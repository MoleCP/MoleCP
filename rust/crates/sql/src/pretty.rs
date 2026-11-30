//! "Format" in the Query tab: SQL as one readable block – clause keywords on their own lines with their content
//! indented below (4 spaces), one list item per line, `AND` / `OR` of a condition on their own lines, subqueries
//! indented (user, 2026-11-30). Queries an AI assistant sent through MCP
//! arrive as one long line (the activity log keeps them as sent).
//!
//! Only whitespace changes, plus upper case for words that are reserved in MySQL and PostgreSQL alike (never an
//! unquoted table name – MySQL table names can be case-sensitive) and for the built-in functions of `functions`. Strings, quoted names, comments, numbers and
//! operators are copied as they are. [`format`] re-reads its result and refuses it when the tokens differ from the
//! input (a `-` next to a `-` would start a comment, a glued `N'…'` prefix must stay glued) – the text then stays as
//! it was. Formatting never decides what runs: the Query tab's checks run on whatever is in the editor.

use molecp_core::models::DatabaseEngine;

use crate::functions;
use crate::lexer::{self, TokenKind};
use crate::text::utf16;

/// Indentation per level.
const INDENT: &str = "    ";

/// Reserved in MySQL and PostgreSQL – written in upper case (`end` only inside `CASE`, `intersect` / `except` only
/// for PostgreSQL: not reserved before MySQL 8.0.31).
const UPPER: &[&str] = &[
    "select", "from", "where", "and", "or", "not", "in", "is", "null", "like", "between", "join", "left", "right",
    "inner", "outer", "cross", "on", "using", "group", "by", "order", "having", "as", "distinct", "union", "all",
    "case", "when", "then", "else", "asc", "desc", "with", "exists", "true", "false", "limit", "natural",
];

/// Operators written with a space on both sides; any other operator text keeps the spacing it had (`$1`, `::`, `t.*`).
const BINARY: &[&str] = &[
    "=", "<", ">", "<=", ">=", "<>", "!=", "<=>", "||", "&&", "+", "-", "*", "/", "%", ":=", "->", "->>",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    /// A lexer token: kind, text, glued to the item before it (no whitespace in the input)
    Word(TokenKind, String),
    Open,
    Close,
    Comma,
    /// Operator text between tokens (one whitespace-free run)
    Op(String),
}

#[derive(Debug, Clone)]
struct Piece {
    item: Item,
    /// No whitespace before it in the input
    glued: bool,
}

/// The input as tokens and the punctuation between them.
fn pieces(text: &str, engine: DatabaseEngine) -> Vec<Piece> {
    let u = utf16(text);
    let mut out: Vec<Piece> = Vec::new();
    let mut glued = false;
    let gap = |from: usize, to: usize, out: &mut Vec<Piece>, glued: &mut bool| {
        let mut run = String::new();
        let flush = |run: &mut String, out: &mut Vec<Piece>, glued: &mut bool| {
            if !run.is_empty() {
                out.push(Piece {
                    item: Item::Op(std::mem::take(run)),
                    glued: *glued,
                });
                *glued = true;
            }
        };
        for c in char::decode_utf16(u[from..to].iter().copied()).map(|c| c.unwrap_or('\u{FFFD}')) {
            if c.is_whitespace() {
                flush(&mut run, out, glued);
                *glued = false;
                continue;
            }
            let single = match c {
                '(' => Some(Item::Open),
                ')' => Some(Item::Close),
                ',' => Some(Item::Comma),
                _ => None,
            };
            match single {
                Some(item) => {
                    flush(&mut run, out, glued);
                    out.push(Piece { item, glued: *glued });
                    *glued = true;
                }
                None => run.push(c),
            }
        }
        flush(&mut run, out, glued);
    };
    let mut at = 0;
    for token in lexer::tokens_utf16(&u, engine) {
        gap(at, token.range.location, &mut out, &mut glued);
        let word = String::from_utf16_lossy(&u[token.range.location..token.range.end()]);
        out.push(Piece {
            item: Item::Word(token.kind, word),
            glued,
        });
        glued = true;
        at = token.range.end();
    }
    gap(at, u.len(), &mut out, &mut glued);
    if let Some(first) = out.first_mut() {
        first.glued = false;
    }
    out
}

/// What must stay the same: every token (keywords in lower case) and operator run, and the gluing that carries
/// meaning – two words, or an operator that is no plain binary operator and its neighbor.
fn signature(text: &str, engine: DatabaseEngine) -> Vec<String> {
    let list = pieces(text, engine);
    let mut out = Vec::with_capacity(list.len());
    for (index, piece) in list.iter().enumerate() {
        let text = match &piece.item {
            Item::Word(TokenKind::Keyword, w) => format!("k:{}", w.to_lowercase()),
            Item::Word(TokenKind::Function, w) if functions::entry(w, engine).is_some() => {
                format!("f:{}", w.to_lowercase())
            }
            Item::Word(kind, w) => format!("{kind:?}:{w}"),
            Item::Open => "(".to_owned(),
            Item::Close => ")".to_owned(),
            Item::Comma => ",".to_owned(),
            Item::Op(op) => format!("o:{op}"),
        };
        let previous = index.checked_sub(1).and_then(|i| list.get(i));
        let meaningful_glue = piece.glued && previous.is_some_and(|p| glue_matters(&p.item, &piece.item));
        out.push(if meaningful_glue { format!("+{text}") } else { text });
    }
    out
}

/// What a clause holds – decides where commas and `AND` / `OR` break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clause {
    None,
    /// SELECT, FROM, GROUP BY, ORDER BY, WITH, WINDOW: one item per line
    List,
    /// WHERE, HAVING: `AND` / `OR` start a line at the content's indentation
    Condition,
    /// A join line: its `ON … AND …` continue one level deeper
    Join,
    /// LIMIT, OFFSET and the like: kept on one line
    Plain,
    /// UNION, INTERSECT, EXCEPT: a line of its own
    SetOperator,
}

/// One query level: the top level of a statement or a subquery / CTE body.
#[derive(Debug, Clone, Copy)]
struct Level {
    /// Indentation of its clause keywords; the clause content is one level deeper
    clause_indent: usize,
    clause: Clause,
    /// Indentation of the line its `(` stands on – the `)` goes there
    close_indent: usize,
}

/// Formats `text` (one or several statements): clause keywords on their own line, their content one level
/// (4 spaces) deeper, one list item per line, `AND` / `OR` of a condition on their own lines, subqueries indented.
/// `Err` = the result would not be the same SQL – keep the text.
pub fn format(text: &str, engine: DatabaseEngine) -> Result<String, String> {
    let list = pieces(text, engine);
    let top = Level {
        clause_indent: 0,
        clause: Clause::None,
        close_indent: 0,
    };
    let mut out = String::new();
    let mut levels: Vec<Level> = vec![top];
    // every open parenthesis: true = subquery (has a level)
    let mut frames: Vec<bool> = Vec::new();
    let mut line_start = true;
    let mut indent = 0usize;
    let mut case_depth = 0usize;
    let mut between = false;
    let mut blank_line = false;
    // after a clause keyword: its content starts on the next line (modifiers like BY / DISTINCT stay)
    let mut content_pending = false;
    let mut previous: Option<&Item> = None;
    // clause breaks only outside plain parentheses (function arguments, IN lists, grouped conditions)
    let breakable = |frames: &[bool]| frames.last().is_none_or(|subquery| *subquery);

    let newline = |out: &mut String, line_start: &mut bool, indent: &mut usize, to: usize| {
        if !out.is_empty() && !*line_start {
            while out.ends_with(' ') {
                out.pop();
            }
            out.push('\n');
        }
        *line_start = true;
        *indent = to;
    };

    for (index, piece) in list.iter().enumerate() {
        let next_keyword = match list.get(index + 1).map(|p| &p.item) {
            Some(Item::Word(TokenKind::Keyword, w)) => Some(w.to_lowercase()),
            _ => None,
        };
        let lower = match &piece.item {
            Item::Word(TokenKind::Keyword, w) => w.to_lowercase(),
            _ => String::new(),
        };
        let previous_keyword = match previous {
            Some(Item::Word(TokenKind::Keyword, w)) => w.to_lowercase(),
            _ => String::new(),
        };

        // MARK: line breaks before the item
        if blank_line {
            if !matches!(piece.item, Item::Word(TokenKind::Semicolon, _)) {
                newline(&mut out, &mut line_start, &mut indent, 0);
                out.push('\n');
            }
            blank_line = false;
        }
        let closes_subquery = matches!(piece.item, Item::Close) && frames.last() == Some(&true);
        if closes_subquery {
            frames.pop();
            let closed = levels.pop().unwrap_or(top);
            if levels.is_empty() {
                levels.push(top);
            }
            content_pending = false;
            newline(&mut out, &mut line_start, &mut indent, closed.close_indent);
        }
        let level = levels.last().copied().unwrap_or(top);
        let content = level.clause_indent + 1;
        let mut is_clause = false;
        if let Item::Word(TokenKind::Keyword, _) = piece.item
            && breakable(&frames)
        {
            const JOINS: [&str; 9] = [
                "left",
                "right",
                "inner",
                "outer",
                "cross",
                "full",
                "natural",
                "join",
                "straight_join",
            ];
            let clause = match lower.as_str() {
                "select" | "from" | "window" => Some(Clause::List),
                "with" if previous_keyword != "start" => Some(Clause::List),
                "group" | "order" if next_keyword.as_deref() == Some("by") => Some(Clause::List),
                "where" | "having" => Some(Clause::Condition),
                "limit" | "offset" | "fetch" => Some(Clause::Plain),
                "union" | "intersect" | "except" => Some(Clause::SetOperator),
                // LEFT(…) / RIGHT(…) are functions, not joins
                w if JOINS.contains(&w)
                    && !JOINS.contains(&previous_keyword.as_str())
                    && list.get(index + 1).map(|p| &p.item) != Some(&Item::Open) =>
                {
                    Some(Clause::Join)
                }
                _ => None,
            };
            if let Some(clause) = clause {
                is_clause = true;
                between = false;
                if clause == Clause::Join {
                    newline(&mut out, &mut line_start, &mut indent, content);
                    content_pending = false;
                } else {
                    newline(&mut out, &mut line_start, &mut indent, level.clause_indent);
                    content_pending = clause != Clause::SetOperator;
                }
                if let Some(last) = levels.last_mut() {
                    last.clause = clause;
                }
            } else if matches!(lower.as_str(), "and" | "or") {
                match level.clause {
                    _ if lower == "and" && between => between = false,
                    Clause::Condition => newline(&mut out, &mut line_start, &mut indent, content),
                    Clause::Join => newline(&mut out, &mut line_start, &mut indent, content + 1),
                    _ => {}
                }
            }
        }
        if lower == "between" {
            between = true;
        }
        // the clause's content starts one level deeper on the next line; BY / DISTINCT / ALL stay with the keyword
        if content_pending && !is_clause {
            let modifier = matches!(lower.as_str(), "by" | "distinct" | "all" | "recursive")
                || matches!(piece.item, Item::Word(TokenKind::Semicolon, _));
            if !modifier {
                newline(&mut out, &mut line_start, &mut indent, content);
                content_pending = false;
            }
        }

        // MARK: the item
        let space = !line_start && spaced(previous, piece, &list, index);
        if line_start {
            out.push_str(&INDENT.repeat(indent));
            line_start = false;
        } else if space {
            out.push(' ');
        }
        match &piece.item {
            Item::Word(TokenKind::Keyword, w) => {
                let upper = UPPER.contains(&lower.as_str())
                    || (lower == "end" && case_depth > 0)
                    || (engine == DatabaseEngine::Postgresql && matches!(lower.as_str(), "intersect" | "except"));
                out.push_str(&if upper { w.to_uppercase() } else { w.clone() });
                if lower == "case" {
                    case_depth += 1;
                } else if lower == "end" {
                    case_depth = case_depth.saturating_sub(1);
                }
            }
            // built-in functions (the Query tab's function help knows them) are case-insensitive in both engines
            Item::Word(TokenKind::Function, w) if functions::entry(w, engine).is_some() => {
                out.push_str(&w.to_uppercase());
            }
            Item::Word(TokenKind::Comment, w) => {
                out.push_str(w);
                if !w.starts_with("/*") {
                    // a line comment ends the line
                    let same = indent;
                    newline(&mut out, &mut line_start, &mut indent, same);
                }
            }
            Item::Word(TokenKind::Semicolon, w) => {
                out.push_str(w);
                frames.clear();
                levels = vec![top];
                case_depth = 0;
                content_pending = false;
                blank_line = true;
            }
            Item::Word(_, w) | Item::Op(w) => out.push_str(w),
            Item::Open => {
                out.push('(');
                let subquery = matches!(next_keyword.as_deref(), Some("select" | "with"));
                frames.push(subquery);
                if subquery {
                    levels.push(Level {
                        clause_indent: indent + 1,
                        clause: Clause::None,
                        close_indent: indent,
                    });
                }
            }
            Item::Close => {
                if !closes_subquery {
                    frames.pop();
                }
                out.push(')');
            }
            Item::Comma => {
                out.push(',');
                if breakable(&frames) && level.clause == Clause::List {
                    newline(&mut out, &mut line_start, &mut indent, content);
                }
            }
        }
        previous = Some(&piece.item);
    }
    let formatted = out.trim_end().to_owned();
    if signature(text, engine) == signature(&formatted, engine) {
        Ok(formatted)
    } else {
        Err("This SQL cannot be formatted without changing it – it stays as it is.".to_owned())
    }
}

/// Gluing that carries meaning: a prefix and its string (`N'x'`, `x'0A'`, `E'…'`, `_utf8mb4'…'`), or an operator
/// other than the plain binary ones and its neighbor (`$1`, `::`, `t.*`, `a.b`). Any other gluing (`` `a`IS ``) is
/// only layout.
fn glue_matters(previous: &Item, item: &Item) -> bool {
    match (previous, item) {
        (Item::Word(a, _), Item::Word(b, _)) => {
            matches!(a, TokenKind::Identifier | TokenKind::Keyword)
                && matches!(b, TokenKind::String | TokenKind::QuotedIdentifier)
        }
        (Item::Op(op), _) | (_, Item::Op(op)) => !BINARY.contains(&op.as_str()),
        _ => false,
    }
}

/// Whether a space goes between `previous` and `piece` (both on the same line).
fn spaced(previous: Option<&Item>, piece: &Piece, list: &[Piece], index: usize) -> bool {
    let tight = match (previous, &piece.item) {
        (None | Some(Item::Open), _)
        | (_, Item::Comma | Item::Close | Item::Word(TokenKind::Semicolon, _))
        | (Some(Item::Word(TokenKind::Function, _)), Item::Open) => true,
        (Some(before), item) if piece.glued && glue_matters(before, item) => true,
        // unary + / -: no space between the sign and its operand
        (Some(Item::Op(op)), _) => (op == "-" || op == "+") && unary_at(list, index - 1),
        _ => false,
    };
    !tight
}

/// Whether the operator at `index` is a sign: nothing, `(`, `,`, an operator or a keyword before it.
fn unary_at(list: &[Piece], index: usize) -> bool {
    match index.checked_sub(1).and_then(|i| list.get(i)).map(|p| &p.item) {
        None | Some(Item::Open | Item::Comma | Item::Op(_)) => true,
        Some(Item::Word(kind, _)) => *kind == TokenKind::Keyword,
        Some(Item::Close) => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const MYSQL: DatabaseEngine = DatabaseEngine::Mysql;
    const PG: DatabaseEngine = DatabaseEngine::Postgresql;

    /// Lines joined with "\n" – the expected layouts stay readable here.
    fn lines(list: &[&str]) -> String {
        list.join("\n")
    }

    #[test]
    fn keyword_lines_with_indented_content() {
        // the layout asked for (user, 2026-11-30, translated); a glued `IS` gets its space
        let sql = "select max(`column`) from `table` where `columnB`IS NOT NULL and `columnC` IS NULL";
        assert_eq!(
            format(sql, MYSQL).unwrap(),
            lines(&[
                "SELECT",
                "    MAX(`column`)",
                "FROM",
                "    `table`",
                "WHERE",
                "    `columnB` IS NOT NULL",
                "    AND `columnC` IS NULL",
            ])
        );
    }

    #[test]
    fn lists_joins_and_conditions() {
        let sql = "select p.plan, count(*) as n, sum(o.amount) from shop.orders o left join shop.plans p on p.id = o.plan_id and p.active = 1 where o.status <> 'cancelled' and (o.is_test = 0 or o.id in (1,2)) group by p.plan order by n desc limit 10";
        assert_eq!(
            format(sql, MYSQL).unwrap(),
            lines(&[
                "SELECT",
                "    p.plan,",
                "    COUNT(*) AS n,",
                "    SUM(o.amount)",
                "FROM",
                "    shop.orders o",
                "    LEFT JOIN shop.plans p ON p.id = o.plan_id",
                "        AND p.active = 1",
                "WHERE",
                "    o.status <> 'cancelled'",
                "    AND (o.is_test = 0 OR o.id IN (1, 2))",
                "GROUP BY",
                "    p.plan",
                "ORDER BY",
                "    n DESC",
                "LIMIT",
                "    10",
            ])
        );
    }

    #[test]
    fn subqueries_ctes_and_statements() {
        let sql = "SELECT id FROM t WHERE id IN (SELECT t_id FROM u WHERE x BETWEEN 1 AND 5); select distinct 1";
        assert_eq!(
            format(sql, MYSQL).unwrap(),
            lines(&[
                "SELECT",
                "    id",
                "FROM",
                "    t",
                "WHERE",
                "    id IN (",
                "        SELECT",
                "            t_id",
                "        FROM",
                "            u",
                "        WHERE",
                "            x BETWEEN 1 AND 5",
                "    );",
                "",
                "SELECT DISTINCT",
                "    1",
            ])
        );
        let cte = "with a as (select 1 as x), b as (select 2) select * from a union all select * from b";
        assert_eq!(
            format(cte, PG).unwrap(),
            lines(&[
                "WITH",
                "    a AS (",
                "        SELECT",
                "            1 AS x",
                "    ),",
                "    b AS (",
                "        SELECT",
                "            2",
                "    )",
                "SELECT",
                "    *",
                "FROM",
                "    a",
                "UNION ALL",
                "SELECT",
                "    *",
                "FROM",
                "    b",
            ])
        );
    }

    #[test]
    fn keeps_what_carries_meaning() {
        // strings, comments, casts, placeholders, prefixes, signs, table names that are no reserved words
        let sql = "-- top\nselect 'a  ,  b', N'x', x'0A', $1::int, -1, a - -1, t.*, \"order\" /* c */ from Status where e = E'\\n'";
        let formatted = format(sql, PG).unwrap();
        assert_eq!(
            formatted,
            lines(&[
                "-- top",
                "SELECT",
                "    'a  ,  b',",
                "    N'x',",
                "    x'0A',",
                "    $1::int,",
                "    -1,",
                "    a - -1,",
                "    t.*,",
                "    \"order\" /* c */",
                "FROM",
                "    Status",
                "WHERE",
                "    e = E'\\n'",
            ])
        );
        assert_eq!(
            format(&formatted, PG).unwrap(),
            formatted,
            "formatting twice changes nothing"
        );
        // CASE … END stays on its line, END in upper case only there; LEFT(…) is a function, not a join
        assert_eq!(
            format("select case when a then 1 else 2 end as v, left(name, 2) from t", MYSQL).unwrap(),
            lines(&[
                "SELECT",
                "    CASE WHEN a THEN 1 ELSE 2 END AS v,",
                "    LEFT(name, 2)",
                "FROM",
                "    t"
            ])
        );
    }

    #[test]
    fn refuses_instead_of_changing_sql() {
        // `= - -1` would become `=--1` (a comment) – refused, the text stays
        assert!(!matches!(format("select 1 = - -1", MYSQL), Ok(f) if f.contains("--")));
        assert_eq!(format("", MYSQL).unwrap(), "");
    }
}
