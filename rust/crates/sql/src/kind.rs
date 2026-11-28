//! Rough kind of a column for syntax colors (`ColumnKind`): from the declared type
//! (table data, structure) or guessed from the values (free queries, where the clients print no types).

use std::collections::HashMap;

use molecp_core::text::trim_blank;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColumnKind {
    Integer,
    Decimal,
    Text,
    Date,
    Json,
    Binary,
    Enumeration,
    Bool,
    Other,
}

impl ColumnKind {
    pub const ALL: [Self; 9] = [
        Self::Integer,
        Self::Decimal,
        Self::Text,
        Self::Date,
        Self::Json,
        Self::Binary,
        Self::Enumeration,
        Self::Bool,
        Self::Other,
    ];

    /// Stable name of the kind (frontend, stored data).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Integer => "integer",
            Self::Decimal => "decimal",
            Self::Text => "text",
            Self::Date => "date",
            Self::Json => "json",
            Self::Binary => "binary",
            Self::Enumeration => "enumeration",
            Self::Bool => "bool",
            Self::Other => "other",
        }
    }

    /// MySQL `COLUMN_TYPE` / PostgreSQL `format_type` text, e.g. "int(10) unsigned", "character varying(255)".
    pub fn of_type(ty: &str) -> Option<Self> {
        let lower = ty.to_lowercase();
        let t = trim_blank(&lower);
        if t.is_empty() {
            return None;
        }
        if t.ends_with("[]") {
            return Some(Self::Other);
        }
        if t.starts_with("tinyint(1)") || t.starts_with("bool") {
            return Some(Self::Bool);
        }
        if ["date", "time", "timestamp", "interval", "year"]
            .iter()
            .any(|p| t.starts_with(p))
        {
            return Some(Self::Date);
        }
        let integers = [
            "tinyint",
            "smallint",
            "mediumint",
            "bigint",
            "int",
            "integer",
            "serial",
            "bigserial",
            "smallserial",
            "bit",
            "oid",
        ];
        if integers
            .iter()
            .any(|p| t == *p || t.starts_with(&format!("{p}(")) || t.starts_with(&format!("{p} ")))
        {
            return Some(Self::Integer);
        }
        if ["decimal", "numeric", "float", "double", "real", "money"]
            .iter()
            .any(|p| t.starts_with(p))
        {
            return Some(Self::Decimal);
        }
        if t.starts_with("json") {
            return Some(Self::Json);
        }
        if t.contains("blob") || t.contains("binary") || t == "bytea" {
            return Some(Self::Binary);
        }
        if t.starts_with("enum") || t.starts_with("set(") {
            return Some(Self::Enumeration);
        }
        if t.contains("char") || t.contains("text") || ["uuid", "name", "citext", "inet"].contains(&t) {
            return Some(Self::Text);
        }
        Some(Self::Other)
    }

    /// Kind per column: declared type if known, else guessed from the values.
    pub fn kinds(columns: &[String], rows: &[Vec<Option<String>>], types: &HashMap<String, String>) -> Vec<Self> {
        columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                Self::of_type(types.get(column).map_or("", String::as_str))
                    .unwrap_or_else(|| Self::infer(rows.iter().map(|r| r.get(index).cloned().flatten())))
            })
            .collect()
    }

    /// Guess from up to 200 values (NULLs ignored): all integers, all decimals, all dates, all JSON, else text.
    pub fn infer<I: IntoIterator<Item = Option<String>>>(values: I) -> Self {
        let sample: Vec<String> = values.into_iter().flatten().take(200).collect();
        if sample.is_empty() {
            return Self::Text;
        }
        let all = |f: fn(&str) -> bool| sample.iter().all(|s| f(s));
        if all(is_integer) {
            return Self::Integer;
        }
        if all(is_decimal) {
            return Self::Decimal;
        }
        if all(is_date) {
            return Self::Date;
        }
        if all(|s| (s.starts_with('{') && s.ends_with('}')) || (s.starts_with('[') && s.ends_with(']'))) {
            return Self::Json;
        }
        Self::Text
    }
}

/// `^-?[0-9]+$`
fn is_integer(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `^-?[0-9]*\.?[0-9]+([eE][-+]?[0-9]+)?$`
fn is_decimal(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    let (mantissa, exponent) = match s.find(['e', 'E']) {
        Some(pos) => (&s[..pos], Some(&s[pos + 1..])),
        None => (s, None),
    };
    let digits = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = match mantissa.split_once('.') {
        Some((int, frac)) => digits(int) && !frac.is_empty() && digits(frac),
        None => !mantissa.is_empty() && digits(mantissa),
    };
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['-', '+']).unwrap_or(e);
        !e.is_empty() && digits(e)
    });
    mantissa_ok && exponent_ok
}

/// `^[0-9]{4}-[0-9]{2}-[0-9]{2}([ T][0-9]{2}:[0-9]{2}(:[0-9]{2}(\.[0-9]+)?)?([+-][0-9:]+|Z)?)?$`
/// `|^[0-9]{2}:[0-9]{2}:[0-9]{2}(\.[0-9]+)?$`
fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    let digits =
        |from: usize, count: usize| b.len() >= from + count && b[from..from + count].iter().all(u8::is_ascii_digit);
    // optional "(\.[0-9]+)?" at i → new position, None = a dot without digits (no match)
    let fraction = |i: usize| -> Option<usize> {
        if b.get(i) != Some(&b'.') {
            return Some(i);
        }
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        (j > i + 1).then_some(j)
    };
    // time of day alone
    if b.len() >= 8
        && digits(0, 2)
        && b[2] == b':'
        && digits(3, 2)
        && b[5] == b':'
        && digits(6, 2)
        && fraction(8) == Some(b.len())
    {
        return true;
    }
    if !(digits(0, 4) && b.get(4) == Some(&b'-') && digits(5, 2) && b.get(7) == Some(&b'-') && digits(8, 2)) {
        return false;
    }
    let mut i = 10;
    if i == b.len() {
        return true;
    }
    if !(matches!(b[i], b' ' | b'T') && digits(i + 1, 2) && b.get(i + 3) == Some(&b':') && digits(i + 4, 2)) {
        return false;
    }
    i += 6;
    if b.get(i) == Some(&b':') && digits(i + 1, 2) {
        i += 3;
        let Some(next) = fraction(i) else { return false };
        i = next;
    }
    match b.get(i) {
        None => true,
        Some(b'Z') => i + 1 == b.len(),
        Some(b'+' | b'-') => i + 1 < b.len() && b[i + 1..].iter().all(|c| c.is_ascii_digit() || *c == b':'),
        Some(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_decimals() {
        for ok in [
            "2026-11-20",
            "2026-11-20 10:00",
            "2026-11-20T10:00:00.123+01:00",
            "2026-11-20 10:00:00Z",
            "10:00:00.5",
        ] {
            assert!(is_date(ok), "{ok}");
        }
        for bad in [
            "2026-11-2",
            "2026-11-20 10:00:5",
            "2026-11-20 10:00:00.",
            "10:00",
            "2026-11-20 10:00+",
        ] {
            assert!(!is_date(bad), "{bad}");
        }
        assert!(is_decimal(".5") && is_decimal("1.5e3") && !is_decimal("1.") && !is_decimal("e3"));
    }
}
