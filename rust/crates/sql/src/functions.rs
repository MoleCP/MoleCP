//! Short help for common MySQL / PostgreSQL functions (`SQLFunctionHelp`): shown
//! under the Query editor and the WHERE filter while the cursor is in a call (current argument highlighted) and
//! offered by the autocompletion.

use std::fmt;

use molecp_core::models::DatabaseEngine;

use crate::lexer::{self, TokenKind};
use crate::text::{substring, utf16};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Engines {
    Both,
    Mysql,
    Postgresql,
}

impl fmt::Display for Engines {
    /// Lower-case name of the variant (`both`, `mysql`, `postgresql`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Both => "both",
            Self::Mysql => "mysql",
            Self::Postgresql => "postgresql",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Entry {
    pub name: &'static str,
    /// Arguments as written in the signature ("expr", "[, decimals]")
    pub arguments: &'static [&'static str],
    pub summary: &'static str,
    pub engines: Engines,
    pub example: Option<&'static str>,
}

impl Entry {
    pub fn available(&self, engine: DatabaseEngine) -> bool {
        self.engines == Engines::Both || (self.engines == Engines::Mysql) == (engine == DatabaseEngine::Mysql)
    }
}

/// The function the cursor is in (or on) and the argument index (`None` = on the name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hint {
    pub entry: &'static Entry,
    pub argument: Option<usize>,
}

#[rustfmt::skip]
pub static ENTRIES: &[Entry] = &[
    Entry { name: "COUNT", arguments: &["expr | * | DISTINCT expr"], summary: "Number of rows (COUNT(*)) or of non-NULL values of expr in the group.", engines: Engines::Both, example: Some("COUNT(DISTINCT customer_id)") },
    Entry { name: "SUM", arguments: &["[DISTINCT] expr"], summary: "Sum of the non-NULL values in the group; NULL if there are none.", engines: Engines::Both, example: None },
    Entry { name: "AVG", arguments: &["[DISTINCT] expr"], summary: "Average of the non-NULL values in the group.", engines: Engines::Both, example: None },
    Entry { name: "MIN", arguments: &["expr"], summary: "Smallest value of expr in the group (NULLs ignored). Works for numbers, dates and strings.", engines: Engines::Both, example: None },
    Entry { name: "MAX", arguments: &["expr"], summary: "Largest value of expr in the group (NULLs ignored). Works for numbers, dates and strings.", engines: Engines::Both, example: Some("MAX(created_at)") },
    Entry { name: "GROUP_CONCAT", arguments: &["[DISTINCT] expr [ORDER BY …] [SEPARATOR 'str']"], summary: "Joins the group's values into one string (default separator ','; cut at group_concat_max_len, default 1024).", engines: Engines::Mysql, example: Some("GROUP_CONCAT(id ORDER BY id SEPARATOR ', ')") },
    Entry { name: "STRING_AGG", arguments: &["expr", "delimiter [ORDER BY …]"], summary: "Joins the group's values into one string with the delimiter.", engines: Engines::Postgresql, example: Some("STRING_AGG(name, ', ' ORDER BY name)") },
    Entry { name: "ARRAY_AGG", arguments: &["expr [ORDER BY …]"], summary: "Collects the group's values into an array.", engines: Engines::Postgresql, example: None },
    Entry { name: "JSON_ARRAYAGG", arguments: &["expr"], summary: "Collects the group's values into a JSON array.", engines: Engines::Mysql, example: None },
    Entry { name: "JSON_OBJECTAGG", arguments: &["key", "value"], summary: "Builds one JSON object from key/value pairs of the group.", engines: Engines::Mysql, example: None },
    Entry { name: "STDDEV", arguments: &["expr"], summary: "Standard deviation of the group's values.", engines: Engines::Both, example: None },
    Entry { name: "COALESCE", arguments: &["value1", "value2", "…"], summary: "First argument that is not NULL.", engines: Engines::Both, example: Some("COALESCE(nickname, firstname, '-')") },
    Entry { name: "IFNULL", arguments: &["expr", "fallback"], summary: "expr, or fallback if expr is NULL.", engines: Engines::Mysql, example: None },
    Entry { name: "NULLIF", arguments: &["a", "b"], summary: "NULL if a = b, else a (e.g. avoid division by zero: x / NULLIF(y, 0)).", engines: Engines::Both, example: None },
    Entry { name: "IF", arguments: &["condition", "then", "else"], summary: "then if the condition is true, else the third argument.", engines: Engines::Mysql, example: Some("IF(amount > 100, 'big', 'small')") },
    Entry { name: "GREATEST", arguments: &["value1", "value2", "…"], summary: "Largest of the arguments (MySQL: NULL if any is NULL; PostgreSQL ignores NULLs).", engines: Engines::Both, example: None },
    Entry { name: "LEAST", arguments: &["value1", "value2", "…"], summary: "Smallest of the arguments (MySQL: NULL if any is NULL; PostgreSQL ignores NULLs).", engines: Engines::Both, example: None },
    Entry { name: "CONCAT", arguments: &["str1", "str2", "…"], summary: "Joins the strings. MySQL: NULL if any argument is NULL; PostgreSQL treats NULL as ''.", engines: Engines::Both, example: None },
    Entry { name: "CONCAT_WS", arguments: &["separator", "str1", "str2", "…"], summary: "Joins the strings with the separator, skipping NULLs.", engines: Engines::Both, example: None },
    Entry { name: "LENGTH", arguments: &["str"], summary: "MySQL: length in bytes (ü = 2); PostgreSQL: length in characters.", engines: Engines::Both, example: None },
    Entry { name: "CHAR_LENGTH", arguments: &["str"], summary: "Length in characters.", engines: Engines::Both, example: None },
    Entry { name: "LOWER", arguments: &["str"], summary: "Lower case.", engines: Engines::Both, example: None },
    Entry { name: "UPPER", arguments: &["str"], summary: "Upper case.", engines: Engines::Both, example: None },
    Entry { name: "TRIM", arguments: &["[[BOTH | LEADING | TRAILING] [chars] FROM] str"], summary: "Removes spaces (or chars) at both ends / the start / the end.", engines: Engines::Both, example: None },
    Entry { name: "LTRIM", arguments: &["str"], summary: "Removes leading spaces.", engines: Engines::Both, example: None },
    Entry { name: "RTRIM", arguments: &["str"], summary: "Removes trailing spaces.", engines: Engines::Both, example: None },
    Entry { name: "SUBSTRING", arguments: &["str", "start (1 = first)", "[length]"], summary: "Part of str from start (1-based); negative start counts from the end (MySQL).", engines: Engines::Both, example: Some("SUBSTRING(email, 1, 5)") },
    Entry { name: "SUBSTRING_INDEX", arguments: &["str", "delimiter", "count"], summary: "Part before the count-th delimiter (negative count: after it, from the right).", engines: Engines::Mysql, example: Some("SUBSTRING_INDEX(email, '@', -1)") },
    Entry { name: "SPLIT_PART", arguments: &["str", "delimiter", "n"], summary: "n-th field of str split at delimiter (1-based).", engines: Engines::Postgresql, example: Some("SPLIT_PART(email, '@', 2)") },
    Entry { name: "LEFT", arguments: &["str", "length"], summary: "First length characters.", engines: Engines::Both, example: None },
    Entry { name: "RIGHT", arguments: &["str", "length"], summary: "Last length characters.", engines: Engines::Both, example: None },
    Entry { name: "REPLACE", arguments: &["str", "search", "replacement"], summary: "Replaces every occurrence of search (case-sensitive).", engines: Engines::Both, example: None },
    Entry { name: "LOCATE", arguments: &["substr", "str", "[start]"], summary: "Position of substr in str (1-based), 0 if not found.", engines: Engines::Mysql, example: None },
    Entry { name: "INSTR", arguments: &["str", "substr"], summary: "Position of substr in str (1-based), 0 if not found.", engines: Engines::Mysql, example: None },
    Entry { name: "STRPOS", arguments: &["str", "substr"], summary: "Position of substr in str (1-based), 0 if not found.", engines: Engines::Postgresql, example: None },
    Entry { name: "LPAD", arguments: &["str", "length", "pad"], summary: "Pads str on the left with pad to length (cuts if longer).", engines: Engines::Both, example: Some("LPAD(id, 8, '0')") },
    Entry { name: "RPAD", arguments: &["str", "length", "pad"], summary: "Pads str on the right with pad to length (cuts if longer).", engines: Engines::Both, example: None },
    Entry { name: "REGEXP_REPLACE", arguments: &["str", "pattern", "replacement", "[flags / pos, occurrence, match_type]"], summary: "Replaces matches of the regular expression.", engines: Engines::Both, example: None },
    Entry { name: "REGEXP_LIKE", arguments: &["str", "pattern", "[match_type]"], summary: "1 if str matches the regular expression (same as str REGEXP pattern).", engines: Engines::Mysql, example: None },
    Entry { name: "FIND_IN_SET", arguments: &["str", "comma_list"], summary: "Position of str in a comma separated list ('a,b,c'), 0 if missing.", engines: Engines::Mysql, example: None },
    Entry { name: "FORMAT", arguments: &["number", "decimals", "[locale]"], summary: "Number as text with thousands separators, e.g. FORMAT(1234.5, 2, 'de_DE') → '1.234,50'.", engines: Engines::Mysql, example: None },
    Entry { name: "MD5", arguments: &["str"], summary: "MD5 hash as 32 hex characters.", engines: Engines::Both, example: None },
    Entry { name: "SHA2", arguments: &["str", "bits (224, 256, 384, 512)"], summary: "SHA-2 hash as hex.", engines: Engines::Mysql, example: None },
    Entry { name: "HEX", arguments: &["str | number"], summary: "Hex representation – exact bytes of binary columns.", engines: Engines::Mysql, example: None },
    Entry { name: "ROUND", arguments: &["number", "[decimals]"], summary: "Rounds to decimals places (default 0).", engines: Engines::Both, example: None },
    Entry { name: "FLOOR", arguments: &["number"], summary: "Largest integer ≤ number.", engines: Engines::Both, example: None },
    Entry { name: "CEIL", arguments: &["number"], summary: "Smallest integer ≥ number.", engines: Engines::Both, example: None },
    Entry { name: "ABS", arguments: &["number"], summary: "Absolute value.", engines: Engines::Both, example: None },
    Entry { name: "MOD", arguments: &["n", "m"], summary: "Remainder of n / m.", engines: Engines::Both, example: None },
    Entry { name: "TRUNCATE", arguments: &["number", "decimals"], summary: "Cuts off after decimals places (no rounding).", engines: Engines::Mysql, example: None },
    Entry { name: "TRUNC", arguments: &["number", "[decimals]"], summary: "Cuts off after decimals places (no rounding).", engines: Engines::Postgresql, example: None },
    Entry { name: "POWER", arguments: &["base", "exponent"], summary: "base raised to exponent.", engines: Engines::Both, example: None },
    Entry { name: "RAND", arguments: &[], summary: "Random number 0 ≤ x < 1 (ORDER BY RAND() for random rows – slow on big tables).", engines: Engines::Mysql, example: None },
    Entry { name: "RANDOM", arguments: &[], summary: "Random number 0 ≤ x < 1.", engines: Engines::Postgresql, example: None },
    Entry { name: "NOW", arguments: &[], summary: "Current date and time (start of the statement).", engines: Engines::Both, example: None },
    Entry { name: "CURDATE", arguments: &[], summary: "Current date.", engines: Engines::Mysql, example: None },
    Entry { name: "DATE", arguments: &["datetime"], summary: "Date part of a datetime.", engines: Engines::Mysql, example: Some("DATE(created_at) = CURDATE()") },
    Entry { name: "DATE_FORMAT", arguments: &["date", "format"], summary: "Date as text: %Y year, %m month, %d day, %H hour, %i minute, %s second, %W weekday.", engines: Engines::Mysql, example: Some("DATE_FORMAT(created_at, '%Y-%m')") },
    Entry { name: "TO_CHAR", arguments: &["value", "format"], summary: "Date/number as text: YYYY, MM, DD, HH24, MI, SS, Day.", engines: Engines::Postgresql, example: Some("TO_CHAR(created_at, 'YYYY-MM')") },
    Entry { name: "DATE_ADD", arguments: &["date", "INTERVAL n unit"], summary: "Adds an interval (DAY, WEEK, MONTH, YEAR, HOUR, MINUTE, …).", engines: Engines::Mysql, example: Some("DATE_ADD(NOW(), INTERVAL -7 DAY)") },
    Entry { name: "DATE_SUB", arguments: &["date", "INTERVAL n unit"], summary: "Subtracts an interval (DAY, WEEK, MONTH, YEAR, HOUR, MINUTE, …).", engines: Engines::Mysql, example: Some("created_at > DATE_SUB(NOW(), INTERVAL 30 DAY)") },
    Entry { name: "DATEDIFF", arguments: &["date1", "date2"], summary: "Days from date2 to date1 (date1 − date2).", engines: Engines::Mysql, example: None },
    Entry { name: "TIMESTAMPDIFF", arguments: &["unit", "start", "end"], summary: "Difference end − start in unit (SECOND, MINUTE, HOUR, DAY, MONTH, YEAR).", engines: Engines::Mysql, example: Some("TIMESTAMPDIFF(YEAR, birthday, CURDATE())") },
    Entry { name: "DATE_TRUNC", arguments: &["'field'", "timestamp"], summary: "Cuts the timestamp down to 'day', 'week', 'month', 'year', 'hour', …", engines: Engines::Postgresql, example: Some("DATE_TRUNC('month', created_at)") },
    Entry { name: "EXTRACT", arguments: &["field FROM date"], summary: "Part of a date: YEAR, MONTH, DAY, HOUR, MINUTE, SECOND (PostgreSQL also DOW, EPOCH).", engines: Engines::Both, example: Some("EXTRACT(YEAR FROM created_at)") },
    Entry { name: "YEAR", arguments: &["date"], summary: "Year of the date.", engines: Engines::Mysql, example: None },
    Entry { name: "MONTH", arguments: &["date"], summary: "Month of the date (1–12).", engines: Engines::Mysql, example: None },
    Entry { name: "DAY", arguments: &["date"], summary: "Day of the month (1–31).", engines: Engines::Mysql, example: None },
    Entry { name: "LAST_DAY", arguments: &["date"], summary: "Last day of the date's month.", engines: Engines::Mysql, example: None },
    Entry { name: "UNIX_TIMESTAMP", arguments: &["[date]"], summary: "Seconds since 1970-01-01 UTC (now without argument).", engines: Engines::Mysql, example: None },
    Entry { name: "FROM_UNIXTIME", arguments: &["seconds", "[format]"], summary: "Datetime from seconds since 1970 (session time zone).", engines: Engines::Mysql, example: None },
    Entry { name: "STR_TO_DATE", arguments: &["str", "format"], summary: "Parses text into a date with DATE_FORMAT codes.", engines: Engines::Mysql, example: Some("STR_TO_DATE('20.11.2026', '%d.%m.%Y')") },
    Entry { name: "TO_DATE", arguments: &["text", "format"], summary: "Parses text into a date.", engines: Engines::Postgresql, example: Some("TO_DATE('20.11.2026', 'DD.MM.YYYY')") },
    Entry { name: "TO_TIMESTAMP", arguments: &["text, format | seconds"], summary: "Parses text into a timestamp, or converts Unix seconds.", engines: Engines::Postgresql, example: None },
    Entry { name: "AGE", arguments: &["timestamp1", "[timestamp2]"], summary: "Interval between the timestamps (from now without second argument).", engines: Engines::Postgresql, example: None },
    Entry { name: "CAST", arguments: &["expr AS type"], summary: "Converts expr: MySQL SIGNED, UNSIGNED, DECIMAL(m,d), CHAR, DATE, DATETIME, JSON; PostgreSQL any type (also expr::type).", engines: Engines::Both, example: Some("CAST(amount AS DECIMAL(10,2))") },
    Entry { name: "CONVERT", arguments: &["expr", "type | expr USING charset"], summary: "Like CAST, or converts the character set (CONVERT(col USING utf8mb4)).", engines: Engines::Mysql, example: None },
    Entry { name: "JSON_EXTRACT", arguments: &["json", "path", "[path …]"], summary: "Value at the path ('$.a.b', '$[0]') as JSON; short form col->'$.a', unquoted col->>'$.a'.", engines: Engines::Mysql, example: Some("meta->>'$.address.city'") },
    Entry { name: "JSON_UNQUOTE", arguments: &["json"], summary: "JSON string as plain text (without quotes).", engines: Engines::Mysql, example: None },
    Entry { name: "JSON_CONTAINS", arguments: &["target", "candidate", "[path]"], summary: "1 if target contains candidate (candidate is JSON: '\"x\"' or '1').", engines: Engines::Mysql, example: None },
    Entry { name: "JSON_LENGTH", arguments: &["json", "[path]"], summary: "Number of elements of an array/object.", engines: Engines::Mysql, example: None },
    Entry { name: "JSON_KEYS", arguments: &["json", "[path]"], summary: "Keys of a JSON object as array.", engines: Engines::Mysql, example: None },
    Entry { name: "JSON_OBJECT", arguments: &["key1", "value1", "…"], summary: "Builds a JSON object.", engines: Engines::Mysql, example: None },
    Entry { name: "JSON_ARRAY", arguments: &["value1", "…"], summary: "Builds a JSON array.", engines: Engines::Mysql, example: None },
    Entry { name: "JSON_BUILD_OBJECT", arguments: &["key1", "value1", "…"], summary: "Builds a JSON object.", engines: Engines::Postgresql, example: None },
    Entry { name: "JSONB_ARRAY_LENGTH", arguments: &["jsonb"], summary: "Number of elements of a JSON array.", engines: Engines::Postgresql, example: None },
    Entry { name: "JSONB_EXTRACT_PATH_TEXT", arguments: &["jsonb", "key1", "…"], summary: "Text at the key path; short form col->'a'->>'b'.", engines: Engines::Postgresql, example: None },
    Entry { name: "ROW_NUMBER", arguments: &[], summary: "Running number per partition: ROW_NUMBER() OVER (PARTITION BY … ORDER BY …).", engines: Engines::Both, example: Some("ROW_NUMBER() OVER (PARTITION BY customer_id ORDER BY created_at DESC)") },
    Entry { name: "RANK", arguments: &[], summary: "Rank with gaps for ties: RANK() OVER (ORDER BY …).", engines: Engines::Both, example: None },
    Entry { name: "DENSE_RANK", arguments: &[], summary: "Rank without gaps: DENSE_RANK() OVER (ORDER BY …).", engines: Engines::Both, example: None },
    Entry { name: "LAG", arguments: &["expr", "[offset]", "[default]"], summary: "Value of a previous row: LAG(x) OVER (ORDER BY …).", engines: Engines::Both, example: None },
    Entry { name: "LEAD", arguments: &["expr", "[offset]", "[default]"], summary: "Value of a following row: LEAD(x) OVER (ORDER BY …).", engines: Engines::Both, example: None },
    Entry { name: "DATABASE", arguments: &[], summary: "Current database (schema).", engines: Engines::Mysql, example: None },
    Entry { name: "VERSION", arguments: &[], summary: "Server version.", engines: Engines::Both, example: None },
    Entry { name: "UUID", arguments: &[], summary: "New random UUID.", engines: Engines::Mysql, example: None },
    Entry { name: "GEN_RANDOM_UUID", arguments: &[], summary: "New random UUID.", engines: Engines::Postgresql, example: None },
];

/// Entry for a function name (case-insensitive, common aliases) that exists for `engine`.
pub fn entry(name: &str, engine: DatabaseEngine) -> Option<&'static Entry> {
    let upper = name.to_uppercase();
    let alias = match upper.as_str() {
        "CEILING" => "CEIL",
        "POW" => "POWER",
        "SUBSTR" | "MID" => "SUBSTRING",
        "CHARACTER_LENGTH" => "CHAR_LENGTH",
        "STDDEV_POP" | "STD" => "STDDEV",
        "CURRENT_TIMESTAMP" | "LOCALTIMESTAMP" => "NOW",
        other => other,
    };
    ENTRIES.iter().find(|e| e.name == alias && e.available(engine))
}

/// Innermost known function call around `cursor` (UTF-16) (or the function name under it) and the argument the
/// cursor is in.
pub fn hint(text: &str, cursor: usize, engine: DatabaseEngine) -> Option<Hint> {
    let u = utf16(text);
    if cursor > u.len() {
        return None;
    }
    let tokens = lexer::tokens_utf16(&u, engine);
    let text_of = |t: &lexer::SqlToken| substring(&u, t.range.location, t.range.length);
    // on a function name (also while typing it)
    if let Some(token) = tokens
        .iter()
        .find(|t| t.kind == TokenKind::Function && t.range.location <= cursor && cursor <= t.range.end())
        && let Some(entry) = entry(&text_of(token), engine)
    {
        return Some(Hint { entry, argument: None });
    }
    let skipped: Vec<_> = tokens
        .iter()
        .filter(|t| {
            matches!(
                t.kind,
                TokenKind::String | TokenKind::Comment | TokenKind::QuotedIdentifier
            )
        })
        .collect();
    let mut stack: Vec<(Option<String>, usize)> = Vec::new();
    let mut i = 0;
    let mut skip_index = 0;
    while i < cursor {
        while skip_index < skipped.len() && skipped[skip_index].range.end() <= i {
            skip_index += 1;
        }
        if skip_index < skipped.len() && skipped[skip_index].range.location <= i {
            i = skipped[skip_index].range.end();
            continue;
        }
        match u.get(i) {
            Some(40) => {
                // (
                let name = tokens
                    .iter()
                    .rev()
                    .find(|t| {
                        t.kind == TokenKind::Function
                            && t.range.end() <= i
                            && substring(&u, t.range.end(), i - t.range.end())
                                .chars()
                                .all(char::is_whitespace)
                    })
                    .map(text_of);
                stack.push((name, 0));
            }
            Some(41) => {
                // )
                stack.pop();
            }
            Some(44) => {
                // ,
                if let Some(frame) = stack.last_mut() {
                    frame.1 += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    for (name, commas) in stack.iter().rev() {
        if let Some(entry) = name.as_deref().and_then(|n| entry(n, engine)) {
            let argument = if entry.arguments.is_empty() {
                None
            } else {
                Some((*commas).min(entry.arguments.len() - 1))
            };
            return Some(Hint { entry, argument });
        }
    }
    None
}
