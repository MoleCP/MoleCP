//! Input checks of the Data/MCP commands (the web view is not a trust boundary we rely on – 25-rust.md). Positions
//! from the frontend are UTF-16 code units (JS string indices); the SQL crate works in the same unit, so they are
//! only checked against the text's UTF-16 length here, never turned into byte offsets by hand.

use std::collections::BTreeMap;

use molecp_core::models::DatabaseEngine;
use molecp_data::TunnelInfo;
use molecp_data::browser::{DataContext, Source};
use molecp_data::mcp_data::{self, McpSource};
use molecp_sql::Utf16Range;

use super::CommandError;

/// SQL editor text (bytes).
pub const MAX_SQL: usize = 2_000_000;
/// WHERE filter (bytes).
pub const MAX_FILTER: usize = 200_000;
/// Names, ids, keys (bytes).
pub const MAX_NAME: usize = 1024;
/// Sort keys of a table page.
pub const MAX_ORDER: usize = 64;
/// Values of one quick filter / selected rows.
pub const MAX_VALUES: usize = 100_000;
/// Arguments of one tool call at most.
const MAX_ARGUMENTS: usize = 100;

/// Length of a text in UTF-16 code units (`CodeMirror` / JS string length).
pub fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Window ids: `main`, `shared` or the generated ids of extra windows – they become window labels and URL fragments.
pub fn window_id(id: &str) -> Result<(), CommandError> {
    let ok =
        !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(CommandError::input(format!("Invalid window id: {id:?}")))
    }
}

/// Text without control characters (line breaks allowed only where `multiline`), at most `max` bytes.
pub fn text(what: &str, value: &str, max: usize, multiline: bool) -> Result<(), CommandError> {
    if value.len() > max {
        return Err(CommandError::input(format!(
            "{what} is too long ({} bytes, at most {max})",
            value.len()
        )));
    }
    let bad = value
        .chars()
        .any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\r' | '\t')));
    if bad {
        return Err(CommandError::input(format!("{what} contains control characters")));
    }
    Ok(())
}

/// Arguments of a tool form: field → text.
pub fn arguments(values: &BTreeMap<String, String>) -> Result<(), CommandError> {
    if values.len() > MAX_ARGUMENTS {
        return Err(CommandError::input("Too many arguments"));
    }
    for (name, value) in values {
        text("Argument", name, MAX_NAME, false)?;
        text("Value", value, MAX_SQL, true)?;
    }
    Ok(())
}

/// Hidden-columns / filter-history key ("server|schema.table" or "server|query:<id>").
pub fn store_key(key: &str) -> Result<(), CommandError> {
    text("Key", key, MAX_NAME, false)?;
    match key.split_once('|') {
        Some((server, rest)) if !server.is_empty() && !rest.is_empty() => Ok(()),
        _ => Err(CommandError::input(format!("Invalid key: {key:?}"))),
    }
}

/// Server part of a store key.
pub fn server_of_key(key: &str) -> &str {
    key.split_once('|').map_or(key, |(server, _)| server)
}

/// A database of a server (source id, ADR 0031: the server id names its first database, `<server>/<forward>` further
/// ones).
pub fn source(info: &dyn TunnelInfo, id: &str) -> Result<Source, CommandError> {
    text("Server", id, MAX_NAME, false)?;
    molecp_data::db::find_source(info, id)
        .map(|(server, db)| Source { server, db })
        .ok_or_else(|| CommandError::input(format!("Unknown database server: {id}")))
}

/// A Data tab source: a database (ADR 0031) or a remote MCP server (`mcp:<connection>/<module>`, ADR 0036).
#[derive(Debug, Clone)]
pub enum AnySource {
    Database(Box<Source>),
    Mcp(Box<McpSource>),
}

impl AnySource {
    /// SQL dialect (guessed for MCP servers that name none).
    pub fn engine(&self) -> DatabaseEngine {
        match self {
            Self::Database(s) => s.db.engine,
            Self::Mcp(m) => m.engine,
        }
    }

    /// Module tunnel key (`None`: an MCP server reached directly).
    pub fn tunnel(&self) -> Option<&str> {
        match self {
            Self::Database(s) => Some(&s.db.tunnel),
            Self::Mcp(m) => m.tunnel(),
        }
    }
}

/// A source of the Data tab by id – databases and MCP servers.
pub fn data_source(data: &DataContext, id: &str) -> Result<AnySource, CommandError> {
    if mcp_data::is_mcp(id) {
        text("Server", id, MAX_NAME, false)?;
        return mcp_data::find(data.app.as_ref(), &data.remote, id)
            .map(|m| AnySource::Mcp(Box::new(m)))
            .ok_or_else(|| CommandError::input(format!("Unknown MCP server: {id}")));
    }
    source(data.app.as_ref(), id).map(|s| AnySource::Database(Box::new(s)))
}

/// Selection of the query editor (UTF-16, `from`…`to`) → range + cursor (start of the selection). A
/// backwards selection is ordered; positions past the end are refused.
pub fn selection(sql: &str, from: usize, to: usize) -> Result<(Utf16Range, usize), CommandError> {
    let (start, end) = if from <= to { (from, to) } else { (to, from) };
    let length = utf16_len(sql);
    if end > length {
        return Err(CommandError::input(format!(
            "Selection {start}…{end} is outside the text ({length} characters)"
        )));
    }
    Ok((Utf16Range::new(start, end - start), start))
}

/// A cursor position (UTF-16) inside `text`.
pub fn cursor(text: &str, cursor: usize) -> Result<usize, CommandError> {
    let length = utf16_len(text);
    if cursor > length {
        return Err(CommandError::input(format!(
            "Cursor {cursor} is outside the text ({length} characters)"
        )));
    }
    Ok(cursor)
}

/// Row limit from the frontend (a JS number): rounded and clamped to 1…`max`; NaN = default.
pub fn limit(value: f64, default: i64, max: i64) -> i64 {
    if !value.is_finite() {
        return default;
    }
    let rounded = value.round().clamp(1.0, 1e15);
    // the clamp keeps the value far inside i64 – the conversion is exact for integers up to 2^53
    format!("{rounded:.0}").parse::<i64>().unwrap_or(default).clamp(1, max)
}

/// "1,234,567" (en-US grouping, the row count label).
pub fn grouped(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    for (index, c) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if value < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn utf16_positions() {
        // "ä" = 1 unit (2 bytes), "😀" = 2 units (4 bytes) – JS indices, not bytes or chars
        let sql = "SELECT 'ä😀' FROM t";
        assert_eq!(utf16_len(sql), 19);
        assert_eq!(utf16_len("😀"), 2);
        assert_eq!(selection(sql, 0, 19).unwrap(), (Utf16Range::new(0, 19), 0));
        assert_eq!(selection(sql, 12, 3).unwrap(), (Utf16Range::new(3, 9), 3));
        assert!(selection(sql, 0, 20).is_err());
        assert!(selection(sql, sql.len(), sql.len()).is_err()); // byte length 22 > 19 units
        assert_eq!(cursor(sql, 19).unwrap(), 19);
        assert!(cursor(sql, 20).is_err());
        assert_eq!(selection("", 0, 0).unwrap(), (Utf16Range::new(0, 0), 0));
    }

    #[test]
    fn utf16_matches_the_sql_crate() {
        // the statement under a cursor behind a non-BMP character is found with JS offsets
        let script = "SELECT '😀';\nSELECT 2";
        let second = utf16_len("SELECT '😀';\n");
        let range =
            molecp_sql::lexer::statement(script, second + 2, molecp_core::models::DatabaseEngine::Mysql).unwrap();
        assert_eq!(range.location, second);
        assert_eq!(range.length, utf16_len("SELECT 2"));
    }

    #[test]
    fn requests_are_validated() {
        assert!(window_id("main").is_ok());
        assert!(window_id("w1a2b-c_d").is_ok());
        for bad in ["", "../x", "a b", "data#1", &"x".repeat(65)] {
            assert!(window_id(bad).is_err(), "{bad}");
        }
        assert!(store_key("srv|db.t").is_ok());
        assert!(store_key("srv|query:ABC").is_ok());
        for bad in ["srv", "|db.t", "srv|", "srv|a\nb"] {
            assert!(store_key(bad).is_err(), "{bad}");
        }
        assert_eq!(server_of_key("srv|db.t"), "srv");
        assert!(text("Filter", "a\nb", 10, true).is_ok());
        assert!(text("Name", "a\nb", 10, false).is_err());
        assert!(text("Filter", "a\u{0}", 10, true).is_err());
        assert!(text("Filter", "abcdef", 3, true).is_err());
    }

    #[test]
    fn limits_and_numbers() {
        assert_eq!(limit(250.0, 100, 100_000), 250);
        assert_eq!(limit(12.6, 100, 100_000), 13);
        assert_eq!(limit(-5.0, 100, 100_000), 1);
        assert_eq!(limit(1e12, 100, 100_000), 100_000);
        assert_eq!(limit(f64::NAN, 100, 100_000), 100);
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(-12_345), "-12,345");
    }
}
