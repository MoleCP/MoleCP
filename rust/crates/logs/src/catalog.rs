//! The Data Catalog entry of a log module (ADR 0062): its structure only – field names with kind and share of lines,
//! the time field and layout, the files with size and time range, the server mode. Never values: `find_data` and the
//! assistant learn *where* to look, the log itself stays on the server. Stored as
//! `catalog/logs-<connection id>@<module>.json`.
//!
//! Keys that are data themselves (ids, addresses, hashes as JSON keys – `{"users": {"4711": …}}`) are folded to
//! `parent.*`, so the catalog neither grows with the log nor carries values; at most [`MAX_FIELDS`] fields.

use std::collections::BTreeMap;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::parse::{LineParser, Parsed, Shape};

/// Most fields kept per module.
pub const MAX_FIELDS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    Number,
    Text,
    Ip,
    Time,
    Bool,
    List,
    Object,
}

impl FieldKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Text => "text",
            Self::Ip => "ip",
            Self::Time => "time",
            Self::Bool => "bool",
            Self::List => "list",
            Self::Object => "object",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldInfo {
    pub name: String,
    pub kind: FieldKind,
    /// Share of sampled lines that have the field (0–100).
    pub percent: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub path: String,
    pub size: u64,
    #[serde(default)]
    pub compressed: bool,
    /// Unix ms of the first / last line (when the file was sampled).
    #[serde(default)]
    pub first: Option<i64>,
    #[serde(default)]
    pub last: Option<i64>,
}

/// One module's catalog file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogCatalog {
    pub format: String,
    #[serde(default)]
    pub fields: Vec<FieldInfo>,
    #[serde(default)]
    pub time_field: Option<String>,
    #[serde(default)]
    pub time_layout: Option<String>,
    #[serde(default)]
    pub files: Vec<FileInfo>,
    /// `full` (jq), `reduced` (no jq), `minimal` (SFTP only), `sql` (table).
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub sampled_lines: u64,
    /// Share of sampled lines the format read (0–100) – low = the format does not fit.
    #[serde(default)]
    pub parsed_percent: u8,
    /// Unix seconds.
    #[serde(default)]
    pub updated: u64,
}

/// A key segment that is a value rather than a name.
pub fn is_data_key(segment: &str) -> bool {
    let hex = segment.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    segment.chars().all(|c| c.is_ascii_digit())
        || (hex && segment.len() >= 16)
        || segment.contains('@')
        || segment.contains(':')
        || segment.parse::<IpAddr>().is_ok()
        || segment.len() > 64
}

/// `users.4711.name` → `users.*.name`; runs of data segments become one `*` (`hits.192.0.2.1` → `hits.*`), and a
/// segment with `@` ends the key (`by_mail.max@example.com` → `by_mail.*` – the address had dots).
pub fn fold_key(name: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for segment in name.split('.') {
        if is_data_key(segment) {
            if out.last() != Some(&"*") {
                out.push("*");
            }
            if segment.contains('@') {
                break;
            }
        } else {
            out.push(segment);
        }
    }
    out.join(".")
}

pub fn kind_of(value: &Value) -> Option<FieldKind> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(_) => FieldKind::Bool,
        Value::Number(_) => FieldKind::Number,
        Value::Array(_) => FieldKind::List,
        Value::Object(_) => FieldKind::Object,
        Value::String(s) if s.parse::<IpAddr>().is_ok() => FieldKind::Ip,
        Value::String(s) if crate::time::detect_layout(s).filter(|l| l.as_str() != "%s").is_some() => FieldKind::Time,
        Value::String(_) => FieldKind::Text,
    })
}

/// Fields of sample lines: name (folded), the most frequent kind, share of parsed lines. Returns the fields and the
/// share of lines the parser read.
pub fn sample_fields(parser: &LineParser, lines: &[&str]) -> (Vec<FieldInfo>, u8) {
    let mut seen: BTreeMap<String, (u64, BTreeMap<FieldKind, u64>)> = BTreeMap::new();
    let (mut parsed, mut total) = (0u64, 0u64);
    for line in lines.iter().filter(|l| !l.is_empty()) {
        total += 1;
        let Parsed::Record(r) = parser.parse(line) else {
            continue;
        };
        parsed += 1;
        let mut keys: BTreeMap<String, FieldKind> = BTreeMap::new();
        for (k, v) in &r.fields {
            if let Some(kind) = kind_of(v) {
                keys.insert(fold_key(k), kind);
            } else {
                keys.entry(fold_key(k)).or_insert(FieldKind::Text);
            }
        }
        for (k, kind) in keys {
            if seen.len() >= MAX_FIELDS && !seen.contains_key(&k) {
                continue;
            }
            let e = seen.entry(k).or_default();
            e.0 += 1;
            *e.1.entry(kind).or_default() += 1;
        }
    }
    let fields = seen
        .into_iter()
        .map(|(name, (n, kinds))| FieldInfo {
            name,
            kind: kinds
                .into_iter()
                .max_by_key(|(_, c)| *c)
                .map_or(FieldKind::Text, |(k, _)| k),
            percent: percent(n, parsed),
        })
        .collect();
    (fields, percent(parsed, total))
}

fn percent(part: u64, whole: u64) -> u8 {
    if whole == 0 {
        return 0;
    }
    u8::try_from((part * 100 + whole / 2) / whole).unwrap_or(100)
}

/// The catalog of a file module from a sample (files and mode are filled by the runner).
pub fn of_sample(parser: &LineParser, lines: &[&str]) -> LogCatalog {
    let (fields, parsed_percent) = sample_fields(parser, lines);
    LogCatalog {
        format: match parser.shape {
            Shape::Json => "json",
            Shape::Logfmt => "logfmt",
            Shape::Csv { .. } => "csv",
            Shape::Pattern(_) => "pattern",
            Shape::Text => "text",
        }
        .to_owned(),
        fields,
        time_field: parser.time_field.clone(),
        time_layout: parser.time_layout.as_ref().map(|l| l.as_str().to_owned()),
        sampled_lines: lines.len() as u64,
        parsed_percent,
        ..LogCatalog::default()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use molecp_core::log_format::{CsvDelimiter, LogFormat};

    #[test]
    fn folds_and_samples() {
        assert_eq!(fold_key("users.4711.name"), "users.*.name");
        assert_eq!(fold_key("hits.192.0.2.1"), "hits.*");
        assert_eq!(fold_key("by_mail.max@example.com"), "by_mail.*");
        assert_eq!(fold_key("http.status"), "http.status");
        let p = LineParser::new(LogFormat::Json, None, &[], CsvDelimiter::Comma, None, None).unwrap();
        let lines = [
            r#"{"ts":"2026-12-12T08:00:00Z","ip":"192.0.2.1","n":1,"users":{"17":{"name":"a"}}}"#,
            r#"{"ts":"2026-12-12T08:00:01Z","ip":"192.0.2.2","users":{"18":{"name":"b"}}}"#,
            "broken",
        ];
        let (fields, parsed) = sample_fields(&p, &lines);
        assert_eq!(parsed, 67);
        let names: Vec<_> = fields.iter().map(|f| (f.name.as_str(), f.kind, f.percent)).collect();
        assert_eq!(
            names,
            vec![
                ("ip", FieldKind::Ip, 100),
                ("n", FieldKind::Number, 50),
                ("ts", FieldKind::Time, 100),
                ("users.*.name", FieldKind::Text, 100)
            ]
        );
        assert!(!serde_json::to_string(&fields).unwrap().contains("192.0.2"));
    }
}
