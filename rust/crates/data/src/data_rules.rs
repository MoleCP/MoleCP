//! Data rules for AI assistants (ADR 0083), the part with I/O: which rules a database has (connection + this device),
//! a look at its structure right before every statement of an assistant, and the structure the user confirmed last
//! (`<data dir>/data-rules/<source>.json`, names only, 0600). The check itself is `molecp_sql::data_rules`.
//!
//! Nothing here falls back to "no rules": a structure that cannot be read, a state file that cannot be read or a rule
//! that cannot be parsed refuses the statement.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use molecp_catalog::catalog::{CatalogTable, ServerSchema};
use molecp_catalog::glossary::{GlossaryEntry, GlossaryTable};
use molecp_core::data_rule::{DataRule, KeyRule};
use molecp_core::models::{DatabaseEngine, DatabaseSource};
use molecp_engine::settings::Settings;
use molecp_sql::data_rules::{DbStructure, Guard, structure_query};
use molecp_sql::doc_rules::{self, Collection, DocGuard};
use molecp_sql::elastic::Cluster;
use molecp_sql::elastic_rules::{self, ElasticGuard};
use molecp_sql::key_rules::KeyGuard;
use molecp_sql::structure::TableStructure;
use molecp_sql::structure_state::{self, Change, Item, Names};
use molecp_sql::tabular::TabularResult;
use serde::{Deserialize, Serialize};

use crate::db::DatabaseConnection;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The rules of one database: the connection's and the user's own (they only add).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rules {
    pub rules: Vec<DataRule>,
    /// `Redis`: key patterns instead of tables and columns.
    pub keys: Vec<KeyRule>,
    pub review_new: bool,
}

impl Rules {
    /// `Ok(None)` = the database has no rules and behaves as always.
    pub fn of(settings: &Settings, source: &DatabaseSource) -> Result<Option<Self>, String> {
        let own = settings
            .data_rules
            .get(&source.rules_key())
            .map_or(&[][..], Vec::as_slice);
        if source.rules.is_empty() && own.is_empty() {
            return Ok(None);
        }
        let texts = source.rules.exclude.iter().chain(own);
        if source.engine == DatabaseEngine::Redis {
            return Ok(Some(Self {
                keys: texts.map(|r| KeyRule::parse(r)).collect::<Result<_, _>>()?,
                ..Self::default()
            }));
        }
        let rules = texts
            .map(|r| DataRule::parse_for(r, source.engine))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(Self {
            rules,
            keys: Vec::new(),
            review_new: source.rules.review_new,
        }))
    }
}

/// The rules as the statements of one database are checked against them.
#[derive(Debug, Clone)]
pub enum AiGuard {
    /// Tables and columns, applied to the live structure.
    Sql(Arc<Guard>),
    /// Keys and hash fields (`Redis`).
    Keys(KeyGuard),
    /// Collections and document fields (`MongoDB`).
    Docs(Arc<DocGuard>),
    /// Indexes and fields (`Elasticsearch`).
    Search(Arc<ElasticGuard>),
}

impl AiGuard {
    pub fn sql(&self) -> Option<&Guard> {
        match self {
            Self::Sql(guard) => Some(guard),
            _ => None,
        }
    }

    pub fn keys(&self) -> Option<&KeyGuard> {
        match self {
            Self::Keys(guard) => Some(guard),
            _ => None,
        }
    }

    pub fn docs(&self) -> Option<&DocGuard> {
        match self {
            Self::Docs(guard) => Some(guard),
            _ => None,
        }
    }

    pub fn search(&self) -> Option<&ElasticGuard> {
        match self {
            Self::Search(guard) => Some(guard),
            _ => None,
        }
    }

    fn closed_views(&self) -> Vec<(String, String)> {
        match self {
            Self::Sql(guard) => guard.closed_views(),
            Self::Docs(guard) => guard.closed_views(),
            Self::Search(guard) => guard.closed_views(),
            Self::Keys(_) => Vec::new(),
        }
    }
}

/// State file of one database.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct State {
    version: u32,
    /// What the user (or the first look) confirmed – `None`: a rule names something this database never had.
    confirmed: Option<Names>,
    /// Unix time of the last look that found nothing to ask.
    confirmed_at: i64,
    /// The structure seen last, only while something waits.
    #[serde(skip_serializing_if = "Option::is_none")]
    current: Option<Names>,
    /// Views that read excluded data – the stored catalog leaves them out.
    closed_views: Vec<(String, String)>,
}

/// Something the user has to look at (Data Catalog, Sources → To Review).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub source: String,
    /// `PostgreSQL`: the database.
    pub database: Option<String>,
    /// Excluded tables / columns that disappeared.
    pub lost: Vec<Item>,
    /// New since then – closed for assistants.
    pub new: Vec<Item>,
    /// First look, and these rules name something that is not there: the whole database waits.
    pub unmatched: Vec<String>,
    pub confirmed_at: i64,
    /// Identifies what the user saw ([`DataRuleStore::confirm`]).
    pub revision: String,
}

/// What a state file says about the stored catalog: waiting items and closed views; `None` = unreadable.
type Known = Option<(Names, Vec<(String, String)>)>;

/// What a look at the database returned.
#[derive(Debug, Clone, PartialEq)]
enum Look {
    Sql(TabularResult),
    Docs(Vec<Collection>),
    Search(Box<Cluster>),
}

struct Cached {
    look: Look,
    rules: Rules,
    waiting: Names,
    guard: AiGuard,
}

/// Called when something starts or stops waiting (rules key).
pub type ChangeHandler = Box<dyn Fn(&str) + Send + Sync>;

pub struct DataRuleStore {
    dir: PathBuf,
    /// Also the lock around reading, comparing and writing a state file.
    guards: Mutex<HashMap<String, Cached>>,
    on_change: Mutex<Option<ChangeHandler>>,
}

impl std::fmt::Debug for DataRuleStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DataRuleStore")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

const STATE_VERSION: u32 = 1;
const MAX_ROWS: i64 = 5_000_000;

fn file_part(name: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02x}");
        }
    }
    out
}

/// Rules that name a table this structure does not have (a rule for a column in every table may match nothing).
fn unmatched(names: &Names, rules: &[DataRule]) -> Vec<String> {
    names
        .unmatched(rules)
        .into_iter()
        .filter(|r| r.names_table())
        .map(|r| r.text().to_owned())
        .collect()
}

/// What waits: everything at an unconfirmed first look, else what the comparison says.
fn change(state: &State, current: &Names, rules: &Rules) -> Change {
    match &state.confirmed {
        Some(confirmed) => structure_state::compare(confirmed, current, &rules.rules, rules.review_new),
        None if unmatched(current, &rules.rules).is_empty() => Change::default(),
        None => Change {
            lost: Vec::new(),
            waiting: current.since(&Names::default()),
        },
    }
}

impl DataRuleStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            guards: Mutex::default(),
            on_change: Mutex::default(),
        }
    }

    pub fn set_on_change(&self, handler: ChangeHandler) {
        *locked(&self.on_change) = Some(handler);
    }

    fn notify(&self, source: &str) {
        if let Some(handler) = locked(&self.on_change).as_ref() {
            handler(source);
        }
    }

    fn key(source: &str, database: Option<&str>) -> String {
        match database {
            Some(d) => format!("{}#{}", file_part(source), file_part(d)),
            None => file_part(source),
        }
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.json"))
    }

    fn read(path: &Path) -> Result<State, String> {
        let unreadable = |why: String| format!("the state of the data rules is unreadable ({why})");
        match std::fs::read_to_string(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(unreadable(e.to_string())),
            Ok(text) => {
                let state: State = serde_json::from_str(&text).map_err(|e| unreadable(e.to_string()))?;
                if state.version > STATE_VERSION {
                    return Err(unreadable("written by a newer MoleCP".into()));
                }
                Ok(state)
            }
        }
    }

    fn write(&self, key: &str, state: &State) -> Result<(), String> {
        let text = serde_json::to_string(&State {
            version: STATE_VERSION,
            ..state.clone()
        })
        .map_err(|e| e.to_string())?;
        molecp_platform::fs::create_private_dir(&self.dir)
            .and_then(|()| molecp_platform::fs::write_private(&self.path(key), text.as_bytes()))
            .map_err(|e| format!("the state of the data rules cannot be saved: {e}"))
    }

    /// Reads the structure through `connection` and returns the rules applied to it. `source`:
    /// `DatabaseSource::rules_key`. Blocking (one client run).
    pub fn guard(
        &self,
        source: &str,
        rules: &Rules,
        connection: &DatabaseConnection,
        database: Option<&str>,
    ) -> Result<AiGuard, String> {
        if connection.engine == DatabaseEngine::Mongodb {
            let lines = connection.mongo_documents("db.molecpStructure()", None, MAX_ROWS)?;
            let look = Look::Docs(molecp_sql::mongo::structure(&lines)?);
            return self.apply(source, rules, connection.engine, None, look);
        }
        if connection.engine == DatabaseEngine::Elasticsearch {
            let look = Look::Search(Box::new(crate::nosql::elastic_cluster(connection)?));
            return self.apply(source, rules, connection.engine, None, look);
        }
        let query = structure_query(connection.engine)
            .ok_or_else(|| format!("data rules are not possible for {}", connection.engine.title()))?;
        // PostgreSQL: every database has its own tables, MySQL shows all at once
        let database = (connection.engine == DatabaseEngine::Postgresql).then(|| {
            database
                .filter(|d| !d.is_empty())
                .or(connection.database.as_deref())
                .unwrap_or("postgres")
                .to_owned()
        });
        let rows = connection.run_table(&query, database.as_deref(), MAX_ROWS)?;
        self.apply(source, rules, connection.engine, database.as_deref(), Look::Sql(rows))
    }

    /// The structure seen now against the confirmed one.
    fn apply(
        &self,
        source: &str,
        rules: &Rules,
        engine: DatabaseEngine,
        database: Option<&str>,
        look: Look,
    ) -> Result<AiGuard, String> {
        let key = Self::key(source, database);
        let (guard, changed) = {
            let mut guards = locked(&self.guards);
            let old = Self::read(&self.path(&key))?;
            let structure = match &look {
                Look::Sql(rows) => DbStructure::parse(rows)?,
                Look::Docs(_) | Look::Search(_) => DbStructure::default(),
            };
            let names = match &look {
                Look::Sql(_) => structure.names(),
                Look::Docs(collections) => doc_rules::names(collections, &rules.rules),
                Look::Search(cluster) => elastic_rules::names(cluster, &rules.rules),
            };
            let change = change(&old, &names, rules);
            let guard = match (guards.get(&key), &look) {
                (Some(c), _) if c.look == look && c.rules == *rules && c.waiting == change.waiting => c.guard.clone(),
                (_, Look::Sql(_)) => {
                    AiGuard::Sql(Arc::new(Guard::new(engine, &structure, &rules.rules, &change.waiting)))
                }
                (_, Look::Docs(collections)) => {
                    AiGuard::Docs(Arc::new(DocGuard::new(collections, &rules.rules, &change.waiting)))
                }
                (_, Look::Search(cluster)) => {
                    AiGuard::Search(Arc::new(ElasticGuard::new(cluster, &rules.rules, &change.waiting)))
                }
            };
            // nothing to ask: what is there now is the new known state
            let settled = change.lost.is_empty() && change.waiting.is_empty();
            let mut new = State {
                closed_views: guard.closed_views(),
                ..old.clone()
            };
            if settled {
                if new.confirmed.as_ref() != Some(&names) || new.current.is_some() {
                    new.confirmed_at = molecp_platform::time::unix_now();
                }
                new.confirmed = Some(names);
                new.current = None;
            } else {
                new.current = Some(names);
            }
            if new != old {
                self.write(&key, &new)?;
            }
            guards.insert(
                key,
                Cached {
                    look,
                    rules: rules.clone(),
                    waiting: change.waiting,
                    guard: guard.clone(),
                },
            );
            (guard, new.current != old.current)
        };
        if changed {
            self.notify(source);
        }
        Ok(guard)
    }

    /// State files of a source with their `PostgreSQL` database.
    fn files(&self, source: &str) -> Vec<(Option<String>, String)> {
        let own = file_part(source);
        let mut list: Vec<(Option<String>, String)> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_owned))
            .filter_map(|key| match key.split_once('#') {
                Some((s, d)) if s == own => Some((Some(decoded(d)), key.clone())),
                None if key == own => Some((None, key)),
                _ => None,
            })
            .collect();
        list.sort();
        list
    }

    /// What waits for the user. An unreadable state file is an `Err` – its database is refused until it is confirmed.
    pub fn pending(&self, source: &str, rules: &Rules) -> Vec<Result<Pending, String>> {
        let _guards = locked(&self.guards);
        self.files(source)
            .into_iter()
            .filter_map(|(database, key)| {
                let state = match Self::read(&self.path(&key)) {
                    Ok(s) => s,
                    Err(e) => return Some(Err(e)),
                };
                let current = state.current.as_ref()?;
                let change = change(&state, current, rules);
                let unmatched = if state.confirmed.is_none() {
                    unmatched(current, &rules.rules)
                } else {
                    Vec::new()
                };
                if change.lost.is_empty() && change.waiting.is_empty() {
                    return None; // settled by changed rules – the next look writes it
                }
                Some(Ok(Pending {
                    source: source.to_owned(),
                    database,
                    lost: change.lost,
                    // the list of a whole database says nothing – the rules without a match do
                    new: if unmatched.is_empty() {
                        change.waiting.items()
                    } else {
                        Vec::new()
                    },
                    unmatched,
                    confirmed_at: state.confirmed_at,
                    revision: revision(current),
                }))
            })
            .collect()
    }

    /// The user looked at what waits: the structure they saw is the known one now. Refused when it changed meanwhile –
    /// they would confirm something they never saw.
    pub fn confirm(&self, source: &str, database: Option<&str>, seen: &str) -> Result<(), String> {
        {
            let mut guards = locked(&self.guards);
            let key = Self::key(source, database);
            let mut state = Self::read(&self.path(&key))?;
            let Some(current) = state.current.take() else {
                return Ok(());
            };
            if revision(&current) != seen {
                return Err("The database changed again meanwhile – look at the list once more.".into());
            }
            state.confirmed = Some(current);
            state.confirmed_at = molecp_platform::time::unix_now();
            self.write(&key, &state)?;
            guards.remove(&key);
        }
        self.notify(source);
        Ok(())
    }

    /// Forgets an unreadable state (the user's click): the next look starts from the beginning.
    pub fn discard(&self, source: &str) {
        {
            let mut guards = locked(&self.guards);
            for (_, key) in self.files(source) {
                if Self::read(&self.path(&key)).is_err() {
                    let _ = std::fs::remove_file(self.path(&key));
                    guards.remove(&key);
                }
            }
        }
        self.notify(source);
    }

    /// Changes whenever a state file of the source does (cached counts).
    pub fn stamp(&self, source: &str) -> String {
        self.files(source)
            .into_iter()
            .filter_map(|(_, key)| {
                let m = std::fs::metadata(self.path(&key)).ok()?;
                Some(format!("{key} {:?} {}", m.modified().ok(), m.len()))
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    /// Renamed connections and modules take their state along (`renames`: old → new key).
    pub fn rename(&self, renames: &[(String, String)]) {
        let mut guards = locked(&self.guards);
        guards.clear();
        // two steps: names may be swapped
        let mut moves = Vec::new();
        for (old, new) in renames {
            for (database, key) in self.files(old) {
                let aside = self.dir.join(format!("{key}.moving"));
                if std::fs::rename(self.path(&key), &aside).is_ok() {
                    moves.push((aside, self.path(&Self::key(new, database.as_deref()))));
                }
            }
        }
        for (aside, target) in moves {
            let _ = std::fs::rename(aside, target);
        }
    }

    /// The stored catalog as an assistant sees it: without excluded and waiting tables and columns, and without views
    /// that read them. `rules` = the result of [`Rules::of`].
    pub fn visible(
        &self,
        source: &DatabaseSource,
        rules: &Result<Option<Rules>, String>,
        mut schema: ServerSchema,
    ) -> ServerSchema {
        let rules = match rules {
            Ok(None) => return schema,
            Ok(Some(rules)) => rules,
            Err(_) => {
                schema.tables.clear();
                return schema;
            }
        };
        if source.engine == DatabaseEngine::Redis {
            let guard = KeyGuard::new(rules.keys.clone());
            schema.tables.retain_mut(|group| {
                if guard.group_closed(&group.name).is_some() {
                    return false;
                }
                let all = group.columns.len();
                group.columns.retain(|c| !guard.field_hidden(&group.name, &c.name));
                if group.columns.len() < all {
                    note_hidden(group, "some fields are not available to AI assistants");
                }
                true
            });
            return schema;
        }
        // what the last look found besides the rules' own names: `copy_to` targets, indexes named by another alias
        let looked = match locked(&self.guards).get(&Self::key(&source.rules_key(), None)) {
            Some(Cached {
                guard: AiGuard::Search(guard),
                rules: seen,
                ..
            }) if seen == rules => Some(Arc::clone(guard)),
            _ => None,
        };
        let postgres = source.engine == DatabaseEngine::Postgresql;
        let mut states: HashMap<Option<String>, Known> = HashMap::new();
        {
            let _guards = locked(&self.guards);
            for (database, key) in self.files(&source.rules_key()) {
                let state = Self::read(&self.path(&key)).ok().map(|state| {
                    let waiting = state
                        .current
                        .as_ref()
                        .map(|current| change(&state, current, rules).waiting)
                        .unwrap_or_default();
                    (waiting, state.closed_views)
                });
                states.insert(database, state);
            }
        }
        schema.tables.retain_mut(|table| {
            let (database, name) = match table.schema.split_once('.') {
                Some((d, s)) if postgres => (Some(d.to_owned()), s.to_owned()),
                _ => (None, table.schema.clone()),
            };
            let (waiting, views) = match states.get(&database) {
                Some(Some((waiting, views))) => (Some(waiting), views.as_slice()),
                Some(None) => return false, // unreadable
                // never looked at yet: which views read excluded data is unknown
                None if table.is_view() => return false,
                None => (None, &[][..]),
            };
            if rules.rules.iter().any(|r| r.matches_table(&name, &table.name))
                || waiting.is_some_and(|w| w.table_is_new(&name, &table.name))
                || views.iter().any(|(s, t)| *s == name && *t == table.name)
            {
                return false;
            }
            let all = table.columns.len();
            table.columns.retain(|c| {
                !rules
                    .rules
                    .iter()
                    .any(|r| r.matches_column(&name, &table.name, &c.name))
                    && !waiting.is_some_and(|w| w.has_column(&name, &table.name, &c.name))
                    && !looked.as_ref().is_some_and(|g| g.field_hidden(&table.name, &c.name))
            });
            if table.columns.len() < all {
                let what = if source.engine.is_nosql() {
                    "some fields are not available to AI assistants"
                } else {
                    "some columns are not available to AI assistants"
                };
                note_hidden(table, what);
            }
            true
        });
        schema
    }
}

/// Said with the table, so the assistant does not call the list complete.
fn note_hidden(table: &mut CatalogTable, note: &str) {
    table.comment = Some(match table.note() {
        Some(comment) if !comment.is_empty() => format!("{comment} ({note})"),
        _ => note.to_owned(),
    });
}

/// Takes excluded names out of the tables and columns glossary terms list. `rules`: source id and rule; a term's table
/// that is bound to another source keeps its name.
pub fn visible_glossary(entries: &mut [GlossaryEntry], rules: &[(String, DataRule)]) {
    // `schema.table`, PostgreSQL `database.schema.table`
    let split = |name: &str| -> Option<(String, String)> {
        // index names contain dots
        if let Some(index) = name.strip_prefix("indices.") {
            return Some((molecp_sql::elastic::SCHEMA.to_owned(), index.to_owned()));
        }
        let mut parts = name.rsplitn(3, '.');
        let table = parts.next()?.to_owned();
        Some((parts.next()?.to_owned(), table))
    };
    let meant = |table: &GlossaryTable| -> Vec<&DataRule> {
        let bound = table.bound();
        rules
            .iter()
            .filter(|(id, _)| {
                bound.as_ref().is_none_or(|b| match id.split_once('/') {
                    Some((server, module)) => b.matches(server, Some(module)),
                    None => b.same_connection(id),
                })
            })
            .map(|(_, r)| r)
            .collect()
    };
    for entry in entries {
        let hidden = |column: &str| {
            let name = column.rsplit('.').next().unwrap_or(column);
            entry
                .tables
                .iter()
                .any(|t| split(&t.name).is_some_and(|(s, n)| meant(t).iter().any(|r| r.matches_column(&s, &n, name))))
        };
        let columns = entry.columns.iter().filter(|c| !hidden(&c.name)).cloned().collect();
        let tables = entry
            .tables
            .iter()
            .filter(|t| !split(&t.name).is_some_and(|(s, n)| meant(t).iter().any(|r| r.matches_table(&s, &n))))
            .cloned()
            .collect();
        entry.columns = columns;
        entry.tables = tables;
    }
}

fn decoded(part: &str) -> String {
    let mut bytes = Vec::new();
    let raw = part.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        let hex = (raw[i] == b'%')
            .then(|| part.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        if let Some(b) = hex {
            bytes.push(b);
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn revision(names: &Names) -> String {
    molecp_core::proposal::revision(&serde_json::to_string(names).unwrap_or_default())
}

/// Fields and indexes of a collection without excluded names (`describe_table`).
pub fn visible_fields(mut structure: TableStructure, guard: &DocGuard, database: &str, name: &str) -> TableStructure {
    let open = |field: &str| !guard.field_hidden(database, name, field);
    structure.columns.retain(|c| open(&c.name));
    structure.keys.retain(|k| k.columns.iter().all(|c| open(c)));
    structure
}

/// Keys and foreign keys without excluded names (`describe_table`).
pub fn visible_keys(mut structure: TableStructure, guard: &Guard, schema: &str, table: &str) -> TableStructure {
    let Some(open) = guard.open_columns(schema, table) else {
        structure
            .foreign_keys
            .retain(|f| target_open(guard, schema, &f.referenced_table, &f.referenced_columns));
        return structure;
    };
    let shown = |c: &String| open.iter().any(|o| o.eq_ignore_ascii_case(c));
    structure.keys.retain(|k| k.columns.iter().all(shown));
    structure.foreign_keys.retain(|f| {
        f.columns.iter().all(shown) && target_open(guard, schema, &f.referenced_table, &f.referenced_columns)
    });
    structure
}

fn target_open(guard: &Guard, schema: &str, target: &str, columns: &[String]) -> bool {
    let (s, t) = target.rsplit_once('.').unwrap_or((schema, target));
    guard.table_closed(s, t).is_none() && !columns.iter().any(|c| guard.column_hidden(s, t, c))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use molecp_catalog::catalog::{CatalogColumn, Timestamp};
    use molecp_sql::data_rules::statement;

    const E: DatabaseEngine = DatabaseEngine::Mysql;

    fn rows(columns: &[&str]) -> TabularResult {
        TabularResult {
            rows: columns
                .iter()
                .map(|c| {
                    let p: Vec<&str> = c.split('.').collect();
                    ["c", p[0], p[1], p[2], "varchar(40)", "1"]
                        .iter()
                        .map(|v| Some((*v).to_owned()))
                        .collect()
                })
                .collect(),
            ..TabularResult::default()
        }
    }

    fn rules(list: &[&str], review_new: bool) -> Rules {
        Rules {
            rules: list.iter().map(|r| DataRule::parse(r).unwrap()).collect(),
            keys: Vec::new(),
            review_new,
        }
    }

    fn store(name: &str) -> (DataRuleStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("molecp-data-rules-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (DataRuleStore::new(&dir), dir)
    }

    /// The refactoring of the user's question: the excluded column moves to another table under another name.
    #[test]
    fn a_moved_column_holds_new_ones_back() {
        let (store, dir) = store("moved");
        let r = rules(&["shop.customers.phone"], false);
        let before = ["shop.customers.id", "shop.customers.phone", "shop.orders.id"];
        let look = |c: &[&str]| store.apply("db", &r, E, None, Look::Sql(rows(c))).unwrap();
        let ok = |g: &AiGuard, sql: &str| statement(sql, E, g.sql()).is_ok();
        let g = look(&before);
        assert!(ok(&g, "SELECT id FROM shop.customers") && store.pending("db", &r).is_empty());

        let after = [
            "shop.customers.id",
            "shop.contacts.id",
            "shop.contacts.phone_number",
            "shop.orders.id",
            "shop.orders.channel",
        ];
        let g = look(&after);
        assert!(!ok(&g, "SELECT phone_number FROM shop.contacts"));
        assert!(!ok(&g, "SELECT channel FROM shop.orders"));
        assert!(ok(&g, "SELECT id FROM shop.orders"), "known names stay usable");
        let pending = store.pending("db", &r).remove(0).unwrap();
        assert_eq!(pending.lost[0].text(), "shop.customers.phone");
        assert_eq!(pending.new.len(), 3);

        // more arrives before the click: not what the user saw
        let mut more = after.to_vec();
        more.push("shop.orders.note");
        look(&more);
        assert!(store.confirm("db", None, &pending.revision).is_err());
        let pending = store.pending("db", &r).remove(0).unwrap();
        store.confirm("db", None, &pending.revision).unwrap();
        assert!(store.pending("db", &r).is_empty());
        let r2 = rules(&["shop.customers.phone", "shop.contacts.phone_number"], false);
        let g = store.apply("db", &r2, E, None, Look::Sql(rows(&more))).unwrap();
        assert!(ok(&g, "SELECT channel, note FROM shop.orders") && !ok(&g, "SELECT phone_number FROM shop.contacts"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn first_look_strict_mode_and_unreadable_state() {
        let (store, dir) = store("first");
        // the rule names a table that is not there: the file may be older than the database
        let old = rules(&["shop.clients.email", "*.*.iban"], false);
        let now = ["shop.customers.id", "shop.customers.email"];
        let g = store.apply("a", &old, E, None, Look::Sql(rows(&now))).unwrap();
        assert!(statement("SELECT id FROM shop.customers", E, g.sql()).is_err());
        let p = store.pending("a", &old).remove(0).unwrap();
        assert_eq!(p.unmatched, ["shop.clients.email"]);
        // a rule that fits settles it without a click
        let fits = rules(&["shop.customers.email", "*.*.iban"], false);
        let g = store.apply("a", &fits, E, None, Look::Sql(rows(&now))).unwrap();
        assert!(statement("SELECT id FROM shop.customers", E, g.sql()).is_ok());

        let strict = rules(&[], true);
        store.apply("b", &strict, E, None, Look::Sql(rows(&now))).unwrap();
        let g = store
            .apply(
                "b",
                &strict,
                E,
                None,
                Look::Sql(rows(&[
                    "shop.customers.id",
                    "shop.customers.email",
                    "shop.customers.new",
                ])),
            )
            .unwrap();
        assert!(statement("SELECT new FROM shop.customers", E, g.sql()).is_err());
        assert!(statement("SELECT email FROM shop.customers", E, g.sql()).is_ok());

        std::fs::write(dir.join("b.json"), "{broken").unwrap();
        assert!(
            store.apply("b", &strict, E, None, Look::Sql(rows(&now))).is_err(),
            "never overwritten on a guess"
        );
        assert!(store.pending("b", &strict)[0].is_err());
        store.discard("b");
        assert!(store.apply("b", &strict, E, None, Look::Sql(rows(&now))).is_ok());

        store.rename(&[("a".into(), "z/pg".into())]);
        assert!(dir.join("z%2fpg.json").exists() && !dir.join("a.json").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_catalog_leaves_excluded_names_out() {
        let (store, dir) = store("catalog");
        let mut server = molecp_core::connections::servers_of(
            "- name: s\n  host: h\n  modules:\n    - type: database\n      name: pg\n      engine: postgresql\n      \
             target: 127.0.0.1:5432\n      local-port: 40001\n      exclude:\n        - shop.secret\n        - '*.*.email'\n",
        )
        .unwrap()
        .remove(0);
        let source = server.database_sources().remove(0);
        server.names.clear();
        let table = |name: &str, columns: &[&str]| CatalogTable {
            schema: "app.shop".into(),
            name: name.into(),
            comment: None,
            rows: None,
            view: None,
            columns: columns
                .iter()
                .map(|c| CatalogColumn {
                    name: (*c).into(),
                    kind: "text".into(),
                    comment: None,
                })
                .collect(),
        };
        let schema = ServerSchema {
            server: "s".into(),
            updated: Timestamp(0),
            access: true,
            error: None,
            tables: vec![
                table("secret", &["id"]),
                table("customers", &["id", "Email"]),
                table("orders", &["id"]),
            ],
            engine: None,
        };
        let rules = Rules::of(&Settings::default(), &source);
        let seen = store.visible(&source, &rules, schema.clone());
        let names: Vec<String> = seen.tables.iter().map(CatalogTable::qualified_name).collect();
        assert_eq!(names, ["app.shop.customers", "app.shop.orders"]);
        assert_eq!(seen.tables[0].columns.len(), 1);
        assert!(seen.tables[0].comment.is_some() && seen.tables[1].comment.is_none());
        assert!(store.visible(&source, &Err("broken".into()), schema).tables.is_empty());
        let mut settings = Settings::default();
        settings.data_rules.insert("s/pg".into(), vec!["orders".into()]);
        assert!(
            Rules::of(&settings, &source).is_err(),
            "a broken own rule is no missing rule"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A renamed collection takes the rule for its field away – the new name waits, although nobody knows its fields.
    #[test]
    fn a_renamed_collection_waits() {
        let (store, dir) = store("mongo");
        let look = |names: &[&str], r: &Rules| {
            let list = names.iter().map(|n| Collection {
                database: "shop".into(),
                name: (*n).into(),
                ..Collection::default()
            });
            store
                .apply("m", r, DatabaseEngine::Mongodb, None, Look::Docs(list.collect()))
                .unwrap()
        };
        let ok = |g: &AiGuard, text: &str| g.docs().unwrap().statement(text, Some("shop")).is_ok();
        let r = rules(&["shop.customers.email", "*.*.iban"], false);
        assert!(ok(&look(&["customers", "orders", "old"], &r), "db.customers.find()"));
        // one without a rule of its own may go
        assert!(ok(&look(&["customers", "orders", "news"], &r), "db.news.find()"));
        let g = look(&["clients", "orders", "news"], &r);
        assert!(!ok(&g, "db.clients.find()") && ok(&g, "db.orders.find()"));
        let pending = store.pending("m", &r).remove(0).unwrap();
        assert_eq!(pending.lost[0].text(), "shop.customers.email");
        assert_eq!(pending.new.iter().map(Item::text).collect::<Vec<_>>(), ["shop.clients"]);
        store.confirm("m", None, &pending.revision).unwrap();
        assert!(ok(&look(&["clients", "orders", "news"], &r), "db.clients.find()"));
        // a rule for a collection that never was there: the whole database waits
        let wrong = rules(&["shop.nowhere.email"], false);
        let (other, other_dir) = super::tests::store("mongo2");
        let g = other
            .apply(
                "m",
                &wrong,
                DatabaseEngine::Mongodb,
                None,
                Look::Docs(vec![Collection {
                    database: "shop".into(),
                    name: "orders".into(),
                    ..Collection::default()
                }]),
            )
            .unwrap();
        assert!(!ok(&g, "db.orders.find()"));
        for d in [dir, other_dir] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
