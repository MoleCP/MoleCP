//! MySQL user variables in the Query tab: `SET @name = value;`
//! statements are not sent – their values are put into the query in place of `@name` (also for a later MCP use: one
//! plain statement reaches the server – `prepare_script`). The read-only check runs on the result afterwards
//! (`read_only::check_select` – nothing is replaced after it). Order: substitute → check → server (ADR 0027).

use molecp_core::models::DatabaseEngine;

use crate::lexer::{self, TokenKind, Utf16Range};
use crate::read_only::Rejection;
use crate::text::{is_plain_number, substring, trim_ws_nl, utf16};

/// A variable: name (lower case, with @) and value text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    /// The query with the values put in (comments kept – the check drops them)
    pub statement: String,
    /// Variables in the order they were set
    pub variables: Vec<Variable>,
    /// What was taken from the editor (UTF-16, trimmed): the SET statements used, then the query – the Query tab
    /// outlines them after a run
    pub ranges: Vec<Utf16Range>,
}

/// `selection` non-empty: the statements in it (SETs + one query); else the statement under `cursor` plus every
/// `SET @…` before it in the editor. Positions in UTF-16.
pub fn prepare(
    script: &str,
    selection: Utf16Range,
    cursor: usize,
    engine: DatabaseEngine,
) -> Result<Prepared, Rejection> {
    let u = utf16(script);
    if engine.is_nosql() {
        return prepare_nosql(&u, selection, cursor, engine);
    }
    let text_of = |r: Utf16Range| substring(&u, r.location, r.length);
    let all = lexer::statements_utf16(&u, engine);
    let sets: Vec<Utf16Range>;
    let target: Utf16Range;
    if selection.length > 0 && selection.end() <= u.len() {
        let inside: Vec<Utf16Range> = all
            .iter()
            .copied()
            .filter(|r| r.intersection_length(selection) > 0)
            .collect();
        let queries: Vec<Utf16Range> = inside
            .iter()
            .copied()
            .filter(|r| !is_set(&text_of(*r), engine))
            .collect();
        if queries.len() > 1 {
            return Err(Rejection::new(format!(
                "the selection holds {} queries – select one (SET @… statements may be included)",
                queries.len()
            )));
        }
        let Some(query) = queries.first() else {
            return Err(Rejection::new("the selection holds no query, only SET statements"));
        };
        sets = inside
            .iter()
            .copied()
            .filter(|r| is_set(&text_of(*r), engine))
            .collect();
        target = *query;
    } else {
        let Some(current) = lexer::statement_utf16(&u, cursor.min(u.len()), engine) else {
            return Err(Rejection::new("nothing to run – write a SELECT query"));
        };
        if is_set(&text_of(current), engine) {
            return Err(Rejection::new(
                "the cursor is on a SET statement – put it on the query below (the SET values are applied)",
            ));
        }
        sets = all
            .iter()
            .copied()
            .filter(|r| r.end() <= current.location && is_set(&text_of(*r), engine))
            .collect();
        target = current;
    }
    let mut variables: Vec<Variable> = Vec::new();
    let mut ranges = sets.clone();
    ranges.push(target);
    for range in sets {
        for pair in assignments(&text_of(range), engine, &variables)? {
            variables.retain(|v| v.name != pair.name);
            variables.push(pair);
        }
    }
    let statement = substitute(&text_of(target), engine, &variables)?;
    Ok(Prepared {
        statement,
        variables,
        ranges,
    })
}

/// `MongoDB` / `Redis` (ADR 0054): no variables. The selection, else the block under the cursor – `Redis` one line
/// (one command per line), `MongoDB` and `Elasticsearch` the lines between blank lines (a request may span lines). Trimmed.
fn prepare_nosql(
    u: &[u16],
    selection: Utf16Range,
    cursor: usize,
    engine: DatabaseEngine,
) -> Result<Prepared, Rejection> {
    const LF: u16 = b'\n' as u16;
    let range = if selection.length > 0 && selection.end() <= u.len() {
        selection
    } else {
        let cursor = cursor.min(u.len());
        let line_start = |at: usize| u[..at].iter().rposition(|c| *c == LF).map_or(0, |i| i + 1);
        let line_end = |at: usize| u[at..].iter().position(|c| *c == LF).map_or(u.len(), |i| at + i);
        let blank = |start: usize, end: usize| substring(u, start, end - start).trim().is_empty();
        let (mut start, mut end) = (line_start(cursor), line_end(cursor));
        if engine != DatabaseEngine::Redis && !blank(start, end) {
            while start > 0 {
                let previous = line_start(start - 1);
                if blank(previous, start - 1) {
                    break;
                }
                start = previous;
            }
            while end < u.len() {
                let next = line_end(end + 1);
                if blank(end + 1, next) {
                    break;
                }
                end = next;
            }
        }
        Utf16Range::new(start, end - start)
    };
    // trim the range (UTF-16 offsets of the first / last non-blank unit)
    let is_blank = |c: &u16| char::from_u32(u32::from(*c)).is_some_and(char::is_whitespace);
    let slice = &u[range.location..range.end()];
    let Some(first) = slice.iter().position(|c| !is_blank(c)) else {
        return Err(Rejection::new(match engine {
            DatabaseEngine::Redis => "nothing to run – write a command like HGETALL user:1",
            DatabaseEngine::Elasticsearch => "nothing to run – write a request like GET orders/_search",
            _ => "nothing to run – write a request like db.orders.find({})",
        }));
    };
    let last = slice.iter().rposition(|c| !is_blank(c)).unwrap_or(first);
    let trimmed = Utf16Range::new(range.location + first, last - first + 1);
    Ok(Prepared {
        statement: substring(u, trimmed.location, trimmed.length),
        variables: Vec::new(),
        ranges: vec![trimmed],
    })
}

/// MCP `query` (backlog 2026-11-29): a script of `SET @var = …;` statements and one query becomes that query with the
/// values put in – the same rules as the Query tab with the whole script selected. A script without a SET statement
/// comes back unchanged (one plain statement, or several that the read-only check refuses). The caller runs the
/// read-only check on the result as the last step.
pub fn prepare_script(script: &str, engine: DatabaseEngine) -> Result<String, Rejection> {
    if engine.is_nosql() {
        return Ok(script.to_owned());
    }
    let u = utf16(script);
    let has_set = lexer::statements_utf16(&u, engine)
        .iter()
        .any(|r| is_set(&substring(&u, r.location, r.length), engine));
    if !has_set {
        return Ok(script.to_owned());
    }
    prepare(script, Utf16Range::new(0, u.len()), u.len(), engine).map(|p| p.statement)
}

/// `SET …` statement (first keyword)
pub fn is_set(statement: &str, engine: DatabaseEngine) -> bool {
    let u = utf16(statement);
    lexer::tokens_utf16(&u, engine)
        .into_iter()
        .find(|t| t.kind != TokenKind::Comment)
        .is_some_and(|t| substring(&u, t.range.location, t.range.length).to_lowercase() == "set")
}

/// `^\s*(@[A-Za-z0-9_$.]+)\s*:?=\s*` → (end of the match in chars, captured name).
fn assignment_prefix(text: &str) -> Option<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    if chars.get(i) != Some(&'@') {
        return None;
    }
    let name_start = i;
    i += 1;
    let body = i;
    while i < chars.len() && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '$' | '.')) {
        i += 1;
    }
    if i == body {
        return None;
    }
    let name: String = chars[name_start..i].iter().collect();
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    if chars.get(i) == Some(&':') {
        i += 1;
    }
    if chars.get(i) != Some(&'=') {
        return None;
    }
    i += 1;
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    Some((i, name))
}

/// `SET @a = 1, @b := 'x' COLLATE …` → [(@a, 1), (@b, 'x' COLLATE …)] with earlier variables put into the values.
pub fn assignments(statement: &str, engine: DatabaseEngine, known: &[Variable]) -> Result<Vec<Variable>, Rejection> {
    if !engine.is_mysql() {
        return Err(Rejection::new(
            "SET statements are not supported for PostgreSQL – write the values into the query",
        ));
    }
    let u = utf16(statement);
    let all_tokens = lexer::tokens_utf16(&u, engine);
    let tokens: Vec<_> = all_tokens.iter().filter(|t| t.kind != TokenKind::Comment).collect();
    let Some(set) = tokens.first() else {
        return Ok(Vec::new());
    };
    // split the rest at top-level commas (outside strings, parentheses)
    let unbalanced = || Rejection::new("unbalanced parentheses in the SET statement");
    let skipped: Vec<Utf16Range> = tokens
        .iter()
        .filter(|t| matches!(t.kind, TokenKind::String | TokenKind::QuotedIdentifier))
        .map(|t| t.range)
        .chain(
            all_tokens
                .iter()
                .filter(|t| t.kind == TokenKind::Comment)
                .map(|t| t.range),
        )
        .collect();
    let mut parts: Vec<Utf16Range> = Vec::new();
    let mut start = set.range.end();
    let mut depth: i64 = 0;
    let mut i = start;
    while i < u.len() {
        if let Some(token) = skipped.iter().find(|r| r.location == i) {
            i = token.end();
            continue;
        }
        match u[i] {
            40 => depth += 1,
            41 => {
                depth -= 1;
                if depth < 0 {
                    return Err(unbalanced());
                }
            }
            44 if depth == 0 => {
                parts.push(Utf16Range::new(start, i - start));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return Err(unbalanced());
    }
    parts.push(Utf16Range::new(start, u.len().saturating_sub(start)));
    let mut result: Vec<Variable> = Vec::new();
    for part in parts {
        let text = substring(&u, part.location, part.length);
        let Some((end, captured)) = assignment_prefix(&text) else {
            return Err(Rejection::new(format!(
                "only SET @variable = value is supported (got “{}”)",
                trim_ws_nl(&text)
            )));
        };
        let assignment: String = text.chars().take(end).collect();
        // the first "@…" piece between ":= \t\n"; if the name follows another whitespace character (U+00A0, lone
        // "\r") there may be none – then the captured name is used
        let name = assignment
            .split([':', '=', ' ', '\t', '\n'])
            .find(|p| p.starts_with('@'))
            .map_or(captured, str::to_owned)
            .to_lowercase();
        // comments in the value are dropped (a line comment would swallow the rest of the query)
        let mut value: Vec<u16> = utf16(&text.chars().skip(end).collect::<String>());
        let comments: Vec<_> = lexer::tokens_utf16(&value, engine)
            .into_iter()
            .filter(|t| t.kind == TokenKind::Comment)
            .collect();
        for comment in comments.iter().rev() {
            value.splice(comment.range.location..comment.range.end(), [32]);
        }
        let value = trim_ws_nl(&String::from_utf16_lossy(&value)).to_owned();
        if value.is_empty() {
            return Err(Rejection::new(format!("{name} has no value")));
        }
        let mut visible: Vec<Variable> = known.to_vec();
        visible.extend(result.iter().cloned());
        let resolved = substitute(&value, engine, &visible)?;
        result.push(Variable { name, value: resolved });
    }
    Ok(result)
}

/// Replaces every `@name` (outside strings/comments) with its value – a single literal as it is, anything else in
/// parentheses. An unknown variable is refused (MySQL would silently use NULL).
pub fn substitute(text: &str, engine: DatabaseEngine, variables: &[Variable]) -> Result<String, Rejection> {
    if !engine.is_mysql() {
        return Ok(text.to_owned());
    }
    let mut result = utf16(text);
    let tokens = lexer::tokens_utf16(&result, engine);
    for token in tokens.iter().rev().filter(|t| t.kind == TokenKind::Identifier) {
        let word = substring(&result, token.range.location, token.range.length);
        if !word.starts_with('@') || word.chars().count() <= 1 || word.starts_with("@@") {
            continue;
        }
        // "@@session.x": the lexer splits it into "@" and "@session"
        if token.range.location > 0 && result[token.range.location - 1] == 64 {
            continue;
        }
        let lower = word.to_lowercase();
        let Some(value) = variables.iter().rev().find(|v| v.name == lower).map(|v| &v.value) else {
            return Err(Rejection::new(format!(
                "{word} is not set – add SET {word} = …; above the query"
            )));
        };
        let replacement = if is_literal(value, engine) {
            value.clone()
        } else {
            format!("({value})")
        };
        result.splice(token.range.location..token.range.end(), replacement.encode_utf16());
    }
    Ok(String::from_utf16_lossy(&result))
}

/// One string or number (or NULL / TRUE / FALSE) – fits anywhere, also after LIMIT.
pub fn is_literal(value: &str, engine: DatabaseEngine) -> bool {
    let u = utf16(value);
    let tokens = lexer::tokens_utf16(&u, engine);
    match tokens.as_slice() {
        [token] if token.range.location == 0 && token.range.end() == u.len() => {
            matches!(token.kind, TokenKind::String | TokenKind::Number)
                || ["null", "true", "false"].contains(&value.to_lowercase().as_str())
        }
        _ => is_plain_number(value),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn nosql_blocks_under_the_cursor() {
        let text = "db.a.find({\n  x: 1\n})\n\ndb.b.find()\n";
        let at = |needle: &str| utf16(&text[..text.find(needle).unwrap()]).len();
        let none = Utf16Range::new(0, 0);
        let p = prepare(text, none, at("x: 1"), DatabaseEngine::Mongodb).unwrap();
        assert_eq!(p.statement, "db.a.find({\n  x: 1\n})");
        let p = prepare(text, none, at("db.b"), DatabaseEngine::Mongodb).unwrap();
        assert_eq!(p.statement, "db.b.find()");
        let redis = "GET a\n  HGETALL b  \n";
        let p = prepare(redis, none, 8, DatabaseEngine::Redis).unwrap();
        assert_eq!(
            (p.statement.as_str(), p.ranges[0]),
            ("HGETALL b", Utf16Range::new(8, 9))
        );
        assert!(prepare("\n\n", none, 1, DatabaseEngine::Redis).is_err());
        let p = prepare(redis, Utf16Range::new(0, 5), 0, DatabaseEngine::Redis).unwrap();
        assert_eq!(p.statement, "GET a");
        assert_eq!(prepare_script("GET a", DatabaseEngine::Redis).unwrap(), "GET a");
    }
}
