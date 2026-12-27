//! Data rules of `Elasticsearch` modules (ADR 0083, 0085): indexes and fields AI assistants never read.
//! SECURITY-CRITICAL, the counterpart of `doc_rules` for search requests.
//!
//! Two parts, neither is enough alone:
//! - the **request** passes only with query and aggregation types that are listed here, and each names its fields one by
//!   one. A type that looks into fields it does not name (`query_string`, `more_like_this`, `highlight`, …) is refused;
//! - the **answer** is built anew from the parts we know, `_source` and `fields` without the excluded fields.
//!
//! The mapping says where else a value can be found: `alias` fields, `copy_to` targets, computed fields. `flattened`
//! fields and objects are refused as a whole – a search in them reads every value inside.

use std::collections::{BTreeMap, BTreeSet};

use molecp_core::data_rule::{DataRule, path_contains};

use crate::data_rules::{AiStatement, GrantTable, Reason, Refusal, Refused, refusal, unchecked, unclear};
use crate::elastic::{self, Cluster, MappedField, Operation, Request, SCHEMA};
use crate::mongo::{Doc, Fields};
use crate::structure_state::Names;

/// Top-level keys of a search in an index with excluded fields. Not here: `highlight`, `suggest`, `knn`, `rescore`, `explain`,
/// `retriever`, `indices_boost`.
const SEARCH_KEYS: [&str; 19] = [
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
    "collapse",
    "min_score",
    "track_total_hits",
    "track_scores",
    "post_filter",
    "search_after",
    "timeout",
    "terminate_after",
    "version",
];

/// `{"term": {"<field>": …}}`: every key is a field name.
const FIELD_QUERIES: [&str; 14] = [
    "term",
    "match",
    "match_phrase",
    "match_phrase_prefix",
    "match_bool_prefix",
    "prefix",
    "wildcard",
    "regexp",
    "fuzzy",
    "range",
    "terms",
    "geo_distance",
    "geo_bounding_box",
    "intervals",
];
/// Options next to the field name.
const QUERY_OPTIONS: [&str; 6] = [
    "boost",
    "_name",
    "distance",
    "distance_type",
    "validation_method",
    "ignore_unmapped",
];

/// Aggregations whose only field names are values of `field` (also deeper: `composite`, `multi_terms`, `weighted_avg`).
const FIELD_AGGREGATIONS: [&str; 26] = [
    "terms",
    "rare_terms",
    "multi_terms",
    "composite",
    "histogram",
    "date_histogram",
    "auto_date_histogram",
    "variable_width_histogram",
    "range",
    "date_range",
    "ip_range",
    "missing",
    "avg",
    "sum",
    "min",
    "max",
    "stats",
    "extended_stats",
    "value_count",
    "cardinality",
    "percentiles",
    "percentile_ranks",
    "median_absolute_deviation",
    "boxplot",
    "weighted_avg",
    "string_stats",
];
/// Work on the results of other aggregations, or name nothing.
const PLAIN_AGGREGATIONS: [&str; 14] = [
    "global",
    "reverse_nested",
    "avg_bucket",
    "sum_bucket",
    "min_bucket",
    "max_bucket",
    "stats_bucket",
    "extended_stats_bucket",
    "percentiles_bucket",
    "cumulative_sum",
    "cumulative_cardinality",
    "derivative",
    "serial_diff",
    "bucket_sort",
];

/// Metadata fields a request may name.
const META_FIELDS: [&str; 6] = ["_id", "_index", "_score", "_doc", "_count", "_key"];

/// Excluded fields of one or several indexes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Hidden {
    /// Counts at any depth.
    names: BTreeMap<String, Reason>,
    /// From the top of the document, with everything below.
    paths: BTreeMap<String, Reason>,
    /// Objects and `flattened` fields: not searchable as a whole.
    whole: BTreeSet<String>,
}

impl Hidden {
    fn is_empty(&self) -> bool {
        self.names.is_empty() && self.paths.is_empty()
    }

    fn reason(&self, path: &str) -> Option<&Reason> {
        let path = path.to_lowercase();
        let below = |p: &String| path == *p || path.strip_prefix(p.as_str()).is_some_and(|r| r.starts_with('.'));
        self.names
            .iter()
            .find(|(n, _)| path_contains(&path, n))
            .or_else(|| self.paths.iter().find(|(p, _)| below(p)))
            .map(|(_, r)| r)
    }

    fn add(&mut self, other: &Self) {
        self.names.extend(other.names.clone());
        self.paths.extend(other.paths.clone());
        self.whole.extend(other.whole.iter().cloned());
    }

    /// A field a request searches, sorts or groups by.
    fn open(&self, field: &str) -> Result<(), Refusal> {
        if let Some(reason) = self.reason(field) {
            return Err(refusal(field, reason.clone()));
        }
        if field.starts_with('_') && !field.contains('.') {
            return if META_FIELDS.contains(&field) {
                Ok(())
            } else {
                Err(unchecked(field, "a field of the server itself"))
            };
        }
        if field.is_empty() || field.contains('*') {
            return Err(unclear("Name each field – no * here.".into()));
        }
        if self.whole.contains(&field.to_lowercase()) {
            return Err(unclear(format!(
                "{field} is not available as a whole – name the field inside it (describe_table lists them)."
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Entry {
    closed: Option<Reason>,
    hidden: Hidden,
}

/// The rules of one module applied to its indexes as they are now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ElasticGuard {
    indexes: BTreeMap<String, Entry>,
    /// Every name a request can use (index, alias, data stream) → its indexes.
    names: BTreeMap<String, Vec<String>>,
    /// Tables of the catalog.
    tables: BTreeMap<String, Vec<String>>,
}

/// The structure for the confirmed state (`structure_state`): tables of the catalog with their fields. A rule that names
/// only indexes behind an alias or data stream stands for itself there – those come and go with every rollover.
pub fn names(cluster: &Cluster, rules: &[DataRule]) -> Names {
    let mut names = Names::default();
    let tables = cluster.tables();
    for table in &tables {
        names.insert_table(SCHEMA, &table.name, &cluster.fields(table));
    }
    let covers =
        |rule: &DataRule, name: &str| rule.matches_table(SCHEMA, name) || rule.column_in(SCHEMA, name).is_some();
    for rule in rules.iter().filter(|r| r.names_table()) {
        if tables.iter().any(|t| covers(rule, &t.name)) {
            continue;
        }
        let aliases = [&cluster.aliases, &cluster.streams].into_iter().flatten();
        let found: Vec<&String> = cluster
            .indexes
            .keys()
            .filter(|n| covers(rule, n))
            .chain(aliases.filter(|(n, _)| covers(rule, n)).flat_map(|(_, list)| list))
            .collect();
        if !found.is_empty() {
            let pattern = rule.text().split("->").next().unwrap_or_default();
            let fields: Vec<(String, String)> = found
                .iter()
                .filter_map(|n| cluster.indexes.get(*n)?.fields.as_ref())
                .flatten()
                .filter(|f| !f.sub && rule.matches_column(SCHEMA, pattern, &f.path))
                .map(|f| (f.path.clone(), f.kind.clone()))
                .collect();
            names.insert_table(SCHEMA, pattern, &fields);
        }
    }
    names
}

impl ElasticGuard {
    pub fn new(cluster: &Cluster, rules: &[DataRule], waiting: &Names) -> Self {
        let tables = cluster.tables();
        let mut guard = Self {
            tables: tables.iter().map(|t| (t.name.clone(), t.indexes.clone())).collect(),
            ..Self::default()
        };
        for (name, index) in &cluster.indexes {
            guard.names.insert(name.clone(), vec![name.clone()]);
            // every name the index can be meant by
            let mut called: Vec<&str> = vec![name];
            called.extend(index.aliases.iter().chain(&index.stream).map(String::as_str));
            called.extend(
                tables
                    .iter()
                    .filter(|t| t.indexes.contains(name))
                    .map(|t| t.name.as_str()),
            );
            for map in [&cluster.aliases, &cluster.streams] {
                called.extend(map.iter().filter(|(_, l)| l.contains(name)).map(|(n, _)| n.as_str()));
            }
            let mut entry = Entry::default();
            for rule in rules {
                let reason = || Reason::Rule(rule.text().to_owned());
                if called.iter().any(|n| rule.matches_table(SCHEMA, n)) {
                    entry.closed.get_or_insert_with(reason);
                }
                if let Some(field) = called.iter().find_map(|n| rule.column_in(SCHEMA, n)) {
                    entry.hidden.names.insert(field.to_owned(), reason());
                }
            }
            for table in &called {
                if waiting.table_is_new(SCHEMA, table) {
                    entry.closed.get_or_insert_with(|| Reason::Waiting((*table).to_owned()));
                }
            }
            match &index.fields {
                Some(fields) => {
                    for f in fields {
                        if called.iter().any(|t| waiting.has_column(SCHEMA, t, &f.path)) {
                            let reason = Reason::Waiting(format!("{name}->{}", f.path));
                            entry.hidden.paths.insert(f.path.to_lowercase(), reason);
                        }
                    }
                    hand_on(&mut entry.hidden, fields);
                }
                None => {
                    entry
                        .closed
                        .get_or_insert_with(|| Reason::Unchecked(format!("the mapping of {name} is not readable")));
                }
            }
            guard.indexes.insert(name.clone(), entry);
        }
        for map in [&cluster.aliases, &cluster.streams] {
            guard.names.extend(map.clone());
        }
        guard
    }

    /// Aliases and data streams that read a closed index – the stored catalog leaves them out.
    pub fn closed_views(&self) -> Vec<(String, String)> {
        self.tables
            .keys()
            .filter(|t| self.table_closed(t).is_some())
            .map(|t| (SCHEMA.to_owned(), t.clone()))
            .collect()
    }

    fn indexes_of(&self, table: &str) -> &[String] {
        self.tables
            .get(table)
            .or_else(|| self.names.get(table))
            .map_or(&[], Vec::as_slice)
    }

    pub fn table_closed(&self, table: &str) -> Option<Reason> {
        self.indexes_of(table).iter().find_map(|i| match self.indexes.get(i) {
            Some(entry) => entry.closed.clone(),
            None => Some(Reason::Unchecked(format!("{i} is not readable"))),
        })
    }

    /// Is this field excluded in one of the table's indexes?
    pub fn field_hidden(&self, table: &str, field: &str) -> bool {
        self.indexes_of(table)
            .iter()
            .filter_map(|i| self.indexes.get(i))
            .any(|e| e.hidden.reason(field).is_some())
    }

    /// The way of an assistant's request to the server: read-only check → rules.
    pub fn statement(&self, text: &str) -> Result<AiStatement, Refused> {
        let request = elastic::parse(text).map_err(|r| Refused::ReadOnly(r.message))?;
        self.check(&request).map_err(Refused::Rules)?;
        Ok(AiStatement::checked(request.text()))
    }

    /// The answer of a checked request without the excluded fields. `true`: the index has excluded fields (not whether one
    /// was there).
    pub fn strip(&self, request: &Request, answer: &Doc) -> Result<(Doc, bool), String> {
        let hidden = self.check(request).map_err(|r| r.text)?;
        if hidden.is_empty() {
            return Ok((answer.clone(), false));
        }
        let unknown = || "the answer could not be checked".to_owned();
        let mut out = Fields::new();
        match &request.op {
            Operation::Search { .. } => {
                let hits = answer
                    .get("hits")
                    .and_then(|h| h.get("hits"))
                    .and_then(Doc::as_array)
                    .ok_or_else(unknown)?;
                let hits = hits.iter().map(|h| strip_hit(h, &hidden)).collect();
                out.push(("hits".into(), Doc::Object(vec![("hits".into(), Doc::Array(hits))])));
                // only values of fields the request named, and those are checked
                if let Some(aggs) = answer.get("aggregations") {
                    out.push(("aggregations".into(), aggs.clone()));
                }
            }
            Operation::Get { .. } => return Ok((strip_hit(answer, &hidden), true)),
            Operation::Count { .. } => out.push(("count".into(), answer.get("count").ok_or_else(unknown)?.clone())),
            _ => return Err(unknown()),
        }
        Ok((Doc::Object(out), true))
    }

    /// The excluded fields of everything a target reads.
    fn target(&self, target: &str) -> Result<Hidden, Refusal> {
        let mut hidden = Hidden::default();
        for part in target.split(',') {
            if part.starts_with('.') {
                return Err(unchecked(part, "the server's own indexes"));
            }
            let not_found = || {
                unclear(format!(
                    "{part} was not found – find_data lists the indexes, names are case-sensitive."
                ))
            };
            let found: Vec<&String> = if part.contains('*') {
                self.names
                    .iter()
                    .filter(|(name, _)| !name.starts_with('.') && fits(part, name))
                    .flat_map(|(_, indexes)| indexes)
                    .collect()
            } else {
                self.names.get(part).into_iter().flatten().collect()
            };
            if found.is_empty() {
                return Err(not_found());
            }
            for index in found {
                let entry = self.indexes.get(index).ok_or_else(not_found)?;
                if let Some(reason) = &entry.closed {
                    let mut refused = refusal(part, reason.clone());
                    if part.contains('*') {
                        refused.text.push_str(" Name the indexes you need.");
                    }
                    return Err(refused);
                }
                hidden.add(&entry.hidden);
            }
        }
        Ok(hidden)
    }

    fn check(&self, request: &Request) -> Result<Hidden, Refusal> {
        let body = match &request.op {
            Operation::Search { body } | Operation::Count { body } => body,
            Operation::Get { .. } => {
                let hidden = self.target(request.target.as_deref().unwrap_or_default())?;
                return hidden.open("_id").map(|()| hidden);
            }
            // they print names of excluded indexes and fields
            _ => {
                return Err(unclear(
                    "Not available here – find_data lists the indexes, describe_table the fields.".into(),
                ));
            }
        };
        let hidden = self.target(request.target.as_deref().unwrap_or_default())?;
        if hidden.is_empty() {
            other_index(&Doc::Object(body.clone()))?;
            return Ok(hidden);
        }
        for (key, value) in body {
            if !SEARCH_KEYS.contains(&key.as_str()) {
                return Err(not_here(key));
            }
            match key.as_str() {
                "query" | "post_filter" => query(value, &hidden)?,
                "aggs" | "aggregations" => aggregations(value, &hidden)?,
                "sort" => sort(value, &hidden)?,
                "_source" => source(value, &hidden)?,
                // a pattern is fine: the answer loses the excluded ones
                "fields" => field_list(value, &hidden, true)?,
                "docvalue_fields" | "stored_fields" => field_list(value, &hidden, false)?,
                "collapse" => match value.as_object() {
                    Some([(name, Doc::String(field))]) if name == "field" => hidden.open(field)?,
                    _ => return Err(unclear("“collapse” takes only a field here.".into())),
                },
                _ => {}
            }
        }
        Ok(hidden)
    }
}

fn fits(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = parts.next().and_then(|head| name.strip_prefix(head)) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Fields that show the value of an excluded one: aliases, `copy_to` targets, computed fields – until nothing changes.
fn hand_on(hidden: &mut Hidden, fields: &[MappedField]) {
    hidden.whole = fields
        .iter()
        .filter(|f| matches!(f.kind.as_str(), "object" | "nested" | "flattened" | "passthrough"))
        .map(|f| f.path.to_lowercase())
        .collect();
    loop {
        let before = hidden.paths.len();
        for f in fields {
            let own = hidden.reason(&f.path).cloned();
            if let Some(reason) = &own {
                for target in &f.copy_to {
                    hidden
                        .paths
                        .entry(target.to_lowercase())
                        .or_insert_with(|| reason.clone());
                }
                continue;
            }
            let through = f.alias.as_deref().and_then(|p| hidden.reason(p)).cloned();
            let computed = (f.computed && !hidden.is_empty())
                .then(|| Reason::Unchecked(format!("{} is computed from other fields", f.path)));
            if let Some(reason) = through.or(computed) {
                hidden.paths.insert(f.path.to_lowercase(), reason);
            }
        }
        if hidden.paths.len() == before {
            return;
        }
    }
}

fn not_here(what: &str) -> Refusal {
    unclear(format!(
        "“{what}” is not available for an index with excluded fields – use plain queries and aggregations that name their fields."
    ))
}

/// Queries that read a document of another index (`terms` lookup, `geo_shape`, `percolate`, `more_like_this`).
fn other_index(value: &Doc) -> Result<(), Refusal> {
    match value {
        Doc::Object(pairs) => pairs.iter().try_for_each(|(key, inner)| {
            if matches!(key.as_str(), "index" | "_index") && inner.as_str().is_some() {
                return Err(unclear(
                    "A query cannot read from another index here – name all indexes in the path.".into(),
                ));
            }
            other_index(inner)
        }),
        Doc::Array(items) => items.iter().try_for_each(other_index),
        _ => Ok(()),
    }
}

type Typed<'d> = (&'d str, &'d [(String, Doc)]);

/// `{"<type>": {…}}`
fn typed<'d>(value: &'d Doc, what: &str) -> Result<Typed<'d>, Refusal> {
    match value.as_object() {
        Some([(name, inner)]) => inner
            .as_object()
            .map(|inner| (name.as_str(), inner))
            .ok_or_else(|| unclear(format!("“{name}” needs an object {{…}}."))),
        _ => Err(unclear(format!("A {what} is an object with one key."))),
    }
}

fn text_field(value: &Doc, hidden: &Hidden) -> Result<(), Refusal> {
    match value {
        Doc::String(field) => hidden.open(field),
        _ => Err(unclear("A field is given by its name.".into())),
    }
}

fn query(value: &Doc, hidden: &Hidden) -> Result<(), Refusal> {
    let (name, body) = typed(value, "query")?;
    let each = |value: &Doc| match value {
        Doc::Array(list) => list.iter().try_for_each(|q| query(q, hidden)),
        one => query(one, hidden),
    };
    // keys of a compound query: inner queries, field names, or plain options
    let parts = |queries: &[&str], fields: &[&str], options: &[&str]| {
        body.iter().try_for_each(|(key, inner)| {
            if queries.contains(&key.as_str()) {
                each(inner)
            } else if fields.contains(&key.as_str()) {
                text_field(inner, hidden)
            } else if (options.contains(&key.as_str()) || matches!(key.as_str(), "boost" | "_name"))
                && !inner.is_object()
            {
                Ok(())
            } else {
                Err(not_here(key))
            }
        })
    };
    match name {
        "match_all" | "match_none" => parts(&[], &[], &[]),
        "ids" => {
            hidden.open("_id")?;
            parts(&[], &[], &["values"])
        }
        "exists" => parts(&[], &["field"], &[]),
        "bool" => parts(
            &["must", "filter", "should", "must_not"],
            &[],
            &["minimum_should_match", "adjust_pure_negative"],
        ),
        "constant_score" => parts(&["filter"], &[], &[]),
        "dis_max" => parts(&["queries"], &[], &["tie_breaker"]),
        "boosting" => parts(&["positive", "negative"], &[], &["negative_boost"]),
        "nested" => {
            for (key, inner) in body {
                match (key.as_str(), inner) {
                    ("query", q) => query(q, hidden)?,
                    // an object by its nature – only its name can be excluded
                    ("path", Doc::String(path)) => {
                        if let Some(reason) = hidden.reason(path) {
                            return Err(refusal(path, reason.clone()));
                        }
                    }
                    ("score_mode" | "ignore_unmapped" | "boost" | "_name", _) => {}
                    _ => return Err(not_here(key)),
                }
            }
            Ok(())
        }
        "has_child" => parts(
            &["query"],
            &[],
            &["type", "score_mode", "min_children", "max_children", "ignore_unmapped"],
        ),
        "has_parent" => parts(&["query"], &[], &["parent_type", "score", "ignore_unmapped"]),
        "multi_match" | "combined_fields" => {
            // without `fields` it searches all of them
            let Some(list) = body.iter().find(|(k, _)| k == "fields").and_then(|(_, v)| v.as_array()) else {
                return Err(unclear(format!("“{name}” needs “fields”: a list of field names.")));
            };
            if list.is_empty() {
                return Err(unclear(format!("“{name}” needs “fields”: a list of field names.")));
            }
            for field in list {
                let field = field.as_str().unwrap_or_default();
                hidden.open(field.split('^').next().unwrap_or_default())?;
            }
            match body
                .iter()
                .find(|(k, v)| k != "fields" && (v.is_object() || v.is_array()))
            {
                Some((key, _)) => Err(not_here(key)),
                None => Ok(()),
            }
        }
        // `intervals` may use the text of another field
        _ if FIELD_QUERIES.contains(&name) => {
            for (key, inner) in body {
                // a field may have the name of an option – the excluded one never passes as one
                if QUERY_OPTIONS.contains(&key.as_str()) && hidden.reason(key).is_none() && !inner.is_object() {
                    continue;
                }
                hidden.open(key)?;
                // a lookup reads the values from a document of another index
                if name == "terms" && !inner.is_array() {
                    return Err(unclear("“terms” takes a list of values here.".into()));
                }
                no_field_inside(inner)?;
            }
            Ok(())
        }
        _ => Err(not_here(name)),
    }
}

/// Parameters of a field query name no other field (`use_field` of `intervals`, `indexed_shape`).
fn no_field_inside(value: &Doc) -> Result<(), Refusal> {
    match value {
        Doc::Object(pairs) => pairs.iter().try_for_each(|(key, inner)| {
            if matches!(
                key.as_str(),
                "field" | "use_field" | "fields" | "path" | "index" | "indexed_shape"
            ) {
                return Err(not_here(key));
            }
            no_field_inside(inner)
        }),
        Doc::Array(items) => items.iter().try_for_each(no_field_inside),
        _ => Ok(()),
    }
}

fn aggregations(value: &Doc, hidden: &Hidden) -> Result<(), Refusal> {
    for (_, aggregation) in value
        .as_object()
        .ok_or_else(|| unclear("“aggs” is an object: name → aggregation.".into()))?
    {
        let parts = aggregation
            .as_object()
            .ok_or_else(|| unclear("An aggregation is an object.".into()))?;
        for (kind, body) in parts {
            match kind.as_str() {
                "aggs" | "aggregations" => aggregations(body, hidden)?,
                "meta" => {}
                "filter" => query(body, hidden)?,
                "filters" => {
                    for (key, inner) in body.as_object().unwrap_or_default() {
                        match (key.as_str(), inner) {
                            ("filters", Doc::Object(named)) => named.iter().try_for_each(|(_, q)| query(q, hidden))?,
                            ("filters", Doc::Array(list)) => list.iter().try_for_each(|q| query(q, hidden))?,
                            ("other_bucket" | "other_bucket_key", _) => {}
                            _ => return Err(not_here(key)),
                        }
                    }
                }
                "nested" => match body.as_object() {
                    Some([(key, Doc::String(path))]) if key == "path" => {
                        if let Some(reason) = hidden.reason(path) {
                            return Err(refusal(path, reason.clone()));
                        }
                    }
                    _ => return Err(unclear("“nested” takes only a path.".into())),
                },
                k if FIELD_AGGREGATIONS.contains(&k) => fields_inside(body, hidden)?,
                k if PLAIN_AGGREGATIONS.contains(&k) => {}
                other => return Err(not_here(other)),
            }
        }
    }
    Ok(())
}

/// Every `field` anywhere in an aggregation's parameters.
fn fields_inside(value: &Doc, hidden: &Hidden) -> Result<(), Refusal> {
    match value {
        Doc::Object(pairs) => pairs.iter().try_for_each(|(key, inner)| match key.as_str() {
            "field" => text_field(inner, hidden),
            "fields" | "path" | "background_filter" | "index" => Err(not_here(key)),
            _ => fields_inside(inner, hidden),
        }),
        Doc::Array(items) => items.iter().try_for_each(|v| fields_inside(v, hidden)),
        _ => Ok(()),
    }
}

fn sort(value: &Doc, hidden: &Hidden) -> Result<(), Refusal> {
    let one = |value: &Doc| match value {
        Doc::String(field) => hidden.open(field),
        Doc::Object(pairs) => pairs.iter().try_for_each(|(field, options)| {
            hidden.open(field)?;
            // `nested: {path, filter}` may ask for another field
            let plain = options
                .as_object()
                .is_none_or(|o| o.iter().all(|(_, v)| !v.is_object() && !v.is_array()));
            if plain {
                Ok(())
            } else {
                Err(unclear("“sort” takes only a field and its order here.".into()))
            }
        }),
        _ => Err(unclear("“sort” is a list of fields.".into())),
    };
    match value {
        Doc::Array(list) => list.iter().try_for_each(one),
        other => one(other),
    }
}

/// `_source`: the answer loses the excluded fields anyway – naming one is an error so nobody takes it for empty.
fn source(value: &Doc, hidden: &Hidden) -> Result<(), Refusal> {
    let named = |value: &Doc| {
        let list = match value {
            Doc::Array(list) => list.as_slice(),
            one => std::slice::from_ref(one),
        };
        list.iter()
            .filter_map(Doc::as_str)
            .find_map(|f| hidden.reason(f).map(|r| refusal(f, r.clone())))
            .map_or(Ok(()), Err)
    };
    match value {
        Doc::Object(pairs) => pairs.iter().try_for_each(|(key, inner)| match key.as_str() {
            "includes" | "include" => named(inner),
            "excludes" | "exclude" => Ok(()),
            _ => Err(not_here(key)),
        }),
        Doc::Bool(_) => Ok(()),
        other => named(other),
    }
}

fn field_list(value: &Doc, hidden: &Hidden, patterns: bool) -> Result<(), Refusal> {
    let list = match value {
        Doc::Array(list) => list.as_slice(),
        one => std::slice::from_ref(one),
    };
    list.iter().try_for_each(|item| {
        let name = item
            .as_str()
            .or_else(|| item.get("field").and_then(Doc::as_str))
            .ok_or_else(|| unclear("A field is given by its name.".into()))?;
        if patterns && name.contains('*') {
            return Ok(());
        }
        hidden.open(name)
    })
}

/// A document with only the parts we know.
fn strip_hit(hit: &Doc, hidden: &Hidden) -> Doc {
    let mut out = Fields::new();
    for (key, value) in hit.as_object().unwrap_or_default() {
        match key.as_str() {
            "_id" if hidden.reason("_id").is_some() => {}
            "_index" | "_id" | "_score" | "found" | "_version" | "sort" => out.push((key.clone(), value.clone())),
            "_source" | "fields" => {
                let mut value = value.clone();
                strip_value(&mut value, "", hidden);
                out.push((key.clone(), value));
            }
            _ => {}
        }
    }
    Doc::Object(out)
}

fn strip_value(value: &mut Doc, path: &str, hidden: &Hidden) {
    match value {
        Doc::Object(fields) => {
            let below = |name: &str| {
                if path.is_empty() {
                    name.to_owned()
                } else {
                    format!("{path}.{name}")
                }
            };
            fields.retain(|(name, _)| hidden.reason(&below(name)).is_none());
            for (name, inner) in fields {
                strip_value(inner, &below(name), hidden);
            }
        }
        Doc::Array(items) => items.iter_mut().for_each(|v| strip_value(v, path, hidden)),
        _ => {}
    }
}

/// A role that reads only what the rules leave open. MoleCP never runs it.
pub fn role(tables: &[GrantTable], rules: &[DataRule]) -> String {
    let words = |list: &[String]| Doc::Array(list.iter().map(|s| Doc::String(s.clone())).collect()).to_string();
    let mut open = Vec::new();
    let mut partly = Vec::new();
    for t in tables {
        if rules.iter().any(|r| r.matches_table(SCHEMA, &t.table)) {
            continue;
        }
        let mut except: Vec<String> = rules
            .iter()
            .filter_map(|r| r.column_in(SCHEMA, &t.table))
            .flat_map(|f| {
                let mapped = t.columns.iter().filter(|c| path_contains(&c.to_lowercase(), f));
                mapped.flat_map(|c| [c.clone(), format!("{c}.*")]).collect::<Vec<_>>()
            })
            .collect();
        except.sort();
        except.dedup();
        if except.is_empty() {
            open.push(t.table.clone());
        } else {
            partly.push(format!(
                "    {{ \"names\": {}, \"privileges\": [\"read\", \"view_index_metadata\"],\n      \"field_security\": \
                 {{ \"grant\": [\"*\"], \"except\": {} }} }}",
                words(std::slice::from_ref(&t.table)),
                words(&except)
            ));
        }
    }
    let mut lines = Vec::new();
    if !open.is_empty() {
        lines.push(format!(
            "    {{ \"names\": {}, \"privileges\": [\"read\", \"view_index_metadata\"] }}",
            words(&open)
        ));
    }
    lines.extend(partly.iter().cloned());
    let note = if partly.is_empty() {
        ""
    } else {
        "# field_security needs a Platinum or Enterprise license – without it leave these indexes out.\n\
         # Fields that receive values through copy_to must be added to “except” by hand.\n"
    };
    format!(
        "# A role for AI assistants (Kibana → Dev Tools, as an administrator). Then create a user or an API key with it\n\
         # and use that login in MoleCP.\n{note}PUT _security/role/ai_reader\n{{\n  \"indices\": [\n{}\n  ]\n}}\n",
        lines.join(",\n")
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use molecp_core::models::DatabaseEngine;

    fn rules(list: &[&str]) -> Vec<DataRule> {
        list.iter()
            .map(|r| DataRule::parse_for(r, DatabaseEngine::Elasticsearch).unwrap())
            .collect()
    }

    fn doc(json: &str) -> Doc {
        Doc::parse_plain(json).unwrap()
    }

    fn cluster() -> Cluster {
        let customers = r#"{"mappings":{
          "runtime":{"initial":{"type":"keyword","script":{"source":"x"}}},
          "properties":{
            "name":{"type":"text","fields":{"keyword":{"type":"keyword"}}},
            "email":{"type":"keyword","copy_to":["search_all"],"fields":{"text":{"type":"text"}}},
            "search_all":{"type":"text"},"mail":{"type":"alias","path":"email"},"all_alias":{"type":"alias","path":"search_all"},
            "city":{"type":"keyword"},"plan":{"type":"keyword"},"since":{"type":"date"},
            "address":{"properties":{"zip":{"type":"keyword"},"street":{"type":"text"}}},
            "contacts":{"type":"nested","properties":{"kind":{"type":"keyword"},"email":{"type":"keyword"}}},
            "labels":{"type":"flattened"}}}}"#;
        let orders = r#"{"mappings":{"properties":{"customer":{"type":"integer"},"total":{"type":"double"},"status":{"type":"keyword"}}}}"#;
        let mappings = doc(&format!(
            r#"{{"customers":{customers},"orders-000001":{orders},"orders-000002":{orders},"cards-000001":{orders},
            ".ds-events-1":{orders},"notes":{orders}}}"#
        ));
        let resolve = doc(
            r#"{"indices":[{"name":"customers","attributes":["open"],"aliases":["everything"]},
            {"name":"orders-000001","attributes":["open"],"aliases":["orders"]},{"name":"orders-000002","attributes":["open"],"aliases":["orders","everything"]},
            {"name":"cards-000001","attributes":["open"],"aliases":["cards","mixed"]},{"name":"notes","attributes":["open"],"aliases":["mixed"]},
            {"name":".ds-events-1","attributes":["hidden","open"],"data_stream":"events"},{"name":"broken","attributes":["closed"]}],
            "aliases":[{"name":"orders","indices":["orders-000001","orders-000002"]},{"name":"everything","indices":["customers","orders-000002"]},
            {"name":"cards","indices":["cards-000001"]},{"name":"mixed","indices":["cards-000001","notes"]}],
            "data_streams":[{"name":"events","backing_indices":[".ds-events-1"]}]}"#,
        );
        Cluster::parse(&resolve, &resolve, &mappings).unwrap()
    }

    fn guard() -> ElasticGuard {
        ElasticGuard::new(&cluster(), &rules(&["*->email", "cards"]), &Names::default())
    }

    #[test]
    fn requests() {
        // for `*->email` alone every index has excluded fields; this one leaves orders without any
        let g = ElasticGuard::new(
            &cluster(),
            &rules(&["customers->email", "cards", "events->status"]),
            &Names::default(),
        );
        let ways = include_str!("../tests/data_rules/elastic.txt");
        let mut wrong = Vec::new();
        for line in ways.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (expected, text) = line.split_once('|').unwrap();
            elastic::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            if g.statement(text).is_ok() != (expected == "yes") {
                wrong.push(line);
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn answers_lose_excluded_fields() {
        let g = guard();
        let request = elastic::parse("GET customers/_search").unwrap();
        let answer = doc(
            r#"{"took":1,"profile":{"x":"secret"},"hits":{"hits":[{"_index":"customers","_id":"1","_score":1,"_explanation":{"email":"secret"},
            "_source":{"name":"M","Email":"secret","contact.email":"secret","a":{"email":{"x":"secret"},"b":[{"email":"secret","c":1}]},
              "labels":{"email":"secret","s":"web"},"search_all":"secret"},
            "fields":{"mail":["secret"],"search_all.x":["secret"],"email.text":["secret"],"all_alias":["secret"],"initial":["secret"],"plan":["pro"],
              "contacts":[{"kind":["b"],"email":["secret"]}]},"highlight":{"email":["secret"]},"inner_hits":{"email":"secret"}}]},
            "aggregations":{"n":{"value":1}}}"#,
        );
        let (out, limited) = g.strip(&request, &answer).unwrap();
        let text = out.to_string();
        assert!(limited && !text.contains("secret"), "{text}");
        for kept in [
            "\"name\":\"M\"",
            "\"c\":1",
            "\"s\":\"web\"",
            "\"plan\":[\"pro\"]",
            "\"kind\":[\"b\"]",
            "aggregations",
        ] {
            assert!(text.contains(kept), "{kept}: {text}");
        }
        let get = elastic::parse("GET customers/_doc/1").unwrap();
        let answer = doc(r#"{"_id":"1","found":true,"_source":{"email":"secret","plan":"pro"},"_ignored":["email"]}"#);
        assert_eq!(
            g.strip(&get, &answer).unwrap().0.to_string(),
            r#"{"_id":"1","found":true,"_source":{"plan":"pro"}}"#
        );
    }

    /// Fields named like an option of a query, or the document id itself.
    #[test]
    fn unusual_field_names() {
        let g = ElasticGuard::new(
            &cluster(),
            &rules(&["orders->distance", "orders->boost", "orders->_id"]),
            &Names::default(),
        );
        let ok = |body: &str| g.statement(&format!("GET orders/_search {body}")).is_ok();
        assert!(ok("{query: {term: {status: 'paid', _name: 'x'}}}"));
        for refused in [
            "{query: {range: {distance: {gte: 5}}}}",
            "{query: {term: {distance: 5}}}",
            "{query: {term: {boost: {value: 5}}}}",
            "{query: {term: {_name: {value: 5}}}}",
            "{query: {ids: {values: ['1']}}}",
            "{query: {prefix: {_id: '1'}}}",
            "{sort: ['_id']}",
        ] {
            assert!(!ok(refused), "{refused}");
        }
        assert!(g.statement("GET orders/_doc/1").is_err());
        let request = elastic::parse("GET orders/_search").unwrap();
        let answer =
            doc(r#"{"hits":{"hits":[{"_index":"orders","_id":"secret","_source":{"distance":1,"status":"paid"}}]}}"#);
        let text = g.strip(&request, &answer).unwrap().0.to_string();
        assert!(
            text.contains("paid") && !text.contains("secret") && !text.contains("distance"),
            "{text}"
        );
    }

    #[test]
    fn names_of_an_index() {
        let g = guard();
        // the alias closes its index and with it every other alias of it – but not the rest of those
        assert!(g.table_closed("cards").is_some() && g.table_closed("mixed").is_some());
        assert!(g.statement("GET cards-000001/_search").is_err() && g.statement("GET notes/_search").is_ok());
        assert!(g.table_closed("broken").is_some() && g.table_closed("orders").is_none());
        let g = ElasticGuard::new(&cluster(), &rules(&["orders-*->total", "events"]), &Names::default());
        assert!(g.field_hidden("orders", "total") && g.field_hidden("everything", "total"));
        assert!(!g.field_hidden("customers", "total") && g.table_closed("events").is_some());
        assert!(g.statement("GET .ds-events-1/_search").is_err());
        assert!(fits("a*c*", "abcd") && fits("*", "x") && !fits("a*c", "abcd") && !fits("ab*ba", "aba"));
        assert!(!fits("b*", "abc") && fits("a*b*b", "abab") && fits("abc", "abc"));
    }

    #[test]
    fn waiting_and_lost() {
        use crate::structure_state::compare;
        let own = rules(&["customers->email"]);
        let before = names(&cluster(), &own);
        let mut after = cluster();
        let fields = after.indexes.get_mut("customers").unwrap().fields.as_mut().unwrap();
        fields.retain(|f| !f.path.contains("email"));
        fields.push(MappedField {
            path: "contact_address".into(),
            kind: "keyword".into(),
            ..MappedField::default()
        });
        let change = compare(&before, &names(&after, &own), &own, false);
        // the same when the rule names an index that is only listed under its alias
        let renamed = |c: &mut Cluster| {
            let index = c.indexes.remove("customers").unwrap();
            c.indexes.insert("customers-v1".into(), index);
            c.aliases
                .insert("everything".into(), vec!["customers-v1".into(), "orders-000002".into()]);
        };
        let (mut old, mut new) = (cluster(), after.clone());
        renamed(&mut old);
        renamed(&mut new);
        let v1 = rules(&["customers-v*->email"]);
        assert_eq!(compare(&names(&old, &v1), &names(&new, &v1), &v1, false).lost.len(), 2);
        assert_eq!(change.lost.len(), 2, "{:?}", change.lost);
        let g = ElasticGuard::new(&after, &own, &change.waiting);
        assert!(g.field_hidden("customers", "contact_address"));
        assert!(
            g.statement("GET customers/_count {query: {exists: {field: 'contact_address'}}}")
                .is_err()
        );
        assert!(
            g.statement("GET customers/_count {query: {exists: {field: 'plan'}}}")
                .is_ok()
        );
        // a rollover is no change
        let own = rules(&["orders-*", "cards-0*->total"]);
        let before = names(&cluster(), &own);
        assert!(before.unmatched(&own).is_empty(), "{before:?}");
        let mut after = cluster();
        let index = after.indexes.remove("orders-000001").unwrap();
        after.indexes.insert("orders-000003".into(), index);
        after
            .aliases
            .insert("orders".into(), vec!["orders-000002".into(), "orders-000003".into()]);
        assert_eq!(names(&after, &own), before);
    }

    #[test]
    fn role_text() {
        let table = |name: &str, columns: &[&str]| GrantTable {
            schema: SCHEMA.into(),
            table: name.into(),
            view: false,
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
        };
        let list = [
            table("orders", &["total"]),
            table("cards", &["x"]),
            table("customers", &["email", "contacts.email", "city"]),
        ];
        let text = role(&list, &rules(&["cards", "*->email"]));
        assert!(
            text.contains(r#""names": ["orders"]"#) && !text.contains("cards"),
            "{text}"
        );
        assert!(
            text.contains(r#""except": ["contacts.email","contacts.email.*","email","email.*"]"#),
            "{text}"
        );
    }
}
