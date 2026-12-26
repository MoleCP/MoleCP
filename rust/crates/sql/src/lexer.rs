//! SQL tokens for editor colors, the statement under the cursor and the SELECT-only check (`SQLLexer`).
//! Works on UTF-16 code units (JavaScript/CodeMirror offsets).

use molecp_core::models::DatabaseEngine;

use crate::text::{substring, utf16};

/// A UTF-16 range (`NSRange`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Utf16Range {
    pub location: usize,
    pub length: usize,
}

impl Utf16Range {
    pub fn new(location: usize, length: usize) -> Self {
        Self { location, length }
    }

    /// `NSMaxRange`.
    pub fn end(self) -> usize {
        self.location + self.length
    }

    /// `NSLocationInRange`.
    pub fn contains(self, location: usize) -> bool {
        location >= self.location && location - self.location < self.length
    }

    /// Length of `NSIntersectionRange`.
    pub fn intersection_length(self, other: Self) -> usize {
        let start = self.location.max(other.location);
        let end = self.end().min(other.end());
        end.saturating_sub(start)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    Keyword,
    Function,
    Identifier,
    QuotedIdentifier,
    String,
    Number,
    Comment,
    Semicolon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SqlToken {
    pub kind: TokenKind,
    /// UTF-16 range (editor offsets)
    pub range: Utf16Range,
}

pub const KEYWORDS: &[&str] = &[
    "select",
    "from",
    "where",
    "and",
    "or",
    "not",
    "in",
    "is",
    "null",
    "like",
    "ilike",
    "between",
    "join",
    "left",
    "right",
    "inner",
    "outer",
    "cross",
    "full",
    "natural",
    "straight_join",
    "on",
    "using",
    "group",
    "by",
    "order",
    "having",
    "limit",
    "offset",
    "as",
    "distinct",
    "union",
    "intersect",
    "except",
    "all",
    "any",
    "some",
    "case",
    "when",
    "then",
    "else",
    "end",
    "asc",
    "desc",
    "with",
    "recursive",
    "exists",
    "true",
    "false",
    "interval",
    "regexp",
    "rlike",
    "div",
    "mod",
    "xor",
    "lateral",
    "over",
    "partition",
    "window",
    "rows",
    "range",
    "unbounded",
    "preceding",
    "following",
    "current",
    "row",
    "fetch",
    "first",
    "next",
    "only",
    "similar",
    "collate",
    "escape",
    "nulls",
    "last",
    "show",
    "describe",
    "explain",
    "insert",
    "into",
    "values",
    "update",
    "set",
    "delete",
    "create",
    "drop",
    "alter",
    "table",
    "view",
    "index",
    "truncate",
    "replace",
    "grant",
    "revoke",
    "merge",
    "call",
    "lock",
    "unlock",
    "for",
    "share",
    "key",
    "primary",
    "foreign",
    "references",
    "default",
    "binary",
    "unsigned",
    "date",
    "time",
    "timestamp",
    "year",
    "month",
    "day",
    "hour",
    "minute",
    "second",
    "week",
    "quarter",
    "character",
    "charset",
    "filter",
    "within",
    "returning",
    "do",
    "load",
    "handler",
    "rename",
    "commit",
    "rollback",
    "begin",
    "start",
    "transaction",
    "use",
    "outfile",
    "dumpfile",
];

/// Keywords that stay keywords before "(" (otherwise a word before "(" is a function call)
pub const NOT_FUNCTIONS: &[&str] = &[
    "in",
    "exists",
    "values",
    "not",
    "and",
    "or",
    "any",
    "all",
    "some",
    "using",
    "over",
    "as",
    "on",
    "from",
    "join",
    "into",
    "select",
    "where",
    "with",
    "when",
    "then",
    "else",
    "union",
    "intersect",
    "except",
    "lateral",
    "by",
    "is",
    "table",
    "filter",
    "within",
    "partition",
    "recursive",
];

pub fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(&word)
}

const DASH: u16 = 45;
const SLASH: u16 = 47;
const STAR: u16 = 42;
const QUOTE: u16 = 39;
const DQUOTE: u16 = 34;
const BACKTICK: u16 = 96;
const BACKSLASH: u16 = 92;
const NEWLINE: u16 = 10;
const HASH: u16 = 35;
const DOLLAR: u16 = 36;
const DOT: u16 = 46;
const SEMICOLON: u16 = 59;

fn is_word_start(c: u16) -> bool {
    (65..=90).contains(&c) || (97..=122).contains(&c) || c == 95 || c > 127
}

fn is_word(c: u16) -> bool {
    is_word_start(c) || is_digit(c) || c == 36
}

fn is_digit(c: u16) -> bool {
    (48..=57).contains(&c)
}

fn is_space(c: u16) -> bool {
    matches!(c, 32 | 9 | 10 | 13 | 12)
}

/// Tokens of `text` (whitespace and operators are not reported). Unterminated strings/comments run to the end.
pub fn tokens(text: &str, engine: DatabaseEngine) -> Vec<SqlToken> {
    tokens_utf16(&utf16(text), engine)
}

/// `tokens` on UTF-16 code units.
pub fn tokens_utf16(u: &[u16], engine: DatabaseEngine) -> Vec<SqlToken> {
    let mysql = engine.is_mysql();
    let backticks = mysql || matches!(engine, DatabaseEngine::Clickhouse | DatabaseEngine::Sqlite);
    let n = u.len();
    let mut tokens: Vec<SqlToken> = Vec::new();
    let mut i = 0;
    let at = |k: usize| -> u16 { if k < n { u[k] } else { 0 } };
    let mut add = |kind: TokenKind, start: usize, end: usize| {
        tokens.push(SqlToken {
            kind,
            range: Utf16Range::new(start, end - start),
        });
    };

    while i < n {
        let c = u[i];
        if is_space(c) {
            i += 1;
            continue;
        }
        let line_comment =
            (c == DASH && at(i + 1) == DASH && (!mysql || i + 2 >= n || is_space(at(i + 2)))) || (mysql && c == HASH);
        if line_comment {
            let start = i;
            while i < n && u[i] != NEWLINE {
                i += 1;
            }
            add(TokenKind::Comment, start, i);
            continue;
        }
        if c == SLASH && at(i + 1) == STAR {
            let start = i;
            i += 2;
            while i < n && !(u[i] == STAR && at(i + 1) == SLASH) {
                i += 1;
            }
            i = (i + 2).min(n);
            add(TokenKind::Comment, start, i);
            continue;
        }
        if !mysql && c == DOLLAR && (i == 0 || !is_word(u[i - 1])) {
            let mut tag_end = i + 1;
            while tag_end < n && (is_word_start(u[tag_end]) || (tag_end > i + 1 && is_digit(u[tag_end]))) {
                tag_end += 1;
            }
            if at(tag_end) == DOLLAR {
                let tag = &u[i..=tag_end];
                let mut end = tag_end + 1;
                while end + tag.len() <= n && &u[end..end + tag.len()] != tag {
                    end += 1;
                }
                let stop = if end + tag.len() <= n { end + tag.len() } else { n };
                add(TokenKind::String, i, stop);
                i = stop;
                continue;
            }
        }
        if c == QUOTE || c == DQUOTE || (backticks && c == BACKTICK) {
            let start = i;
            i += 1;
            while i < n {
                if u[i] == BACKSLASH && c != BACKTICK {
                    i += 2;
                    continue;
                }
                if u[i] == c {
                    if at(i + 1) == c {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            i = i.min(n);
            let kind = if c == QUOTE || (mysql && c == DQUOTE) {
                TokenKind::String
            } else {
                TokenKind::QuotedIdentifier
            };
            add(kind, start, i);
            continue;
        }
        if is_digit(c) || (c == DOT && is_digit(at(i + 1)) && (i == 0 || !is_word(u[i - 1]))) {
            let start = i;
            if c == 48 && (at(i + 1) == 120 || at(i + 1) == 88) {
                // 0x…
                i += 2;
                while i < n && is_word(u[i]) {
                    i += 1;
                }
            } else {
                while i < n && (is_digit(u[i]) || u[i] == DOT) {
                    i += 1;
                }
                if i < n
                    && (u[i] == 101 || u[i] == 69)
                    && (is_digit(at(i + 1)) || ((at(i + 1) == 43 || at(i + 1) == DASH) && is_digit(at(i + 2))))
                {
                    i += 2;
                    while i < n && is_digit(u[i]) {
                        i += 1;
                    }
                }
                if i < n && is_word_start(u[i]) {
                    // 1abc is an identifier (MySQL allows it)
                    while i < n && is_word(u[i]) {
                        i += 1;
                    }
                    add(TokenKind::Identifier, start, i);
                    continue;
                }
            }
            add(TokenKind::Number, start, i);
            continue;
        }
        if is_word_start(c) || (c == 64 && i + 1 < n) {
            // @var counts as identifier
            let start = i;
            i += 1;
            while i < n && is_word(u[i]) {
                i += 1;
            }
            let word = String::from_utf16_lossy(&u[start..i]).to_lowercase();
            let mut next = i;
            while next < n && is_space(u[next]) {
                next += 1;
            }
            let after_dot = start > 0 && u[start - 1] == DOT;
            let call = at(next) == 40 && !after_dot;
            if call && !NOT_FUNCTIONS.contains(&word.as_str()) {
                add(TokenKind::Function, start, i);
            } else if is_keyword(&word) && !after_dot {
                add(TokenKind::Keyword, start, i);
            } else {
                add(TokenKind::Identifier, start, i);
            }
            continue;
        }
        if c == SEMICOLON {
            add(TokenKind::Semicolon, i, i + 1);
        }
        i += 1;
    }
    tokens
}

/// One part of the text between semicolons with its tokens.
struct Part {
    start: usize,
    end: usize,
    tokens: Vec<SqlToken>,
}

impl Part {
    fn has_code(&self) -> bool {
        self.tokens.iter().any(|t| t.kind != TokenKind::Comment)
    }
}

/// Range of the statement around `location` (statements end at `;` outside strings/comments), trimmed.
/// A cursor right after a `;` (or on an empty part) belongs to the statement before it. `None` = nothing there.
pub fn statement(text: &str, location: usize, engine: DatabaseEngine) -> Option<Utf16Range> {
    statement_utf16(&utf16(text), location, engine)
}

/// `statement` on UTF-16 code units.
pub fn statement_utf16(u: &[u16], location: usize, engine: DatabaseEngine) -> Option<Utf16Range> {
    let tokens = tokens_utf16(u, engine);
    // parts: [start, end) between semicolons, with their tokens
    let mut parts: Vec<Part> = Vec::new();
    let mut start = 0;
    let mut current: Vec<SqlToken> = Vec::new();
    for token in tokens {
        if token.kind == TokenKind::Semicolon {
            parts.push(Part {
                start,
                end: token.range.location,
                tokens: std::mem::take(&mut current),
            });
            start = token.range.location + 1;
        } else {
            current.push(token);
        }
    }
    parts.push(Part {
        start,
        end: u.len(),
        tokens: current,
    });
    // end + 1: the cursor right after the `;` still belongs to that statement
    let mut index = parts
        .iter()
        .position(|p| location >= p.start && location <= p.end + 1)?;
    if !parts[index].has_code() {
        if let Some(before) = parts[..index].iter().rposition(Part::has_code) {
            index = before;
        } else {
            index += parts[index..].iter().position(Part::has_code)?;
        }
    }
    trimmed(u, &parts[index])
}

/// The part without surrounding whitespace (operators like a closing ")" are no tokens – keep them).
fn trimmed(u: &[u16], part: &Part) -> Option<Utf16Range> {
    let space = |k: usize| u.get(k).is_some_and(|&c| matches!(c, 32 | 9 | 10 | 13 | 12));
    let mut start = part.start;
    let mut end = part.end;
    while start < end && space(start) {
        start += 1;
    }
    while end > start && space(end - 1) {
        end -= 1;
    }
    (end > start).then(|| Utf16Range::new(start, end - start))
}

/// Ranges of all statements with code (trimmed), in order.
pub fn statements(text: &str, engine: DatabaseEngine) -> Vec<Utf16Range> {
    statements_utf16(&utf16(text), engine)
}

/// `statements` on UTF-16 code units.
pub fn statements_utf16(u: &[u16], engine: DatabaseEngine) -> Vec<Utf16Range> {
    let mut ranges: Vec<Utf16Range> = Vec::new();
    let tokens = tokens_utf16(u, engine);
    let mut bounds: Vec<usize> = tokens
        .iter()
        .filter(|t| t.kind == TokenKind::Semicolon)
        .map(|t| t.range.location)
        .collect();
    bounds.push(u.len());
    let mut start = 0;
    for end in bounds {
        // a text ending with ";" leaves an empty part after it (start > end) – nothing there
        if end >= start {
            let part = Utf16Range::new(start, end - start);
            let has_code = tokens.iter().any(|t| {
                t.kind != TokenKind::Comment && t.kind != TokenKind::Semicolon && t.range.intersection_length(part) > 0
            });
            let range = if has_code {
                statement_utf16(u, part.location + part.length / 2, engine)
            } else {
                None
            };
            if let Some(range) = range.filter(|r| !ranges.contains(r)) {
                ranges.push(range);
            }
        }
        start = end + 1;
    }
    ranges
}

/// Text of a token / range.
pub fn text_of(u: &[u16], range: Utf16Range) -> String {
    substring(u, range.location, range.length)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statement_after_trailing_semicolon() {
        let s = "SELECT 1;";
        assert_eq!(statements(s, DatabaseEngine::Mysql), vec![Utf16Range::new(0, 8)]);
        assert_eq!(statement(s, 9, DatabaseEngine::Mysql), Some(Utf16Range::new(0, 8)));
    }

    #[test]
    fn dollar_quote_and_utf16() {
        let t = tokens("select 'ü😀', $a$x$a$", DatabaseEngine::Postgresql);
        assert_eq!(t[1].range, Utf16Range::new(7, 5));
        assert_eq!(t[2].kind, TokenKind::String);
    }
}
