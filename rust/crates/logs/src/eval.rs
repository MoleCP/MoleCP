//! One evaluation over a stream of lines (ADR 0062): rows (the newest matches) or groups (count / sum / avg / min /
//! max per key, top N). [`Evaluator`] is the local twin of the jq program (`jq::PROGRAM`) – used for the reduced
//! mode (no jq on the server: lines after a `grep -F` prefilter), the SFTP mode and local files – and both produce the
//! same [`Outcome`] JSON.

use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};

use molecp_core::log_format::is_field_name;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::parse::{LineParser, Parsed, capped};
use crate::query::Query;

/// Most rows one request returns (the Data tab's row limit; AI answers use the much lower `logMaxRows`).
pub const MAX_LIMIT: usize = 50_000;
/// Most groups counted before new keys go to "other" (memory guard on the server).
pub const MAX_GROUPS: usize = 10_000;
/// Most groups returned.
pub const MAX_TOP: usize = 1_000;
/// Most group-by fields.
pub const MAX_GROUP_FIELDS: usize = 4;
/// Unparsed lines kept as examples (format check in the editor preview).
pub const SAMPLES: usize = 2;
/// Length of a kept unparsed example.
pub const SAMPLE_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    Minute,
    Hour,
    Day,
}

impl Bucket {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "minute" => Some(Self::Minute),
            "hour" => Some(Self::Hour),
            "day" => Some(Self::Day),
            _ => None,
        }
    }

    pub fn millis(self) -> i64 {
        match self {
            Self::Minute => 60_000,
            Self::Hour => 3_600_000,
            Self::Day => 86_400_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Metric {
    Count,
    Sum(String),
    Avg(String),
    Min(String),
    Max(String),
}

impl Metric {
    pub fn parse(name: &str, field: Option<&str>) -> Result<Self, String> {
        if name == "count" {
            return Ok(Self::Count);
        }
        let field = field
            .filter(|f| is_field_name(f))
            .ok_or("this metric needs a numeric field")?
            .to_owned();
        Ok(match name {
            "sum" => Self::Sum(field),
            "avg" => Self::Avg(field),
            "min" => Self::Min(field),
            "max" => Self::Max(field),
            other => return Err(format!("unknown metric “{other}” (count, sum, avg, min, max)")),
        })
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Count => "count",
            Self::Sum(_) => "sum",
            Self::Avg(_) => "avg",
            Self::Min(_) => "min",
            Self::Max(_) => "max",
        }
    }

    pub fn field(&self) -> Option<&str> {
        match self {
            Self::Count => None,
            Self::Sum(f) | Self::Avg(f) | Self::Min(f) | Self::Max(f) => Some(f),
        }
    }
}

/// Group order: by value (largest first) or by key (time buckets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Value,
    Key,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Aggregation {
    pub group: Vec<String>,
    pub bucket: Option<Bucket>,
    pub metric: Metric,
    pub top: usize,
    pub max_groups: usize,
    pub order: Order,
}

impl Aggregation {
    pub fn new(group: Vec<String>, bucket: Option<Bucket>, metric: Metric, top: usize) -> Result<Self, String> {
        if group.len() > MAX_GROUP_FIELDS {
            return Err(format!("at most {MAX_GROUP_FIELDS} group-by fields"));
        }
        if let Some(bad) = group.iter().find(|g| !is_field_name(g)) {
            return Err(format!("“{bad}” is no field name"));
        }
        Ok(Self {
            group,
            order: if bucket.is_some() { Order::Key } else { Order::Value },
            bucket,
            metric,
            top: top.clamp(1, MAX_TOP),
            max_groups: MAX_GROUPS,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    /// The newest `limit` matching lines, optionally only these fields.
    Rows {
        limit: usize,
        fields: Option<Vec<String>>,
        /// The newest by the lines' time, not by their place in the stream: a wildcard path reads several logs one
        /// after another (ADR 0062 addendum 2026-12-15). Lines without a time count as the oldest; equal times keep
        /// the stream's order. The jq program does the same (`$p.by_time`).
        by_time: bool,
    },
    Aggregate(Aggregation),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub query: Query,
    pub mode: Mode,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub t: Option<i64>,
    pub r: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub k: Vec<Value>,
    /// Matching lines in the group.
    pub n: u64,
    /// The metric (count = n; null when no line had a number in the metric field).
    pub v: Option<f64>,
}

/// What one evaluation found – the jq program prints exactly this JSON.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub scanned: u64,
    pub parsed: u64,
    pub unparsed: u64,
    pub matched: u64,
    /// Time range of the matching lines.
    pub first: Option<i64>,
    pub last: Option<i64>,
    #[serde(default)]
    pub rows: Vec<Row>,
    #[serde(default)]
    pub groups: Vec<Group>,
    /// Matching lines outside the returned groups.
    #[serde(default)]
    pub other: u64,
    /// The group cap was reached: later keys were counted in `other`.
    #[serde(default)]
    pub capped: bool,
    #[serde(default)]
    pub samples: Vec<String>,
}

#[derive(Debug, Default)]
struct Acc {
    n: u64,
    sum: f64,
    nums: u64,
    min: Option<f64>,
    max: Option<f64>,
}

#[derive(Debug)]
pub struct Evaluator<'a> {
    parser: &'a LineParser,
    request: &'a Request,
    out: Outcome,
    rows: VecDeque<Row>,
    groups: HashMap<String, (Vec<Value>, Acc)>,
    over: u64,
}

impl<'a> Evaluator<'a> {
    pub fn new(parser: &'a LineParser, request: &'a Request) -> Self {
        Self {
            parser,
            request,
            out: Outcome::default(),
            rows: VecDeque::new(),
            groups: HashMap::new(),
            over: 0,
        }
    }

    pub fn feed(&mut self, line: &str) {
        let line = line.strip_suffix('\r').unwrap_or(line);
        self.out.scanned += 1;
        if line.is_empty() || !self.request.query.matches_line(line) {
            return;
        }
        let record = match self.parser.parse(line) {
            Parsed::Header => return,
            Parsed::Unparsed => {
                self.out.unparsed += 1;
                if self.out.samples.len() < SAMPLES {
                    self.out.samples.push(line.chars().take(SAMPLE_CHARS).collect());
                }
                return;
            }
            Parsed::Record(r) => r,
        };
        self.out.parsed += 1;
        if !self.request.query.matches(&record) {
            return;
        }
        self.out.matched += 1;
        if let Some(t) = record.time {
            self.out.first = Some(self.out.first.map_or(t, |f| f.min(t)));
            self.out.last = Some(self.out.last.map_or(t, |l| l.max(t)));
        }
        match &self.request.mode {
            Mode::Rows { limit, fields, by_time } => {
                let r = record
                    .fields
                    .iter()
                    .filter(|(k, _)| fields.as_ref().is_none_or(|f| f.contains(k)))
                    .map(|(k, v)| (k.clone(), capped(v)))
                    .collect();
                self.rows.push_back(Row { t: record.time, r });
                if !*by_time && self.rows.len() > *limit {
                    self.rows.pop_front();
                } else if *by_time && self.rows.len() > 2 * *limit {
                    newest_by_time(&mut self.rows, *limit);
                }
            }
            Mode::Aggregate(a) => {
                let mut key: Vec<Value> = Vec::new();
                if let Some(b) = a.bucket {
                    key.push(
                        record
                            .time
                            .map_or(Value::Null, |t| Value::from(t.div_euclid(b.millis()) * b.millis())),
                    );
                }
                key.extend(
                    a.group
                        .iter()
                        .map(|g| capped(record.fields.get(g).unwrap_or(&Value::Null))),
                );
                let text = Value::Array(key.clone()).to_string();
                if !self.groups.contains_key(&text) && self.groups.len() >= a.max_groups {
                    self.over += 1;
                    self.out.capped = true;
                    return;
                }
                let acc = &mut self.groups.entry(text).or_insert_with(|| (key, Acc::default())).1;
                acc.n += 1;
                if let Some(x) = a
                    .metric
                    .field()
                    .and_then(|f| record.fields.get(f))
                    .and_then(Value::as_f64)
                {
                    acc.sum += x;
                    acc.nums += 1;
                    acc.min = Some(acc.min.map_or(x, |m| m.min(x)));
                    acc.max = Some(acc.max.map_or(x, |m| m.max(x)));
                }
            }
        }
    }

    pub fn finish(mut self) -> Outcome {
        if let Mode::Rows {
            limit, by_time: true, ..
        } = &self.request.mode
        {
            newest_by_time(&mut self.rows, *limit);
        }
        self.out.rows = self.rows.into_iter().collect();
        if let Mode::Aggregate(a) = &self.request.mode {
            #[allow(clippy::cast_precision_loss)]
            let mut groups: Vec<Group> = self
                .groups
                .into_values()
                .map(|(k, acc)| Group {
                    v: match a.metric {
                        Metric::Count => Some(acc.n as f64),
                        Metric::Sum(_) => (acc.nums > 0).then_some(acc.sum),
                        Metric::Avg(_) => (acc.nums > 0).then(|| acc.sum / acc.nums as f64),
                        Metric::Min(_) => acc.min,
                        Metric::Max(_) => acc.max,
                    },
                    k,
                    n: acc.n,
                })
                .collect();
            sort_groups(&mut groups, a.order);
            let rest: u64 = groups.iter().skip(a.top).map(|g| g.n).sum();
            groups.truncate(a.top);
            self.out.groups = groups;
            self.out.other = rest + self.over;
        }
        self.out
    }
}

/// Keeps the `limit` rows with the latest time (stable: `None` first, like jq's `sort_by(.t)`), oldest first.
fn newest_by_time(rows: &mut VecDeque<Row>, limit: usize) {
    rows.make_contiguous().sort_by_key(|r| r.t);
    let drop = rows.len().saturating_sub(limit);
    rows.drain(..drop);
}

/// Value order (largest first, then key text) or key order (jq's order of values).
pub fn sort_groups(groups: &mut [Group], order: Order) {
    match order {
        Order::Value => groups.sort_by(|a, b| {
            b.v.unwrap_or(f64::MIN)
                .partial_cmp(&a.v.unwrap_or(f64::MIN))
                .unwrap_or(Ordering::Equal)
                .then_with(|| {
                    Value::Array(a.k.clone())
                        .to_string()
                        .cmp(&Value::Array(b.k.clone()).to_string())
                })
        }),
        Order::Key => groups.sort_by(|a, b| jq_cmp_list(&a.k, &b.k)),
    }
}

fn rank(v: &Value) -> u8 {
    match v {
        Value::Null => 0,
        Value::Bool(false) => 1,
        Value::Bool(true) => 2,
        Value::Number(_) => 3,
        Value::String(_) => 4,
        Value::Array(_) => 5,
        Value::Object(_) => 6,
    }
}

fn jq_cmp_list(a: &[Value], b: &[Value]) -> Ordering {
    a.iter()
        .zip(b)
        .map(|(x, y)| jq_cmp(x, y))
        .find(|o| o.is_ne())
        .unwrap_or_else(|| a.len().cmp(&b.len()))
}

/// jq's total order of values (objects compared by their JSON text – group keys never hold objects).
pub fn jq_cmp(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x
            .as_f64()
            .unwrap_or(0.0)
            .partial_cmp(&y.as_f64().unwrap_or(0.0))
            .unwrap_or(Ordering::Equal),
        (Value::String(x), Value::String(y)) => x.cmp(y),
        (Value::Array(x), Value::Array(y)) => jq_cmp_list(x, y),
        _ => rank(a).cmp(&rank(b)).then_with(|| a.to_string().cmp(&b.to_string())),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::query::{Condition, Op};
    use molecp_core::log_format::{CsvDelimiter, LogFormat};
    use serde_json::json;

    #[test]
    fn rows_and_groups() {
        let p = LineParser::new(LogFormat::Logfmt, None, &[], CsvDelimiter::Comma, Some("t"), None).unwrap();
        let lines = [
            "t=1765569600 ip=192.0.2.1 status=404",
            "t=1765569660 ip=192.0.2.2 status=404",
            "t=1765569720 ip=192.0.2.1 status=404",
            "t=1765569780 ip=192.0.2.1 status=200",
            "not logfmt",
        ];
        let q = Query::new(
            vec![Condition::new("status", Op::Eq, &json!(404)).unwrap()],
            None,
            None,
            None,
        )
        .unwrap();
        let rows = Request {
            query: q.clone(),
            mode: Mode::Rows {
                limit: 2,
                fields: Some(vec!["ip".into()]),
                by_time: false,
            },
        };
        let mut e = Evaluator::new(&p, &rows);
        for l in lines {
            e.feed(l);
        }
        let o = e.finish();
        assert_eq!((o.scanned, o.parsed, o.unparsed, o.matched), (5, 4, 1, 3));
        assert_eq!(o.rows.len(), 2);
        assert_eq!(o.rows[1].r, json!({"ip": "192.0.2.1"}).as_object().cloned().unwrap());
        let by_time = Request {
            query: Query::default(),
            mode: Mode::Rows {
                limit: 2,
                fields: Some(vec!["ip".into()]),
                by_time: true,
            },
        };
        let mut e = Evaluator::new(&p, &by_time);
        for l in lines.iter().rev() {
            e.feed(l);
        }
        let o = e.finish();
        let times: Vec<Option<i64>> = o.rows.iter().map(|r| r.t).collect();
        assert_eq!(times, [Some(1_765_569_720_000), Some(1_765_569_780_000)]);
        let agg = Request {
            query: q,
            mode: Mode::Aggregate(Aggregation::new(vec!["ip".into()], None, Metric::Count, 1).unwrap()),
        };
        let mut e = Evaluator::new(&p, &agg);
        for l in lines {
            e.feed(l);
        }
        let o = e.finish();
        assert_eq!(
            o.groups,
            vec![Group {
                k: vec![json!("192.0.2.1")],
                n: 2,
                v: Some(2.0)
            }]
        );
        assert_eq!(o.other, 1);
    }
}
