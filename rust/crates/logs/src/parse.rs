//! Log lines → records (ADR 0062). A record is a flat JSON object (nested JSON keys joined with `.`) plus the line's
//! time. The rules here exist a second time as jq functions (`jq::PROGRAM`) for the server; `tests/jq.rs` runs both on
//! the same lines – change them together.
//!
//! Value typing (logfmt, csv, pattern `{field}`): `-` is "none" (null), a plain decimal number (optional `-`, at most
//! one `.`, ≤ 15 characters, no leading zero) is a number, everything else a string. Quoted pattern fields stay
//! strings; a quoted `"-"` or a bare `-` there is the empty string (servers write it for "none").

use molecp_core::log_format::{CsvDelimiter, FieldKind, LogFormat, LogPattern, Piece, TimeLayout, is_field_name};
use serde_json::{Map, Number, Value};

use crate::time;

/// Longest string value kept in a row (longer ones end in `…`); the jq program uses the same cap.
pub const MAX_VALUE_CHARS: usize = 2000;

/// One parsed line.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub fields: Map<String, Value>,
    /// Unix milliseconds (UTC) of the line, when the format has a time and it could be read.
    pub time: Option<i64>,
}

/// What a line was.
#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    Record(Record),
    /// The csv header line (skipped).
    Header,
    Unparsed,
}

/// The line format with everything the evaluation needs resolved (csv columns, time field and layout).
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Json,
    Logfmt,
    Csv {
        delimiter: char,
        columns: Vec<String>,
    },
    Pattern(LogPattern),
    /// Every line is a record `{line}`; a time at the line start in `time_layout` is its time.
    Text,
}

/// How a line is read.
#[derive(Debug, Clone, PartialEq)]
pub struct LineParser {
    pub shape: Shape,
    /// The field holding the time (not for text).
    pub time_field: Option<String>,
    /// Layout of string times (numbers are always Unix time); text: the layout at the line start.
    pub time_layout: Option<TimeLayout>,
    /// A csv header line: lines equal to it are skipped (rotated files repeat it).
    pub header: Option<String>,
}

impl LineParser {
    /// The parser of a module. `columns` empty for csv = the header line is needed: pass it as `header`
    /// ([`csv_columns`] makes the names). The time layout is resolved later from a sample ([`Self::resolve_time`])
    /// unless the pattern names it.
    pub fn new(
        format: LogFormat,
        pattern: Option<&LogPattern>,
        columns: &[String],
        delimiter: CsvDelimiter,
        time_field: Option<&str>,
        header: Option<&str>,
    ) -> Result<Self, String> {
        let shape = match format {
            LogFormat::Json => Shape::Json,
            LogFormat::Logfmt => Shape::Logfmt,
            LogFormat::Text => Shape::Text,
            LogFormat::Csv => {
                let columns = if columns.is_empty() {
                    match header {
                        Some(h) => csv_columns(h, delimiter.char()),
                        None => return Err("the csv log has no columns and no header line".into()),
                    }
                } else {
                    columns.to_vec()
                };
                Shape::Csv {
                    delimiter: delimiter.char(),
                    columns,
                }
            }
            LogFormat::Pattern => Shape::Pattern(pattern.ok_or("the pattern log has no pattern")?.clone()),
            LogFormat::Table => return Err("a table log is read with SQL".into()),
        };
        let (time_field, time_layout) = match (&shape, time_field) {
            (_, Some(f)) => {
                let layout = match &shape {
                    Shape::Pattern(p) => p.time_field().filter(|(n, _)| *n == f).map(|(_, l)| l.clone()),
                    _ => None,
                };
                (Some(f.to_owned()), layout)
            }
            (Shape::Pattern(p), None) => match p.time_field() {
                Some((n, l)) => (Some(n.to_owned()), Some(l.clone())),
                None => (None, None),
            },
            _ => (None, None),
        };
        Ok(Self {
            header: match shape {
                Shape::Csv { .. } if columns.is_empty() => header.map(str::to_owned),
                _ => None,
            },
            shape,
            time_field,
            time_layout,
        })
    }

    /// Picks the time field (when none is set) and the layout of string times from sample lines: the first of
    /// [`time::TIME_FIELDS`] that holds a time, the first auto layout that reads it.
    pub fn resolve_time(&mut self, sample: &[&str]) {
        if self.time_layout.is_some() {
            return;
        }
        if self.shape == Shape::Text {
            self.time_layout = sample.iter().find_map(|line| {
                time::AUTO_LAYOUTS
                    .iter()
                    .filter_map(|l| TimeLayout::parse(l).ok())
                    .filter(|l| l.as_str() != "%s")
                    .find(|l| time::parse_prefix(line, l).is_some())
            });
            return;
        }
        let records: Vec<Record> = sample
            .iter()
            .filter_map(|l| match self.parse(l) {
                Parsed::Record(r) => Some(r),
                _ => None,
            })
            .collect();
        let candidates: Vec<String> = match &self.time_field {
            Some(f) => vec![f.clone()],
            None => time::TIME_FIELDS.iter().map(|f| (*f).to_owned()).collect(),
        };
        for field in candidates {
            for record in &records {
                match record.fields.get(&field) {
                    Some(Value::Number(n)) if n.as_f64().and_then(time::epoch_ms).is_some() => {
                        self.time_field = Some(field);
                        return;
                    }
                    Some(Value::String(s)) => {
                        if let Some(layout) = time::detect_layout(s) {
                            self.time_field = Some(field);
                            self.time_layout = Some(layout);
                            return;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn parse(&self, line: &str) -> Parsed {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if self.header.as_deref() == Some(line) {
            return Parsed::Header;
        }
        let fields = match &self.shape {
            Shape::Json => json(line),
            Shape::Logfmt => logfmt(line),
            Shape::Csv { delimiter, columns } => csv_values(line, *delimiter).map(|values| {
                columns
                    .iter()
                    .zip(values)
                    .map(|(c, v)| (c.clone(), typed(&v)))
                    .collect()
            }),
            Shape::Pattern(p) => pattern(p, line),
            Shape::Text => {
                let time = self
                    .time_layout
                    .as_ref()
                    .and_then(|l| time::parse_prefix(line, l))
                    .map(|(t, _)| t);
                let mut fields = Map::new();
                fields.insert("line".into(), Value::String(line.to_owned()));
                return Parsed::Record(Record { fields, time });
            }
        };
        match fields {
            Some(fields) => {
                let time = self
                    .time_field
                    .as_ref()
                    .and_then(|f| fields.get(f))
                    .and_then(|v| match v {
                        Value::Number(n) => n.as_f64().and_then(time::epoch_ms),
                        Value::String(s) => self.time_layout.as_ref().and_then(|l| time::parse(s, l)),
                        _ => None,
                    });
                Parsed::Record(Record { fields, time })
            }
            None => Parsed::Unparsed,
        }
    }
}

/// Column names from a csv header line: names that are no field names become `column<n>`.
pub fn csv_columns(header: &str, delimiter: char) -> Vec<String> {
    csv_values(header.strip_suffix('\r').unwrap_or(header), delimiter)
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let name = name.trim().to_owned();
            if is_field_name(&name) {
                name
            } else {
                format!("column{}", i + 1)
            }
        })
        .collect()
}

/// `-` → null, a plain number → number, else the string.
pub fn typed(text: &str) -> Value {
    if text == "-" {
        return Value::Null;
    }
    if is_number(text) {
        if !text.contains('.')
            && let Ok(n) = text.parse::<i64>()
        {
            return Value::Number(n.into());
        }
        if let Some(n) = text.parse::<f64>().ok().and_then(Number::from_f64) {
            return Value::Number(n);
        }
    }
    Value::String(text.to_owned())
}

fn is_number(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let b = digits.as_bytes();
    !b.is_empty()
        && text.len() <= 15
        && b.iter().all(|c| c.is_ascii_digit() || *c == b'.')
        && digits.matches('.').count() <= 1
        && b[0] != b'.'
        && b[b.len() - 1] != b'.'
        && (b[0] != b'0' || b.len() == 1 || b[1] == b'.')
}

/// Nested objects → dotted keys; arrays and empty objects stay values.
pub fn flatten(value: Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, value) in value {
        match value {
            Value::Object(inner) if !inner.is_empty() => {
                for (k, v) in flatten(inner) {
                    out.insert(format!("{key}.{k}"), v);
                }
            }
            other => {
                out.insert(key, other);
            }
        }
    }
    out
}

fn json(line: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(line) {
        Ok(Value::Object(o)) => Some(flatten(o)),
        _ => None,
    }
}

/// `key=value key="quoted \" value" flag` – at least one `=`; an unterminated quote is no record.
fn logfmt(line: &str) -> Option<Map<String, Value>> {
    #[derive(PartialEq)]
    enum S {
        Between,
        Key,
        ValueStart,
        Quoted,
        Bare,
    }
    let mut out = Map::new();
    let (mut key, mut value) = (String::new(), String::new());
    let (mut state, mut escaped, mut pairs) = (S::Between, false, 0usize);
    for ch in line.chars() {
        let space = ch == ' ' || ch == '\t';
        match state {
            S::Between => {
                if !space {
                    key = ch.to_string();
                    state = S::Key;
                }
            }
            S::Key => {
                if ch == '=' {
                    value.clear();
                    state = S::ValueStart;
                    pairs += 1;
                } else if space {
                    out.insert(std::mem::take(&mut key), Value::Bool(true));
                    state = S::Between;
                } else {
                    key.push(ch);
                }
            }
            S::ValueStart => {
                if ch == '"' {
                    state = S::Quoted;
                } else if space {
                    out.insert(std::mem::take(&mut key), Value::String(String::new()));
                    state = S::Between;
                } else {
                    value.push(ch);
                    state = S::Bare;
                }
            }
            S::Quoted => {
                if escaped {
                    value.push(match ch {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    out.insert(std::mem::take(&mut key), Value::String(std::mem::take(&mut value)));
                    state = S::Between;
                } else {
                    value.push(ch);
                }
            }
            S::Bare => {
                if space {
                    out.insert(std::mem::take(&mut key), typed(&value));
                    state = S::Between;
                } else {
                    value.push(ch);
                }
            }
        }
    }
    match state {
        S::Quoted => return None,
        S::Key => {
            out.insert(key, Value::Bool(true));
        }
        S::ValueStart => {
            out.insert(key, Value::String(String::new()));
        }
        S::Bare => {
            out.insert(key, typed(&value));
        }
        S::Between => {}
    }
    (pairs > 0).then_some(out)
}

/// One csv line (RFC 4180 without line breaks in values): `"` quotes a value, `""` inside is one quote.
pub fn csv_values(line: &str, delimiter: char) -> Option<Vec<String>> {
    let mut values = Vec::new();
    let mut value = String::new();
    let (mut quoted, mut after_quote) = (false, false);
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    value.push('"');
                } else {
                    quoted = false;
                    after_quote = true;
                }
            } else {
                value.push(ch);
            }
        } else if ch == delimiter {
            values.push(std::mem::take(&mut value));
            after_quote = false;
        } else if ch == '"' && value.is_empty() && !after_quote {
            quoted = true;
        } else {
            value.push(ch);
        }
    }
    if quoted {
        return None;
    }
    values.push(value);
    Some(values)
}

fn pattern(p: &LogPattern, line: &str) -> Option<Map<String, Value>> {
    let pieces = p.pieces();
    let mut out = Map::new();
    let mut rest = line;
    for (k, piece) in pieces.iter().enumerate() {
        match piece {
            Piece::Lit(lit) => rest = rest.strip_prefix(lit.as_str())?,
            Piece::Field { name, kind } => {
                if *kind == FieldKind::Quoted {
                    if let Some(after) = rest.strip_prefix('"') {
                        let (value, used) = quoted(after)?;
                        let value = if value == "-" { String::new() } else { value };
                        out.insert(name.clone(), Value::String(value));
                        rest = &after[used..];
                    } else {
                        rest = rest.strip_prefix('-')?;
                        out.insert(name.clone(), Value::String(String::new()));
                    }
                    continue;
                }
                let end = match pieces.get(k + 1) {
                    Some(Piece::Lit(next)) => rest.find(next.as_str())?,
                    _ => rest.len(),
                };
                let text = &rest[..end];
                out.insert(
                    name.clone(),
                    match kind {
                        FieldKind::Time(_) => Value::String(text.to_owned()),
                        _ => typed(text),
                    },
                );
                rest = &rest[end..];
            }
        }
    }
    rest.is_empty().then_some(out)
}

/// A quoted value after its opening `"`: `\"` and `\\` (any `\x` keeps `x`); returns the value and the bytes up to
/// and including the closing quote.
fn quoted(text: &str) -> Option<(String, usize)> {
    let mut value = String::new();
    let mut escaped = false;
    for (i, ch) in text.char_indices() {
        if escaped {
            value.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some((value, i + 1));
        } else {
            value.push(ch);
        }
    }
    None
}

/// A value as compared text: strings as they are, null as "", whole floats without `.0` (like jq), others as JSON.
pub fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => i.to_string(),
            #[allow(clippy::cast_possible_truncation)]
            (None, Some(f)) if f.fract() == 0.0 && f.abs() < 1e15 => (f as i64).to_string(),
            _ => n.to_string(),
        },
        other => other.to_string(),
    }
}

/// A row value capped at [`MAX_VALUE_CHARS`].
pub fn capped(value: &Value) -> Value {
    match value {
        Value::String(s) if s.chars().count() > MAX_VALUE_CHARS => {
            Value::String(s.chars().take(MAX_VALUE_CHARS).chain(['…']).collect())
        }
        other => other.clone(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::many_single_char_names)]
mod tests {
    use super::*;
    use serde_json::json;

    const COMBINED: &str = r#"{remote_addr} - {remote_user} [{time_local:%d/%b/%Y:%H:%M:%S %z}] "{request}" {status} {body_bytes_sent} {http_referer:quoted} {http_user_agent:quoted}"#;

    fn record(p: &LineParser, line: &str) -> Record {
        match p.parse(line) {
            Parsed::Record(r) => r,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn formats() {
        let pat = LogPattern::parse(COMBINED).unwrap();
        let p = LineParser::new(LogFormat::Pattern, Some(&pat), &[], CsvDelimiter::Comma, None, None).unwrap();
        let r = record(
            &p,
            r#"192.0.2.7 - - [12/Dec/2026:21:14:05 +0100] "GET /a?b HTTP/1.1" 404 153 "-" "curl/8.5 \"x\"""#,
        );
        assert_eq!(r.fields["status"], json!(404));
        assert_eq!(r.fields["remote_user"], Value::Null);
        assert_eq!(r.fields["http_referer"], json!(""));
        assert_eq!(r.fields["http_user_agent"], json!("curl/8.5 \"x\""));
        assert_eq!(r.time.map(time::format).unwrap(), "2026-12-12T20:14:05Z");
        assert_eq!(p.parse("garbage"), Parsed::Unparsed);

        let mut j = LineParser::new(LogFormat::Json, None, &[], CsvDelimiter::Comma, None, None).unwrap();
        let line = r#"{"ts":"2026-12-12T20:00:00Z","http":{"status":500,"path":"/x"},"tags":[1]}"#;
        j.resolve_time(&[line]);
        let r = record(&j, line);
        assert_eq!(j.time_field.as_deref(), Some("ts"));
        assert_eq!(r.fields["http.status"], json!(500));
        assert_eq!(r.fields["tags"], json!([1]));
        assert!(r.time.is_some());
        assert_eq!(j.parse("[1,2]"), Parsed::Unparsed);

        let l = LineParser::new(LogFormat::Logfmt, None, &[], CsvDelimiter::Comma, None, None).unwrap();
        let r = record(&l, r#"level=warn msg="disk \"almost\" full" pct=91.5 retry"#);
        assert_eq!(r.fields["msg"], json!("disk \"almost\" full"));
        assert_eq!(r.fields["pct"], json!(91.5));
        assert_eq!(r.fields["retry"], json!(true));
        assert_eq!(l.parse("just words"), Parsed::Unparsed);
        assert_eq!(l.parse(r#"a="open"#), Parsed::Unparsed);

        let c = LineParser::new(
            LogFormat::Csv,
            None,
            &[],
            CsvDelimiter::Comma,
            None,
            Some("user,ip,query"),
        )
        .unwrap();
        assert_eq!(c.parse("user,ip,query"), Parsed::Header);
        let r = record(&c, r#"bob,192.0.2.9,"SELECT 1, ""x""""#);
        assert_eq!(r.fields["query"], json!("SELECT 1, \"x\""));

        let mut t = LineParser::new(LogFormat::Text, None, &[], CsvDelimiter::Comma, None, None).unwrap();
        t.resolve_time(&["2026/12/12 20:14:05 [error] 12#12: boom"]);
        let r = record(&t, "2026/12/12 20:14:05 [error] 12#12: boom");
        assert!(r.time.is_some());
    }

    #[test]
    fn typing() {
        assert_eq!(typed("042"), json!("042"));
        assert_eq!(typed("0.5"), json!(0.5));
        assert_eq!(typed("1e5"), json!("1e5"));
        assert_eq!(typed("12345678901234567"), json!("12345678901234567"));
        assert_eq!(text_of(&json!(2.0)), "2");
    }
}
