//! Index hints of the Data tab: columns in a WHERE filter or in the conditions of a query (`WHERE`, `JOIN … ON`)
//! that no index can serve, and conditions that keep an existing index from being used (the column inside a
//! function call, `LIKE '%…'`). The editor marks them with a short explanation.
//!
//! A static look at the text against the live structure (`TableStructure`) – never `EXPLAIN` (that would be a further
//! statement kind next to the read-only check). The planner may still choose differently (small tables, statistics,
//! another condition with an index narrowing the rows first); the messages say "cannot use an index", never "full
//! scan" as a fact.

use std::collections::HashSet;

use molecp_core::models::DatabaseEngine;

use crate::lexer::{self, SqlToken, TokenKind, Utf16Range};
use crate::structure::{Key, TableStructure};
use crate::text::{substring, utf16};

/// A table the statement reads, with the alias it has there.
#[derive(Debug, Clone, Copy)]
pub struct IndexedTable<'a> {
    /// Table name (without schema) – the qualifier `orders.status` and the messages use it
    pub name: &'a str,
    pub alias: Option<&'a str>,
    pub structure: &'a TableStructure,
    /// Row estimate of the catalog, shown in the message
    pub rows: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HintKind {
    /// No index has the column as its first column
    NoIndex,
    /// The column is only a later column of a multi-column index whose leading column has no condition
    LaterIndexColumn,
    /// An indexed column inside a function call (`DATE(created_at) = …`)
    Function,
    /// An indexed column compared with `LIKE '%…'`
    LeadingWildcard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexHint {
    /// UTF-16 range of the column reference (with its qualifier)
    pub range: Utf16Range,
    pub table: String,
    pub column: String,
    pub kind: HintKind,
    pub message: String,
}

/// Engines whose structure lists real indexes: `ClickHouse` has a sparse sorting key only, `MongoDB` / `Redis` no SQL.
pub fn supported(engine: DatabaseEngine) -> bool {
    matches!(
        engine,
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb | DatabaseEngine::Postgresql | DatabaseEngine::Sqlite
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clause {
    Condition,
    Other,
}

#[derive(Debug, Clone, Copy)]
struct Frame {
    /// Clause outside the parenthesis, restored at `)`
    outer: Clause,
    /// Opened by a function call
    function: bool,
    /// A subquery starts inside (`(SELECT …`) – function calls outside it do not wrap its columns
    subquery: bool,
}

/// One column reference inside a condition.
#[derive(Debug, Clone)]
struct Reference {
    range: Utf16Range,
    table: usize,
    column: String,
    in_function: bool,
    leading_wildcard: bool,
}

/// Hints for `text`: a whole statement (`filter` false – conditions after `WHERE` / `ON`) or the Data tab's WHERE
/// filter (`filter` true – the text is a condition on `tables[0]`).
pub fn hints(text: &str, engine: DatabaseEngine, tables: &[IndexedTable<'_>], filter: bool) -> Vec<IndexHint> {
    if !supported(engine) || tables.is_empty() {
        return Vec::new();
    }
    let u = utf16(text);
    let tokens: Vec<SqlToken> = lexer::tokens_utf16(&u, engine)
        .into_iter()
        .filter(|t| t.kind != TokenKind::Comment)
        .collect();
    let references = references(&u, &tokens, tables, filter);
    // columns with a condition per table – a later column of a multi-column index counts when every column before it
    // has one too
    let conditioned: Vec<HashSet<String>> = (0..tables.len())
        .map(|i| {
            references
                .iter()
                .filter(|r| r.table == i)
                .map(|r| r.column.to_lowercase())
                .collect()
        })
        .collect();
    let qualify = tables.len() > 1;
    let mut result = Vec::new();
    for reference in &references {
        let table = &tables[reference.table];
        let Some(set) = conditioned.get(reference.table) else {
            continue;
        };
        let shown = if qualify {
            format!("{}.{}", table.name, reference.column)
        } else {
            reference.column.clone()
        };
        let Some((kind, message)) = judge(table, reference, set, &shown) else {
            continue;
        };
        result.push(IndexHint {
            range: reference.range,
            table: table.name.to_owned(),
            column: reference.column.clone(),
            kind,
            message,
        });
    }
    result
}

/// Keys a plain comparison can use (FULLTEXT / SPATIAL need `MATCH … AGAINST` / geometry functions).
fn plain_keys(structure: &TableStructure) -> impl Iterator<Item = &Key> {
    structure
        .keys
        .iter()
        .filter(|k| !matches!(k.display_kind(), "FULLTEXT" | "SPATIAL"))
}

fn judge(
    table: &IndexedTable<'_>,
    reference: &Reference,
    conditioned: &HashSet<String>,
    shown: &str,
) -> Option<(HintKind, String)> {
    let column = reference.column.to_lowercase();
    let position = |key: &Key| key.columns.iter().position(|c| c.to_lowercase() == column);
    let usable = plain_keys(table.structure).find(|key| {
        position(key).is_some_and(|p| key.columns[..p].iter().all(|c| conditioned.contains(&c.to_lowercase())))
    });
    let rows = table
        .rows
        .filter(|r| *r > 0)
        .map(|r| format!(" (≈ {} rows)", grouped(r)))
        .unwrap_or_default();
    if let Some(key) = usable {
        let index = index_name(key);
        // PostgreSQL / SQLite expression indexes (`lower(email)`) are listed as "(expression)" – a function call
        // may be exactly what they index
        let expression_index = table
            .structure
            .keys
            .iter()
            .any(|k| k.columns.iter().any(|c| c.starts_with('(')));
        return if reference.in_function && !expression_index {
            Some((
                HintKind::Function,
                format!(
                    "{shown} is inside a function call – the {index} cannot be used for it. Compare the column \
                     itself – e.g. a date range instead of DATE({}) = ….",
                    reference.column
                ),
            ))
        } else if reference.leading_wildcard {
            Some((
                HintKind::LeadingWildcard,
                format!(
                    "LIKE with a leading wildcard cannot use the {index} on {shown} – only a fixed start ('abc%') can."
                ),
            ))
        } else {
            None
        };
    }
    if let Some(key) = plain_keys(table.structure).find(|k| position(k).is_some_and(|p| p > 0)) {
        let missing: Vec<&str> = key
            .columns
            .iter()
            .take_while(|c| c.to_lowercase() != column)
            .filter(|c| !conditioned.contains(&c.to_lowercase()))
            .map(String::as_str)
            .collect();
        return Some((
            HintKind::LaterIndexColumn,
            format!(
                "{shown} is not the first column of the {} ({}) – the index helps only together with a \
                 condition on {}. Otherwise the database reads the whole table{rows}.",
                index_name(key),
                key.columns.join(", "),
                missing.join(", ")
            ),
        ));
    }
    Some((
        HintKind::NoIndex,
        format!(
            "No index on {shown} – this condition cannot use an index. Unless another condition narrows the \
             rows with an index, the database reads the whole table{rows}."
        ),
    ))
}

fn index_name(key: &Key) -> String {
    if key.kind == "PRIMARY" {
        "primary key".to_owned()
    } else {
        format!("index {}", key.name)
    }
}

fn grouped(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if value < 0 { format!("-{out}") } else { out }
}

const DOT: u16 = 46;
const OPEN: u16 = 40;
const CLOSE: u16 = 41;

fn is_space(c: u16) -> bool {
    matches!(c, 32 | 9 | 10 | 13 | 12)
}

/// Column references in condition clauses, resolved to a table of `tables`.
fn references(u: &[u16], tokens: &[SqlToken], tables: &[IndexedTable<'_>], filter: bool) -> Vec<Reference> {
    let text_of = |t: &SqlToken| substring(u, t.range.location, t.range.length);
    let word = |t: &SqlToken| {
        let text = text_of(t);
        if t.kind == TokenKind::QuotedIdentifier {
            let mut chars = text.chars();
            chars.next();
            chars.next_back();
            chars.as_str().to_owned()
        } else {
            text
        }
    };
    let is_name = |t: &SqlToken| matches!(t.kind, TokenKind::Identifier | TokenKind::QuotedIdentifier);
    let start_clause = if filter { Clause::Condition } else { Clause::Other };
    let mut clause = start_clause;
    let mut stack: Vec<Frame> = Vec::new();
    let mut result = Vec::new();
    let mut previous: Option<&SqlToken> = None;
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        // parentheses live in the gaps between tokens (the lexer reports no operators)
        let gap_start = previous.map_or(0, |p| p.range.end());
        let mut first_in_gap = true;
        let gap = u.get(gap_start..token.range.location.min(u.len())).unwrap_or_default();
        for &c in gap {
            match c {
                OPEN => {
                    let function = first_in_gap && previous.is_some_and(|p| p.kind == TokenKind::Function);
                    stack.push(Frame {
                        outer: clause,
                        function,
                        subquery: false,
                    });
                }
                CLOSE => {
                    if let Some(frame) = stack.pop() {
                        clause = frame.outer;
                    }
                }
                c if is_space(c) => continue,
                _ => {}
            }
            first_in_gap = false;
        }
        match token.kind {
            TokenKind::Semicolon => {
                clause = start_clause;
                stack.clear();
            }
            TokenKind::Keyword => match word(token).to_lowercase().as_str() {
                "where" | "on" => clause = Clause::Condition,
                "select" => {
                    if let Some(frame) = stack.last_mut() {
                        frame.subquery = true;
                    }
                    clause = Clause::Other;
                }
                "from" | "join" | "group" | "order" | "having" | "limit" | "offset" | "union" | "intersect"
                | "except" | "window" | "using" | "returning" | "fetch" | "into" | "qualify" => {
                    clause = Clause::Other;
                }
                _ => {}
            },
            _ if is_name(token) && clause == Clause::Condition => {
                // `[schema .] [table .] column` – parts glued by dots without spaces
                let mut parts = vec![word(token)];
                let mut j = i;
                while j + 1 < tokens.len()
                    && is_name(&tokens[j + 1])
                    && u.get(tokens[j].range.end()) == Some(&DOT)
                    && tokens[j + 1].range.location == tokens[j].range.end() + 1
                {
                    j += 1;
                    parts.push(word(&tokens[j]));
                }
                let last = &tokens[j];
                let range = Utf16Range::new(token.range.location, last.range.end() - token.range.location);
                if let Some((table, column)) = resolve(&parts, tables) {
                    let in_function = stack.iter().rev().take_while(|f| !f.subquery).any(|f| f.function);
                    result.push(Reference {
                        range,
                        table,
                        column,
                        in_function,
                        leading_wildcard: leading_wildcard(u, tokens, j, &word),
                    });
                }
                previous = Some(last);
                i = j + 1;
                continue;
            }
            _ => {}
        }
        previous = Some(token);
        i += 1;
    }
    result
}

/// The table (index into `tables`) and the column's name as the structure spells it.
fn resolve(parts: &[String], tables: &[IndexedTable<'_>]) -> Option<(usize, String)> {
    let (column, qualifier) = match parts {
        [column] => (column, None),
        [.., qualifier, column] => (column, Some(qualifier)),
        [] => return None,
    };
    let lower = column.to_lowercase();
    let find = |t: &IndexedTable<'_>| {
        t.structure
            .columns
            .iter()
            .find(|c| c.name.to_lowercase() == lower)
            .map(|c| c.name.clone())
    };
    if let Some(qualifier) = qualifier {
        let q = qualifier.to_lowercase();
        // an alias hides the table name (`FROM orders o` – `orders.id` is then an error anyway)
        let index = tables
            .iter()
            .position(|t| t.alias.is_some_and(|a| a.to_lowercase() == q))
            .or_else(|| {
                tables
                    .iter()
                    .position(|t| t.alias.is_none() && t.name.to_lowercase() == q)
            })?;
        return find(&tables[index]).map(|c| (index, c));
    }
    let mut hits = tables.iter().enumerate().filter_map(|(i, t)| find(t).map(|c| (i, c)));
    let first = hits.next()?;
    // the same name in two tables: ambiguous for the server too – no guess
    if hits.next().is_some() { None } else { Some(first) }
}

/// `column [NOT] LIKE|ILIKE '%…'` – only whitespace between the parts (`a || 'x' LIKE …` is an expression).
fn leading_wildcard(u: &[u16], tokens: &[SqlToken], at: usize, word: &impl Fn(&SqlToken) -> String) -> bool {
    let only_space = |from: usize, to: usize| u.get(from..to).is_some_and(|gap| gap.iter().all(|c| is_space(*c)));
    let mut k = at + 1;
    let mut end = tokens[at].range.end();
    let keyword = |t: &SqlToken, w: &str| t.kind == TokenKind::Keyword && word(t).eq_ignore_ascii_case(w);
    if let Some(t) = tokens.get(k)
        && keyword(t, "not")
        && only_space(end, t.range.location)
    {
        end = t.range.end();
        k += 1;
    }
    let Some(like) = tokens.get(k) else { return false };
    if !(keyword(like, "like") || keyword(like, "ilike")) || !only_space(end, like.range.location) {
        return false;
    }
    let Some(pattern) = tokens.get(k + 1) else { return false };
    if pattern.kind != TokenKind::String || !only_space(like.range.end(), pattern.range.location) {
        return false;
    }
    let text = word(pattern);
    // `'…'`, `E'…'`, `N'…'`: the first character after the opening quote
    text.find('\'')
        .and_then(|q| text[q + 1..].chars().next())
        .is_some_and(|c| c == '%' || c == '_')
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::structure::Column;

    fn orders() -> TableStructure {
        TableStructure {
            columns: vec![
                Column::new("id", "int", false, ""),
                Column::new("customer_id", "int", false, ""),
                Column::new("status", "varchar(20)", false, ""),
                Column::new("created_at", "datetime", false, ""),
                Column::new("note", "text", true, ""),
                Column::new("body", "text", true, ""),
            ],
            keys: vec![
                Key::new("PRIMARY", "PRIMARY", &["id"], "BTREE"),
                Key::new("idx_customer_status", "INDEX", &["customer_id", "status"], "BTREE"),
                Key::new("idx_created", "INDEX", &["created_at"], "BTREE"),
                Key::new("ft_body", "INDEX", &["body"], "FULLTEXT"),
            ],
            ..Default::default()
        }
    }

    fn customers() -> TableStructure {
        TableStructure {
            columns: vec![
                Column::new("id", "int", false, ""),
                Column::new("email", "varchar(200)", false, ""),
                Column::new("city", "varchar(80)", true, ""),
            ],
            keys: vec![
                Key::new("PRIMARY", "PRIMARY", &["id"], "BTREE"),
                Key::new("uq_email", "UNIQUE", &["email"], "BTREE"),
            ],
            ..Default::default()
        }
    }

    fn kinds(text: &str, hints: &[IndexHint]) -> Vec<(String, HintKind)> {
        let u = utf16(text);
        hints
            .iter()
            .map(|h| (substring(&u, h.range.location, h.range.length), h.kind))
            .collect()
    }

    #[test]
    fn filter_marks_unindexed_columns() {
        let s = orders();
        let tables = [IndexedTable {
            name: "orders",
            alias: None,
            structure: &s,
            rows: Some(120_000),
        }];
        let text = "id = 5 AND note LIKE 'x%' OR `status` = 'paid' AND body = 'a'";
        let found = hints(text, DatabaseEngine::Mysql, &tables, true);
        assert_eq!(
            kinds(text, &found),
            [
                ("note".into(), HintKind::NoIndex),
                ("`status`".into(), HintKind::LaterIndexColumn),
                ("body".into(), HintKind::NoIndex),
            ]
        );
        assert!(found[0].message.contains("120,000 rows"), "{}", found[0].message);
        assert!(found[1].message.contains("customer_id"), "{}", found[1].message);
        // with the leading column the later one is fine
        assert!(
            hints(
                "customer_id = 1 AND status = 'paid'",
                DatabaseEngine::Mysql,
                &tables,
                true
            )
            .is_empty()
        );
    }

    #[test]
    fn functions_and_wildcards_on_indexed_columns() {
        let s = orders();
        let tables = [IndexedTable {
            name: "orders",
            alias: None,
            structure: &s,
            rows: None,
        }];
        let text = "DATE(created_at) = '2026-11-01' AND id NOT LIKE '%5' AND id IN (1, 2) AND created_at > NOW()";
        assert_eq!(
            kinds(text, &hints(text, DatabaseEngine::Mysql, &tables, true)),
            [
                ("created_at".into(), HintKind::Function),
                ("id".into(), HintKind::LeadingWildcard),
            ]
        );
    }

    #[test]
    fn statements_check_where_and_on_with_aliases() {
        let (o, c) = (orders(), customers());
        let tables = [
            IndexedTable {
                name: "orders",
                alias: Some("o"),
                structure: &o,
                rows: None,
            },
            IndexedTable {
                name: "customers",
                alias: None,
                structure: &c,
                rows: None,
            },
        ];
        let text = "SELECT o.note, city FROM shop.orders o JOIN customers ON customers.id = o.customer_id \
                    WHERE customers.city = 'Berlin' AND o.note <> '' AND id = 1 ORDER BY o.note";
        let found = hints(text, DatabaseEngine::Mysql, &tables, false);
        // `id` is in both tables – ambiguous, no guess; SELECT / ORDER BY columns are no conditions
        assert_eq!(
            kinds(text, &found),
            [
                ("customers.city".into(), HintKind::NoIndex),
                ("o.note".into(), HintKind::NoIndex),
            ]
        );
        assert!(found[0].message.starts_with("No index on customers.city"));
    }

    #[test]
    fn subqueries_and_unsupported_engines() {
        let s = orders();
        let tables = [IndexedTable {
            name: "orders",
            alias: None,
            structure: &s,
            rows: None,
        }];
        // the function around the subquery does not wrap its WHERE; its SELECT list is no condition
        let text =
            "SELECT * FROM orders WHERE COALESCE((SELECT note FROM orders WHERE status = 'x'), '') = '' AND id = 1";
        assert_eq!(
            kinds(text, &hints(text, DatabaseEngine::Postgresql, &tables, false)),
            [("status".into(), HintKind::LaterIndexColumn)]
        );
        assert!(hints("note = 1", DatabaseEngine::Clickhouse, &tables, true).is_empty());
        assert!(hints("note = 1", DatabaseEngine::Redis, &tables, true).is_empty());
        assert!(hints("", DatabaseEngine::Mysql, &tables, true).is_empty());
    }
}
