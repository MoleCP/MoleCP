//! `MongoDB` requests (ADR 0054): what the Data tab, the Query tab and AI assistants send to a `MongoDB` module.
//!
//! SECURITY-CRITICAL – one implementation for the Data tab, the Query tab and MCP (`15-coding.md`). `mongosh` would
//! run any JavaScript (`db.dropDatabase()`), so text from the user or an AI assistant is **never** evaluated: it is
//! parsed here into a [`Request`] – one of a few read operations with document arguments – and checked. `mongosh`
//! only runs the fixed [`SCRIPT`], which reads the request as Extended JSON from stdin and calls the matching driver
//! method. Nothing the user typed becomes code.
//!
//! Accepted text (shell syntax, the arguments are documents – no expressions, variables or functions):
//! `db.orders.find({status: "paid"}, {total: 1}).sort({_id: -1}).skip(10).limit(20)`, `db.orders.findOne(…)`,
//! `db.orders.aggregate([…])`, `db.orders.countDocuments(…)`, `db.orders.distinct("status", {…})`,
//! `db.orders.getIndexes()`, `db.getCollectionNames()`, `show collections`, `show dbs`;
//! `db.getCollection("name")` / `db["name"]` for any collection name, `db.getSiblingDB("shop").orders…` for another
//! database. Literals: JSON plus bare keys, '…' strings, `ObjectId("…")`, `ISODate("…")`, `new Date("…")`,
//! `NumberLong(…)`, `NumberInt(…)`, `NumberDecimal("…")`, `UUID("…")`, `/regex/flags`.
//!
//! Refused anywhere in a document: `$where`, `$function`, `$accumulator` and `$code` (JavaScript on the server),
//! `$out` and `$merge` (writes), `$changeStream` (never ends). `MongoDB` has no read-only session – the server
//! role (`read`) is the actual protection; this check keeps writes and server-side code out of every request.

use std::fmt::Write as _;

use crate::read_only::Rejection;
use crate::tabular::TabularResult;

/// The fixed `mongosh` script (`--eval`) – no text of the user or an AI assistant is ever part of it. stdin carries
/// the login as the first line (`{"user", "password", "authDb"}`, `{}` = none – the password never in argv or the
/// environment), then one request per line (`Request::wire`). Each request prints its documents as Extended JSON,
/// one per line, and ends with a line `END_MARKER` + `{}` or `{"error": …}`; the shell then reads the next line, so
/// one process can serve several requests (kept open while the tunnel is connected – `molecp_data::mongo_session`).
/// Port and TLS come from the environment (`MOLECP_MONGO_PORT`, `MOLECP_MONGO_TLS`).
pub const SCRIPT: &str = r"const fs = require('fs');
const env = process.env;
const END = '\u0001MOLECP-END ';
let pending = Buffer.alloc(0);
const chunk = Buffer.alloc(65536);
const nextLine = () => {
  for (;;) {
    const i = pending.indexOf(10);
    if (i >= 0) { const line = pending.subarray(0, i).toString('utf8'); pending = pending.subarray(i + 1); return line; }
    let n = 0;
    try { n = fs.readSync(0, chunk, 0, chunk.length, null); } catch (e) { if (e.code === 'EAGAIN') { sleep(5); continue; } throw e; }
    if (n === 0) return null;
    pending = Buffer.concat([pending, chunk.subarray(0, n)]);
  }
};
const login = JSON.parse(nextLine() || '{}');
let uri = 'mongodb://';
if (login.user) uri += encodeURIComponent(login.user) + ':' + encodeURIComponent(login.password || '') + '@';
uri += '127.0.0.1:' + env.MOLECP_MONGO_PORT + '/?directConnection=true&serverSelectionTimeoutMS=10000&appName=MoleCP';
if (login.user) uri += '&authSource=' + encodeURIComponent(login.authDb || 'admin');
if (env.MOLECP_MONGO_TLS === '1') uri += '&tls=true&tlsAllowInvalidCertificates=true&tlsAllowInvalidHostnames=true';
login.password = '';
let client = null;
try { client = new Mongo(uri); } catch (e) { print(END + JSON.stringify({ error: String(e.message || e), fatal: true })); quit(1); }
uri = '';
const ms = 110000;
const out = (d) => print(EJSON.stringify(d, { relaxed: true }));
const each = (cursor, n) => { let i = 0; while (i < n && cursor.hasNext()) { out(cursor.next()); i++; } };
const dbs = () => client.getDB('admin').adminCommand({ listDatabases: 1, nameOnly: true, authorizedDatabases: true }).databases.map((d) => d.name);
const colls = (d) => d.getCollectionInfos({}, { nameOnly: true, authorizedCollections: true });
const run = (r) => {
  const max = r.maxRows;
  const base = r.db ? client.getDB(r.db) : null;
  const c = r.collection ? base.getCollection(r.collection) : null;
  switch (r.op) {
    case 'find': { let q = c.find(r.filter, r.projection || undefined).maxTimeMS(ms); if (r.sort) q = q.sort(r.sort); if (r.skip) q = q.skip(r.skip); q = q.limit(r.limit ? Math.min(r.limit, max) : max); each(q, max); break; }
    case 'aggregate': each(c.aggregate(r.pipeline, { maxTimeMS: ms }), max); break;
    case 'count': out({ count: c.countDocuments(r.filter, { maxTimeMS: ms }) }); break;
    case 'distinct': c.distinct(r.key, r.filter, { maxTimeMS: ms }).slice(0, max).forEach((v) => out({ value: v })); break;
    case 'indexes': c.getIndexes().slice(0, max).forEach(out); break;
    case 'collections': colls(base).slice(0, max).forEach((i) => out({ name: i.name, type: i.type })); break;
    case 'databases': dbs().slice(0, max).forEach((n) => out({ name: n })); break;
    case 'sample': each(c.aggregate([{ $sample: { size: r.size } }], { maxTimeMS: ms }), r.size); break;
    case 'structure': {
      for (const name of dbs()) {
        if (name === 'admin' || name === 'config' || name === 'local') continue;
        const d = client.getDB(name);
        let infos = [];
        try { infos = d.getCollectionInfos(); } catch (e) { infos = colls(d); }
        for (const i of infos) {
          if (i.name.startsWith('system.')) continue;
          const o = i.options || {};
          const line = { db: name, collection: i.name, type: i.type };
          if (i.type === 'view' && o.viewOn) { line.viewOn = o.viewOn; line.pipeline = o.pipeline || []; }
          out(line);
        }
      }
      break;
    }
    case 'catalog': {
      let left = r.maxCollections;
      for (const name of dbs()) {
        if (name === 'admin' || name === 'config' || name === 'local') continue;
        const d = client.getDB(name);
        let infos = [];
        try { infos = colls(d); } catch (e) { out({ db: name, error: String(e.message || e) }); continue; }
        for (const i of infos) {
          if (left-- <= 0) break;
          if (i.name.startsWith('system.')) continue;
          const line = { db: name, collection: i.name, type: i.type };
          try {
            const x = d.getCollection(i.name);
            if (i.type === 'collection') line.count = x.estimatedDocumentCount();
            const stage = i.type === 'view' ? { $limit: r.size } : { $sample: { size: r.size } };
            line.sample = x.aggregate([stage], { maxTimeMS: 20000 }).toArray();
          } catch (e) { line.error = String(e.message || e); }
          out(line);
        }
      }
      break;
    }
    default: throw new Error('unknown request');
  }
};
for (;;) {
  const line = nextLine();
  if (line === null) break;
  if (!line.trim()) continue;
  try { run(EJSON.parse(line)); print(END + '{}'); } catch (e) { print(END + JSON.stringify({ error: String(e.message || e) })); }
}
";

/// Starts the line that ends the output of one request (followed by `{}` or `{"error": …}`). U+0001 never starts a
/// document line.
pub const END_MARKER: &str = "\u{1}MOLECP-END ";

/// The login line the script reads first (JSON; `None` = no login). The password goes only through stdin.
pub fn login_line(user: Option<(&str, &str, &str)>) -> String {
    let mut line = match user {
        Some((user, password, auth_db)) => format!(
            "{{\"user\":{},\"password\":{},\"authDb\":{}}}",
            json_string(user),
            json_string(password),
            json_string(auth_db)
        ),
        None => "{}".to_owned(),
    };
    line.push('\n');
    line
}

/// The answer to one request: the document lines before the end marker and the error the marker names. `None` =
/// no end marker (the shell died – its stderr names why).
pub fn split_reply(lines: &[String]) -> Option<(Vec<Fields>, Option<String>)> {
    let end = lines.iter().position(|l| l.starts_with(END_MARKER))?;
    let status = Doc::parse_json(&lines[end][END_MARKER.len()..]);
    let error = status
        .as_ref()
        .and_then(|s| s.get("error"))
        .and_then(Doc::as_str)
        .map(str::to_owned);
    Some((documents(&lines[..end].join("\n")), error))
}

/// The config `mongosh` reads from its home folder: no telemetry, no log files. MoleCP starts mongosh with an own,
/// private home folder – mongosh ignored `DO_NOT_TRACK` and wrote one log file per run to `~/.mongodb/mongosh`
/// (seen 2026-12-02), and the user's own mongosh settings stay untouched.
pub const SHELL_CONFIG: &str = "{\"enableTelemetry\":false,\"disableLogging\":true}\n";

/// Documents per collection the catalog reads to name its fields.
pub const CATALOG_SAMPLE: i64 = 20;
/// Collections the catalog reads at most (all databases together).
pub const CATALOG_MAX_COLLECTIONS: i64 = 2000;
/// Documents "Structure" samples to name the fields of one collection.
pub const STRUCTURE_SAMPLE: i64 = 200;
/// Columns of a result grid at most (documents may have any number of fields).
pub const MAX_COLUMNS: usize = 300;
/// Nesting depth of a request document at most.
const MAX_DEPTH: usize = 64;

/// Keys refused anywhere in a request (see the module comment).
pub const FORBIDDEN_KEYS: &[&str] = &[
    "$where",
    "$function",
    "$accumulator",
    "$code",
    "$out",
    "$merge",
    "$changeStream",
];

/// A document or value in request / result order. `serde_json`'s map sorts its keys, but order is meaning in
/// `MongoDB` (`sort({b: 1, a: 1})`, index keys, `$group` output, the field order of a result).
#[derive(Debug, Clone, PartialEq)]
pub enum Doc {
    Null,
    Bool(bool),
    /// The number's JSON text as written / printed (whole numbers keep every digit).
    Number(String),
    String(String),
    Array(Vec<Doc>),
    Object(Vec<(String, Doc)>),
}

impl Doc {
    pub fn int(n: i64) -> Self {
        Self::Number(n.to_string())
    }

    pub fn object(pairs: impl IntoIterator<Item = (&'static str, Doc)>) -> Self {
        Self::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Self::Object(_))
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n) => n.parse().ok(),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn is_array(&self) -> bool {
        matches!(self, Self::Array(_))
    }

    pub fn as_array(&self) -> Option<&[Doc]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Doc)]> {
        match self {
            Self::Object(pairs) => Some(pairs),
            _ => None,
        }
    }

    /// The value of a key of an object.
    pub fn get(&self, key: &str) -> Option<&Doc> {
        self.as_object()?.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Parses JSON (strict JSON is a subset of the request syntax).
    pub fn parse_json(text: &str) -> Option<Self> {
        let mut p = Parser::new(text);
        let value = p.value(0).ok()?;
        p.skip_space();
        (p.pos == p.chars.len()).then_some(value)
    }

    /// JSON with bare keys, '…' strings and `//` comments, but without the shell's literals (`ObjectId(…)`, `/regex/`) –
    /// request bodies and answers of `Elasticsearch` (ADR 0084).
    pub fn parse_plain(text: &str) -> Result<Self, Rejection> {
        let mut p = Parser::new(text);
        p.plain = true;
        let value = p.value(0)?;
        p.skip_space();
        if p.pos < p.chars.len() {
            return Err(Rejection::new("one request only – nothing may follow the JSON body"));
        }
        Ok(value)
    }

    fn write_json(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Number(n) => out.push_str(n),
            Self::String(s) => out.push_str(&json_string(s)),
            Self::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_json(out);
                }
                out.push(']');
            }
            Self::Object(pairs) => {
                out.push('{');
                for (i, (key, value)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&json_string(key));
                    out.push(':');
                    value.write_json(out);
                }
                out.push('}');
            }
        }
    }
}

/// Compact JSON.
impl std::fmt::Display for Doc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = String::new();
        self.write_json(&mut out);
        f.write_str(&out)
    }
}

/// The fields of a document in order.
pub type Fields = Vec<(String, Doc)>;

/// One read operation.
#[derive(Debug, Clone, PartialEq)]
pub enum Operation {
    Find {
        filter: Doc,
        projection: Option<Doc>,
        sort: Option<Doc>,
        skip: i64,
        limit: Option<i64>,
    },
    Aggregate {
        pipeline: Vec<Doc>,
    },
    Count {
        filter: Doc,
    },
    Distinct {
        key: String,
        filter: Doc,
    },
    Indexes,
    Collections,
    Databases,
    /// Random documents of a collection – the fields of "Structure".
    Sample {
        size: i64,
    },
    /// Every database's collections with a few sampled documents – the data catalog (internal, never typed).
    Catalog,
    /// Every database's collections, views with their definition – the data rules (internal, never typed).
    Structure,
}

impl Operation {
    fn name(&self) -> &'static str {
        match self {
            Self::Find { .. } => "find",
            Self::Aggregate { .. } => "aggregate",
            Self::Count { .. } => "count",
            Self::Distinct { .. } => "distinct",
            Self::Indexes => "indexes",
            Self::Collections => "collections",
            Self::Databases => "databases",
            Self::Sample { .. } => "sample",
            Self::Catalog => "catalog",
            Self::Structure => "structure",
        }
    }

    fn needs_collection(&self) -> bool {
        !matches!(
            self,
            Self::Collections | Self::Databases | Self::Catalog | Self::Structure
        )
    }
}

/// A checked request: database (`None` = the caller's), collection and operation.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub database: Option<String>,
    pub collection: Option<String>,
    pub op: Operation,
}

impl Request {
    pub fn new(collection: Option<&str>, op: Operation) -> Self {
        Self {
            database: None,
            collection: collection.map(str::to_owned),
            op,
        }
    }

    /// The canonical text (shell syntax, JSON arguments) – what the footer shows, the MCP log records and what
    /// [`parse`] reads back to the same request.
    pub fn shell(&self) -> String {
        let mut out = String::new();
        let db = match &self.database {
            Some(name) => format!("db.getSiblingDB({})", json_string(name)),
            None => "db".to_owned(),
        };
        let collection = || {
            let name = self.collection.as_deref().unwrap_or_default();
            if is_identifier(name) && !SHELL_METHODS.contains(&name) {
                format!("{db}.{name}")
            } else {
                format!("{db}.getCollection({})", json_string(name))
            }
        };
        match &self.op {
            Operation::Find {
                filter,
                projection,
                sort,
                skip,
                limit,
            } => {
                let _ = write!(out, "{}.find({}", collection(), filter);
                if let Some(projection) = projection {
                    let _ = write!(out, ", {projection}");
                }
                out.push(')');
                if let Some(sort) = sort {
                    let _ = write!(out, ".sort({sort})");
                }
                if *skip > 0 {
                    let _ = write!(out, ".skip({skip})");
                }
                if let Some(limit) = limit {
                    let _ = write!(out, ".limit({limit})");
                }
            }
            Operation::Aggregate { pipeline } => {
                let _ = write!(out, "{}.aggregate({})", collection(), Doc::Array(pipeline.clone()));
            }
            Operation::Count { filter } => {
                let _ = write!(out, "{}.countDocuments({filter})", collection());
            }
            Operation::Distinct { key, filter } => {
                let _ = write!(out, "{}.distinct({}, {filter})", collection(), json_string(key));
            }
            Operation::Indexes => out = format!("{}.getIndexes()", collection()),
            Operation::Collections => out = format!("{db}.getCollectionNames()"),
            Operation::Databases => "show dbs".clone_into(&mut out),
            Operation::Sample { size } => {
                let _ = write!(out, "{}.aggregate([{{\"$sample\":{{\"size\":{size}}}}}])", collection());
            }
            Operation::Catalog => "db.molecpCatalog()".clone_into(&mut out),
            Operation::Structure => "db.molecpStructure()".clone_into(&mut out),
        }
        out
    }

    /// What the script reads on stdin: the request as JSON with the database filled in and the row cap.
    /// `database`: used when the request names none.
    pub fn wire(&self, database: Option<&str>, max_rows: i64) -> Result<String, Rejection> {
        let mut object = Vec::new();
        object.push(("op".into(), Doc::String(self.op.name().into())));
        let database = self
            .database
            .as_deref()
            .or(database)
            .map(str::trim)
            .filter(|d| !d.is_empty());
        if self.op.needs_collection() || self.op == Operation::Collections {
            let Some(database) = database else {
                return Err(Rejection::new(
                    "no database chosen – pick one, or write db.getSiblingDB(\"name\").collection…",
                ));
            };
            check_database_name(database)?;
            object.push(("db".into(), Doc::String(database.into())));
        }
        if let Some(collection) = &self.collection {
            object.push(("collection".into(), Doc::String(collection.clone())));
        }
        object.push(("maxRows".into(), Doc::int(max_rows.max(1))));
        match &self.op {
            Operation::Find {
                filter,
                projection,
                sort,
                skip,
                limit,
            } => {
                object.push(("filter".into(), filter.clone()));
                if let Some(p) = projection {
                    object.push(("projection".into(), p.clone()));
                }
                if let Some(s) = sort {
                    object.push(("sort".into(), s.clone()));
                }
                object.push(("skip".into(), Doc::int(*skip)));
                if let Some(limit) = limit {
                    object.push(("limit".into(), Doc::int(*limit)));
                }
            }
            Operation::Aggregate { pipeline } => {
                object.push(("pipeline".into(), Doc::Array(pipeline.clone())));
            }
            Operation::Count { filter } => {
                object.push(("filter".into(), filter.clone()));
            }
            Operation::Distinct { key, filter } => {
                object.push(("key".into(), Doc::String(key.clone())));
                object.push(("filter".into(), filter.clone()));
            }
            Operation::Sample { size } => {
                object.push(("size".into(), Doc::int(*size)));
            }
            Operation::Catalog => {
                object.push(("size".into(), Doc::int(CATALOG_SAMPLE)));
                object.push(("maxCollections".into(), Doc::int(CATALOG_MAX_COLLECTIONS)));
            }
            Operation::Indexes | Operation::Collections | Operation::Databases | Operation::Structure => {}
        }
        // checked again as a whole – the one place every request passes right before the client
        check_value(&Doc::Object(object.clone()), 0)?;
        Ok(Doc::Object(object).to_string())
    }
}

/// The read-only check of a `MongoDB` request (`read_only::check` for this engine): the canonical text, or why it
/// is refused.
pub fn check(text: &str) -> Result<String, Rejection> {
    parse(text).map(|r| r.shell())
}

/// Parses a request (see the module comment). Every document is checked ([`FORBIDDEN_KEYS`], depth).
pub fn parse(text: &str) -> Result<Request, Rejection> {
    let mut p = Parser::new(text);
    p.skip_space();
    let request = p.request()?;
    p.skip_space();
    if p.peek() == Some(';') {
        p.pos += 1;
        p.skip_space();
    }
    if p.pos < p.chars.len() {
        return Err(Rejection::new(
            "one request only – nothing may follow it (no second statement, no JavaScript)",
        ));
    }
    if let Some(collection) = &request.collection {
        check_collection_name(collection)?;
    }
    if let Some(database) = &request.database {
        check_database_name(database)?;
    }
    match &request.op {
        Operation::Find {
            filter,
            projection,
            sort,
            ..
        } => {
            check_document(filter, "filter")?;
            for v in [projection, sort].into_iter().flatten() {
                check_document(v, "argument")?;
            }
        }
        Operation::Aggregate { pipeline } => {
            for stage in pipeline {
                check_document(stage, "pipeline stage")?;
            }
        }
        Operation::Count { filter } | Operation::Distinct { filter, .. } => check_document(filter, "filter")?,
        _ => {}
    }
    Ok(request)
}

/// A Data tab page / MCP `browse_table` of a collection: the filter text (a document, empty = all), the sort
/// columns (`true` = descending), skip and limit (`None` = all – export).
pub fn page_request(
    collection: &str,
    filter: &str,
    order: &[(String, bool)],
    skip: i64,
    limit: Option<i64>,
) -> Result<Request, Rejection> {
    check_collection_name(collection)?;
    let sort = (!order.is_empty()).then(|| {
        Doc::Object(
            order
                .iter()
                .map(|(column, descending)| (column.clone(), Doc::int(if *descending { -1 } else { 1 })))
                .collect(),
        )
    });
    Ok(Request::new(
        Some(collection),
        Operation::Find {
            filter: parse_filter(filter)?,
            projection: None,
            sort,
            skip: skip.max(0),
            limit,
        },
    ))
}

/// "Count" of the Data tab: the documents matching the filter.
pub fn count_request(collection: &str, filter: &str) -> Result<Request, Rejection> {
    check_collection_name(collection)?;
    Ok(Request::new(
        Some(collection),
        Operation::Count {
            filter: parse_filter(filter)?,
        },
    ))
}

/// Read-only data-tab filter: empty = every document; otherwise a document (relaxed syntax).
pub fn parse_filter(text: &str) -> Result<Doc, Rejection> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Doc::Object(Vec::new()));
    }
    let mut p = Parser::new(text);
    p.skip_space();
    let value = p.value(0)?;
    p.skip_space();
    if p.pos < p.chars.len() {
        return Err(Rejection::new("the filter is one document like {status: \"paid\"}"));
    }
    check_document(&value, "filter")?;
    Ok(value)
}

fn check_document(value: &Doc, what: &str) -> Result<(), Rejection> {
    if !value.is_object() {
        return Err(Rejection::new(format!("the {what} must be a document {{…}}")));
    }
    check_value(value, 0)
}

fn check_value(value: &Doc, depth: usize) -> Result<(), Rejection> {
    if depth > MAX_DEPTH {
        return Err(Rejection::new("the request is nested too deeply"));
    }
    match value {
        Doc::Object(map) => {
            for (key, inner) in map {
                if key.contains('\0') {
                    return Err(Rejection::new("a key contains a NUL character"));
                }
                if FORBIDDEN_KEYS.contains(&key.as_str()) {
                    return Err(Rejection::new(format!(
                        "{key} is not allowed (it runs JavaScript on the server, writes or never ends) – only reads"
                    )));
                }
                check_value(inner, depth + 1)?;
            }
            Ok(())
        }
        Doc::Array(items) => items.iter().try_for_each(|v| check_value(v, depth + 1)),
        _ => Ok(()),
    }
}

/// Collection names: not empty, no NUL / control characters, no `$`, at most 255 bytes.
fn check_collection_name(name: &str) -> Result<(), Rejection> {
    if name.is_empty() || name.len() > 255 || name.contains('$') || name.chars().any(char::is_control) {
        return Err(Rejection::new(format!("“{name}” is not a collection name")));
    }
    Ok(())
}

/// Database names as `MongoDB` allows them (no `/\. "$`, no control characters, at most 64 bytes).
fn check_database_name(name: &str) -> Result<(), Rejection> {
    if name.is_empty() || name.len() > 64 || name.chars().any(|c| "/\\. \"$*<>:|?".contains(c) || c.is_control()) {
        return Err(Rejection::new(format!("“{name}” is not a database name")));
    }
    Ok(())
}

fn json_string(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

/// Names that are methods of `db` – such a collection is written `db.getCollection("…")`.
const SHELL_METHODS: &[&str] = &[
    "getCollection",
    "getSiblingDB",
    "getCollectionNames",
    "getCollectionInfos",
    "molecpCatalog",
    "molecpStructure",
];

// MARK: Parser

struct Parser {
    chars: Vec<char>,
    pos: usize,
    /// No shell literals ([`Doc::parse_plain`]).
    plain: bool,
}

impl Parser {
    fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            pos: 0,
            plain: false,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_space(&mut self) {
        loop {
            while self.peek().is_some_and(char::is_whitespace) {
                self.pos += 1;
            }
            // `//` line comments (shell scripts often carry one) – a comment never reaches the server anyway
            if self.peek() == Some('/') && self.chars.get(self.pos + 1) == Some(&'/') {
                while self.peek().is_some_and(|c| c != '\n') {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
    }

    fn eat(&mut self, c: char) -> bool {
        self.skip_space();
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: char) -> Result<(), Rejection> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(self.error(&format!("expected “{c}”")))
        }
    }

    fn error(&self, message: &str) -> Rejection {
        let near: String = self.chars.iter().skip(self.pos).take(20).collect();
        if near.is_empty() {
            Rejection::new(format!("{message} at the end"))
        } else {
            Rejection::new(format!("{message} near “{near}”"))
        }
    }

    fn word(&mut self) -> String {
        self.skip_space();
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    /// `show dbs`, `show collections` or `db…`.
    fn request(&mut self) -> Result<Request, Rejection> {
        // the canonical JSON form is not accepted: only the shell form has one meaning per text
        let first = self.word();
        match first.as_str() {
            "show" => {
                let what = self.word();
                return match what.as_str() {
                    "dbs" | "databases" => Ok(Request::new(None, Operation::Databases)),
                    "collections" | "tables" => Ok(Request::new(None, Operation::Collections)),
                    _ => Err(Rejection::new("show dbs or show collections")),
                };
            }
            "db" => {}
            "" => return Err(self.error("write a request like db.orders.find({})")),
            _ => {
                return Err(Rejection::new(format!(
                    "requests start with db. (db.orders.find({{}}), show collections) – “{first}” is not allowed"
                )));
            }
        }
        let mut database = None;
        let collection = loop {
            if self.eat('[') {
                let name = self.string()?;
                self.expect(']')?;
                break name;
            }
            self.expect('.')?;
            let name = self.word();
            match name.as_str() {
                "getSiblingDB" if database.is_none() => {
                    self.expect('(')?;
                    database = Some(self.string()?);
                    self.expect(')')?;
                }
                "getCollection" => {
                    self.expect('(')?;
                    let name = self.string()?;
                    self.expect(')')?;
                    break name;
                }
                "getCollectionNames" | "getCollectionInfos" => {
                    self.expect('(')?;
                    self.expect(')')?;
                    return Ok(Request {
                        database,
                        collection: None,
                        op: Operation::Collections,
                    });
                }
                "molecpCatalog" | "molecpStructure" => {
                    self.expect('(')?;
                    self.expect(')')?;
                    return Ok(Request {
                        database,
                        collection: None,
                        op: if name == "molecpCatalog" {
                            Operation::Catalog
                        } else {
                            Operation::Structure
                        },
                    });
                }
                "" => return Err(self.error("expected a collection name")),
                _ => break name,
            }
        };
        let collection = Some(collection);
        self.expect('.')?;
        let method = self.word();
        let args = self.arguments()?;
        let arg = |i: usize| args.get(i).cloned();
        let empty = || Doc::Object(Vec::new());
        let too_many = |n: usize| {
            if args.len() > n {
                Err(Rejection::new(format!("{method}() takes at most {n} arguments here")))
            } else {
                Ok(())
            }
        };
        let op = match method.as_str() {
            "find" | "findOne" => {
                too_many(2)?;
                let mut op = Operation::Find {
                    filter: arg(0).unwrap_or_else(empty),
                    projection: arg(1),
                    sort: None,
                    skip: 0,
                    limit: (method == "findOne").then_some(1),
                };
                if method == "find" {
                    self.chain(&mut op)?;
                }
                op
            }
            "aggregate" => {
                too_many(1)?;
                match arg(0) {
                    Some(Doc::Array(pipeline)) => Operation::Aggregate { pipeline },
                    _ => {
                        return Err(Rejection::new(
                            "aggregate() takes the pipeline: aggregate([{$match: …}, …])",
                        ));
                    }
                }
            }
            "countDocuments" | "count" | "estimatedDocumentCount" => {
                too_many(1)?;
                Operation::Count {
                    filter: arg(0).unwrap_or_else(empty),
                }
            }
            "distinct" => {
                too_many(2)?;
                let Some(Doc::String(key)) = arg(0) else {
                    return Err(Rejection::new(
                        "distinct() takes the field name first: distinct(\"status\")",
                    ));
                };
                Operation::Distinct {
                    key,
                    filter: arg(1).unwrap_or_else(empty),
                }
            }
            "getIndexes" => {
                too_many(0)?;
                Operation::Indexes
            }
            _ => {
                return Err(Rejection::new(format!(
                    "{method}() is not allowed – only reads: find, findOne, aggregate, countDocuments, distinct, \
                     getIndexes"
                )));
            }
        };
        Ok(Request {
            database,
            collection,
            op,
        })
    }

    /// `.sort(…)`, `.skip(n)`, `.limit(n)`, `.projection(…)` and the no-ops `.pretty()` / `.toArray()` after `find`.
    fn chain(&mut self, op: &mut Operation) -> Result<(), Rejection> {
        let Operation::Find {
            projection,
            sort,
            skip,
            limit,
            ..
        } = op
        else {
            return Ok(());
        };
        loop {
            self.skip_space();
            if self.peek() != Some('.') {
                return Ok(());
            }
            self.pos += 1;
            let method = self.word();
            let args = self.arguments()?;
            let single = || {
                if args.len() == 1 {
                    Ok(args[0].clone())
                } else {
                    Err(Rejection::new(format!("{method}() takes one argument")))
                }
            };
            let number = |v: Doc| {
                v.as_i64()
                    .filter(|n| *n >= 0)
                    .ok_or_else(|| Rejection::new(format!("{method}() takes a whole number ≥ 0")))
            };
            match method.as_str() {
                "sort" => *sort = Some(single()?),
                "projection" => *projection = Some(single()?),
                "skip" => *skip = number(single()?)?,
                "limit" => *limit = Some(number(single()?)?).filter(|n| *n > 0),
                "pretty" | "toArray" if args.is_empty() => {}
                _ => {
                    return Err(Rejection::new(format!(
                        ".{method}() is not allowed after find – use sort, skip, limit, projection"
                    )));
                }
            }
        }
    }

    fn arguments(&mut self) -> Result<Vec<Doc>, Rejection> {
        self.expect('(')?;
        let mut args = Vec::new();
        if self.eat(')') {
            return Ok(args);
        }
        loop {
            args.push(self.value(0)?);
            if self.eat(')') {
                return Ok(args);
            }
            self.expect(',')?;
            if self.eat(')') {
                return Ok(args);
            }
        }
    }

    fn string(&mut self) -> Result<String, Rejection> {
        self.skip_space();
        let Some(quote) = self.peek().filter(|c| *c == '"' || *c == '\'') else {
            return Err(self.error("expected a string"));
        };
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(Rejection::new("unterminated string"));
            };
            self.pos += 1;
            if c == quote {
                return Ok(out);
            }
            if c == '\n' {
                return Err(Rejection::new("a line break inside a string – write \\n"));
            }
            if c != '\\' {
                out.push(c);
                continue;
            }
            let Some(e) = self.peek() else {
                return Err(Rejection::new("unterminated string"));
            };
            self.pos += 1;
            match e {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                '0' => out.push('\0'),
                'u' => {
                    let hex: String = self.chars.iter().skip(self.pos).take(4).collect();
                    let code = u32::from_str_radix(&hex, 16).map_err(|_| Rejection::new("bad \\u escape"))?;
                    self.pos += 4;
                    // a surrogate pair (JSON writes characters beyond U+FFFF that way)
                    let code = if (0xD800..0xDC00).contains(&code)
                        && self.chars.get(self.pos) == Some(&'\\')
                        && self.chars.get(self.pos + 1) == Some(&'u')
                    {
                        let low: String = self.chars.iter().skip(self.pos + 2).take(4).collect();
                        let low = u32::from_str_radix(&low, 16).map_err(|_| Rejection::new("bad \\u escape"))?;
                        self.pos += 6;
                        0x10000 + ((code - 0xD800) << 10) + (low.wrapping_sub(0xDC00) & 0x3FF)
                    } else {
                        code
                    };
                    out.push(char::from_u32(code).ok_or_else(|| Rejection::new("bad \\u escape"))?);
                }
                other => out.push(other),
            }
        }
    }

    fn number(&mut self) -> Result<Doc, Rejection> {
        let start = self.pos;
        if self.peek() == Some('-') || self.peek() == Some('+') {
            self.pos += 1;
        }
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '-' | '+'))
        {
            self.pos += 1;
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        let text = text.strip_prefix('+').unwrap_or(&text);
        if let Ok(n) = text.parse::<i64>() {
            return Ok(Doc::int(n));
        }
        // beyond i64 (`unsigned_long`): a float would change the digits
        if self.plain && text.parse::<u64>().is_ok() {
            return Ok(Doc::Number(text.trim_start_matches('0').to_owned()));
        }
        // a valid JSON number either way (`.5`, `1.` are not JSON; EJSON.parse would refuse them)
        text.parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(|n| Doc::Number(n.to_string()))
            .ok_or_else(|| Rejection::new(format!("“{text}” is not a number")))
    }

    fn value(&mut self, depth: usize) -> Result<Doc, Rejection> {
        if depth > MAX_DEPTH {
            return Err(Rejection::new("the request is nested too deeply"));
        }
        self.skip_space();
        match self.peek() {
            Some('{') => {
                self.pos += 1;
                let mut map = Vec::new();
                if self.eat('}') {
                    return Ok(Doc::Object(map));
                }
                loop {
                    self.skip_space();
                    let key = if let Some('"' | '\'') = self.peek() {
                        self.string()?
                    } else {
                        let key = self.word();
                        if key.is_empty() {
                            return Err(self.error("expected a key"));
                        }
                        key
                    };
                    self.expect(':')?;
                    let value = self.value(depth + 1)?;
                    if map.iter().any(|(k, _)| *k == key) {
                        return Err(Rejection::new(format!("the key “{key}” appears twice in one document")));
                    }
                    map.push((key, value));
                    if self.eat('}') {
                        return Ok(Doc::Object(map));
                    }
                    self.expect(',')?;
                    if self.eat('}') {
                        return Ok(Doc::Object(map));
                    }
                }
            }
            Some('[') => {
                self.pos += 1;
                let mut items = Vec::new();
                if self.eat(']') {
                    return Ok(Doc::Array(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    if self.eat(']') {
                        return Ok(Doc::Array(items));
                    }
                    self.expect(',')?;
                    if self.eat(']') {
                        return Ok(Doc::Array(items));
                    }
                }
            }
            Some('"' | '\'') => Ok(Doc::String(self.string()?)),
            Some('/') if !self.plain => self.regex(),
            Some(c) if c.is_ascii_digit() || c == '-' || c == '+' || c == '.' => self.number(),
            Some(_) => {
                let word = self.word();
                match word.as_str() {
                    "true" => Ok(Doc::Bool(true)),
                    "false" => Ok(Doc::Bool(false)),
                    "null" => Ok(Doc::Null),
                    _ if self.plain => Err(Rejection::new(format!("expected a JSON value, not “{word}”"))),
                    "new" => {
                        let name = self.word();
                        if name != "Date" {
                            return Err(Rejection::new(format!(
                                "new {name}() is not allowed – new Date(\"…\") only"
                            )));
                        }
                        self.constructor("Date")
                    }
                    "" => Err(self.error("expected a value")),
                    name => self.constructor(name),
                }
            }
            None => Err(self.error("expected a value")),
        }
    }

    /// `ObjectId("…")` & co. → Extended JSON (`{"$oid": …}`), what `EJSON.parse` turns into the BSON type.
    fn constructor(&mut self, name: &str) -> Result<Doc, Rejection> {
        self.expect('(')?;
        let wrap = |key: &str, value: Doc| Doc::Object(vec![(key.to_owned(), value)]);
        let value = match name {
            "ObjectId" => {
                let id = self.string()?;
                if id.len() != 24 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(Rejection::new(format!("ObjectId(\"{id}\") needs 24 hex digits")));
                }
                wrap("$oid", Doc::String(id))
            }
            "ISODate" | "Date" => wrap("$date", Doc::String(self.string()?)),
            "NumberLong" | "NumberInt" | "NumberDecimal" => {
                self.skip_space();
                let text = if matches!(self.peek(), Some('"' | '\'')) {
                    self.string()?
                } else {
                    self.number()?.to_string()
                };
                if text.parse::<f64>().is_err() {
                    return Err(Rejection::new(format!("{name}(\"{text}\") is not a number")));
                }
                let key = match name {
                    "NumberLong" => "$numberLong",
                    "NumberInt" => "$numberInt",
                    _ => "$numberDecimal",
                };
                wrap(key, Doc::String(text))
            }
            "UUID" => {
                let text = self.string()?;
                let hex: String = text.chars().filter(|c| *c != '-').collect();
                if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(Rejection::new(format!("UUID(\"{text}\") is not a UUID")));
                }
                wrap("$uuid", Doc::String(text))
            }
            _ => {
                return Err(Rejection::new(format!(
                    "{name}(…) is not allowed – values are documents, strings, numbers, ObjectId(…), ISODate(…)"
                )));
            }
        };
        self.expect(')')?;
        Ok(value)
    }

    /// `/pattern/flags` → `{"$regex": …, "$options": …}`.
    fn regex(&mut self) -> Result<Doc, Rejection> {
        self.pos += 1;
        let mut pattern = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(Rejection::new("unterminated /regex/"));
            };
            self.pos += 1;
            match c {
                '/' => break,
                '\n' => return Err(Rejection::new("unterminated /regex/")),
                '\\' => {
                    let Some(next) = self.peek() else {
                        return Err(Rejection::new("unterminated /regex/"));
                    };
                    self.pos += 1;
                    if next != '/' {
                        pattern.push('\\');
                    }
                    pattern.push(next);
                }
                _ => pattern.push(c),
            }
        }
        let mut options = String::new();
        while let Some(c) = self.peek().filter(|c| "imsxu".contains(*c)) {
            options.push(c);
            self.pos += 1;
        }
        let mut map = Vec::new();
        map.push(("$regex".into(), Doc::String(pattern)));
        if !options.is_empty() {
            map.push(("$options".into(), Doc::String(options)));
        }
        Ok(Doc::Object(map))
    }
}

// MARK: Results

/// The script's output: one Extended JSON (relaxed) document per line. Lines that are no JSON object (a driver
/// warning on stdout) are skipped.
pub fn documents(stdout: &str) -> Vec<Fields> {
    stdout
        .lines()
        .filter(|l| l.starts_with('{'))
        .filter_map(|l| match Doc::parse_json(l) {
            Some(Doc::Object(fields)) => Some(fields),
            _ => None,
        })
        .collect()
}

fn field<'a>(fields: &'a [(String, Doc)], key: &str) -> Option<&'a Doc> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// A cell: Extended JSON wrappers (`$oid`, `$date`, `$numberLong`, …) as their plain value, nested documents and
/// arrays as compact JSON (the value viewer formats them), null / missing as NULL.
pub fn cell(value: Option<&Doc>) -> Option<String> {
    match value? {
        Doc::Null => None,
        Doc::String(s) | Doc::Number(s) => Some(s.clone()),
        Doc::Bool(b) => Some(b.to_string()),
        Doc::Object(map) => Some(scalar_wrapper(map).unwrap_or_else(|| Doc::Object(map.clone()).to_string())),
        array @ Doc::Array(_) => Some(array.to_string()),
    }
}

/// `{"$oid": "…"}` → `…`; `{"$date": "…"}` → the date text; number wrappers → the number.
fn scalar_wrapper(map: &[(String, Doc)]) -> Option<String> {
    let [(key, value)] = map else {
        return None;
    };
    match (key.as_str(), value) {
        (
            "$oid" | "$numberLong" | "$numberDecimal" | "$numberDouble" | "$numberInt" | "$symbol" | "$date" | "$uuid",
            Doc::String(s),
        ) => Some(s.clone()),
        ("$date", Doc::Object(_)) => value
            .get("$numberLong")
            .and_then(Doc::as_str)
            .map(|ms| format!("Date({ms})")),
        _ => None,
    }
}

/// Documents as grid rows: `_id` first, then every top-level field in order of first appearance (at most
/// [`MAX_COLUMNS`]).
pub fn table(docs: &[Fields]) -> TabularResult {
    let mut columns: Vec<String> = Vec::new();
    if docs.iter().any(|d| field(d, "_id").is_some()) {
        columns.push("_id".into());
    }
    for doc in docs {
        for (key, _) in doc {
            if columns.len() >= MAX_COLUMNS {
                break;
            }
            if !columns.iter().any(|c| c == key) {
                columns.push(key.clone());
            }
        }
    }
    let rows = docs
        .iter()
        .map(|doc| columns.iter().map(|c| cell(field(doc, c))).collect())
        .collect();
    TabularResult::new(columns, rows)
}

/// BSON type name of a value in Extended JSON (relaxed).
pub fn type_name(value: &Doc) -> &'static str {
    match value {
        Doc::Null => "null",
        Doc::Bool(_) => "bool",
        Doc::String(_) => "string",
        Doc::Number(n) if n.parse::<i64>().is_ok() => "int",
        Doc::Number(_) => "double",
        Doc::Array(_) => "array",
        Doc::Object(map) => match map.as_slice() {
            [(key, _)] => match key.as_str() {
                "$oid" => "objectId",
                "$date" => "date",
                "$numberLong" => "long",
                "$numberDecimal" => "decimal",
                "$numberDouble" => "double",
                "$binary" => "binData",
                "$uuid" => "uuid",
                "$timestamp" => "timestamp",
                "$regularExpression" => "regex",
                _ => "object",
            },
            _ => "object",
        },
    }
}

/// A field seen in sampled documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Top-level name, or `parent.child` one level down.
    pub name: String,
    /// BSON types seen, most frequent first (`null` last).
    pub types: Vec<String>,
    /// In how many of the sampled documents the field exists.
    pub present: usize,
}

impl Field {
    pub fn type_text(&self) -> String {
        self.types.join(" | ")
    }
}

/// Fields of sampled documents (top level plus one level into sub-documents) in order of first appearance, `_id`
/// first. Only names and types – no values (the catalog never stores values).
pub fn fields(docs: &[Fields]) -> Vec<Field> {
    /// name, (type, count) seen, documents with the field
    type Seen = (String, Vec<(&'static str, usize)>, usize);
    let mut seen: Vec<Seen> = Vec::new();
    let mut note = |name: String, value: &Doc| {
        let index = if let Some(i) = seen.iter().position(|(n, _, _)| *n == name) {
            i
        } else {
            seen.push((name, Vec::new(), 0));
            seen.len() - 1
        };
        let entry = &mut seen[index];
        entry.2 += 1;
        let ty = type_name(value);
        match entry.1.iter_mut().find(|(t, _)| *t == ty) {
            Some((_, n)) => *n += 1,
            None => entry.1.push((ty, 1)),
        }
    };
    for doc in docs {
        if let Some(id) = field(doc, "_id") {
            note("_id".into(), id);
        }
        for (key, value) in doc {
            if key == "_id" {
                continue;
            }
            note(key.clone(), value);
            if let Doc::Object(inner) = value
                && type_name(value) == "object"
            {
                for (child, v) in inner {
                    note(format!("{key}.{child}"), v);
                }
            }
        }
    }
    let mut out: Vec<Field> = seen
        .into_iter()
        .map(|(name, mut types, present)| {
            types.sort_by(|a, b| (a.0 == "null").cmp(&(b.0 == "null")).then(b.1.cmp(&a.1)));
            Field {
                name,
                types: types.into_iter().map(|(t, _)| t.to_owned()).collect(),
                present,
            }
        })
        .collect();
    out.truncate(MAX_COLUMNS);
    out
}

/// One line of the catalog operation: a collection with its sampled documents.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogCollection {
    pub database: String,
    pub collection: String,
    pub view: bool,
    pub count: Option<i64>,
    pub fields: Vec<Field>,
    pub error: Option<String>,
}

/// The catalog operation's lines (`documents` of its output).
pub fn catalog(lines: &[Fields]) -> Vec<CatalogCollection> {
    lines
        .iter()
        .filter_map(|line| {
            let line = line.as_slice();
            let database = field(line, "db")?.as_str()?.to_owned();
            let collection = field(line, "collection").and_then(Doc::as_str)?.to_owned();
            let sample: Vec<Fields> = field(line, "sample")
                .and_then(Doc::as_array)
                .map(|docs| docs.iter().filter_map(|d| d.as_object().map(<[_]>::to_vec)).collect())
                .unwrap_or_default();
            Some(CatalogCollection {
                database,
                collection,
                view: field(line, "type").and_then(Doc::as_str) == Some("view"),
                count: field(line, "count")
                    .and_then(|c| cell(Some(c)))
                    .and_then(|t| t.parse().ok()),
                fields: fields(&sample),
                error: field(line, "error").and_then(Doc::as_str).map(str::to_owned),
            })
        })
        .collect()
}

/// The structure operation's lines. `Err` = a line that is not understood: it would be a collection without rules.
pub fn structure(lines: &[Fields]) -> Result<Vec<crate::doc_rules::Collection>, String> {
    lines
        .iter()
        .map(|line| {
            let text = |key: &str| field(line, key).and_then(Doc::as_str).map(str::to_owned);
            let (Some(database), Some(name)) = (text("db"), text("collection")) else {
                return Err("the list of collections could not be read".to_owned());
            };
            Ok(crate::doc_rules::Collection {
                database,
                name,
                view: text("type").as_deref() == Some("view"),
                definition: text("viewOn").zip(field(line, "pipeline").map(Doc::to_string)),
            })
        })
        .collect()
}

/// An index as `getIndexes()` reports it: name, kind (PRIMARY for `_id_`, UNIQUE, INDEX), fields in key order,
/// index type (`text`, `2dsphere`, `hashed`, … – empty for ascending/descending).
pub fn index(doc: &[(String, Doc)]) -> Option<(String, String, Vec<String>, String)> {
    let name = field(doc, "name")?.as_str()?.to_owned();
    let key = field(doc, "key")?.as_object()?;
    let fields: Vec<String> = key.iter().map(|(k, _)| k.clone()).collect();
    let index_type = key
        .iter()
        .find_map(|(_, v)| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    let kind = if name == "_id_" {
        "PRIMARY"
    } else if field(doc, "unique").and_then(Doc::as_bool) == Some(true) {
        "UNIQUE"
    } else {
        "INDEX"
    };
    Some((name, kind.to_owned(), fields, index_type))
}

/// The error a `mongosh` run printed (stderr): the first line naming an error, without the stack trace.
pub fn error_text(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("at ") && !l.starts_with("Warning:"))
        .collect();
    lines
        .iter()
        .find(|l| l.contains("Error") || l.contains("error"))
        .or_else(|| lines.first())
        .map(|l| (*l).to_owned())
        .unwrap_or_default()
}

/// Login refused (wrong user/password, no role) – the server is remembered as "no access".
pub fn is_access_denied(error: &str) -> bool {
    error.contains("Authentication failed")
        || error.contains("not authorized")
        || error.contains("requires authentication")
        || error.contains("Unauthorized")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn ok(text: &str) -> Request {
        parse(text).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    fn refused(text: &str) -> String {
        parse(text).err().unwrap_or_else(|| panic!("accepted: {text}")).message
    }

    fn d(json: &str) -> Doc {
        Doc::parse_json(json).unwrap_or_else(|| panic!("not JSON: {json}"))
    }

    #[test]
    fn shell_forms() {
        let r = ok("db.orders.find({status: 'paid', total: {$gt: 10}}, {total: 1}).sort({_id: -1}).skip(5).limit(20)");
        assert_eq!(r.collection.as_deref(), Some("orders"));
        assert_eq!(
            r.op,
            Operation::Find {
                filter: d(r#"{"status": "paid", "total": {"$gt": 10}}"#),
                projection: Some(d(r#"{"total": 1}"#)),
                sort: Some(d(r#"{"_id": -1}"#)),
                skip: 5,
                limit: Some(20),
            }
        );
        assert_eq!(
            ok("db.getCollection('a b').findOne()").collection.as_deref(),
            Some("a b")
        );
        assert_eq!(ok("db[\"x.y\"].countDocuments({})").collection.as_deref(), Some("x.y"));
        let sibling = ok("db.getSiblingDB(\"shop\").orders.aggregate([{$match: {}}, {$group: {_id: \"$s\"}}]);");
        assert_eq!(sibling.database.as_deref(), Some("shop"));
        assert_eq!(ok("show collections").op, Operation::Collections);
        assert_eq!(ok("show dbs").op, Operation::Databases);
        assert_eq!(ok("db.getCollectionNames()").op, Operation::Collections);
        assert_eq!(ok("db.users.getIndexes()").op, Operation::Indexes);
        assert_eq!(
            ok("db.u.distinct('city', {age: {$gte: 18}})").op,
            Operation::Distinct {
                key: "city".into(),
                filter: d(r#"{"age": {"$gte": 18}}"#)
            }
        );
        // comments and trailing commas like in the shell
        ok("// all paid\ndb.orders.find({status: \"paid\",},)");
    }

    #[test]
    fn key_order_is_kept() {
        // sort order and pipelines mean something by their key order – never sorted alphabetically
        let r = ok("db.o.find({}).sort({zeta: 1, alpha: -1})");
        assert_eq!(r.shell(), "db.o.find({}).sort({\"zeta\":1,\"alpha\":-1})");
        let wire = r.wire(Some("shop"), 5).unwrap();
        assert!(wire.contains("\"sort\":{\"zeta\":1,\"alpha\":-1}"), "{wire}");
        assert!(refused("db.o.find({a: 1, a: 2})").contains("appears twice"));
    }

    #[test]
    fn literals_become_extended_json() {
        let r = ok(
            "db.o.find({_id: ObjectId('65a1b2c3d4e5f60718293a4b'), at: {$gte: ISODate(\"2024-01-01\")}, \
             n: NumberLong(5), d: new Date('2024-02-01'), name: /^max/i, u: UUID('3b241101-e2bb-4255-8caf-4136c566a962'), \
             f: .5, big: 12345678901234567890})",
        );
        let Operation::Find { filter, .. } = r.op else { panic!() };
        assert_eq!(filter.get("_id"), Some(&d(r#"{"$oid": "65a1b2c3d4e5f60718293a4b"}"#)));
        assert_eq!(
            filter.get("at").and_then(|a| a.get("$gte")),
            Some(&d(r#"{"$date": "2024-01-01"}"#))
        );
        assert_eq!(filter.get("n"), Some(&d(r#"{"$numberLong": "5"}"#)));
        assert_eq!(filter.get("d"), Some(&d(r#"{"$date": "2024-02-01"}"#)));
        assert_eq!(filter.get("name"), Some(&d(r#"{"$regex": "^max", "$options": "i"}"#)));
        assert_eq!(filter.get("f"), Some(&Doc::Number("0.5".into())));
        assert_eq!(filter.get("big"), Some(&Doc::Number("1.2345678901234567e+19".into())));
        let Operation::Find { filter, .. } = ok(r#"db.o.find({"x": "\u00fc\ud83d\ude00\n"})"#).op else {
            panic!()
        };
        assert_eq!(filter.get("x"), Some(&Doc::String("ü😀\n".into())));
    }

    #[test]
    fn javascript_writes_and_server_code_refused() {
        for text in [
            "db.orders.drop()",
            "db.orders.insertOne({a: 1})",
            "db.orders.deleteMany({})",
            "db.orders.updateOne({}, {$set: {a: 1}})",
            "db.dropDatabase()",
            "db.orders.find({$where: 'sleep(1000)'})",
            "db.orders.find({a: {$where: '1'}})",
            "db.orders.find({\"\\u0024where\": '1'})",
            "db.orders.aggregate([{$out: 'copy'}])",
            "db.orders.aggregate([{$merge: {into: 'x'}}])",
            "db.orders.aggregate([{$group: {_id: 1, x: {$accumulator: {}}}}])",
            "db.orders.find({$expr: {$function: {body: 'x', args: [], lang: 'js'}}})",
            "db.orders.find({a: {$code: 'x'}})",
            "db.orders.aggregate([{$changeStream: {}}])",
            "db.orders.find({}).forEach(printjson)",
            "db.orders.find({}); db.orders.drop()",
            "db.orders.find({a: function() { return 1 }})",
            "db.orders.find({a: x})",
            "db.orders.find({a: new Function('x')})",
            "db.orders.find({a: 1 + 1})",
            "db.orders.find({}).map(x => x)",
            "db.orders.find({a: `tpl`})",
            "db.eval('1')",
            "db.runCommand({drop: 'orders'})",
            "db.adminCommand({shutdown: 1})",
            "load('x.js')",
            "use shop",
            "{\"op\": \"find\", \"collection\": \"o\"}",
            "db.molecpCatalog(); x",
            "db.getSiblingDB('a/b').o.find()",
            "db.getCollection('$cmd').find()",
            "db.o.find({}, {}, {})",
            "db.o.aggregate({$match: {}})",
            "db.o.find('a')",
            "",
        ] {
            refused(text);
        }
        assert!(refused("db.o.find({$where: '1'})").contains("$where is not allowed"));
        assert!(refused("db.o.insertOne({})").contains("insertOne() is not allowed"));
    }

    #[test]
    fn canonical_round_trip() {
        for text in [
            "db.orders.find({status: 'paid'}).sort({_id: -1}).skip(2).limit(3)",
            "db.getCollection('getCollection').find()",
            "db.getSiblingDB('shop').orders.countDocuments({a: ObjectId('65a1b2c3d4e5f60718293a4b')})",
            "db['a-b'].distinct('x')",
            "db.o.aggregate([{$sample: {size: 3}}])",
            "show dbs",
            "show collections",
            "db.o.getIndexes()",
            "db.o.findOne({a: 1})",
        ] {
            let request = ok(text);
            let shell = request.shell();
            assert_eq!(ok(&shell), request, "{text} → {shell}");
            assert_eq!(check(&shell).unwrap(), shell);
        }
        assert_eq!(check("db.getCollection('find').find()").unwrap(), "db.find.find({})");
        assert_eq!(
            check("db.getCollection('getCollection').find()").unwrap(),
            "db.getCollection(\"getCollection\").find({})"
        );
    }

    #[test]
    fn wire_needs_a_database_and_carries_the_cap() {
        let r = ok("db.o.find({a: 1}).limit(500)");
        assert!(r.wire(None, 10).unwrap_err().message.contains("no database"));
        let wire = d(&r.wire(Some("shop"), 101).unwrap());
        assert_eq!(wire.get("op").and_then(Doc::as_str), Some("find"));
        assert_eq!(wire.get("db").and_then(Doc::as_str), Some("shop"));
        assert_eq!(wire.get("maxRows").and_then(Doc::as_i64), Some(101));
        assert_eq!(wire.get("limit").and_then(Doc::as_i64), Some(500));
        assert!(ok("show dbs").wire(None, 5).is_ok());
        assert!(r.wire(Some("bad.name"), 5).is_err());
        let sibling = ok("db.getSiblingDB('other').o.find()");
        let wire = d(&sibling.wire(Some("shop"), 1).unwrap());
        assert_eq!(wire.get("db").and_then(Doc::as_str), Some("other"));
        // the wire text is JSON that serde reads too (what EJSON.parse gets)
        assert!(
            serde_json::from_str::<serde_json::Value>(&ok("db.o.find({a: 'x\"y'})").wire(Some("s"), 1).unwrap())
                .is_ok()
        );
    }

    #[test]
    fn data_tab_pages() {
        let page = page_request(
            "orders",
            "{status: 'paid'}",
            &[("total".into(), true), ("_id".into(), false)],
            100,
            Some(50),
        )
        .unwrap();
        assert_eq!(
            page.shell(),
            "db.orders.find({\"status\":\"paid\"}).sort({\"total\":-1,\"_id\":1}).skip(100).limit(50)"
        );
        assert_eq!(ok(&page.shell()), page);
        assert!(page_request("o", "{$where: '1'}", &[], 0, None).is_err());
        assert_eq!(count_request("o", "").unwrap().shell(), "db.o.countDocuments({})");
    }

    #[test]
    fn filter_text() {
        assert_eq!(parse_filter("  ").unwrap(), Doc::Object(Vec::new()));
        assert_eq!(parse_filter("{city: 'Köln'}").unwrap(), d(r#"{"city": "Köln"}"#));
        assert!(parse_filter("{$where: 'x'}").is_err());
        assert!(parse_filter("[1]").is_err());
        assert!(parse_filter("{a: 1} x").is_err());
    }

    #[test]
    fn documents_to_rows_and_fields() {
        let out = "Warning: something\n\
            {\"_id\":{\"$oid\":\"65a1\"},\"name\":\"Max\",\"at\":{\"$date\":\"2024-01-01T00:00:00Z\"},\"tags\":[1,2]}\n\
            {\"name\":\"Erika\",\"_id\":{\"$oid\":\"65a2\"},\"address\":{\"city\":\"Köln\",\"zip\":\"50667\"},\"n\":1.5,\"x\":null}\n";
        let docs = documents(out);
        let t = table(&docs);
        assert_eq!(t.columns, ["_id", "name", "at", "tags", "address", "n", "x"]);
        assert_eq!(
            t.rows[0],
            [
                Some("65a1".into()),
                Some("Max".into()),
                Some("2024-01-01T00:00:00Z".into()),
                Some("[1,2]".into()),
                None,
                None,
                None
            ]
        );
        assert_eq!(t.rows[1][4].as_deref(), Some("{\"city\":\"Köln\",\"zip\":\"50667\"}"));
        let f = fields(&docs);
        let names: Vec<&str> = f.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "_id",
                "name",
                "at",
                "tags",
                "address",
                "address.city",
                "address.zip",
                "n",
                "x"
            ]
        );
        assert_eq!(f[0].type_text(), "objectId");
        assert_eq!(f[2].type_text(), "date");
        assert_eq!(f[1].present, 2);
        assert_eq!(f[7].type_text(), "double");
        assert_eq!(f[8].type_text(), "null");
    }

    #[test]
    fn catalog_lines_and_indexes() {
        let out = "{\"db\":\"shop\",\"collection\":\"orders\",\"type\":\"collection\",\"count\":12,\
                   \"sample\":[{\"_id\":1,\"total\":2.5}]}\n\
                   {\"db\":\"shop\",\"collection\":\"v\",\"type\":\"view\",\"sample\":[]}\n\
                   {\"db\":\"x\",\"error\":\"not authorized\"}\n";
        let c = catalog(&documents(out));
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].count, Some(12));
        assert_eq!(c[0].fields.len(), 2);
        assert!(c[1].view);
        let doc = d(r#"{"v": 2, "key": {"last": 1, "first": 1}, "name": "name_1", "unique": true}"#);
        let (name, kind, fields, ty) = index(doc.as_object().unwrap()).unwrap();
        assert_eq!((name.as_str(), kind.as_str(), ty.as_str()), ("name_1", "UNIQUE", ""));
        assert_eq!(fields, ["last", "first"]);
        let text = d(r#"{"key": {"body": "text"}, "name": "body_text"}"#);
        assert_eq!(index(text.as_object().unwrap()).unwrap().3, "text");
    }

    #[test]
    fn replies_and_login_line() {
        let lines: Vec<String> = ["{\"a\":1}", "{\"a\":2}", &format!("{END_MARKER}{{}}"), "{\"next\":1}"]
            .iter()
            .map(|l| (*l).to_owned())
            .collect();
        let (docs, error) = split_reply(&lines).unwrap();
        assert_eq!((docs.len(), error), (2, None));
        let failed = vec![format!("{END_MARKER}{{\"error\":\"not authorized\"}}")];
        assert_eq!(split_reply(&failed).unwrap().1.as_deref(), Some("not authorized"));
        assert!(split_reply(&["{}".to_owned()]).is_none());
        let line = login_line(Some(("dev", "p\"w\n", "admin")));
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1, "{line}");
        assert_eq!(
            Doc::parse_json(line.trim_end())
                .unwrap()
                .get("password")
                .and_then(Doc::as_str),
            Some("p\"w\n")
        );
        assert_eq!(login_line(None), "{}\n");
    }

    #[test]
    fn errors() {
        let stderr = "MongoServerError: Authentication failed.\n    at foo (bar.js:1:1)\n";
        assert_eq!(error_text(stderr), "MongoServerError: Authentication failed.");
        assert!(is_access_denied(&error_text(stderr)));
    }
}
