//! Autocompletion of the Query editor and the WHERE filter.
//! Table and column names from the data catalog for the word at the cursor. Context: `alias.` / `table.` → columns of
//! that table, `schema.` → its tables; after FROM/JOIN tables first, else the columns of the tables the statement
//! names (FROM/JOIN, with aliases) or the filtered table first. Catalog only – no database call (ADR 0027).

use std::collections::HashSet;

use molecp_core::models::DatabaseEngine;

use crate::catalog::CatalogTable;
use crate::functions;
use crate::lexer::{self, KEYWORDS, SqlToken, TokenKind, Utf16Range};
use crate::quote;
use crate::read_only::WRITE_WORDS;
use crate::text::{stable_sort, substring, utf16};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemKind {
    Column,
    Table,
    Schema,
    Function,
    Keyword,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    pub kind: ItemKind,
    /// Inserted text (quoted when needed)
    pub text: String,
    /// Shown next to it: column type, schema / row estimate, …
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestions {
    /// Range of the typed word that a chosen item replaces
    pub range: Utf16Range,
    pub items: Vec<CompletionItem>,
}

pub const MAX_ITEMS: usize = 60;

/// Not suggested (refused in the Query tab or useless there): `WRITE_WORDS` plus these.
const NON_SELECT_EXTRA: &[&str] = &[
    "show",
    "describe",
    "explain",
    "set",
    "unlock",
    "rename",
    "commit",
    "rollback",
    "begin",
    "start",
    "transaction",
    "use",
    "outfile",
    "dumpfile",
    "load",
    "do",
    "share",
    "values",
    "returning",
    "table",
    "view",
    "index",
    "primary",
    "foreign",
    "references",
    "default",
];

pub fn is_non_select_keyword(word: &str) -> bool {
    WRITE_WORDS.contains(&word) || NON_SELECT_EXTRA.contains(&word)
}

/// MySQL: catalog schema; PostgreSQL: the "schema" part of the catalog's "database.schema"
pub fn sql_schema(table: &CatalogTable, engine: DatabaseEngine) -> &str {
    match (engine, table.schema.split_once('.')) {
        (DatabaseEngine::Postgresql, Some((_, schema))) => schema,
        _ => &table.schema,
    }
}

/// `^[A-Za-z_][A-Za-z0-9_]*$`
fn is_simple_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Name as it can be written: plain when it is a simple identifier and no keyword, else quoted.
pub fn name(value: &str, engine: DatabaseEngine) -> String {
    let simple = is_simple_identifier(value)
        && !lexer::is_keyword(&value.to_lowercase())
        && (engine == DatabaseEngine::Mysql || value == value.to_lowercase()); // PostgreSQL folds unquoted names to lower case
    if simple {
        value.to_owned()
    } else {
        quote::identifier(value, engine)
    }
}

/// Where the completion runs: catalog tables, the tables the text belongs to (WHERE filter: the shown table), the
/// schema whose tables are suggested without schema, and whether it was triggered by hand (also without a prefix).
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub engine: DatabaseEngine,
    pub tables: &'a [CatalogTable],
    pub context_tables: &'a [CatalogTable],
    pub default_schema: Option<&'a str>,
    pub manual: bool,
}

fn is_word(c: u16) -> bool {
    (65..=90).contains(&c) || (97..=122).contains(&c) || (48..=57).contains(&c) || c == 95 || c == 36 || c > 127
}

/// `text`/`cursor` in UTF-16.
pub fn suggestions(text: &str, cursor: usize, ctx: &Context<'_>) -> Option<Suggestions> {
    let engine = ctx.engine;
    let u = utf16(text);
    if cursor > u.len() {
        return None;
    }
    let tokens = lexer::tokens_utf16(&u, engine);
    let sub = |r: Utf16Range| substring(&u, r.location, r.length);
    // no completion inside strings, comments, quoted identifiers
    let inside = |token: &SqlToken| {
        if !matches!(
            token.kind,
            TokenKind::String | TokenKind::Comment | TokenKind::QuotedIdentifier
        ) || token.range.location >= cursor
            || cursor > token.range.end()
        {
            return false;
        }
        if cursor < token.range.end() || token.kind == TokenKind::Comment {
            return true;
        }
        // at the end: inside only while the quote is still open
        let body: Vec<char> = sub(token.range).chars().collect();
        body.len() < 2 || body.last() != body.first()
    };
    if tokens.iter().any(inside) {
        return None;
    }
    let mut start = cursor;
    while start > 0 && is_word(u[start - 1]) {
        start -= 1;
    }
    let prefix = substring(&u, start, cursor - start);
    if prefix.chars().next().is_some_and(char::is_numeric) {
        return None; // a number
    }
    let range = Utf16Range::new(start, cursor - start);

    // qualifier before "."  (a.b| → a; s.t.c| → t with schema s)
    let name_ending_at = |end: usize| -> Option<(String, usize)> {
        let token = tokens.iter().rev().find(|t| {
            t.range.end() == end
                && matches!(
                    t.kind,
                    TokenKind::Identifier | TokenKind::QuotedIdentifier | TokenKind::Keyword
                )
        })?;
        let mut value = sub(token.range);
        if token.kind == TokenKind::QuotedIdentifier {
            value = strip_quotes(&value);
        }
        Some((value, token.range.location))
    };
    let mut qualifier: Option<String> = None;
    let mut qualifier_schema: Option<String> = None;
    if start > 0 && u[start - 1] == 46 {
        let (q, q_start) = name_ending_at(start - 1)?;
        qualifier = Some(q);
        if q_start > 0 && u[q_start - 1] == 46 {
            qualifier_schema = name_ending_at(q_start - 1).map(|(s, _)| s);
        }
    }
    if !(ctx.manual || !prefix.is_empty() || qualifier.is_some()) {
        return None;
    }

    let statement_range = lexer::statement_utf16(&u, cursor, engine).unwrap_or(Utf16Range::new(0, u.len()));
    let statement_tokens: Vec<SqlToken> = tokens
        .iter()
        .filter(|t| statement_range.contains(t.range.location) || t.range.location == statement_range.end())
        .copied()
        .collect();
    let referenced = references(&statement_tokens, &u, engine, ctx.tables, ctx.default_schema);
    let lower = prefix.to_lowercase();

    let finish = |groups: Vec<Vec<CompletionItem>>| -> Option<Suggestions> {
        // 0 = prefix, 1 = contains
        let matches = |value: &str| -> Option<u8> {
            let v = value.to_lowercase();
            if lower.is_empty() || v.starts_with(&lower) {
                return Some(0);
            }
            v.contains(&lower).then_some(1)
        };
        let mut seen: HashSet<String> = HashSet::new();
        let mut ranked: Vec<(u8, usize, CompletionItem)> = Vec::new();
        for item in groups.into_iter().flatten() {
            let key = item.text.to_lowercase();
            let plain = item.text.trim_matches(['`', '"']);
            let last = plain.split('.').rfind(|s| !s.is_empty()).unwrap_or(plain);
            if seen.contains(&key) {
                continue;
            }
            let Some(quality) = matches(last).or_else(|| matches(plain)) else {
                continue;
            };
            // the word is already complete
            if !lower.is_empty() && last.to_lowercase() == lower && item.kind != ItemKind::Table {
                seen.insert(key);
                continue;
            }
            seen.insert(key);
            let order = ranked.len();
            ranked.push((quality, order, item));
        }
        stable_sort(
            &mut ranked,
            &|a: &(u8, usize, CompletionItem), b: &(u8, usize, CompletionItem)| (a.0, a.1) < (b.0, b.1),
        );
        let items: Vec<CompletionItem> = ranked.into_iter().take(MAX_ITEMS).map(|r| r.2).collect();
        (!items.is_empty()).then_some(Suggestions { range, items })
    };
    let columns_of = |table: &CatalogTable| -> Vec<CompletionItem> {
        table
            .columns
            .iter()
            .map(|c| CompletionItem {
                kind: ItemKind::Column,
                text: name(&c.name, engine),
                detail: c.type_name.clone(),
            })
            .collect()
    };
    let table_item = |table: &CatalogTable, qualified: bool| -> CompletionItem {
        let schema = sql_schema(table, engine);
        let text = if qualified {
            format!("{}.{}", name(schema, engine), name(&table.name, engine))
        } else {
            name(&table.name, engine)
        };
        let rows = table.rows.map(|r| format!(" · ~{r}")).unwrap_or_default();
        let view = if table.view == Some(true) { "view in " } else { "" };
        CompletionItem {
            kind: ItemKind::Table,
            text,
            detail: format!("{view}{schema}{rows}"),
        }
    };
    let in_default = |table: &CatalogTable| ctx.default_schema == Some(sql_schema(table, engine));

    if let Some(qualifier) = qualifier {
        let q = qualifier.to_lowercase();
        let mut groups: Vec<Vec<CompletionItem>> = Vec::new();
        let hit = referenced
            .iter()
            .find(|r| r.alias.as_deref().map(str::to_lowercase).as_deref() == Some(q.as_str()))
            .or_else(|| referenced.iter().find(|r| r.table.name.to_lowercase() == q));
        if let Some(hit) = hit {
            groups.push(columns_of(hit.table));
        }
        let named: Vec<&CatalogTable> = ctx
            .tables
            .iter()
            .filter(|t| {
                t.name.to_lowercase() == q
                    && qualifier_schema
                        .as_ref()
                        .is_none_or(|s| sql_schema(t, engine).to_lowercase() == s.to_lowercase())
            })
            .collect();
        if let Some(table) = named.iter().find(|t| in_default(t)).or_else(|| named.first()) {
            groups.push(columns_of(table));
        }
        if qualifier_schema.is_none() {
            groups.push(
                ctx.tables
                    .iter()
                    .filter(|t| sql_schema(t, engine).to_lowercase() == q)
                    .map(|t| table_item(t, false))
                    .collect(),
            );
        }
        return finish(groups);
    }

    // keyword before the word: FROM/JOIN → tables first
    let previous = tokens
        .iter()
        .rev()
        .find(|t| t.range.end() <= start && t.kind != TokenKind::Comment);
    let previous_word = previous.map(|t| sub(t.range).to_lowercase()).unwrap_or_default();
    let wants_table = previous.is_some_and(|t| t.kind == TokenKind::Keyword)
        && ["from", "join", "into", "update", "table"].contains(&previous_word.as_str());

    let context_columns: Vec<CompletionItem> = referenced
        .iter()
        .map(|r| r.table)
        .chain(ctx.context_tables.iter())
        .flat_map(columns_of)
        .collect();
    let aliases: Vec<CompletionItem> = referenced
        .iter()
        .filter_map(|r| {
            r.alias.as_ref().map(|a| CompletionItem {
                kind: ItemKind::Table,
                text: a.clone(),
                detail: format!("alias of {}", r.table.name),
            })
        })
        .collect();
    let mut sorted: Vec<&CatalogTable> = ctx.tables.iter().collect();
    stable_sort(&mut sorted, &|a: &&CatalogTable, b: &&CatalogTable| {
        (u8::from(!in_default(a)), &a.name) < (u8::from(!in_default(b)), &b.name)
    });
    let table_items: Vec<CompletionItem> = sorted
        .iter()
        .map(|t| table_item(t, ctx.default_schema.is_some() && !in_default(t)))
        .collect();
    let mut schemas: Vec<CompletionItem> = Vec::new();
    for table in ctx.tables {
        let text = name(sql_schema(table, engine), engine);
        if !schemas.iter().any(|s| s.text == text) {
            let detail = if engine == DatabaseEngine::Postgresql {
                "schema"
            } else {
                "database"
            };
            schemas.push(CompletionItem {
                kind: ItemKind::Schema,
                text,
                detail: detail.to_owned(),
            });
        }
    }
    let upper = prefix.chars().next().is_none_or(char::is_uppercase);
    let short = lower.chars().count() < 2 || wants_table;
    // keywords of a SELECT only, by prefix
    let keywords: Vec<CompletionItem> = if short {
        Vec::new()
    } else {
        let mut words: Vec<&str> = KEYWORDS.iter().copied().filter(|k| !is_non_select_keyword(k)).collect();
        words.sort_unstable();
        words.dedup();
        words
            .into_iter()
            .filter(|k| k.starts_with(&lower))
            .map(|k| CompletionItem {
                kind: ItemKind::Keyword,
                text: if upper { k.to_uppercase() } else { k.to_owned() },
                detail: "keyword".to_owned(),
            })
            .collect()
    };
    let functions: Vec<CompletionItem> = if short {
        Vec::new()
    } else {
        functions::ENTRIES
            .iter()
            .filter(|e| e.available(engine))
            .map(|e| CompletionItem {
                kind: ItemKind::Function,
                text: format!(
                    "{}(",
                    if upper {
                        e.name.to_owned()
                    } else {
                        e.name.to_lowercase()
                    }
                ),
                detail: format!("{}({})", e.name, e.arguments.join(", ")),
            })
            .collect()
    };
    finish(if wants_table {
        vec![table_items, schemas, context_columns]
    } else {
        vec![aliases, context_columns, table_items, schemas, functions, keywords]
    })
}

/// `"name"` / `` `name` `` without the outer quote characters (first and last character dropped).
fn strip_quotes(value: &str) -> String {
    let mut chars = value.chars();
    chars.next();
    chars.next_back();
    chars.as_str().to_owned()
}

/// Tables named after FROM / JOIN (also "a, b" lists) with their aliases.
pub fn references<'a>(
    tokens: &[SqlToken],
    u: &[u16],
    engine: DatabaseEngine,
    tables: &'a [CatalogTable],
    default_schema: Option<&str>,
) -> Vec<OwnedReference<'a>> {
    let value = |t: &SqlToken| {
        let text = substring(u, t.range.location, t.range.length);
        if t.kind == TokenKind::QuotedIdentifier {
            strip_quotes(&text)
        } else {
            text
        }
    };
    let is_name = |t: &SqlToken| matches!(t.kind, TokenKind::Identifier | TokenKind::QuotedIdentifier);
    let char_after = |t: &SqlToken| -> Option<u16> {
        let mut k = t.range.end();
        while k < u.len() && matches!(u[k], 32 | 9 | 10 | 13) {
            k += 1;
        }
        u.get(k).copied()
    };
    let mut result: Vec<OwnedReference<'a>> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let word = if tokens[i].kind == TokenKind::Keyword {
            value(&tokens[i]).to_lowercase()
        } else {
            String::new()
        };
        if word != "from" && word != "join" {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < tokens.len() && is_name(&tokens[j]) {
            // [schema .] table
            let mut schema: Option<String> = None;
            let mut table = value(&tokens[j]);
            if j + 1 < tokens.len()
                && is_name(&tokens[j + 1])
                && u.get(tokens[j].range.end()) == Some(&46)
                && tokens[j + 1].range.location == tokens[j].range.end() + 1
            {
                schema = Some(table);
                table = value(&tokens[j + 1]);
                j += 1;
            }
            let end = tokens[j];
            j += 1;
            let mut alias: Option<String> = None;
            if char_after(&end) != Some(44) && j < tokens.len() {
                // no comma directly after the table
                if tokens[j].kind == TokenKind::Keyword
                    && value(&tokens[j]).to_lowercase() == "as"
                    && j + 1 < tokens.len()
                    && is_name(&tokens[j + 1])
                {
                    alias = Some(value(&tokens[j + 1]));
                    j += 2;
                } else if is_name(&tokens[j]) {
                    alias = Some(value(&tokens[j]));
                    j += 1;
                }
            }
            let table_lower = table.to_lowercase();
            let candidates: Vec<&'a CatalogTable> = tables
                .iter()
                .filter(|t| {
                    t.name.to_lowercase() == table_lower
                        && schema
                            .as_ref()
                            .is_none_or(|s| sql_schema(t, engine).to_lowercase() == s.to_lowercase())
                })
                .collect();
            let hit = candidates
                .iter()
                .find(|t| default_schema == Some(sql_schema(t, engine)))
                .or_else(|| candidates.first());
            if let Some(hit) = hit {
                result.push(OwnedReference { table: hit, alias });
            }
            // "a x, b y": continue after a comma
            let last = if j > 0 { tokens[j - 1] } else { end };
            if char_after(&last) != Some(44) {
                break;
            }
        }
        i = j.max(i + 1);
    }
    result
}

/// `references` result: the catalog table and its alias (owned text from the statement).
#[derive(Debug, Clone)]
pub struct OwnedReference<'a> {
    pub table: &'a CatalogTable,
    pub alias: Option<String>,
}
