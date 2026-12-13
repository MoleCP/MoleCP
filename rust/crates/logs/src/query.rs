//! Conditions of a log search (ADR 0062): what an assistant or the Data tab asks for, checked once here. The same
//! comparison rules run in the jq program on the server (`jq::PROGRAM`) and locally ([`Condition::matches`]).
//! Field names pass [`is_field_name`]; values stay data – they reach the server only inside the `$p` JSON argument
//! (jq) or as quoted `grep -F` words ([`prefilter`]).

use std::net::Ipv4Addr;

use molecp_core::log_format::is_field_name;
use serde_json::{Value, json};

use crate::parse::{Record, text_of};

/// Most conditions of one request.
pub const MAX_CONDITIONS: usize = 20;
/// Most values of an `in` condition.
pub const MAX_IN: usize = 50;
/// Longest compared value.
pub const MAX_VALUE: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    /// Case-insensitive (ASCII) substring.
    Contains,
    NotContains,
    /// Case-sensitive start.
    Prefix,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    /// IPv4 range `a.b.c.d/n`.
    Cidr,
}

impl Op {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "=" | "==" | "eq" | "is" => Self::Eq,
            "!=" | "<>" | "ne" | "is not" => Self::Ne,
            "contains" | "~" => Self::Contains,
            "not contains" | "!~" => Self::NotContains,
            "starts with" | "prefix" => Self::Prefix,
            "<" | "lt" => Self::Lt,
            "<=" | "le" => Self::Le,
            ">" | "gt" => Self::Gt,
            ">=" | "ge" => Self::Ge,
            "in" => Self::In,
            "cidr" | "in range" => Self::Cidr,
            _ => return None,
        })
    }

    /// The name the jq program switches on.
    pub fn code(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::Ne => "ne",
            Self::Contains => "contains",
            Self::NotContains => "notcontains",
            Self::Prefix => "prefix",
            Self::Lt => "lt",
            Self::Le => "le",
            Self::Gt => "gt",
            Self::Ge => "ge",
            Self::In => "in",
            Self::Cidr => "cidr",
        }
    }
}

/// One condition: a field, an operator, a value (a list for `in`, a range for `cidr`).
#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    pub field: String,
    pub op: Op,
    value: Value,
    range: Option<(u32, u32)>,
}

fn scalar(value: &Value) -> Result<Value, String> {
    match value {
        Value::String(s) if s.chars().count() > MAX_VALUE => Err(format!("a value is longer than {MAX_VALUE}")),
        Value::String(_) | Value::Number(_) | Value::Bool(_) | Value::Null => Ok(value.clone()),
        _ => Err("a value must be text or a number".into()),
    }
}

/// `a.b.c.d/n` → the first and last address.
pub fn ipv4_range(text: &str) -> Option<(u32, u32)> {
    let (ip, bits) = text.trim().split_once('/').unwrap_or((text.trim(), "32"));
    let ip: Ipv4Addr = ip.parse().ok()?;
    let bits: u32 = bits.parse().ok().filter(|b| *b <= 32)?;
    let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
    let lo = u32::from(ip) & mask;
    Some((lo, lo | !mask))
}

impl Condition {
    pub fn new(field: &str, op: Op, value: &Value) -> Result<Self, String> {
        if !is_field_name(field) {
            return Err(format!("“{field}” is no field name"));
        }
        let (value, range) = match op {
            Op::In => {
                let list = value.as_array().ok_or("“in” needs a list of values")?;
                if list.is_empty() || list.len() > MAX_IN {
                    return Err(format!("“in” needs 1–{MAX_IN} values"));
                }
                (Value::Array(list.iter().map(scalar).collect::<Result<_, _>>()?), None)
            }
            Op::Cidr => {
                let text = value.as_str().unwrap_or_default();
                let range = ipv4_range(text).ok_or("“cidr” needs an IPv4 range like 192.0.2.0/24")?;
                (Value::String(text.to_owned()), Some(range))
            }
            _ => (scalar(value)?, None),
        };
        Ok(Self {
            field: field.to_owned(),
            op,
            value,
            range,
        })
    }

    /// `{"field": …, "op": …, "value": …}` from a tool call.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let field = value
            .get("field")
            .and_then(Value::as_str)
            .ok_or("a condition needs “field”")?;
        let op_text = value.get("op").and_then(Value::as_str).unwrap_or("=");
        let op = Op::parse(op_text).ok_or_else(|| format!("unknown operator “{op_text}”"))?;
        Self::new(field, op, value.get("value").unwrap_or(&Value::Null))
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    /// The condition as the jq program reads it.
    pub fn to_jq(&self) -> Value {
        let mut v = json!({"f": self.field, "op": self.op.code(), "v": self.value});
        if let Some((lo, hi)) = self.range {
            v["lo"] = json!(lo);
            v["hi"] = json!(hi);
        }
        v
    }

    pub fn matches(&self, record: &Record) -> bool {
        let field = record.fields.get(&self.field).unwrap_or(&Value::Null);
        match self.op {
            Op::Eq => equal(field, &self.value),
            Op::Ne => !equal(field, &self.value),
            Op::Contains => contains(field, &self.value),
            Op::NotContains => !contains(field, &self.value),
            Op::Prefix => text_of(field).starts_with(&text_of(&self.value)),
            Op::Lt => order(field, &self.value).is_some_and(std::cmp::Ordering::is_lt),
            Op::Le => order(field, &self.value).is_some_and(std::cmp::Ordering::is_le),
            Op::Gt => order(field, &self.value).is_some_and(std::cmp::Ordering::is_gt),
            Op::Ge => order(field, &self.value).is_some_and(std::cmp::Ordering::is_ge),
            Op::In => self.value.as_array().is_some_and(|l| l.iter().any(|v| equal(field, v))),
            Op::Cidr => match (self.range, field.as_str().and_then(|s| s.parse::<Ipv4Addr>().ok())) {
                (Some((lo, hi)), Some(ip)) => (lo..=hi).contains(&u32::from(ip)),
                _ => false,
            },
        }
    }
}

/// Exact like jq's `==` on numbers.
#[allow(clippy::float_cmp)]
fn equal(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) if a.is_number() && b.is_number() => x == y,
        _ => text_of(a) == text_of(b),
    }
}

fn contains(a: &Value, b: &Value) -> bool {
    text_of(a)
        .to_ascii_lowercase()
        .contains(&text_of(b).to_ascii_lowercase())
}

/// Numbers by value, two strings by text; anything else does not compare.
fn order(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64()?.partial_cmp(&y.as_f64()?),
        (Value::String(x), Value::String(y)) => Some(x.cmp(y)),
        _ => None,
    }
}

/// What a search asks for: conditions (all must hold), a time window, a case-insensitive text in the raw line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    pub conditions: Vec<Condition>,
    /// Unix ms, inclusive.
    pub from: Option<i64>,
    /// Unix ms, exclusive.
    pub to: Option<i64>,
    /// Lower case.
    text: Option<String>,
}

impl Query {
    pub fn new(
        conditions: Vec<Condition>,
        from: Option<i64>,
        to: Option<i64>,
        text: Option<&str>,
    ) -> Result<Self, String> {
        if conditions.len() > MAX_CONDITIONS {
            return Err(format!("at most {MAX_CONDITIONS} conditions"));
        }
        let text = text.map(str::trim).filter(|t| !t.is_empty());
        if text.is_some_and(|t| t.chars().count() > MAX_VALUE) {
            return Err(format!("the search text is longer than {MAX_VALUE}"));
        }
        Ok(Self {
            conditions,
            from,
            to,
            text: text.map(str::to_ascii_lowercase),
        })
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    pub fn has_window(&self) -> bool {
        self.from.is_some() || self.to.is_some()
    }

    pub fn matches_line(&self, line: &str) -> bool {
        self.text
            .as_ref()
            .is_none_or(|t| line.to_ascii_lowercase().contains(t.as_str()))
    }

    /// Conditions and window (the line text is checked before parsing).
    pub fn matches(&self, record: &Record) -> bool {
        if self.has_window() {
            let Some(t) = record.time else { return false };
            if self.from.is_some_and(|f| t < f) || self.to.is_some_and(|e| t >= e) {
                return false;
            }
        }
        self.conditions.iter().all(|c| c.matches(record))
    }
}

/// Characters a log writer never escapes – a word made of them appears in the raw line as it is.
fn is_safe(c: char) -> bool {
    c.is_ascii_alphanumeric() || " _.:-@,;=+".contains(c)
}

/// The longest piece of `text` made of safe characters, at least 3 long.
fn safe_piece(text: &str) -> Option<String> {
    text.split(|c: char| !is_safe(c))
        .filter(|p| p.len() >= 3)
        .max_by_key(|p| p.len())
        .map(str::to_owned)
}

/// One `grep -F` step: the line must contain one of the words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrepStep {
    pub words: Vec<String>,
    pub ignore_case: bool,
}

/// Most `grep` steps of a prefilter.
pub const MAX_GREP_STEPS: usize = 4;

/// The `grep -F` prefilter of the reduced mode (no jq on the server): only words every matching line must contain –
/// the exact check runs locally on what passes. Each condition that can only hold when its value appears in the line
/// (`=`, `contains`, `starts with`, `in`, and the line text) gives one step; values that a writer may escape are cut
/// to their longest safe piece, shorter than 3 characters gives no step.
pub fn prefilter(query: &Query) -> Vec<GrepStep> {
    let mut steps = Vec::new();
    if let Some(t) = query.text.as_deref().and_then(safe_piece) {
        steps.push(GrepStep {
            words: vec![t],
            ignore_case: true,
        });
    }
    for c in &query.conditions {
        let values: Vec<&Value> = match c.op {
            Op::Eq | Op::Contains | Op::Prefix => vec![&c.value],
            Op::In => c.value.as_array().map(|l| l.iter().collect()).unwrap_or_default(),
            _ => continue,
        };
        let words: Option<Vec<String>> = values
            .iter()
            .map(|v| match v {
                Value::Null => None,
                v => safe_piece(&text_of(v)),
            })
            .collect();
        if let Some(words) = words.filter(|w| !w.is_empty()) {
            steps.push(GrepStep {
                words,
                ignore_case: c.op == Op::Contains,
            });
        }
    }
    steps.truncate(MAX_GREP_STEPS);
    steps
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::needless_pass_by_value)]
mod tests {
    use super::*;
    use serde_json::Map;

    fn rec(v: Value) -> Record {
        Record {
            fields: v.as_object().cloned().unwrap_or_else(Map::new),
            time: Some(1000),
        }
    }

    #[test]
    fn conditions() {
        let r = rec(json!({"status": 404, "ip": "192.0.2.77", "path": "/Admin/login", "ms": 12.5}));
        let c = |f: &str, op: &str, v: Value| Condition::from_json(&json!({"field": f, "op": op, "value": v})).unwrap();
        assert!(c("status", "=", json!(404)).matches(&r));
        assert!(c("status", "=", json!("404")).matches(&r));
        assert!(c("path", "contains", json!("admin")).matches(&r));
        assert!(!c("path", "starts with", json!("/admin")).matches(&r));
        assert!(c("ms", ">", json!(10)).matches(&r));
        assert!(c("status", "in", json!([403, 404])).matches(&r));
        assert!(c("ip", "cidr", json!("192.0.2.0/25")).matches(&r));
        assert!(!c("ip", "cidr", json!("192.0.2.0/26")).matches(&r));
        assert!(c("missing", "!=", json!("x")).matches(&r));
        assert!(Condition::from_json(&json!({"field": "a;b", "value": 1})).is_err());
        assert!(Condition::from_json(&json!({"field": "a", "op": "cidr", "value": "2001:db8::/32"})).is_err());
        assert!(Condition::from_json(&json!({"field": "a", "value": {"x": 1}})).is_err());
    }

    #[test]
    fn prefilters() {
        let q = Query::new(
            vec![
                Condition::new("status", Op::Eq, &json!(404)).unwrap(),
                Condition::new("ua", Op::Contains, &json!("Bot\"x")).unwrap(),
                Condition::new("m", Op::In, &json!(["POST", "PUT"])).unwrap(),
                Condition::new("bytes", Op::Gt, &json!(5)).unwrap(),
            ],
            None,
            None,
            None,
        )
        .unwrap();
        let steps = prefilter(&q);
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].words, vec!["404"]);
        assert_eq!(
            (steps[1].words.clone(), steps[1].ignore_case),
            (vec!["Bot".to_owned()], true)
        );
        assert_eq!(steps[2].words, vec!["POST", "PUT"]);
    }
}
