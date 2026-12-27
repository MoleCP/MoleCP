//! `Elasticsearch` requests (ADR 0085): what the Data tab, the Query tab and AI assistants send to an `Elasticsearch`
//! module.
//!
//! SECURITY-CRITICAL – one implementation for the Data tab, the Query tab and MCP (`15-coding.md`). `Elasticsearch` has
//! no read-only session, and `DELETE /orders` is one line, so text from the user or an AI assistant is **never** passed
//! on: it is parsed into a [`Request`] – one operation of a closed list with a JSON body – and [`Request::http`] builds
//! method, path and body from that.
//!
//! Accepted text (Kibana's Dev Tools syntax): `GET orders/_search` with a JSON body on the following lines,
//! `GET orders/_count`, `GET orders/_doc/1`, `GET orders/_mapping`, `GET _cat/indices`, `GET _cat/aliases`; the leading `/`
//! is optional, `_search` takes `?q=`, `?size=` and `?from=`.
//!
//! Refused anywhere in a body: scripts ([`FORBIDDEN_KEYS`]). They run on the server without a limit and read any field.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::mongo::{self, Doc, Fields};
use crate::read_only::Rejection;
use crate::tabular::TabularResult;

/// The one schema of a module's catalog: `Elasticsearch` has no databases.
pub const SCHEMA: &str = "indices";
/// `from` + `size` at most (`index.max_result_window`).
pub const MAX_WINDOW: i64 = 10_000;
/// Fields per table of the catalog at most.
const MAX_FIELDS: usize = 2000;
const MAX_DEPTH: usize = 64;

/// Keys refused anywhere in a body.
pub const FORBIDDEN_KEYS: &[&str] = &[
    "script",
    "scripts",
    "_script",
    "script_fields",
    "script_score",
    "scripted_metric",
    "scripted_similarity",
    "bucket_script",
    "bucket_selector",
    "moving_fn",
    "runtime_mappings",
    "init_script",
    "map_script",
    "combine_script",
    "reduce_script",
    "minimum_should_match_script",
];

/// Top-level keys of a `_search` body. Not here on purpose: `pit` (replaces the index in the URL), `slice`, `profile`,
/// `ext`, `stats`.
const SEARCH_KEYS: &[&str] = &[
    "query",
    "from",
    "size",
    "sort",
    "_source",
    "fields",
    "docvalue_fields",
    "stored_fields",
    "aggs",
    "aggregations",
    "highlight",
    "collapse",
    "min_score",
    "track_total_hits",
    "track_scores",
    "post_filter",
    "search_after",
    "timeout",
    "terminate_after",
    "knn",
    "suggest",
    "rescore",
    "explain",
    "version",
    "seq_no_primary_term",
    "indices_boost",
    "retriever",
];

/// One read operation.
#[derive(Debug, Clone, PartialEq)]
pub enum Operation {
    Search {
        body: Fields,
    },
    Count {
        body: Fields,
    },
    Get {
        id: String,
    },
    Mapping,
    Indices,
    Aliases,
    /// Internal – never from text: indexes, aliases and data streams; those that are not hidden; every mapping; documents
    /// per index; the login's user.
    Resolve,
    Visible,
    Mappings,
    Stats,
    Whoami,
}

/// A parsed, checked request.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// Index, alias, data stream, pattern or a list of them.
    pub target: Option<String>,
    pub op: Operation,
}

/// What goes over the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Http {
    pub method: &'static str,
    /// Path and query, encoded.
    pub path: String,
    pub body: Option<String>,
}

fn field<'a>(fields: &'a [(String, Doc)], key: &str) -> Option<&'a Doc> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn put(fields: &mut Fields, key: &str, value: Doc) {
    match fields.iter_mut().find(|(k, _)| k == key) {
        Some((_, old)) => *old = value,
        None => fields.push((key.to_owned(), value)),
    }
}

fn text(value: &str) -> Doc {
    Doc::String(value.to_owned())
}

fn has_aggs(body: &Fields) -> bool {
    field(body, "aggs").is_some() || field(body, "aggregations").is_some()
}

impl Request {
    pub fn new(target: Option<&str>, op: Operation) -> Self {
        Self {
            target: target.map(str::to_owned),
            op,
        }
    }

    /// The canonical text ([`parse`] reads it back).
    pub fn text(&self) -> String {
        let target = self.target.as_deref().unwrap_or_default();
        let with_body = |endpoint: &str, body: &Fields| {
            if body.is_empty() {
                format!("GET {target}/{endpoint}")
            } else {
                format!("GET {target}/{endpoint}\n{}", Doc::Object(body.clone()))
            }
        };
        match &self.op {
            Operation::Search { body } => with_body("_search", body),
            Operation::Count { body } => with_body("_count", body),
            Operation::Get { id } => format!("GET {target}/_doc/{}", encode(id)),
            Operation::Mapping => format!("GET {target}/_mapping"),
            Operation::Indices => "GET _cat/indices".to_owned(),
            Operation::Aliases => "GET _cat/aliases".to_owned(),
            Operation::Resolve | Operation::Visible | Operation::Mappings | Operation::Stats | Operation::Whoami => {
                "(internal request)".to_owned()
            }
        }
    }

    /// The request as it is sent. `max_rows` caps the documents (and is the size of a search that names none).
    /// Everything is checked again – the one place every request passes right before curl.
    pub fn http(&self, max_rows: i64) -> Result<Http, Rejection> {
        let target = match &self.target {
            Some(t) => {
                check_target(t)?;
                t.split(',').map(encode_name).collect::<Vec<_>>().join(",")
            }
            None => String::new(),
        };
        let needs_target = matches!(
            self.op,
            Operation::Search { .. } | Operation::Count { .. } | Operation::Get { .. } | Operation::Mapping
        );
        if needs_target == target.is_empty() {
            return Err(Rejection::new(NAME_INDEX));
        }
        let get = |path: String| {
            Ok(Http {
                method: "GET",
                path,
                body: None,
            })
        };
        match &self.op {
            Operation::Search { body } => {
                check_body(body, SEARCH_KEYS)?;
                let mut body = body.clone();
                limit(&mut body, max_rows)?;
                Ok(Http {
                    method: "POST",
                    // the same shard copies for every page; no partial answers
                    path: format!("/{target}/_search?allow_partial_search_results=false&preference=molecp"),
                    body: Some(Doc::Object(body).to_string()),
                })
            }
            Operation::Count { body } => {
                check_body(body, &["query"])?;
                Ok(Http {
                    method: "POST",
                    path: format!("/{target}/_count"),
                    body: Some(Doc::Object(body.clone()).to_string()),
                })
            }
            Operation::Get { id } => {
                check_id(id)?;
                get(format!("/{target}/_doc/{}", encode(id)))
            }
            Operation::Mapping => get(format!("/{target}/_mapping")),
            Operation::Indices => {
                get("/_cat/indices?format=json&bytes=b&h=index,health,status,docs.count,store.size&s=index".to_owned())
            }
            Operation::Aliases => {
                get("/_cat/aliases?format=json&h=alias,index,is_write_index&s=alias,index".to_owned())
            }
            Operation::Resolve => get("/_resolve/index/*?expand_wildcards=open,hidden".to_owned()),
            Operation::Visible => get("/_resolve/index/*?expand_wildcards=open".to_owned()),
            Operation::Mappings => get("/*/_mapping?expand_wildcards=open,hidden".to_owned()),
            // hidden ones too: the documents of a data stream are in its hidden indexes
            Operation::Stats => {
                get("/_cat/indices?format=json&expand_wildcards=open,hidden&h=index,docs.count".to_owned())
            }
            Operation::Whoami => get("/_security/_authenticate".to_owned()),
        }
    }
}

const NAME_INDEX: &str = "name an index: GET orders/_search (GET _cat/indices lists them)";

/// Puts the row limit into a search: `size` never above it, `from` + `size` within [`MAX_WINDOW`].
fn limit(body: &mut Fields, max_rows: i64) -> Result<(), Rejection> {
    let number = |body: &Fields, key: &str| -> Result<Option<i64>, Rejection> {
        match field(body, key) {
            None => Ok(None),
            Some(v) => v
                .as_i64()
                .filter(|n| *n >= 0)
                .map(Some)
                .ok_or_else(|| Rejection::new(format!("“{key}” must be a whole number"))),
        }
    };
    let from = number(body, "from")?.unwrap_or(0);
    let default = if has_aggs(body) { 0 } else { max_rows.max(1) };
    let size = number(body, "size")?.unwrap_or(default).min(max_rows.max(1));
    if from >= MAX_WINDOW {
        return Err(Rejection::new(format!(
            "Elasticsearch pages only through the first {MAX_WINDOW} documents – narrow the filter or change the order"
        )));
    }
    put(body, "size", Doc::int(size.min(MAX_WINDOW - from)));
    Ok(())
}

/// Unreserved characters stay, everything else is percent-encoded.
fn encode(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn encode_name(name: &str) -> String {
    name.split('*').map(encode).collect::<Vec<_>>().join("*")
}

/// `plus`: `+` is a space (in parameters, not in a path).
fn decode(value: &str, plus: bool) -> Option<String> {
    let raw = value.as_bytes();
    let mut bytes = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            bytes.push(u8::from_str_radix(value.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            bytes.push(if plus && raw[i] == b'+' { b' ' } else { raw[i] });
            i += 1;
        }
    }
    String::from_utf8(bytes).ok()
}

/// A list of index names, aliases, data streams or patterns. Refused: other clusters (`:`), date math (`<`), exclusions
/// (`-x`) and everything that starts with `_` (`_all`, endpoints).
pub fn check_target(target: &str) -> Result<(), Rejection> {
    if target.is_empty() || target.len() > 2000 {
        return Err(Rejection::new(NAME_INDEX));
    }
    for name in target.split(',') {
        let bad = name.is_empty()
            || name.len() > 255
            || name == "."
            || name == ".."
            || name.starts_with(['_', '-', '+'])
            || name
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || "\\/?\"'<>|#:%{}[]()&=;".contains(c));
        if bad {
            return Err(Rejection::new(format!(
                "“{name}” is not an index name – only indexes, aliases and data streams of this server, * as wildcard"
            )));
        }
    }
    Ok(())
}

fn check_id(id: &str) -> Result<(), Rejection> {
    if id.is_empty() || id.len() > 512 || id == "." || id == ".." || id.contains('\0') {
        return Err(Rejection::new("the document id is missing: GET orders/_doc/1"));
    }
    Ok(())
}

fn check_body(body: &Fields, allowed: &[&str]) -> Result<(), Rejection> {
    if let Some((key, _)) = body.iter().find(|(k, _)| !allowed.contains(&k.as_str())) {
        // a script says so instead of "not possible here"
        check_value(&Doc::Object(vec![(key.clone(), Doc::Null)]), 0)?;
        return Err(Rejection::new(format!(
            "“{key}” is not possible here – use {}",
            allowed.join(", ")
        )));
    }
    body.iter().try_for_each(|(k, v)| {
        check_key(k)?;
        check_value(v, 1)
    })
}

fn check_key(key: &str) -> Result<(), Rejection> {
    if key.contains('\0') {
        return Err(Rejection::new("a key contains a NUL character"));
    }
    if FORBIDDEN_KEYS.contains(&key) {
        return Err(Rejection::new(format!(
            "“{key}” is not allowed – scripts run on the server without a limit; only plain queries and aggregations"
        )));
    }
    Ok(())
}

fn check_value(value: &Doc, depth: usize) -> Result<(), Rejection> {
    if depth > MAX_DEPTH {
        return Err(Rejection::new("the request is nested too deeply"));
    }
    match value {
        Doc::Object(pairs) => pairs.iter().try_for_each(|(key, inner)| {
            check_key(key)?;
            check_value(inner, depth + 1)
        }),
        Doc::Array(items) => items.iter().try_for_each(|v| check_value(v, depth + 1)),
        _ => Ok(()),
    }
}

/// The read-only check of an `Elasticsearch` request (`read_only::check` for this engine): the canonical text, or why it is
/// refused.
pub fn check(text: &str) -> Result<String, Rejection> {
    parse(text).map(|r| r.text())
}

/// Parses a request (see the module comment).
pub fn parse(request: &str) -> Result<Request, Rejection> {
    let request = request.trim();
    let (method, rest) = request
        .split_once(char::is_whitespace)
        .ok_or_else(|| Rejection::new("write a request like GET orders/_search with a JSON body below"))?;
    let method = method.to_ascii_uppercase();
    if !matches!(method.as_str(), "GET" | "POST") {
        return Err(Rejection::new(
            if matches!(method.as_str(), "PUT" | "DELETE" | "HEAD" | "PATCH") {
                format!("{method} is not allowed – only reads: GET orders/_search, _count, _doc/<id>, _mapping")
            } else {
                "a request starts with GET, like GET orders/_search with a JSON body below".to_owned()
            },
        ));
    }
    let rest = rest.trim_start();
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let (path, body) = (&rest[..end], rest[end..].trim());
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let segments: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    let body = if body.is_empty() {
        None
    } else {
        match Doc::parse_plain(body)? {
            Doc::Object(fields) => Some(fields),
            _ => return Err(Rejection::new("the body must be a JSON object {…}")),
        }
    };
    let request = match segments.as_slice() {
        ["_search" | "_count"] => return Err(Rejection::new(NAME_INDEX)),
        [target, "_search"] => {
            let mut body = body.clone().unwrap_or_default();
            search_parameters(query, &mut body)?;
            Request::new(Some(target), Operation::Search { body })
        }
        [target, "_count"] => Request::new(
            Some(target),
            Operation::Count {
                body: body.clone().unwrap_or_default(),
            },
        ),
        [target, "_doc", id] => {
            let id = decode(id, false).ok_or_else(|| Rejection::new("the document id is not readable"))?;
            Request::new(Some(target), Operation::Get { id })
        }
        [target, "_mapping"] => Request::new(Some(target), Operation::Mapping),
        ["_cat", "indices"] => Request::new(None, Operation::Indices),
        ["_cat", "aliases"] => Request::new(None, Operation::Aliases),
        _ => {
            return Err(Rejection::new(format!(
                "“{path}” is not available – use <index>/_search, <index>/_count, <index>/_doc/<id>, <index>/_mapping, \
                 _cat/indices or _cat/aliases"
            )));
        }
    };
    if !matches!(request.op, Operation::Search { .. } | Operation::Count { .. }) {
        // `POST orders/_doc/1` writes a document
        if method == "POST" || body.is_some() {
            return Err(Rejection::new("only GET without a body here – writes are not possible"));
        }
    }
    if !matches!(request.op, Operation::Search { .. }) {
        parameters(query)?
            .iter()
            .find(|(k, _)| !DISPLAY_PARAMETERS.contains(&k.as_str()))
            .map_or(Ok(()), |(k, _)| {
                Err(Rejection::new(format!("the parameter “{k}” is not possible here")))
            })?;
    }
    request.http(1)?;
    Ok(request)
}

/// Only change how the server prints – ignored.
const DISPLAY_PARAMETERS: [&str; 4] = ["pretty", "human", "v", "format"];

fn parameters(query: &str) -> Result<Vec<(String, String)>, Rejection> {
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (key, value) = p.split_once('=').unwrap_or((p, ""));
            decode(key, true)
                .zip(decode(value, true))
                .ok_or_else(|| Rejection::new("the parameters after “?” are not readable"))
        })
        .collect()
}

/// `?q=`, `?size=` and `?from=` become part of the body.
fn search_parameters(query: &str, body: &mut Fields) -> Result<(), Rejection> {
    for (key, value) in parameters(query)? {
        if DISPLAY_PARAMETERS.contains(&key.as_str()) {
            continue;
        }
        let target = if key == "q" { "query" } else { key.as_str() };
        if field(body, target).is_some() {
            return Err(Rejection::new(format!("“{target}” is given twice")));
        }
        let value = match key.as_str() {
            "q" => query_string(&value),
            "size" | "from" => value
                .parse::<i64>()
                .map(Doc::int)
                .map_err(|_| Rejection::new(format!("“{key}” must be a whole number")))?,
            _ => {
                return Err(Rejection::new(format!(
                    "the parameter “{key}” is not possible – put it into the JSON body"
                )));
            }
        };
        body.push((target.to_owned(), value));
    }
    Ok(())
}

fn query_string(query: &str) -> Doc {
    Doc::object([("query_string", Doc::object([("query", text(query))]))])
}

/// The Data tab's filter: a query clause (`{"term": {"status": "paid"}}`, also wrapped in `{"query": …}`) or text in Lucene
/// syntax (`status:paid AND total:>10`). Empty = every document.
pub fn parse_filter(filter: &str) -> Result<Option<Doc>, Rejection> {
    let filter = filter.trim();
    if filter.is_empty() {
        return Ok(None);
    }
    if !filter.starts_with('{') {
        return Ok(Some(query_string(filter)));
    }
    let clause = Doc::parse_plain(filter)?;
    check_value(&clause, 1)?;
    Ok(match clause.as_object() {
        Some([]) => None,
        Some([(key, inner)]) if key == "query" => Some(inner.clone()),
        _ => Some(clause),
    })
}

/// A Data tab page / MCP `browse_table`: filter text, sort fields (`true` = descending), offset and limit.
pub fn page_request(
    target: &str,
    filter: &str,
    order: &[(String, bool)],
    from: i64,
    size: i64,
) -> Result<Request, Rejection> {
    let mut body = Fields::new();
    if let Some(query) = parse_filter(filter)? {
        body.push(("query".into(), query));
    }
    if !order.is_empty() {
        let sort = order
            .iter()
            .map(|(name, descending)| {
                let mut options = vec![("order".to_owned(), text(if *descending { "desc" } else { "asc" }))];
                if !name.starts_with('_') {
                    // an index of an alias without the field sorts last instead of failing
                    options.push(("unmapped_type".into(), text("keyword")));
                }
                Doc::Object(vec![(name.clone(), Doc::Object(options))])
            })
            .collect();
        body.push(("sort".into(), Doc::Array(sort)));
    }
    body.push(("track_total_hits".into(), Doc::Bool(false)));
    body.push(("from".into(), Doc::int(from.max(0))));
    body.push(("size".into(), Doc::int(size.max(1))));
    let request = Request::new(Some(target), Operation::Search { body });
    request.http(size)?;
    Ok(request)
}

/// "Count" of the Data tab.
pub fn count_request(target: &str, filter: &str) -> Result<Request, Rejection> {
    let body = parse_filter(filter)?
        .map(|q| vec![("query".to_owned(), q)])
        .unwrap_or_default();
    let request = Request::new(Some(target), Operation::Count { body });
    request.http(1)?;
    Ok(request)
}

/// The field to sort a column by: `text` fields have no order, their keyword sub-field does. `kind`: the catalog's type
/// (`text (.keyword)`).
pub fn sort_field(column: &str, kind: &str) -> String {
    match kind.strip_prefix("text (").and_then(|k| k.split(')').next()) {
        Some(sub) if sub.starts_with('.') => format!("{column}{sub}"),
        _ => column.to_owned(),
    }
}

// MARK: Answers

/// An answer as rows. `Err`: it does not have the form of this operation.
pub fn table(op: &Operation, answer: &Doc) -> Result<TabularResult, String> {
    let unknown = || "Elasticsearch answered in a form MoleCP does not know".to_owned();
    Ok(match op {
        Operation::Search { .. } => {
            if let Some(aggs) = answer.get("aggregations").and_then(Doc::as_object) {
                let mut rows = aggregation_rows(aggs);
                rows.retain(|row| !row.is_empty());
                return Ok(mongo::table(&rows));
            }
            let hits = answer
                .get("hits")
                .and_then(|h| h.get("hits"))
                .and_then(Doc::as_array)
                .ok_or_else(unknown)?;
            hits_table(hits)
        }
        Operation::Count { .. } => {
            let count = answer.get("count").and_then(Doc::as_i64).ok_or_else(unknown)?;
            TabularResult::new(vec!["count".into()], vec![vec![Some(count.to_string())]])
        }
        Operation::Get { .. } => match answer.get("found").and_then(Doc::as_bool) {
            Some(true) => hits_table(std::slice::from_ref(answer)),
            Some(false) => TabularResult::new(vec!["_id".into()], Vec::new()),
            None => return Err(unknown()),
        },
        Operation::Mapping => {
            let mut rows = Vec::new();
            for (index, mapping) in answer.as_object().ok_or_else(unknown)? {
                for f in mapping_fields(mapping.get("mappings").ok_or_else(unknown)?) {
                    rows.push(vec![Some(index.clone()), Some(f.path), Some(f.kind)]);
                }
            }
            TabularResult::new(vec!["index".into(), "field".into(), "type".into()], rows)
        }
        _ => {
            let rows: Vec<Fields> = answer
                .as_array()
                .ok_or_else(unknown)?
                .iter()
                .filter_map(|r| r.as_object().map(<[_]>::to_vec))
                .collect();
            mongo::table(&rows)
        }
    })
}

/// Documents: `_id`, `_index` when there are several, `_score` when the documents were ranked, then the fields.
fn hits_table(hits: &[Doc]) -> TabularResult {
    let indexes: BTreeSet<&str> = hits
        .iter()
        .filter_map(|h| h.get("_index").and_then(Doc::as_str))
        .collect();
    let scores: BTreeSet<String> = hits
        .iter()
        .filter_map(|h| h.get("_score"))
        .filter(|s| **s != Doc::Null)
        .map(ToString::to_string)
        .collect();
    let docs: Vec<Fields> = hits
        .iter()
        .map(|hit| {
            let mut row = Fields::new();
            for key in ["_id", "_index", "_score"] {
                let shown = match key {
                    "_index" => indexes.len() > 1,
                    // the same for every document: a filter without a ranking
                    "_score" => scores.len() > 1,
                    _ => true,
                };
                if let Some(value) = hit.get(key).filter(|_| shown) {
                    row.push((key.to_owned(), value.clone()));
                }
            }
            if let Some(source) = hit.get("_source").and_then(Doc::as_object) {
                row.extend(source.iter().cloned());
            }
            for (name, values) in hit.get("fields").and_then(Doc::as_object).unwrap_or_default() {
                if field(&row, name).is_none() {
                    let value = match values.as_array() {
                        Some([one]) => one.clone(),
                        _ => values.clone(),
                    };
                    row.push((name.clone(), value));
                }
            }
            for key in ["highlight", "inner_hits", "_explanation"] {
                if let Some(value) = hit.get(key) {
                    row.push((key.to_owned(), value.clone()));
                }
            }
            row
        })
        .collect();
    mongo::table(&docs)
}

/// Aggregations as rows: metrics become columns, each bucket a row with its key and `doc_count`; buckets inside
/// buckets are multiplied out, several bucket aggregations on one level follow each other.
fn aggregation_rows(aggs: &[(String, Doc)]) -> Vec<Fields> {
    let mut own = Fields::new();
    let mut lists: Vec<Vec<Fields>> = Vec::new();
    for (name, value) in aggs {
        let Some(result) = value.as_object() else { continue };
        if let Some(buckets) = value.get("buckets") {
            lists.push(bucket_rows(name, buckets));
        } else if field(result, "doc_count").is_some() {
            // a single bucket (filter, nested, global, missing)
            let inner = bucket_content(result);
            let rows = aggregation_rows(&inner);
            let count = (
                format!("{name}.doc_count"),
                field(result, "doc_count").cloned().unwrap_or(Doc::Null),
            );
            if inner.is_empty() {
                own.push(count);
            } else {
                lists.push(
                    rows.into_iter()
                        .map(|mut row| {
                            row.insert(0, count.clone());
                            row
                        })
                        .collect(),
                );
            }
        } else if let Some(single) = field(result, "value") {
            let shown = field(result, "value_as_string").unwrap_or(single);
            own.push((name.clone(), shown.clone()));
        } else {
            for (key, inner) in result {
                own.push((format!("{name}.{key}"), inner.clone()));
            }
        }
    }
    let rows: Vec<Fields> = lists.into_iter().flatten().collect();
    // also when every list is empty: the bucket around them keeps its row
    if rows.is_empty() {
        return vec![own];
    }
    rows.into_iter()
        .map(|row| own.iter().cloned().chain(row).collect())
        .collect()
}

/// The aggregations inside a bucket.
fn bucket_content(bucket: &[(String, Doc)]) -> Fields {
    bucket
        .iter()
        .filter(|(k, v)| {
            v.is_object()
                && !matches!(
                    k.as_str(),
                    "key" | "meta" | "after_key" | "doc_count_error_upper_bound" | "sum_other_doc_count"
                )
        })
        .cloned()
        .collect()
}

fn bucket_rows(name: &str, buckets: &Doc) -> Vec<Fields> {
    let mut rows = Vec::new();
    let mut add = |key: Option<&str>, bucket: &Doc| {
        let Some(fields) = bucket.as_object() else { return };
        let mut head = Fields::new();
        match (key, field(fields, "key_as_string").or_else(|| field(fields, "key"))) {
            (Some(key), _) => head.push((name.to_owned(), text(key))),
            // composite: one column per source
            (None, Some(Doc::Object(parts))) => {
                head.extend(parts.iter().map(|(k, v)| (format!("{name}.{k}"), v.clone())));
            }
            (None, Some(value)) => head.push((name.to_owned(), value.clone())),
            (None, None) => {}
        }
        if let Some(count) = field(fields, "doc_count") {
            head.push(("doc_count".into(), count.clone()));
        }
        let inner = bucket_content(fields);
        if inner.is_empty() {
            rows.push(head);
            return;
        }
        for row in aggregation_rows(&inner) {
            let mut full = head.clone();
            for (key, value) in row {
                // the inner bucket's own count next to the outer one
                let key = if key == "doc_count" { inner_count(&full) } else { key };
                full.push((key, value));
            }
            rows.push(full);
        }
    };
    match buckets {
        Doc::Array(list) => list.iter().for_each(|b| add(None, b)),
        Doc::Object(named) => named.iter().for_each(|(k, b)| add(Some(k), b)),
        _ => {}
    }
    rows
}

fn inner_count(row: &Fields) -> String {
    // a row never has more columns than it has fields
    (2..=row.len() + 2)
        .map(|n| format!("doc_count_{n}"))
        .find(|name| field(row, name).is_none())
        .unwrap_or_default()
}

// MARK: Structure

/// A field of a mapping.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MappedField {
    /// `address.zip`, `name.keyword`
    pub path: String,
    /// `keyword`, `text`, `object`, …
    pub kind: String,
    /// A sub-field (`fields` in the mapping): another index of the same value.
    pub sub: bool,
    pub copy_to: Vec<String>,
    /// The path an `alias` field stands for.
    pub alias: Option<String>,
    /// Filled by a script, or a runtime field: may show the value of any other field.
    pub computed: bool,
}

/// Fields of one index's `mappings`, in the order of the mapping.
pub fn mapping_fields(mappings: &Doc) -> Vec<MappedField> {
    let mut out = Vec::new();
    if let Some(properties) = mappings.get("properties").and_then(Doc::as_object) {
        read_properties(properties, "", &mut out);
    }
    for (name, runtime) in mappings.get("runtime").and_then(Doc::as_object).unwrap_or_default() {
        out.push(MappedField {
            path: name.clone(),
            kind: runtime
                .get("type")
                .and_then(Doc::as_str)
                .unwrap_or("runtime")
                .to_owned(),
            computed: true,
            ..MappedField::default()
        });
        // `composite` runtime fields have the values one level down
        for (sub, _) in runtime.get("fields").and_then(Doc::as_object).unwrap_or_default() {
            out.push(MappedField {
                path: format!("{name}.{sub}"),
                kind: "runtime".into(),
                computed: true,
                ..MappedField::default()
            });
        }
    }
    out
}

fn read_properties(properties: &[(String, Doc)], parent: &str, out: &mut Vec<MappedField>) {
    for (name, definition) in properties {
        let path = if parent.is_empty() {
            name.clone()
        } else {
            format!("{parent}.{name}")
        };
        let words = |key: &str| -> Vec<String> {
            match definition.get(key) {
                Some(Doc::String(s)) => vec![s.clone()],
                Some(Doc::Array(list)) => list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
                _ => Vec::new(),
            }
        };
        out.push(MappedField {
            path: path.clone(),
            kind: definition
                .get("type")
                .and_then(Doc::as_str)
                .unwrap_or("object")
                .to_owned(),
            sub: false,
            copy_to: words("copy_to"),
            alias: words("path")
                .pop()
                .filter(|_| definition.get("type").and_then(Doc::as_str) == Some("alias")),
            computed: definition.get("script").is_some(),
        });
        for (sub, inner) in definition.get("fields").and_then(Doc::as_object).unwrap_or_default() {
            out.push(MappedField {
                path: format!("{path}.{sub}"),
                kind: inner.get("type").and_then(Doc::as_str).unwrap_or("object").to_owned(),
                sub: true,
                ..MappedField::default()
            });
        }
        if let Some(inner) = definition.get("properties").and_then(Doc::as_object) {
            read_properties(inner, &path, out);
        }
    }
}

/// One index.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Index {
    pub hidden: bool,
    pub aliases: Vec<String>,
    pub stream: Option<String>,
    /// `None`: closed, or its mapping is not readable.
    pub fields: Option<Vec<MappedField>>,
}

/// Everything a module has, as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cluster {
    pub indexes: BTreeMap<String, Index>,
    pub aliases: BTreeMap<String, Vec<String>>,
    pub streams: BTreeMap<String, Vec<String>>,
    /// Hidden data streams and aliases (`ilm-history-7`).
    pub hidden: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableKind {
    Index,
    Alias,
    Stream,
    Series,
}

/// An entry of the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub kind: TableKind,
    /// The indexes behind it.
    pub indexes: Vec<String>,
}

impl Cluster {
    /// The answers of [`Operation::Resolve`], [`Operation::Visible`] and [`Operation::Mappings`]. `Err` = not understood: it would be an index
    /// without rules.
    pub fn parse(resolve: &Doc, visible: &Doc, mappings: &Doc) -> Result<Self, String> {
        let bad = || "the list of indexes could not be read".to_owned();
        let list = |doc: &Doc, key: &str| -> Result<Vec<Doc>, String> {
            Ok(doc.get(key).and_then(Doc::as_array).ok_or_else(bad)?.to_vec())
        };
        let words = |doc: &Doc, key: &str| -> Vec<String> {
            match doc.get(key) {
                Some(Doc::Array(items)) => items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
                Some(Doc::String(one)) => vec![one.clone()],
                _ => Vec::new(),
            }
        };
        let name = |doc: &Doc| doc.get("name").and_then(Doc::as_str).map(str::to_owned).ok_or_else(bad);
        let mappings = mappings.as_object().ok_or_else(bad)?;
        let mut cluster = Self::default();
        for index in list(resolve, "indices")? {
            let name = name(&index)?;
            let fields = field(mappings, &name)
                .and_then(|m| m.get("mappings"))
                .map(mapping_fields);
            cluster.indexes.insert(
                name,
                Index {
                    hidden: words(&index, "attributes").iter().any(|a| a == "hidden"),
                    aliases: words(&index, "aliases"),
                    stream: words(&index, "data_stream").pop(),
                    fields,
                },
            );
        }
        for alias in list(resolve, "aliases")? {
            cluster.aliases.insert(name(&alias)?, words(&alias, "indices"));
        }
        for stream in list(resolve, "data_streams")? {
            cluster
                .streams
                .insert(name(&stream)?, words(&stream, "backing_indices"));
        }
        // the answer has no attribute for them
        let mut shown = BTreeSet::new();
        for key in ["aliases", "data_streams"] {
            for item in list(visible, key)? {
                shown.insert(name(&item)?);
            }
        }
        let all = cluster.aliases.keys().chain(cluster.streams.keys());
        cluster.hidden = all.filter(|n| !shown.contains(*n)).cloned().collect();
        Ok(cluster)
    }

    /// What the catalog lists: aliases, data streams, series and single indexes – nothing hidden, no index of a data stream,
    /// and none with a numbered name (`customers-v3`, `orders-000001`) behind an alias. `products` stays listed next to its
    /// alias `products-active`: an alias may show only some of the documents.
    pub fn tables(&self) -> Vec<Table> {
        let shown = |name: &str| !name.starts_with('.') && !self.hidden.contains(name);
        let mut tables = Vec::new();
        for (kind, map) in [(TableKind::Alias, &self.aliases), (TableKind::Stream, &self.streams)] {
            tables.extend(map.iter().filter(|(n, _)| shown(n)).map(|(name, indexes)| Table {
                name: name.clone(),
                kind,
                indexes: indexes.clone(),
            }));
        }
        let single: Vec<&String> = self
            .indexes
            .iter()
            .filter(|(name, i)| {
                let numbered = name.ends_with(|c: char| c.is_ascii_digit());
                let behind = i.stream.is_some() || numbered && i.aliases.iter().any(|n| shown(n));
                shown(name) && !i.hidden && !behind
            })
            .map(|(name, _)| name)
            .collect();
        // what `*` in a request matches
        let visible: BTreeSet<&String> = self
            .indexes
            .iter()
            .filter(|(_, i)| !i.hidden)
            .map(|(n, _)| n)
            .chain(self.aliases.keys())
            .chain(self.streams.keys())
            .collect();
        let mut series: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for name in &single {
            if let Some(pattern) = series_pattern(name) {
                series.entry(pattern).or_default().push((*name).clone());
            }
        }
        series.retain(|pattern, members| {
            let head = pattern.trim_end_matches('*');
            members.len() > 1 && visible.iter().filter(|n| n.starts_with(head)).count() == members.len()
        });
        for name in single {
            if !series.values().any(|m| m.contains(name)) {
                tables.push(Table {
                    name: name.clone(),
                    kind: TableKind::Index,
                    indexes: vec![name.clone()],
                });
            }
        }
        tables.extend(series.into_iter().map(|(name, indexes)| Table {
            name,
            kind: TableKind::Series,
            indexes,
        }));
        tables.sort_by(|a, b| a.name.cmp(&b.name));
        tables
    }

    /// The fields of a table: those of all its indexes, types that differ joined by ` | `. Objects only as `nested`.
    pub fn fields(&self, table: &Table) -> Vec<(String, String)> {
        let mut out: Vec<(String, Vec<String>)> = Vec::new();
        let mut places: BTreeMap<String, usize> = BTreeMap::new();
        for index in &table.indexes {
            let Some(fields) = self.indexes.get(index).and_then(|i| i.fields.as_ref()) else {
                continue;
            };
            for f in fields.iter().filter(|f| !f.sub && f.kind != "object") {
                let kind = kind_text(f, fields);
                let place = *places.entry(f.path.clone()).or_insert_with(|| {
                    out.push((f.path.clone(), Vec::new()));
                    out.len() - 1
                });
                if !out[place].1.contains(&kind) {
                    out[place].1.push(kind);
                }
            }
        }
        out.truncate(MAX_FIELDS);
        out.into_iter().map(|(name, kinds)| (name, kinds.join(" | "))).collect()
    }
}

/// `text (.keyword)`: a text field with the sub-field that can be sorted, grouped and compared as a whole.
fn kind_text(f: &MappedField, all: &[MappedField]) -> String {
    if let Some(path) = &f.alias {
        return format!("alias of {path}");
    }
    let sub = (f.kind == "text").then(|| {
        all.iter()
            .find(|s| s.sub && s.kind == "keyword" && s.path.rsplit_once('.').is_some_and(|(p, _)| p == f.path))
    });
    match sub.flatten() {
        Some(s) => format!("text ({})", &s.path[f.path.len()..]),
        None => f.kind.clone(),
    }
}

/// `logs-2026.12.27` → `logs-*`, `orders-000001` → `orders-*`; `None` for a name without a number after a separator.
pub fn series_pattern(name: &str) -> Option<String> {
    let head = name.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '_'));
    let tail = &name[head.len()..];
    let separator = tail.chars().next().filter(|c| !c.is_ascii_digit())?;
    (!head.is_empty() && tail.chars().any(|c| c.is_ascii_digit())).then(|| format!("{head}{separator}*"))
}

/// Documents per index from [`Operation::Stats`].
pub fn counts(answer: &Doc) -> BTreeMap<String, i64> {
    answer
        .as_array()
        .unwrap_or_default()
        .iter()
        .filter_map(|row| {
            let count = row.get("docs.count")?.as_str()?.parse().ok()?;
            Some((row.get("index")?.as_str()?.to_owned(), count))
        })
        .collect()
}

// MARK: Errors

/// The error of an answer (`{"error": {…}, "status": …}`): type and reason of the root cause. Text that is no such JSON
/// (a proxy in between) comes back shortened.
pub fn error_text(body: &str) -> String {
    let short = |t: &str| {
        let t = t.trim();
        match t.char_indices().nth(600) {
            Some((at, _)) => format!("{}…", &t[..at]),
            None => t.to_owned(),
        }
    };
    let Ok(answer) = Doc::parse_plain(body) else {
        return short(body);
    };
    let Some(error) = answer.get("error") else {
        return short(body);
    };
    if let Some(message) = error.as_str() {
        return short(message);
    }
    let cause = error
        .get("root_cause")
        .and_then(Doc::as_array)
        .and_then(<[Doc]>::first)
        .unwrap_or(error);
    let word = |d: &Doc, key: &str| d.get(key).and_then(Doc::as_str).unwrap_or_default().to_owned();
    let mut out = format!("{}: {}", word(cause, "type"), word(cause, "reason"));
    // "failed to create query" says nothing, the reason below it does
    let deeper = error
        .get("failed_shards")
        .and_then(Doc::as_array)
        .and_then(<[Doc]>::first)
        .and_then(|s| s.get("reason"))
        .and_then(|r| r.get("caused_by"))
        .or_else(|| cause.get("caused_by"))
        .or_else(|| error.get("caused_by"));
    if let Some(reason) = deeper
        .map(|d| word(d, "reason"))
        .filter(|r| !r.is_empty() && !out.contains(r))
    {
        let _ = write!(out, " – {reason}");
    }
    short(&out)
}

/// What curl's error means for the module's TLS setting.
pub fn transport_hint(error: &str, tls: bool) -> &'static str {
    if !tls && error.contains("Empty reply from server") {
        " – the server probably expects HTTPS: set TLS of the module to “require” (tls: require)"
    } else if tls && (error.contains("wrong version number") || error.contains("packet length too long")) {
        " – the server probably speaks plain HTTP: set TLS of the module to “prefer” (without tls: require)"
    } else {
        ""
    }
}

/// Login refused, or it has no rights here.
pub fn is_access_denied(error: &str) -> bool {
    [
        "unable to authenticate",
        "missing authentication credentials",
        "is unauthorized for",
        "failed to authenticate",
    ]
    .iter()
    .any(|m| error.contains(m))
}

/// The index an error names as missing.
pub fn missing_index(error: &str) -> Option<&str> {
    let rest = error.split_once("no such index [")?.1;
    rest.split(']').next()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    fn http(text: &str) -> Http {
        parse(text).unwrap_or_else(|e| panic!("{text}: {e}")).http(100).unwrap()
    }

    fn doc(json: &str) -> Doc {
        Doc::parse_plain(json).unwrap()
    }

    #[test]
    fn requests() {
        let h = http("GET /orders/_search\n{\n  \"query\": {\"term\": {\"status\": \"paid\"}}, // note\n  size: 5\n}");
        assert_eq!(h.method, "POST");
        assert!(h.path.starts_with("/orders/_search?allow_partial_search_results=false"));
        assert_eq!(
            h.body.as_deref(),
            Some(r#"{"query":{"term":{"status":"paid"}},"size":5}"#)
        );
        assert_eq!(http("get orders/_search").body.as_deref(), Some(r#"{"size":100}"#));
        assert_eq!(
            http("GET orders,logs-*/_search?q=status:paid&size=3&pretty")
                .body
                .as_deref(),
            Some(r#"{"query":{"query_string":{"query":"status:paid"}},"size":3}"#)
        );
        assert_eq!(
            http("POST o/_search {\"aggs\": {\"a\": {\"terms\": {\"field\": \"x\"}}}}")
                .body
                .as_deref(),
            Some(r#"{"aggs":{"a":{"terms":{"field":"x"}}},"size":0}"#)
        );
    }

    #[test]
    fn paths_are_built_not_copied() {
        assert_eq!(http("GET orders/_doc/..%2F_all").path, "/orders/_doc/..%2F_all");
        assert_eq!(http("GET orders/_doc/a%2Fb").path, "/orders/_doc/a%2Fb");
        assert_eq!(http("GET größe,a+b/_count").path, "/gr%C3%B6%C3%9Fe,a%2Bb/_count");
        assert_eq!(http("GET orders/_mapping?pretty").path, "/orders/_mapping");
        assert!(http("GET _cat/indices?v").path.starts_with("/_cat/indices?format=json"));
    }

    #[test]
    fn everything_else_is_refused() {
        for text in [
            "DELETE orders",
            "PUT orders/_doc/1\n{}",
            "POST orders/_doc/1\n{\"a\": 1}",
            "POST orders/_doc/1",
            "POST orders/_doc",
            "GET orders/_doc/..",
            "GET orders/_doc/%2E%2E",
            "GET orders/_doc/",
            "GET orders",
            "GET /",
            "GET _search",
            "GET _all/_search",
            "GET /*/../_all/_search",
            "GET orders/../_cluster/_search",
            "GET orders,_all/_search",
            "GET orders,-x/_search",
            "GET other:orders/_search",
            "GET <orders-{now/d}>/_search",
            "GET %3Corders%3E/_search",
            "GET orders//_search",
            "GET orders/_search/template",
            "POST orders/_delete_by_query\n{}",
            "POST orders/_update_by_query\n{}",
            "POST _reindex\n{}",
            "POST _bulk\n{}",
            "GET _sql",
            "POST orders/_pit?keep_alive=1m",
            "GET _search/scroll",
            "GET orders/_search?scroll=1m",
            "GET orders/_search?source={}",
            "GET orders/_count?q=x",
            "GET orders/_mapping\n{}",
            "GET orders/_search\n{\"pit\": {\"id\": \"x\"}}",
            "GET orders/_search\n{\"runtime_mappings\": {}}",
            "GET orders/_search\n{\"script_fields\": {}}",
            "GET orders/_search\n{\"query\": {\"script\": {\"script\": \"1\"}}}",
            "GET orders/_search\n{\"query\": {\"bool\": {\"filter\": [{\"scr\\u0069pt\": {}}]}}}",
            "GET orders/_search\n{\"aggs\": {\"a\": {\"scripted_metric\": {}}}}",
            "GET orders/_search\n{\"sort\": {\"_script\": {}}}",
            "GET orders/_search\n{\"size\": -1}",
            "GET orders/_search\n{\"size\": \"5\"}",
            "GET orders/_search\n{\"from\": 10000}",
            "GET orders/_search\n{}\nDELETE orders",
            "GET orders/_search\n{\"size\": 1, \"size\": 2}",
            "GET orders/_search?size=1\n{\"size\": 2}",
            "GET orders/_search\n{\"a\": ObjectId(\"5f\")}",
            "GET orders/_search\n[]",
            "orders/_search",
            "SELECT 1",
            "",
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn canonical_text_reads_back() {
        for text in [
            "GET orders/_search\n{\"query\":{\"match\":{\"n\":\"a \\\"b\\\" \\u00fc\\n\"}},\"sort\":[{\"b\":\"asc\"},{\"a\":\"desc\"}]}",
            "GET a-*,b/_count\n{\"query\":{\"range\":{\"t\":{\"gte\":1.5}}}}",
            "GET orders/_doc/a%2Fb%20c",
            "GET orders/_mapping",
            "GET _cat/aliases",
        ] {
            let request = parse(text).unwrap();
            assert_eq!(parse(&request.text()).unwrap(), request);
            assert_eq!(check(&request.text()).unwrap(), request.text());
        }
    }

    #[test]
    fn pages() {
        let order = [("total".to_owned(), true), ("_score".to_owned(), false)];
        let r = page_request("orders", "status:paid", &order, 20, 10).unwrap();
        assert_eq!(
            r.http(10).unwrap().body.unwrap(),
            r#"{"query":{"query_string":{"query":"status:paid"}},"sort":[{"total":{"order":"desc","unmapped_type":"keyword"}},{"_score":{"order":"asc"}}],"track_total_hits":false,"from":20,"size":10}"#
        );
        let last = page_request("orders", "", &[], 9995, 10).unwrap().http(10).unwrap();
        assert!(last.body.unwrap().contains("\"size\":5"));
        assert!(page_request("orders", "", &[], 10_000, 10).is_err());
        let r = count_request("orders", "{query: {term: {a: 1}}}").unwrap();
        assert_eq!(r.http(1).unwrap().body.unwrap(), r#"{"query":{"term":{"a":1}}}"#);
        assert!(parse_filter("{script: {}}").is_err() && parse_filter("{a: 1} x").is_err());
        assert_eq!(parse_filter(" {} "), Ok(None));
        assert_eq!(sort_field("name", "text (.raw)"), "name.raw");
        assert_eq!(sort_field("name", "text"), "name");
        assert_eq!(sort_field("plan", "keyword"), "plan");
    }

    #[test]
    fn documents() {
        let op = Operation::Search { body: Vec::new() };
        let answer = doc(r#"{"hits":{"hits":[
            {"_index":"a","_id":"1","_score":1.0,"_source":{"n":"x","o":{"p":[1,2]}},"fields":{"n":["x"],"day":["Mon"]}},
            {"_index":"a","_id":"2","_score":1.0,"_source":{"big":18446744073709551615}}]}}"#);
        let t = table(&op, &answer).unwrap();
        assert_eq!(t.columns, ["_id", "n", "o", "day", "big"]);
        assert_eq!(t.rows[0][2].as_deref(), Some("{\"p\":[1,2]}"));
        assert_eq!(t.rows[1][4].as_deref(), Some("18446744073709551615"));
        let two = doc(
            r#"{"hits":{"hits":[{"_index":"a","_id":"1","_score":2,"_source":{}},{"_index":"b","_id":"1","_score":1,"_source":{}}]}}"#,
        );
        assert_eq!(table(&op, &two).unwrap().columns, ["_id", "_index", "_score"]);
        assert!(table(&op, &doc("{}")).is_err());
        let get = Operation::Get { id: "1".into() };
        assert!(
            table(&get, &doc(r#"{"_id":"1","found":false}"#))
                .unwrap()
                .rows
                .is_empty()
        );
        assert_eq!(
            table(&get, &doc(r#"{"_id":"1","found":true,"_source":{"a":null}}"#))
                .unwrap()
                .rows,
            [[Some("1".to_owned()), None]]
        );
    }

    #[test]
    fn aggregations() {
        let op = Operation::Search { body: Vec::new() };
        let answer = doc(r#"{"hits":{"hits":[]},"aggregations":{
            "all":{"value":3},
            "city":{"doc_count_error_upper_bound":0,"buckets":[
                {"key":"Köln","doc_count":2,"plan":{"buckets":[{"key":"pro","doc_count":1,"s":{"min":1,"max":2}},{"key":"basic","doc_count":1,"s":{"min":3,"max":3}}]}},
                {"key":"Bonn","doc_count":1,"plan":{"buckets":[]}}]}}}"#);
        let t = table(&op, &answer).unwrap();
        assert_eq!(
            t.columns,
            ["all", "city", "doc_count", "plan", "doc_count_2", "s.min", "s.max"]
        );
        // a bucket without inner buckets keeps its row
        assert_eq!(t.rows.len(), 3);
        assert_eq!(t.rows[2][1].as_deref(), Some("Bonn"));
        let answer = doc(
            r#"{"aggregations":{"paid":{"doc_count":2,"sum":{"value":5,"value_as_string":"5 €"}},
            "m":{"buckets":[{"key":1,"key_as_string":"2026-12","doc_count":1}]},
            "c":{"after_key":{"a":1},"buckets":[{"key":{"a":1,"b":"x"},"doc_count":4}]},
            "f":{"buckets":{"old":{"doc_count":7}}}}}"#,
        );
        let t = table(&op, &answer).unwrap();
        assert_eq!(
            t.columns,
            ["paid.doc_count", "sum", "m", "doc_count", "c.a", "c.b", "f"]
        );
        assert_eq!(t.rows.len(), 4);
        assert_eq!(t.rows[0][1].as_deref(), Some("5 €"));
        assert_eq!(t.rows[3][6].as_deref(), Some("old"));
    }

    fn cluster() -> Cluster {
        let resolve = doc(r#"{"indices":[
            {"name":".ds-events-1","attributes":["hidden","open"],"data_stream":"events"},
            {"name":".kibana_1","attributes":["hidden","open"],"aliases":[".kibana"]},
            {"name":"customers","attributes":["open"]},
            {"name":"logs-2026.12.26","attributes":["open"]},{"name":"logs-2026.12.27","attributes":["open"]},
            {"name":"app-1","attributes":["open"]},{"name":"app-2","attributes":["open"]},{"name":"app-archive","attributes":["open"]},
            {"name":"orders-000001","aliases":["orders"],"attributes":["open"]}],
            "aliases":[{"name":"orders","indices":["orders-000001"]},{"name":".kibana","indices":[".kibana_1"]}],
            "data_streams":[{"name":"events","backing_indices":[".ds-events-1"]},{"name":"ilm-history-7","backing_indices":[]}]}"#);
        let mappings = doc(
            r#"{"customers":{"mappings":{"runtime":{"r":{"type":"keyword","script":{}}},"properties":{
              "name":{"type":"text","fields":{"raw":{"type":"keyword"}}},"mail":{"type":"alias","path":"email"},
              "email":{"type":"keyword","copy_to":["all"]},"address":{"properties":{"zip":{"type":"keyword"}}},
              "items":{"type":"nested","properties":{"sku":{"type":"keyword"}}}}}},
            "logs-2026.12.26":{"mappings":{"properties":{"code":{"type":"keyword"}}}},
            "logs-2026.12.27":{"mappings":{"properties":{"code":{"type":"long"},"new":{"type":"date"}}}},
            "orders-000001":{"mappings":{}}}"#,
        );
        let visible = doc(r#"{"aliases":[{"name":"orders"}],"data_streams":[{"name":"events"}]}"#);
        Cluster::parse(&resolve, &visible, &mappings).unwrap()
    }

    #[test]
    fn catalog_tables() {
        let c = cluster();
        let tables = c.tables();
        let names: Vec<(&str, TableKind)> = tables.iter().map(|t| (t.name.as_str(), t.kind)).collect();
        assert_eq!(
            names,
            [
                // `app-*` would also read app-archive
                ("app-1", TableKind::Index),
                ("app-2", TableKind::Index),
                ("app-archive", TableKind::Index),
                ("customers", TableKind::Index),
                ("events", TableKind::Stream),
                ("logs-*", TableKind::Series),
                ("orders", TableKind::Alias),
            ]
        );
        let fields = |name: &str| c.fields(tables.iter().find(|t| t.name == name).unwrap());
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(fields("logs-*"), [pair("code", "keyword | long"), pair("new", "date")]);
        assert_eq!(
            fields("customers"),
            [
                pair("name", "text (.raw)"),
                pair("mail", "alias of email"),
                pair("email", "keyword"),
                pair("address.zip", "keyword"),
                pair("items", "nested"),
                pair("items.sku", "keyword"),
                pair("r", "keyword"),
            ]
        );
        assert!(Cluster::parse(&doc("{}"), &doc("{}"), &doc("{}")).is_err());
        for (name, pattern) in [
            ("a-2026.12", Some("a-*")),
            ("a_1", Some("a_*")),
            ("a.b-000001", Some("a.b-*")),
            ("shop2", None),
            ("2026", None),
            ("a-b", None),
            ("a-", None),
        ] {
            assert_eq!(series_pattern(name).as_deref(), pattern, "{name}");
        }
    }

    #[test]
    fn errors() {
        let sort = r#"{"error":{"root_cause":[{"type":"illegal_argument_exception","reason":"Fielddata is disabled"}],"type":"search_phase_execution_exception","reason":"all shards failed","failed_shards":[{"reason":{"type":"query_shard_exception","reason":"x","caused_by":{"type":"y","reason":"bad date"}}}]},"status":400}"#;
        assert_eq!(
            error_text(sort),
            "illegal_argument_exception: Fielddata is disabled – bad date"
        );
        assert_eq!(error_text("<html>Bad Gateway</html>"), "<html>Bad Gateway</html>");
        let missing =
            r#"{"error":{"root_cause":[{"type":"index_not_found_exception","reason":"no such index [nope]"}]}}"#;
        assert_eq!(missing_index(&error_text(missing)), Some("nope"));
        assert!(is_access_denied(
            "security_exception: unable to authenticate user [x] for REST request [/]"
        ));
        assert!(transport_hint("(52) Empty reply from server", false).contains("require"));
        assert!(transport_hint("(52) Empty reply from server", true).is_empty());
    }
}
