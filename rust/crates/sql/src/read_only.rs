//! Lets only single read-only statements through (`check`, plus `check_select` for the Query tab). The read-only
//! transaction is the actual protection; this check gives clear messages and
//! keeps client commands out (MySQL: statement via stdin). ADR 0015, 0019, 0027. SECURITY-CRITICAL – one
//! implementation for the Data tab, the Query tab and MCP (`15-coding.md`: one implementation per rule).
//!
//! The scanner errs on the safe side: wherever it is unsure, text counts as code (and may be rejected) –
//! it must never take code for a string or comment. PostgreSQL: no `#` comments, no backtick quotes, dollar
//! quotes `$tag$…$tag$`.
//! Whether a backslash escapes in '…'/"…" depends on the server (PostgreSQL E'…' and
//! `standard_conforming_strings`, MySQL `NO_BACKSLASH_ESCAPES`/`ANSI_QUOTES`): `E'\'' ; COMMIT; …` would end the
//! string for the server where the scanner still saw one. A backslash directly before the closing quote character
//! is therefore rejected – without it both readings end every string at the same quote.
//!
//! The scanner walks Unicode scalars, not grapheme clusters: as a grapheme cluster, `'` followed by a combining mark
//! (U+0301) does not compare equal to `'`, so `SELECT '\u{301}' ; DELETE …; '` would pass the check while the server
//! sees a quote there (found 2026-11-21). A scalar is what the server reads, so every quote, `;` and `\` counts here.

use std::fmt;

use molecp_core::models::DatabaseEngine;
use molecp_core::text::{is_blank, is_newline, trim_blank};

use crate::lexer::{self, TokenKind};
use crate::quote;
use crate::text::{contains_phrase, substring, utf16};

/// Why a statement is refused (shown to the user / returned to the MCP client as is).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub message: String,
}

impl Rejection {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Rejection {}

/// First keywords a read-only statement may start with.
pub fn allowed_starts(engine: DatabaseEngine) -> &'static [&'static str] {
    match engine {
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => &["select", "show", "describe", "desc", "explain", "with"],
        DatabaseEngine::Postgresql => &["select", "show", "explain", "with"],
        DatabaseEngine::Clickhouse => &["select", "show", "describe", "desc", "explain", "with", "exists"],
        // no PRAGMA: several of them write (journal_mode, user_version …)
        DatabaseEngine::Sqlite => &["select", "explain", "with"],
        // ADR 0054: checked by `mongo` / `redis`, never by this scanner
        DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => &[],
    }
}

const BACKSLASH_BEFORE_QUOTE: &str = "a backslash directly before a quote is not allowed (escaping depends on server \
                                      settings) – double the quote instead, e.g. 'it''s'";

/// Returns the statement as one line without comments (newlines inside strings stay).
/// `MongoDB` / `Redis` / `Elasticsearch` (ADR 0054, 0084): their own check – a request of the read operations / one
/// command of the allowlist – returns the canonical text.
pub fn check(sql: &str, engine: DatabaseEngine) -> Result<String, Rejection> {
    match engine {
        DatabaseEngine::Mongodb => return crate::mongo::check(sql),
        DatabaseEngine::Redis => return crate::redis::check(sql),
        DatabaseEngine::Elasticsearch => return crate::elastic::check(sql),
        _ => {}
    }
    let mysql = engine.is_mysql();
    // ADR 0052: ClickHouse and SQLite quote identifiers with backticks too; ClickHouse also knows `#` comments
    let backticks = mysql || matches!(engine, DatabaseEngine::Clickhouse | DatabaseEngine::Sqlite);
    let hash_comments = mysql || engine == DatabaseEngine::Clickhouse;
    let chars: Vec<char> = sql.chars().collect();
    let n = chars.len();
    let mut normalized = String::new();
    let mut code = String::new(); // without comments and string contents – for the keyword checks
    // `code`, but quoted identifiers ("url", `url`) in plain text: ClickHouse calls a function by a quoted name too
    let mut names = String::new();
    let mut i = 0;
    let at = |index: usize| chars.get(index).copied();
    // PostgreSQL's lexer treats every non-ASCII character as an identifier character (ident chars are
    // [A-Za-z0-9_$] and any byte >= 0x80), so `is_alphabetic`/`is_numeric` is too narrow: a dollar-quote tag with a
    // non-ASCII, non-letter character ($€$…$€$) was read as code here while the server read a string, hiding a second
    // statement from the `;` check (security check 2026-12-22: `SELECT $€$ ' $€$ AS x; COMMIT; BEGIN; INSERT …`).
    let is_identifier =
        |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$' || !c.is_ascii());

    while i < n {
        let c = chars[i];
        let line_comment = if mysql {
            (c == '-' && at(i + 1) == Some('-') && at(i + 2).is_none_or(char::is_whitespace)) || c == '#'
        } else if hash_comments {
            (c == '-' && at(i + 1) == Some('-')) || c == '#'
        } else {
            c == '-' && at(i + 1) == Some('-')
        };
        if line_comment {
            // ends at the line feed like on the server (comments are dropped from the sent statement anyway)
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            normalized.push(' ');
            code.push(' ');
            names.push(' ');
            continue;
        }
        if c == '/' && at(i + 1) == Some('*') {
            if mysql && at(i + 2) == Some('!') {
                return Err(Rejection::new("executable comments (/*! … */) are not allowed"));
            }
            let mut end = i + 2;
            while end + 1 < n && !(chars[end] == '*' && chars[end + 1] == '/') {
                end += 1;
            }
            if end + 1 >= n {
                return Err(Rejection::new("unterminated comment"));
            }
            i = end + 2;
            normalized.push(' ');
            code.push(' ');
            names.push(' ');
            continue;
        }
        // ClickHouse heredocs ($$…$$, $tag$…$tag$) and SQLite's [identifier] quote text this scanner would read as
        // code – a quote inside could hide a second statement from it (ADR 0052). Refused instead of parsed.
        if engine == DatabaseEngine::Clickhouse && c == '$' {
            return Err(Rejection::new(
                "$ outside strings (heredocs) is not allowed – use '…' strings",
            ));
        }
        if engine == DatabaseEngine::Sqlite && c == '[' {
            return Err(Rejection::new(
                "[…] identifiers are not allowed – quote with \"…\" instead",
            ));
        }
        // PostgreSQL dollar quote: $$…$$ or $tag$…$tag$ (not $1 parameters, not inside identifiers)
        if engine == DatabaseEngine::Postgresql
            && c == '$'
            && !is_identifier(if i > 0 { Some(chars[i - 1]) } else { None })
        {
            let mut tag_end = i + 1;
            while let Some(t) = at(tag_end) {
                // tag characters like a PostgreSQL identifier: ASCII letters / `_` / any non-ASCII anywhere, ASCII
                // digits only after the first character (must match `is_identifier` above, same lexer rule)
                if !(t.is_ascii_alphabetic() || t == '_' || !t.is_ascii() || (tag_end > i + 1 && t.is_ascii_digit())) {
                    break;
                }
                tag_end += 1;
            }
            if at(tag_end) == Some('$') {
                let tag = &chars[i..=tag_end];
                let mut end = tag_end + 1;
                let mut closed = false;
                while end + tag.len() <= n {
                    if &chars[end..end + tag.len()] == tag {
                        closed = true;
                        break;
                    }
                    end += 1;
                }
                if !closed {
                    return Err(Rejection::new("unterminated dollar quote"));
                }
                let last = end + tag.len() - 1;
                normalized.extend(&chars[i..=last]);
                code.push_str(" '' ");
                names.push_str(" '' ");
                i = last + 1;
                continue;
            }
        }
        if c == '\'' || c == '"' || (backticks && c == '`') {
            let mut end = i + 1;
            let mut closed = false;
            while end < n {
                if chars[end] == '\\' && c != '`' {
                    if at(end + 1) == Some(c) {
                        return Err(Rejection::new(BACKSLASH_BEFORE_QUOTE));
                    }
                    end += 2;
                    continue;
                }
                if chars[end] == c {
                    if at(end + 1) == Some(c) {
                        end += 2; // doubled quote
                        continue;
                    }
                    closed = true;
                    break;
                }
                end += 1;
            }
            if !closed {
                return Err(Rejection::new("unterminated quote"));
            }
            normalized.extend(&chars[i..=end]);
            code.push_str(if c == '\'' { " '' " } else { " x " });
            if c == '\'' {
                names.push_str(" '' ");
            } else {
                names.push(' ');
                names.extend(&chars[i + 1..end]);
                names.push(' ');
            }
            i = end + 1;
            continue;
        }
        // "\r\n" becomes one space (not two) – Windows line ends normalize like Unix ones
        let plain = if is_newline(c) { ' ' } else { c };
        if c == '\r' && at(i + 1) == Some('\n') {
            i += 1;
        }
        normalized.push(plain);
        code.push(plain);
        names.push(plain);
        i += 1;
    }

    let mut statement = trim_blank(&normalized).to_owned();
    let mut checked = trim_blank(&code).to_owned();
    while checked.ends_with(';') {
        // the start is trimmed already – trimming the end is enough
        checked.pop();
        checked.truncate(checked.trim_end_matches(is_blank).len());
        statement.pop();
        statement.truncate(statement.trim_end_matches(is_blank).len());
    }
    if checked.is_empty() {
        return Err(Rejection::new("empty statement"));
    }
    if checked.contains(';') {
        return Err(Rejection::new("only one statement per query"));
    }
    if checked.contains('\\') {
        return Err(Rejection::new("backslash commands are not allowed"));
    }
    // sqlite3 reads its input line by line: a line starting with "." would be a shell command (`.shell`, `.output`)
    // – `-safe` refuses those too, this is the second line (ADR 0052)
    if engine == DatabaseEngine::Sqlite && statement.lines().any(|l| l.trim_start().starts_with('.')) {
        return Err(Rejection::new(
            "a line starting with “.” is not allowed (sqlite3 dot command)",
        ));
    }
    let lower = checked.to_lowercase();
    let first: String = lower.chars().take_while(|c| c.is_alphabetic()).collect();
    if !allowed_starts(engine).contains(&first.as_str()) {
        return Err(Rejection::new(if mysql {
            "only SELECT, SHOW, DESCRIBE, EXPLAIN and WITH … SELECT are allowed"
        } else {
            "only SELECT, SHOW, EXPLAIN and WITH … SELECT are allowed"
        }));
    }
    // \bfor\s+(no\s+key\s+)?(update|share|key\s+share)\b – the optional group spelled out
    let locking: &[&[&str]] = &[
        &["for", "update"],
        &["for", "share"],
        &["for", "key", "share"],
        &["for", "no", "key", "update"],
        &["for", "no", "key", "share"],
        &["for", "no", "key", "key", "share"],
    ];
    if locking.iter().any(|words| contains_phrase(&lower, words)) {
        return Err(Rejection::new("locking reads (FOR UPDATE/SHARE) are not allowed"));
    }
    if mysql {
        if contains_phrase(&lower, &["into", "outfile"]) || contains_phrase(&lower, &["into", "dumpfile"]) {
            return Err(Rejection::new("INTO OUTFILE/DUMPFILE is not allowed"));
        }
        if contains_phrase(&lower, &["lock", "in", "share", "mode"]) {
            return Err(Rejection::new("locking reads (LOCK IN SHARE MODE) are not allowed"));
        }
    } else if contains_phrase(&lower, &["into"]) {
        return Err(Rejection::new("SELECT INTO (creates a table) is not allowed"));
    }
    if engine == DatabaseEngine::Clickhouse {
        // Table functions that read from outside the configured database (another host, a file on the DB server,
        // object storage) – SSRF / local file disclosure from the server. `readonly=2` still allows them, so this
        // second line refuses them (defense in depth, security check 2026-12-22). Matched on `names`: a quoted name
        // (`url`(…), "url"(…)) is a call too (security re-check 2026-12-22).
        if let Some(name) = function_calls(&names.to_lowercase()).find(|name| is_clickhouse_external(name)) {
            return Err(Rejection::new(format!(
                "the {name}(…) table function is not allowed (it reads from outside this database)"
            )));
        }
    }
    Ok(statement)
}

/// `ClickHouse` table functions that reach outside the configured database (ADR 0052, ADR 0073). Lowercased, exact
/// names; [`CLICKHOUSE_EXTERNAL_PREFIXES`] covers whole families (`icebergS3Cluster`, `deltaLakeAzure`, …). A list is
/// never complete – the real protection is a database user without the `SOURCES` privileges (`URL`, `REMOTE`,
/// `FILE`, `S3`, …), see `SECURITY.md`.
const CLICKHOUSE_EXTERNAL_FUNCTIONS: &[&str] = &[
    "url",
    "urlcluster",
    "file",
    "filecluster",
    "input",
    "infile",
    "oss",
    "cosn",
    "hive",
];

/// Name prefixes of `ClickHouse` table-function families that read from outside (no read-only scalar function starts
/// with one of them – `URLHierarchy` is why `url` is an exact name above).
const CLICKHOUSE_EXTERNAL_PREFIXES: &[&str] = &[
    "remote",
    "s3",
    "gcs",
    "hdfs",
    "azureblobstorage",
    "deltalake",
    "iceberg",
    "hudi",
    "paimon",
    "jdbc",
    "odbc",
    "mysql",
    "postgres",
    "mongo",
    "redis",
    "sqlite",
    "executable",
    "arrowflight",
    "prometheus",
    "ytsaurus",
];

fn is_clickhouse_external(name: &str) -> bool {
    CLICKHOUSE_EXTERNAL_FUNCTIONS.contains(&name) || CLICKHOUSE_EXTERNAL_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// The names called in `code` (a word, optional whitespace, then `(`). `code` is comment- and string-free, so a name
/// inside a string literal never counts.
fn function_calls(code: &str) -> impl Iterator<Item = &str> {
    let word_char = |c: char| c.is_ascii_alphanumeric() || c == '_' || !c.is_ascii();
    let mut rest = code;
    std::iter::from_fn(move || {
        loop {
            let start = rest.find(word_char)?;
            let word_len = rest[start..]
                .find(|c: char| !word_char(c))
                .unwrap_or(rest.len() - start);
            let word = &rest[start..start + word_len];
            let after = rest[start + word_len..].trim_start();
            rest = &rest[start + word_len..];
            if after.starts_with('(') {
                return Some(word);
            }
        }
    })
}

/// Words that never belong in a SELECT (outside strings/comments, not as function name like MySQL `INSERT(…)`).
pub const WRITE_WORDS: &[&str] = &[
    "insert", "update", "delete", "merge", "replace", "truncate", "drop", "alter", "create", "grant", "revoke", "call",
    "into", "lock", "handler",
];

const ONLY_SELECT: &str = "only SELECT queries are allowed (SELECT … or WITH … SELECT …)";

/// The Query tab: exactly one SELECT (or WITH … SELECT) – on top of `check` (one statement, no client commands,
/// no locking reads / INTO) no SHOW/EXPLAIN and no write keyword anywhere (data-modifying CTEs, MySQL
/// `WITH … UPDATE`, `SELECT … INTO`). Quote an identifier that is named like such a keyword. The read-only
/// transaction stays the actual protection.
pub fn check_select(sql: &str, engine: DatabaseEngine) -> Result<String, Rejection> {
    if engine.is_nosql() {
        return check(sql, engine);
    }
    // the Query tab's own message first (check() would also name SHOW/EXPLAIN)
    let source = utf16(sql);
    if let Some(first) = lexer::tokens_utf16(&source, engine)
        .into_iter()
        .find(|t| t.kind != TokenKind::Comment)
    {
        let word = substring(&source, first.range.location, first.range.length).to_lowercase();
        if word != "select" && word != "with" {
            return Err(Rejection::new(ONLY_SELECT));
        }
    }
    let statement = check(sql, engine)?;
    let text = utf16(&statement);
    let tokens: Vec<_> = lexer::tokens_utf16(&text, engine)
        .into_iter()
        .filter(|t| t.kind != TokenKind::Comment)
        .collect();
    let word = |t: &lexer::SqlToken| substring(&text, t.range.location, t.range.length);
    let starts_select = tokens
        .first()
        .is_some_and(|t| t.kind == TokenKind::Keyword && matches!(word(t).to_lowercase().as_str(), "select" | "with"));
    if !starts_select {
        return Err(Rejection::new(ONLY_SELECT));
    }
    for token in tokens
        .iter()
        .filter(|t| matches!(t.kind, TokenKind::Keyword | TokenKind::Identifier))
    {
        let original = word(token);
        let name = original.to_lowercase();
        if WRITE_WORDS.contains(&name.as_str()) {
            return Err(Rejection::new(format!(
                "only SELECT queries are allowed – “{original}” is not (quote a column named like that: {})",
                quote::identifier(&name, engine)
            )));
        }
    }
    Ok(statement)
}

#[cfg(test)]
mod tests {
    use super::*;
    use DatabaseEngine::{Mysql, Postgresql};

    fn refused(sql: &str, engine: DatabaseEngine) -> bool {
        check(sql, engine).is_err()
    }

    #[test]
    fn backslash_before_quote_bypass() {
        // the original bypass: PostgreSQL E'' string – the server ends it after \' differently than the scanner
        assert!(refused("SELECT E'\\'' ; COMMIT; DROP TABLE t; --'", Postgresql));
        assert!(refused("SELECT '\\'' ; COMMIT; DROP TABLE t; --'", Postgresql));
        assert!(refused("SELECT 'a\\' OR 1=1 -- '", Mysql));
        assert!(refused("SELECT \"a\\\" ; DELETE FROM t; \"", Mysql));
        assert_eq!(
            check("SELECT 'a\\\\' AS x", Mysql).as_deref(),
            Ok("SELECT 'a\\\\' AS x")
        );
        assert_eq!(check("SELECT 'it''s'", Mysql).as_deref(), Ok("SELECT 'it''s'"));
        let message = check("SELECT 'a\\'b'", Mysql)
            .err()
            .map(|r| r.message)
            .unwrap_or_default();
        assert!(message.starts_with("a backslash directly before a quote is not allowed"));
    }

    #[test]
    fn combining_mark_after_quote_is_still_a_quote() {
        // a grapheme-based scanner treats "'\u{301}" as one character ≠ "'" and lets these through
        assert!(refused("SELECT '\u{301}' ; DELETE FROM t; '", Mysql));
        assert!(refused("SELECT 1 ;\u{301} DELETE FROM t", Mysql));
        assert!(refused("SELECT \\\u{301}! rm -rf", Mysql));
    }

    #[test]
    fn crlf_and_comments() {
        assert_eq!(check("SELECT 1\r\nFROM t", Mysql).as_deref(), Ok("SELECT 1 FROM t"));
        assert!(refused("SELECT 1 -- x\r\n; DELETE FROM t", Mysql));
        assert_eq!(
            check("SELECT 1 -- x\nFROM t; -- end", Mysql).as_deref(),
            Ok("SELECT 1   FROM t")
        );
        assert_eq!(check("SELECT 1 # x\n", Mysql).as_deref(), Ok("SELECT 1"));
        assert!(refused("SELECT 1 # x\n; DROP TABLE t", Mysql));
        // PostgreSQL has no # comments: "#" stays code
        assert_eq!(check("SELECT 1 # 2", Postgresql).as_deref(), Ok("SELECT 1 # 2"));
        assert!(refused("SELECT 1 /*! DROP */", Mysql));
        assert!(refused("SELECT 1 /* open", Mysql));
        assert_eq!(
            check("SELECT 1 /* x; y */ FROM t", Mysql).as_deref(),
            Ok("SELECT 1   FROM t")
        );
    }

    #[test]
    fn statements_and_starts() {
        assert!(refused("SELECT 1; DROP TABLE t", Mysql));
        assert!(refused("SELECT 1; SELECT 2", Postgresql));
        assert_eq!(check("SELECT 1 ; ;", Mysql).as_deref(), Ok("SELECT 1"));
        assert!(refused(";", Mysql));
        assert!(refused("   ", Mysql));
        assert!(refused("\\! rm -rf /", Mysql));
        assert!(refused("SELECT 1 \\g", Mysql));
        assert!(refused("UPDATE t SET a = 1", Mysql));
        assert!(refused("DESCRIBE t", Postgresql));
        assert!(!refused("DESCRIBE t", Mysql));
        assert!(refused("SELECT * FROM t FOR UPDATE", Mysql));
        assert!(refused("SELECT * FROM t FOR NO KEY UPDATE", Postgresql));
        assert!(refused("SELECT * FROM t\nFOR\tSHARE", Postgresql));
        assert!(refused("SELECT * FROM t LOCK IN SHARE MODE", Mysql));
        assert!(refused("SELECT * FROM t INTO OUTFILE '/tmp/x'", Mysql));
        assert!(refused("SELECT * INTO new_table FROM t", Postgresql));
        assert!(!refused("SELECT 'into outfile' AS x", Mysql));
        assert!(!refused("SELECT `for update` FROM t", Mysql));
        assert_eq!(
            check("UPDATE t SET a=1", Postgresql)
                .err()
                .map(|r| r.message)
                .as_deref(),
            Some("only SELECT, SHOW, EXPLAIN and WITH … SELECT are allowed")
        );
    }

    #[test]
    fn dollar_quotes() {
        assert_eq!(check("SELECT $$a;b$$", Postgresql).as_deref(), Ok("SELECT $$a;b$$"));
        assert_eq!(
            check("SELECT $t$it's; $$ x$t$ AS v", Postgresql).as_deref(),
            Ok("SELECT $t$it's; $$ x$t$ AS v")
        );
        assert!(refused("SELECT $$a; DROP TABLE t", Postgresql));
        // a$b is an identifier, not a dollar quote; $1 is a parameter
        assert!(refused("SELECT a$b$ ; DROP TABLE t; $b$", Postgresql));
        assert!(refused("SELECT $1$ ; DROP TABLE t; $1$", Postgresql));
        // MySQL has no dollar quotes
        assert!(refused("SELECT $$ ; DROP TABLE t; $$", Mysql));
    }

    #[test]
    fn non_ascii_dollar_tag_bypass() {
        // PostgreSQL accepts every non-ASCII byte in an identifier / dollar-quote tag; the scanner must read $€$…$€$
        // as a string here too, or a second statement slips past the `;` check (security check 2026-12-22).
        assert!(refused(
            "SELECT $\u{20ac}$ ' $\u{20ac}$ AS x; COMMIT; BEGIN; INSERT INTO t VALUES (1); COMMIT; --'",
            Postgresql
        ));
        // a $ directly after a non-ASCII identifier character is part of the identifier, not a tag start
        assert!(refused(
            "SELECT 1 AS \u{20ac}$$ ; COMMIT; BEGIN; INSERT INTO t VALUES (1); $$",
            Postgresql
        ));
        // a non-ASCII-tagged dollar string stays one statement and is accepted unchanged
        assert_eq!(
            check("SELECT $\u{20ac}$a;b$\u{20ac}$ AS v", Postgresql).as_deref(),
            Ok("SELECT $\u{20ac}$a;b$\u{20ac}$ AS v")
        );
    }

    #[test]
    fn clickhouse_external_table_functions() {
        let ch = DatabaseEngine::Clickhouse;
        assert!(refused("SELECT * FROM url('http://x/', 'TSV', 'a String')", ch));
        assert!(refused("SELECT * FROM  remote ('h', d.t)", ch));
        assert!(refused("SELECT * FROM file('/etc/passwd', 'LineAsString')", ch));
        assert!(refused("SELECT * FROM s3('https://b/x', 'CSV')", ch));
        // a quoted name is a call too, and whole families are refused (security re-check 2026-12-22)
        assert!(refused("SELECT * FROM `url`('http://x/', CSV, 'a String')", ch));
        assert!(refused("SELECT * FROM \"URL\" ('http://x/', CSV, 'a String')", ch));
        assert!(refused("SELECT * FROM url/* c */('http://x/', CSV, 'a String')", ch));
        assert!(refused("SELECT * FROM gcs('https://x', CSV)", ch));
        assert!(refused("SELECT * FROM executable('s.sh', TSV, 'a String')", ch));
        assert!(refused(
            "SELECT * FROM fileCluster('c', '/etc/passwd', LineAsString)",
            ch
        ));
        assert!(refused("SELECT * FROM icebergS3Cluster('c', 'https://x')", ch));
        assert!(refused("SELECT * FROM deltaLakeAzure('x')", ch));
        assert!(refused("SELECT file('a.txt')", ch));
        // a column or alias named like a function (no opening paren) stays allowed
        assert!(!refused("SELECT url FROM analytics.hits", ch));
        assert!(!refused("SELECT count() FROM analytics.hits", ch));
        assert!(!refused("SELECT URLHierarchy(url), `url` FROM analytics.hits", ch));
        assert!(!refused("SELECT * FROM analytics.hits WHERE url = 'url(x)'", ch));
        assert!(!refused("SELECT \"remote\" FROM analytics.hits", ch));
    }

    #[test]
    fn select_only() {
        let allowed = |s: &str, e| check_select(s, e).is_ok();
        assert!(allowed("SELECT REPLACE(a, 'x', 'y') FROM t", Mysql));
        assert!(!allowed(
            "WITH d AS (DELETE FROM t RETURNING *) SELECT * FROM d",
            Postgresql
        ));
        assert!(!allowed("SELECT * INTO @a FROM t", Mysql));
        assert!(!allowed("-- c\nSHOW TABLES", Mysql));
        assert_eq!(
            check_select("SELECT Update FROM t", Mysql)
                .err()
                .map(|r| r.message)
                .as_deref(),
            Some("only SELECT queries are allowed – “Update” is not (quote a column named like that: `update`)")
        );
        assert_eq!(
            check_select("SHOW TABLES", Mysql).err().map(|r| r.message).as_deref(),
            Some(ONLY_SELECT)
        );
    }
}
