//! "Format" in the Query tab: SQL as one readable block – clauses on their own lines, the select list one column per
//! line, `AND` / `OR` of a condition on their own lines, subqueries indented. Queries an AI assistant sent through MCP
//! arrive as one long line (the activity log keeps them as sent).
//!
//! Only whitespace changes, plus upper case for words that are reserved in MySQL and PostgreSQL alike (never an
//! unquoted table name – MySQL table names can be case-sensitive). Strings, quoted names, comments, numbers and
//! operators are copied as they are. [`format`] re-reads its result and refuses it when the tokens differ from the
//! input (a `-` next to a `-` would start a comment, a glued `N'…'` prefix must stay glued) – the text then stays as
//! it was. Formatting never decides what runs: the Query tab's checks run on whatever is in the editor.

use molecp_core::models::DatabaseEngine;

use crate::lexer::{self, TokenKind};
use crate::text::utf16;

/// Indentation per level.
const INDENT: &str = "  ";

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
            Item::Word(kind, w) => format!("{kind:?}:{w}"),
            Item::Open => "(".to_owned(),
            Item::Close => ")".to_owned(),
            Item::Comma => ",".to_owned(),
            Item::Op(op) => format!("o:{op}"),
        };
        let previous = index.checked_sub(1).and_then(|i| list.get(i));
        let meaningful_glue = piece.glued
            && previous.is_some_and(|p| match (&p.item, &piece.item) {
                (Item::Word(a, _), Item::Word(b, _)) => *a != TokenKind::Comment && *b != TokenKind::Comment,
                (Item::Op(op), _) | (_, Item::Op(op)) => !BINARY.contains(&op.as_str()),
                _ => false,
            });
        out.push(if meaningful_glue { format!("+{text}") } else { text });
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clause {
    None,
    Select,
    With,
    /// WHERE, HAVING, ON of a join: AND / OR start a line
    Condition,
    Other,
}

#[derive(Debug, Clone, Copy)]
struct Frame {
    subquery: bool,
}

/// Formats `text` (one or several statements). `Err` = the result would not be the same SQL – keep the text.
pub fn format(text: &str, engine: DatabaseEngine) -> Result<String, String> {
    let list = pieces(text, engine);
    let mut out = String::new();
    // per subquery level: its clause; frames: every open parenthesis
    let mut clauses: Vec<Clause> = vec![Clause::None];
    let mut frames: Vec<Frame> = Vec::new();
    let mut line_start = true;
    let mut indent = 0usize;
    let mut case_depth = 0usize;
    let mut between = false;
    let mut blank_line = false;
    let mut previous: Option<&Item> = None;
    let level = |frames: &[Frame]| frames.iter().filter(|f| f.subquery).count();
    // clause breaks only outside plain parentheses (function arguments, IN lists, grouped conditions)
    let breakable = |frames: &[Frame]| frames.last().is_none_or(|f| f.subquery);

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
        let next = list.get(index + 1).map(|p| &p.item);
        let next_word = |offset: usize| match list.get(index + offset).map(|p| &p.item) {
            Some(Item::Word(TokenKind::Keyword, w)) => Some(w.to_lowercase()),
            _ => None,
        };
        let lower = match &piece.item {
            Item::Word(TokenKind::Keyword, w) => w.to_lowercase(),
            _ => String::new(),
        };
        let lvl = level(&frames);
        let current = clauses.last().copied().unwrap_or(Clause::None);

        // MARK: line breaks before the item
        if blank_line {
            if !matches!(piece.item, Item::Word(TokenKind::Semicolon, _)) {
                newline(&mut out, &mut line_start, &mut indent, 0);
                out.push('\n');
            }
            blank_line = false;
        }
        if let Item::Word(TokenKind::Keyword, _) = piece.item
            && breakable(&frames)
        {
            let previous_keyword = match previous {
                Some(Item::Word(TokenKind::Keyword, w)) => w.to_lowercase(),
                _ => String::new(),
            };
            let joins = [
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
                "select" => Some(Clause::Select),
                "with" if !matches!(previous_keyword.as_str(), "start") => Some(Clause::With),
                "from" | "limit" | "union" | "intersect" | "except" | "window" => Some(Clause::Other),
                "where" | "having" => Some(Clause::Condition),
                "group" | "order" if next_word(1).as_deref() == Some("by") => Some(Clause::Other),
                w if joins.contains(&w) && !joins.contains(&previous_keyword.as_str()) => {
                    // LEFT(…) is a function, not a join
                    (next != Some(&Item::Open)).then_some(Clause::Condition)
                }
                _ => None,
            };
            // SELECT right after UNION ALL / ( starts its own line anyway; DISTINCT after SELECT does not break
            if let Some(clause) = clause {
                let after_set = matches!(previous_keyword.as_str(), "union" | "intersect" | "except" | "all");
                if !(lower == "select" && matches!(previous, Some(Item::Open))) || after_set {
                    newline(&mut out, &mut line_start, &mut indent, lvl);
                }
                if let Some(last) = clauses.last_mut() {
                    *last = clause;
                }
                between = false;
            } else if matches!(lower.as_str(), "and" | "or") && current == Clause::Condition {
                if lower == "and" && between {
                    between = false;
                } else {
                    newline(&mut out, &mut line_start, &mut indent, lvl + 1);
                }
            }
        }
        if lower == "between" {
            between = true;
        }
        let closes_subquery = matches!(piece.item, Item::Close) && frames.last().is_some_and(|f| f.subquery);
        if closes_subquery {
            frames.pop();
            clauses.pop();
            newline(&mut out, &mut line_start, &mut indent, level(&frames));
        }
        // a subquery's first line: its SELECT / WITH one level deeper
        if matches!(previous, Some(Item::Open))
            && frames.last().is_some_and(|f| f.subquery)
            && matches!(lower.as_str(), "select" | "with")
        {
            newline(&mut out, &mut line_start, &mut indent, lvl);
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
                clauses = vec![Clause::None];
                case_depth = 0;
                blank_line = true;
            }
            Item::Word(_, w) | Item::Op(w) => out.push_str(w),
            Item::Open => {
                out.push('(');
                let subquery = matches!(next_word(1).as_deref(), Some("select" | "with"));
                frames.push(Frame { subquery });
                if subquery {
                    clauses.push(Clause::None);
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
                if breakable(&frames) && matches!(current, Clause::Select | Clause::With) {
                    newline(
                        &mut out,
                        &mut line_start,
                        &mut indent,
                        if current == Clause::Select { lvl + 1 } else { lvl },
                    );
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

/// Whether a space goes between `previous` and `piece` (both on the same line).
fn spaced(previous: Option<&Item>, piece: &Piece, list: &[Piece], index: usize) -> bool {
    let not_binary = |op: &str| !BINARY.contains(&op);
    let tight = match (previous, &piece.item) {
        (None | Some(Item::Open), _)
        | (_, Item::Comma | Item::Close | Item::Word(TokenKind::Semicolon, _))
        | (Some(Item::Word(TokenKind::Function, _)), Item::Open) => true,
        // N'…', x'0A', E'…': a prefix glued to its string stays glued
        (Some(Item::Word(a, _)), Item::Word(b, _)) => {
            piece.glued && *a != TokenKind::Comment && *b != TokenKind::Comment
        }
        // `$1`, `::`, `t.*`, `a.b`: operators other than the plain binary ones keep their spacing
        (Some(Item::Op(op)), _) if piece.glued && not_binary(op) => true,
        (_, Item::Op(op)) if piece.glued && not_binary(op) => true,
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

    #[test]
    fn one_liner_becomes_readable() {
        let sql = "select p.plan, count(*) as n, sum(o.amount) from shop.orders o left join shop.plans p on p.id = o.plan_id and p.active = 1 where o.status <> 'cancelled' and (o.is_test = 0 or o.id in (1,2)) group by p.plan order by n desc limit 10";
        assert_eq!(
            format(sql, MYSQL).unwrap(),
            "SELECT p.plan,\n  count(*) AS n,\n  sum(o.amount)\nFROM shop.orders o\nLEFT JOIN shop.plans p ON p.id = o.plan_id\n  AND p.active = 1\nWHERE o.status <> 'cancelled'\n  AND (o.is_test = 0 OR o.id IN (1, 2))\nGROUP BY p.plan\nORDER BY n DESC\nLIMIT 10"
        );
    }

    #[test]
    fn subqueries_and_statements() {
        let sql = "SELECT id FROM t WHERE id IN (SELECT t_id FROM u WHERE x BETWEEN 1 AND 5); select 1";
        assert_eq!(
            format(sql, MYSQL).unwrap(),
            "SELECT id\nFROM t\nWHERE id IN (\n  SELECT t_id\n  FROM u\n  WHERE x BETWEEN 1 AND 5\n);\n\nSELECT 1"
        );
        let cte = "with a as (select 1 as x), b as (select 2) select * from a union all select * from b";
        assert_eq!(
            format(cte, PG).unwrap(),
            "WITH a AS (\n  SELECT 1 AS x\n),\nb AS (\n  SELECT 2\n)\nSELECT *\nFROM a\nUNION ALL\nSELECT *\nFROM b"
        );
    }

    #[test]
    fn keeps_what_carries_meaning() {
        // strings, comments, casts, placeholders, prefixes, signs, table names that are no reserved words
        let sql = "-- top\nselect 'a  ,  b', N'x', x'0A', $1::int, -1, a - -1, t.*, \"order\" /* c */ from Status where e = E'\\n'";
        let formatted = format(sql, PG).unwrap();
        assert!(
            formatted.starts_with("-- top\nSELECT 'a  ,  b',\n  N'x',\n  x'0A',\n  $1::int,\n  -1,\n  a - -1,\n  t.*,")
        );
        assert!(formatted.contains("FROM Status"));
        assert_eq!(
            format(&formatted, PG).unwrap(),
            formatted,
            "formatting twice changes nothing"
        );
        // CASE … END stays on its line, END in upper case only there
        assert_eq!(
            format("select case when a then 1 else 2 end as v from t", MYSQL).unwrap(),
            "SELECT CASE WHEN a THEN 1 ELSE 2 END AS v\nFROM t"
        );
    }

    #[test]
    fn refuses_instead_of_changing_sql() {
        // `= - -1` would become `=--1` (a comment) – refused, the text stays
        assert!(format("select 1 = - -1", MYSQL).is_err() || !format("select 1 = - -1", MYSQL).unwrap().contains("--"));
        assert_eq!(format("", MYSQL).unwrap(), "");
    }
}
