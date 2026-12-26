//! Data rules of `MongoDB` modules (ADR 0083 addendum 2026-12-26): collections and fields AI assistants never read.
//! SECURITY-CRITICAL, the counterpart of `data_rules` for requests that are documents.
//!
//! A field rule means the field at any depth of a document (`email` also in `contact.email`). Two parts, neither is
//! enough alone:
//! - the **request** is refused when it names an excluded field (filter, sort, `$path`, `$lookup` field, …) or uses an
//!   operator that takes names or whole documents apart (`$objectToArray`, `$getField`, `$toString`, …). Only listed
//!   operators and stages pass – so a value can never leave its name;
//! - the **answer** loses the excluded fields at every depth. `find({})` therefore works, unlike `SELECT *`.
//!
//! The request itself is never changed. Server errors are cut before the first document they print.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use molecp_core::data_rule::DataRule;

use crate::data_rules::{AiStatement, GrantTable, Reason, Refusal, Refused, refusal, unchecked, unclear};
use crate::mongo::{self, Doc, Fields, Operation, Request};
use crate::structure_state::Names;

/// One collection or view of the structure operation (`mongo::structure`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Collection {
    pub database: String,
    pub name: String,
    pub view: bool,
    /// A view's source and pipeline (JSON); `None` = the login may not read them.
    pub definition: Option<(String, String)>,
}

/// Databases of the server itself: other clients' statements, the replication log with every write.
const SYSTEM_DATABASES: [&str; 3] = ["admin", "config", "local"];

/// Stages a request may use on every collection; what they read besides is found by [`touched`].
const STAGES: [&str; 21] = [
    "$match",
    "$project",
    "$addFields",
    "$set",
    "$unset",
    "$group",
    "$sort",
    "$limit",
    "$skip",
    "$unwind",
    "$count",
    "$sortByCount",
    "$lookup",
    "$graphLookup",
    "$unionWith",
    "$facet",
    "$replaceRoot",
    "$replaceWith",
    "$sample",
    "$bucket",
    "$bucketAuto",
];
/// Further stages that read only their own collection – not where a field is excluded.
const OPEN_STAGES: [&str; 8] = [
    "$setWindowFields",
    "$densify",
    "$fill",
    "$geoNear",
    "$redact",
    "$search",
    "$searchMeta",
    "$vectorSearch",
];

/// Operators for collections with excluded fields: none makes a value of a name, a name of a value, or a text or number
/// of a whole document. Not here on purpose: `$objectToArray`, `$arrayToObject`, `$getField`, `$setField`, `$unsetField`,
/// `$toString`, `$convert`, `$bsonSize`, `$toHashedIndexKey`, `$meta`, `$text`, `$jsonSchema`.
pub const OPERATORS: &[&str] = &[
    // values in Extended JSON
    "$oid",
    "$date",
    "$numberLong",
    "$numberInt",
    "$numberDouble",
    "$numberDecimal",
    "$uuid",
    "$binary",
    "$timestamp",
    "$minKey",
    "$maxKey",
    "$regularExpression",
    // query
    "$eq",
    "$ne",
    "$gt",
    "$gte",
    "$lt",
    "$lte",
    "$in",
    "$nin",
    "$and",
    "$or",
    "$nor",
    "$not",
    "$exists",
    "$type",
    "$expr",
    "$mod",
    "$regex",
    "$options",
    "$all",
    "$elemMatch",
    "$size",
    "$geoWithin",
    "$geoIntersects",
    "$near",
    "$nearSphere",
    "$geometry",
    "$maxDistance",
    "$minDistance",
    "$box",
    "$center",
    "$centerSphere",
    "$polygon",
    // numbers
    "$abs",
    "$add",
    "$ceil",
    "$divide",
    "$exp",
    "$floor",
    "$ln",
    "$log",
    "$log10",
    "$multiply",
    "$pow",
    "$round",
    "$sqrt",
    "$subtract",
    "$trunc",
    "$toInt",
    "$toLong",
    "$toDouble",
    "$toDecimal",
    "$toBool",
    "$isNumber",
    // comparison, conditions
    "$cmp",
    "$cond",
    "$ifNull",
    "$switch",
    "$literal",
    "$let",
    // arrays and sets
    "$arrayElemAt",
    "$concatArrays",
    "$filter",
    "$first",
    "$last",
    "$firstN",
    "$lastN",
    "$maxN",
    "$minN",
    "$indexOfArray",
    "$isArray",
    "$map",
    "$range",
    "$reduce",
    "$reverseArray",
    "$slice",
    "$sortArray",
    "$zip",
    "$setDifference",
    "$setEquals",
    "$setIntersection",
    "$setIsSubset",
    "$setUnion",
    "$anyElementTrue",
    "$allElementsTrue",
    // text
    "$concat",
    "$indexOfBytes",
    "$indexOfCP",
    "$ltrim",
    "$rtrim",
    "$trim",
    "$regexFind",
    "$regexFindAll",
    "$regexMatch",
    "$replaceOne",
    "$replaceAll",
    "$split",
    "$strLenBytes",
    "$strLenCP",
    "$strcasecmp",
    "$substr",
    "$substrBytes",
    "$substrCP",
    "$toLower",
    "$toUpper",
    // dates
    "$dateAdd",
    "$dateDiff",
    "$dateFromParts",
    "$dateFromString",
    "$dateSubtract",
    "$dateToParts",
    "$dateToString",
    "$dateTrunc",
    "$dayOfMonth",
    "$dayOfWeek",
    "$dayOfYear",
    "$hour",
    "$isoDayOfWeek",
    "$isoWeek",
    "$isoWeekYear",
    "$millisecond",
    "$minute",
    "$month",
    "$second",
    "$toDate",
    "$week",
    "$year",
    // accumulators
    "$addToSet",
    "$avg",
    "$bottom",
    "$bottomN",
    "$count",
    "$max",
    "$median",
    "$mergeObjects",
    "$min",
    "$percentile",
    "$push",
    "$stdDevPop",
    "$stdDevSamp",
    "$sum",
    "$top",
    "$topN",
];

/// Arguments that name a field without `$`.
const PATH_KEYS: [&str; 4] = ["localField", "foreignField", "connectFromField", "connectToField"];

/// Excluded field names (lower case) and why.
type Hidden = BTreeMap<String, Reason>;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Entry {
    closed: Option<Reason>,
    hidden: Hidden,
}

/// The rules of one module applied to its collections as they are now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DocGuard {
    /// By database and collection.
    entries: BTreeMap<(String, String), Entry>,
    views: Vec<(String, String)>,
}

/// The collections by name for the confirmed state (`structure_state`). Fields are not part of a structure; the fields of
/// rules that name a collection stand in for them – so a collection that is dropped or renamed counts as lost.
pub fn names(collections: &[Collection], rules: &[DataRule]) -> Names {
    let mut names = Names::default();
    for c in collections {
        let fields: Vec<(String, String)> = rules
            .iter()
            .filter(|r| r.names_table())
            .filter_map(|r| r.column_in(&c.database, &c.name))
            .map(|f| (f.to_owned(), "field".to_owned()))
            .collect();
        names.insert_table(&c.database, &c.name, &fields);
    }
    names
}

impl DocGuard {
    pub fn new(collections: &[Collection], rules: &[DataRule], waiting: &Names) -> Self {
        let mut guard = Self::default();
        for c in collections {
            let (database, name) = (c.database.as_str(), c.name.as_str());
            let closed = rules
                .iter()
                .find(|r| r.matches_table(database, name))
                .map(|r| Reason::Rule(r.text().to_owned()))
                .or_else(|| {
                    waiting
                        .table_is_new(database, name)
                        .then(|| Reason::Waiting(format!("{database}.{name}")))
                });
            let hidden = rules
                .iter()
                .filter_map(|r| {
                    let field = r.column_in(database, name)?;
                    Some((field.to_owned(), Reason::Rule(r.text().to_owned())))
                })
                .collect();
            guard
                .entries
                .insert((c.database.clone(), c.name.clone()), Entry { closed, hidden });
        }
        guard.close_views(collections);
        guard
    }

    /// A view hands on the fields of its source: it takes over their rules, and is closed when its own pipeline would be
    /// refused (it renames an excluded field) or cannot be read. Views on views: until nothing changes.
    fn close_views(&mut self, collections: &[Collection]) {
        loop {
            let mut changed = false;
            for view in collections.iter().filter(|c| c.view) {
                let key = (view.database.clone(), view.name.clone());
                let own = self.entries.get(&key).cloned().unwrap_or_default();
                if own.closed.is_some() {
                    continue;
                }
                let mut next = own.clone();
                match self.view_hidden(view) {
                    Some(hidden) => next.hidden.extend(hidden),
                    None => next.closed = Some(Reason::View(format!("{}.{}", view.database, view.name))),
                }
                // compare the names: the reason of one name may differ between two sources
                if next.closed.is_some() || next.hidden.len() != own.hidden.len() {
                    if next.closed.is_some() {
                        self.views.push(key.clone());
                    }
                    self.entries.insert(key, next);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }

    fn view_hidden(&self, view: &Collection) -> Option<Hidden> {
        let (source, pipeline) = view.definition.as_ref()?;
        let Some(Doc::Array(stages)) = Doc::parse_json(pipeline) else {
            return None;
        };
        let op = Operation::Aggregate { pipeline: stages };
        self.check(&view.database, source, &op).ok()
    }

    /// Views closed because of what they read – the stored catalog leaves them out.
    pub fn closed_views(&self) -> Vec<(String, String)> {
        self.views.clone()
    }

    pub fn collection_closed(&self, database: &str, name: &str) -> Option<&Reason> {
        self.entries
            .get(&(database.to_owned(), name.to_owned()))?
            .closed
            .as_ref()
    }

    /// Is this field (`contact.email`) or one it is part of excluded?
    pub fn field_hidden(&self, database: &str, name: &str, field: &str) -> bool {
        self.entries
            .get(&(database.to_owned(), name.to_owned()))
            .is_some_and(|e| part_of(field, &e.hidden).is_some())
    }

    /// The way of an assistant's request to the server: read-only check → rules. `database`: used when the request names
    /// none.
    pub fn statement(&self, text: &str, database: Option<&str>) -> Result<AiStatement, Refused> {
        let request = mongo::parse(text).map_err(|r| Refused::ReadOnly(r.message))?;
        self.hidden(&request, database).map_err(Refused::Rules)?;
        Ok(AiStatement::checked(request.shell()))
    }

    /// Takes the excluded fields out of the documents a checked request returned. `Ok(true)`: the collection has excluded
    /// fields (not whether one was there).
    pub fn strip(&self, statement: &AiStatement, database: Option<&str>, docs: &mut [Fields]) -> Result<bool, String> {
        let request = mongo::parse(statement.as_str()).map_err(|r| r.message)?;
        let hidden = self.hidden(&request, database).map_err(|r| r.text)?;
        for doc in docs.iter_mut() {
            strip_fields(doc, &hidden);
        }
        Ok(!hidden.is_empty())
    }

    /// A server error for the assistant. Where fields are excluded it ends before the first value in brackets: some
    /// operators print the document they could not work with (`$trim requires … a string, got {email: …}`).
    pub fn error_text(&self, statement: &AiStatement, database: Option<&str>, error: &str) -> String {
        let hidden = mongo::parse(statement.as_str())
            .ok()
            .and_then(|r| self.hidden(&r, database).ok());
        if hidden.is_some_and(|h| h.is_empty()) {
            return error.to_owned();
        }
        match error.find(['{', '[']) {
            Some(at) => format!("{}…", error[..at].trim_end()),
            None => error.to_owned(),
        }
    }

    /// Checks a request; the fields to take out of its answer.
    fn hidden(&self, request: &Request, database: Option<&str>) -> Result<Hidden, Refusal> {
        match &request.op {
            // names only
            Operation::Collections | Operation::Databases => return Ok(Hidden::new()),
            // sampled documents of every collection – internal
            Operation::Catalog | Operation::Structure | Operation::Sample { .. } => {
                return Err(unclear("This request is not available here.".into()));
            }
            _ => {}
        }
        let database = request
            .database
            .as_deref()
            .or(database)
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .ok_or_else(|| unclear("Choose a database, or write db.getSiblingDB(\"name\").collection…".into()))?;
        self.check(database, request.collection.as_deref().unwrap_or_default(), &request.op)
    }

    fn open(&self, database: &str, name: &str) -> Result<&Hidden, Refusal> {
        let shown = format!("{database}.{name}");
        if SYSTEM_DATABASES.contains(&database.to_lowercase().as_str()) || name.starts_with("system.") {
            return Err(unchecked(&shown, "the server's own collections"));
        }
        let entry = self
            .entries
            .get(&(database.to_owned(), name.to_owned()))
            // a view the login cannot see, or one created a moment ago
            .ok_or_else(|| {
                unclear(format!(
                    "{shown} was not found – names are case-sensitive (find_data lists them)."
                ))
            })?;
        match &entry.closed {
            Some(reason) => Err(refusal(&shown, reason.clone())),
            None => Ok(&entry.hidden),
        }
    }

    fn check(&self, database: &str, collection: &str, op: &Operation) -> Result<Hidden, Refusal> {
        let mut hidden = self.open(database, collection)?.clone();
        if let Operation::Aggregate { pipeline } = op {
            let mut others = Vec::new();
            for stage in pipeline {
                touched(stage, &mut others)?;
            }
            // one set for all: after a $lookup nobody can tell whose document a path means
            for name in others {
                hidden.extend(self.open(database, &name)?.clone());
            }
            check_stages(pipeline, hidden.is_empty())?;
        }
        if hidden.is_empty() {
            return Ok(hidden);
        }
        let walk = |v: &Doc, projection: bool| names_hidden(v, projection, &hidden);
        match op {
            Operation::Find {
                filter,
                projection,
                sort,
                ..
            } => {
                walk(filter, false)?;
                projection.iter().try_for_each(|v| walk(v, true))?;
                sort.iter().try_for_each(|v| walk(v, false))?;
            }
            Operation::Count { filter } => walk(filter, false)?,
            Operation::Distinct { key, filter } => {
                path_open(key, &hidden)?;
                walk(filter, false)?;
            }
            Operation::Aggregate { pipeline } => {
                for (name, value) in pipeline.iter().filter_map(Doc::as_object).flatten() {
                    stage_open(name, value, &hidden)?;
                }
            }
            _ => {}
        }
        Ok(hidden)
    }
}

/// The part of a path (`contact.0.email`) that is excluded.
fn part_of<'h>(path: &str, hidden: &'h Hidden) -> Option<&'h Reason> {
    path.split('.').find_map(|part| hidden.get(&part.to_lowercase()))
}

fn path_open(path: &str, hidden: &Hidden) -> Result<(), Refusal> {
    match part_of(path.trim_start_matches('$'), hidden) {
        Some(reason) => Err(refusal(path, reason.clone())),
        None => Ok(()),
    }
}

/// Collections a stage reads besides its own.
fn touched(value: &Doc, list: &mut Vec<String>) -> Result<(), Refusal> {
    let unknown = |stage: &str| unclear(format!("{stage} needs the plain name of a collection here."));
    match value {
        Doc::Object(pairs) => {
            for (key, inner) in pairs {
                match key.as_str() {
                    "$lookup" | "$graphLookup" => match inner.get("from") {
                        Some(Doc::String(name)) => list.push(name.clone()),
                        _ => return Err(unknown(key)),
                    },
                    "$unionWith" => match (inner, inner.get("coll")) {
                        (Doc::String(name), _) => list.push(name.clone()),
                        (_, Some(Doc::String(name))) if inner.get("db").is_none() => list.push(name.clone()),
                        _ => return Err(unknown(key)),
                    },
                    _ => {}
                }
                touched(inner, list)?;
            }
            Ok(())
        }
        Doc::Array(items) => items.iter().try_for_each(|v| touched(v, list)),
        _ => Ok(()),
    }
}

/// Every stage of a pipeline and the pipelines inside it is one we know.
fn check_stages(pipeline: &[Doc], open: bool) -> Result<(), Refusal> {
    for stage in pipeline {
        let Some([(name, value)]) = stage.as_object() else {
            return Err(unclear("A pipeline stage is a document with one key.".into()));
        };
        let known = STAGES.contains(&name.as_str()) || open && OPEN_STAGES.contains(&name.as_str());
        if !known {
            return Err(unclear(format!("{name} is not available here.")));
        }
        let inner: Vec<&Doc> = match name.as_str() {
            "$facet" => value.as_object().unwrap_or_default().iter().map(|(_, v)| v).collect(),
            _ => value.get("pipeline").into_iter().collect(),
        };
        for pipeline in inner {
            let stages = pipeline
                .as_array()
                .ok_or_else(|| unclear(format!("{name} needs a pipeline: [ … ].")))?;
            check_stages(stages, open)?;
        }
    }
    Ok(())
}

/// One stage of a collection with excluded fields.
fn stage_open(name: &str, value: &Doc, hidden: &Hidden) -> Result<(), Refusal> {
    let stages = |pipeline: &Doc| -> Result<(), Refusal> {
        let stages = pipeline.as_array().unwrap_or_default();
        stages
            .iter()
            .filter_map(Doc::as_object)
            .flatten()
            .try_for_each(|(n, v)| stage_open(n, v, hidden))
    };
    match name {
        // takes fields away
        "$unset" => Ok(()),
        "$project" => names_hidden(value, true, hidden),
        "$facet" => value
            .as_object()
            .unwrap_or_default()
            .iter()
            .try_for_each(|(_, pipeline)| stages(pipeline)),
        "$lookup" | "$unionWith" => value.as_object().unwrap_or_default().iter().try_for_each(|(k, v)| {
            if k == "pipeline" {
                stages(v)
            } else {
                names_hidden(&Doc::Object(vec![(k.clone(), v.clone())]), false, hidden)
            }
        }),
        _ => names_hidden(value, false, hidden),
    }
}

/// Refuses a document that names an excluded field or uses an operator that is not listed. `projection`: `{email: 0}`
/// is fine there – it takes the field away.
fn names_hidden(value: &Doc, projection: bool, hidden: &Hidden) -> Result<(), Refusal> {
    match value {
        Doc::Object(pairs) => {
            for (key, inner) in pairs {
                if key.starts_with('$') {
                    if !OPERATORS.contains(&key.as_str()) {
                        return Err(unclear(format!(
                            "{key} is not available for a collection with excluded fields."
                        )));
                    }
                    names_hidden(inner, false, hidden)?;
                    continue;
                }
                let left_out = projection
                    && match inner {
                        Doc::Bool(b) => !b,
                        Doc::Number(n) => n.parse::<f64>() == Ok(0.0),
                        _ => false,
                    };
                if !left_out {
                    path_open(key, hidden)?;
                }
                if let (true, Doc::String(path)) = (PATH_KEYS.contains(&key.as_str()), inner) {
                    path_open(path, hidden)?;
                }
                names_hidden(inner, projection, hidden)?;
            }
            Ok(())
        }
        Doc::Array(items) => items.iter().try_for_each(|v| names_hidden(v, false, hidden)),
        Doc::String(text) if text.starts_with('$') => path_open(text, hidden),
        _ => Ok(()),
    }
}

fn strip_fields(fields: &mut Fields, hidden: &Hidden) {
    fields.retain(|(name, _)| part_of(name, hidden).is_none());
    for (_, value) in fields {
        strip_value(value, hidden);
    }
}

fn strip_value(value: &mut Doc, hidden: &Hidden) {
    match value {
        Doc::Object(fields) => strip_fields(fields, hidden),
        Doc::Array(items) => items.iter_mut().for_each(|v| strip_value(v, hidden)),
        _ => {}
    }
}

/// A role that reads only the collections without excluded data – `MongoDB` has no rights per field. MoleCP never runs it.
pub fn role(collections: &[GrantTable], rules: &[DataRule]) -> String {
    let text = |s: &str| Doc::String(s.to_owned()).to_string();
    let mut privileges = Vec::new();
    let mut databases = Vec::new();
    let mut partly = Vec::new();
    for c in collections {
        if rules.iter().any(|r| r.matches_table(&c.schema, &c.table)) {
            continue;
        }
        // a view may hand on excluded fields under another name
        if c.view || rules.iter().any(|r| r.column_in(&c.schema, &c.table).is_some()) {
            partly.push(format!("{}.{}", c.schema, c.table));
            continue;
        }
        if !databases.contains(&c.schema) {
            databases.push(c.schema.clone());
        }
        privileges.push(format!(
            "    {{ resource: {{ db: {}, collection: {} }}, actions: [\"find\", \"listIndexes\", \"collStats\"] }}",
            text(&c.schema),
            text(&c.table)
        ));
    }
    privileges.extend(databases.iter().map(|d| {
        format!(
            "    {{ resource: {{ db: {}, collection: \"\" }}, actions: [\"listCollections\"] }}",
            text(d)
        )
    }));
    let mut out = format!(
        "// A role for AI assistants that reads only the collections without excluded data (mongosh, as an administrator).\n\
         // Then create a user with it and use that login in MoleCP.\n\
         db.getSiblingDB(\"admin\").createRole({{\n  role: \"aiReader\",\n  privileges: [\n{}\n  ],\n  roles: []\n}});\n",
        privileges.join(",\n")
    );
    if !partly.is_empty() {
        let list = partly.join(", ");
        let _ = write!(
            out,
            "// Left out – views, and collections with excluded fields (MongoDB has no rights per field; a view without\n\
             // these fields would be a way): {list}\n"
        );
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    fn rules(list: &[&str]) -> Vec<DataRule> {
        list.iter().map(|r| DataRule::parse(r).unwrap()).collect()
    }

    fn view(name: &str, source: &str, pipeline: &str) -> Collection {
        Collection {
            database: "shop".into(),
            name: name.into(),
            view: true,
            definition: Some((source.into(), pipeline.into())),
        }
    }

    fn collections() -> Vec<Collection> {
        let mut list: Vec<Collection> = ["customers", "orders", "cards", "fs.files", "newsletter"]
            .iter()
            .map(|n| Collection {
                database: "shop".into(),
                name: (*n).into(),
                ..Collection::default()
            })
            .collect();
        list.extend([
            // before the view it reads: the order does not matter
            view("v_second", "v_plain", r#"[{"$match": {"country": "DE"}}]"#),
            view(
                "v_plain",
                "customers",
                r#"[{"$project": {"country": 1, "contact": 1}}]"#,
            ),
            view("v_mail", "customers", r#"[{"$project": {"mail": "$contact.email"}}]"#),
            view("v_mail2", "v_mail", "[]"),
            view(
                "v_join",
                "orders",
                r#"[{"$lookup": {"from": "cards", "localField": "a", "foreignField": "b", "as": "c"}}]"#,
            ),
            view("v_new", "orders", r#"[{"$someNewStage": {}}]"#),
            view("v_open", "orders", r#"[{"$match": {"status": "paid"}}]"#),
            Collection {
                definition: None,
                ..view("v_unreadable", "", "")
            },
        ]);
        list
    }

    fn guard() -> DocGuard {
        DocGuard::new(
            &collections(),
            &rules(&["*.*.email", "shop.customers.password", "shop.cards", "shop.fs.files"]),
            &Names::default(),
        )
    }

    #[test]
    fn requests() {
        let g = guard();
        let ways = include_str!("../tests/data_rules/mongo.txt");
        let mut wrong = Vec::new();
        for line in ways.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (expected, text) = line.split_once('|').unwrap();
            mongo::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            let accepted = g.statement(text, Some("shop")).is_ok();
            if accepted != (expected == "yes") {
                wrong.push(line);
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn views() {
        let g = guard();
        let mut closed = g.closed_views();
        closed.sort();
        let closed: Vec<&str> = closed.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(closed, ["v_join", "v_mail", "v_mail2", "v_new", "v_unreadable"]);
        // an open view keeps the rules of its source, also over two steps
        assert!(g.field_hidden("shop", "v_second", "password") && g.field_hidden("shop", "v_plain", "Contact.EMAIL"));
        assert!(!g.field_hidden("shop", "v_open", "password") && !g.field_hidden("shop", "v_open", "status"));
    }

    #[test]
    fn answers_lose_excluded_fields() {
        let g = guard();
        let s = g.statement("db.customers.find({})", Some("shop")).unwrap();
        let docs = r#"{"_id":1,"Email":"a","contact":{"email":"b","city":"X"},"list":[{"x":{"email":"c"}},[{"password":"d"}]],"a.email":"e"}"#;
        let mut docs = mongo::documents(docs);
        assert_eq!(g.strip(&s, Some("shop"), &mut docs), Ok(true));
        assert_eq!(
            Doc::Object(docs.remove(0)).to_string(),
            r#"{"_id":1,"contact":{"city":"X"},"list":[{"x":{}},[{}]]}"#
        );
        let error = "$trim requires its input to be a string, got { email: \"a\" } (of type object)";
        assert_eq!(
            g.error_text(&s, Some("shop"), error),
            "$trim requires its input to be a string, got…"
        );
        let shows = g.statement("show collections", None).unwrap();
        assert_eq!(g.error_text(&shows, None, "a {b}"), "a {b}");
    }

    #[test]
    fn new_collections_wait() {
        let mut waiting = Names::default();
        waiting.insert_table("shop", "clients", &[]);
        let waiting = waiting.since(&Names::default());
        let mut list = collections();
        list.push(Collection {
            database: "shop".into(),
            name: "clients".into(),
            ..Collection::default()
        });
        let g = DocGuard::new(&list, &rules(&["shop.customers.email"]), &waiting);
        assert!(g.statement("db.clients.find()", Some("shop")).is_err());
        assert!(g.statement("db.orders.find()", Some("shop")).is_ok());
        assert_eq!(waiting.items().len(), 1);
    }

    #[test]
    fn role_text() {
        let table = |name: &str, view: bool| GrantTable {
            schema: "shop".into(),
            table: name.into(),
            view,
            columns: Vec::new(),
        };
        let list = [
            table("orders", false),
            table("cards", false),
            table("customers", false),
            table("v", true),
        ];
        let text = role(&list, &rules(&["shop.cards", "shop.customers.email"]));
        assert!(
            text.contains("collection: \"orders\"") && !text.contains("cards"),
            "{text}"
        );
        assert!(
            !text.contains("collection: \"customers\"") && text.contains("shop.customers, shop.v"),
            "{text}"
        );
    }
}
