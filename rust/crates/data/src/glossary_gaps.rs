//! "Asked, but not explained" (ADR 0084): `glossary-gaps.json` in the data folder (0600), written only while the user
//! switched it on. Search words may contain personal data, so the file never reaches an export, the diagnostics or an
//! answer for AI assistants. The rules (which words, caps, expiry, format) are in `molecp_catalog::gaps`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use molecp_catalog::gaps::{self, Gaps, Missing, Search};
use molecp_core::models::DatabaseEngine;
use molecp_sql::{completion, elastic, lexer, mongo};

const UNREADABLE: &str = "The list of unexplained words cannot be read – “Clear List” starts a new one.";
/// Sessions whose last search is remembered.
const MAX_SESSIONS: usize = 200;

/// The last search of an assistant's session: tables it reads belong to it until it searches again.
struct Active {
    text: String,
    /// `None` = every word was explained.
    id: Option<String>,
}

#[derive(Default)]
struct State {
    /// Closed by a reset (ADR 0039): nothing is written any more.
    closed: bool,
    sessions: HashMap<u64, Active>,
}

type OnChange = Box<dyn Fn() + Send + Sync>;

pub struct GlossaryGaps {
    path: PathBuf,
    /// Also serializes read-modify-write.
    state: Mutex<State>,
    on_change: Mutex<Option<OnChange>>,
}

impl std::fmt::Debug for GlossaryGaps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlossaryGaps").finish_non_exhaustive()
    }
}

impl GlossaryGaps {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join("glossary-gaps.json"),
            state: Mutex::default(),
            on_change: Mutex::new(None),
        }
    }

    pub fn set_on_change(&self, hook: OnChange) {
        *self.on_change.lock().unwrap_or_else(PoisonError::into_inner) = Some(hook);
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        if let Some(hook) = self.on_change.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            hook();
        }
    }

    /// `Err` = the file exists but is not readable – it is never overwritten then.
    fn read(&self) -> Result<Gaps, String> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => gaps::decode(&text).ok_or_else(|| UNREADABLE.to_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Gaps::default()),
            Err(_) => Err(UNREADABLE.to_owned()),
        }
    }

    fn write(&self, gaps: &Gaps) -> Result<(), String> {
        if gaps.is_empty() {
            return self.delete();
        }
        let text = gaps::encode(gaps).ok_or_else(|| "The unexplained words cannot be written".to_owned())?;
        molecp_platform::fs::write_private(&self.path, text.as_bytes())
            .map_err(|e| format!("The unexplained words cannot be written: {e}"))
    }

    fn delete(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("The unexplained words cannot be removed: {e}"))
            }
            _ => Ok(()),
        }
    }

    /// Changes the file under the caller's lock; `change` returns whether it must be written.
    fn change(&self, state: &State, change: impl FnOnce(&mut Gaps) -> bool) -> Result<bool, String> {
        if state.closed {
            return Ok(false);
        }
        let mut gaps = self.read()?;
        let changed = change(&mut gaps);
        if changed {
            self.write(&gaps)?;
        }
        Ok(changed)
    }

    /// The settings: off removes everything, on forgets what is older than `days`.
    pub fn apply(&self, enabled: bool, days: u32) -> Result<(), String> {
        let mut state = self.lock();
        if enabled {
            let now = molecp_platform::time::unix_millis();
            self.change(&state, |g| gaps::expire(g, now, days))?;
        } else {
            state.sessions.clear();
            self.delete()?;
        }
        drop(state);
        self.changed();
        Ok(())
    }

    /// What is stored, without expired searches.
    pub fn list(&self, days: u32) -> Result<Gaps, String> {
        let _state = self.lock();
        let mut gaps = self.read()?;
        gaps::expire(&mut gaps, molecp_platform::time::unix_millis(), days);
        Ok(gaps)
    }

    /// A finished `find_data` of `session`. The same text again (a retry, the next page) is not counted twice.
    pub fn search(&self, session: u64, client: Option<&str>, text: &str, words: Vec<Missing>, days: u32) {
        let mut state = self.lock();
        if state.sessions.get(&session).is_some_and(|a| a.text == text) {
            return;
        }
        if state.sessions.len() >= MAX_SESSIONS {
            state.sessions.clear();
        }
        let id = (!words.is_empty()).then(crate::ids::new_uuid);
        state.sessions.insert(
            session,
            Active {
                text: text.to_owned(),
                id: id.clone(),
            },
        );
        let Some(id) = id else { return };
        let now = molecp_platform::time::unix_millis();
        let search = Search {
            id,
            at: now,
            client: client.map(str::to_owned),
            text: text.to_owned(),
            words,
            tables: Vec::new(),
        };
        // best effort: an assistant's answer never waits for or fails with this list
        let written = self.change(&state, |g| {
            gaps::expire(g, now, days);
            gaps::record(g, search);
            true
        });
        drop(state);
        if written == Ok(true) {
            self.changed();
        }
    }

    /// Does a table read by this session belong to a search with unexplained words?
    pub fn wants_tables(&self, session: u64) -> bool {
        self.lock().sessions.get(&session).is_some_and(|a| a.id.is_some())
    }

    /// Tables (`schema.table`) the session read.
    pub fn tables(&self, session: u64, tables: &[String]) {
        let state = self.lock();
        let Some(id) = state.sessions.get(&session).and_then(|a| a.id.clone()) else {
            return;
        };
        let written = self.change(&state, |g| {
            tables
                .iter()
                .fold(false, |changed, t| gaps::read_table(g, &id, t) || changed)
        });
        drop(state);
        if written == Ok(true) {
            self.changed();
        }
    }

    pub fn set_ignored(&self, word: &str, ignored: bool) -> Result<(), String> {
        let state = self.lock();
        let changed = self.change(&state, |g| gaps::set_ignored(g, word, ignored))?;
        drop(state);
        if changed {
            self.changed();
        }
        Ok(())
    }

    /// Forgets every search; ignored words stay ignored. An unreadable file is removed as a whole.
    pub fn clear(&self) -> Result<(), String> {
        let mut state = self.lock();
        state.sessions.clear();
        match self.read() {
            Ok(gaps) => self.write(&Gaps {
                searches: Vec::new(),
                ..gaps
            })?,
            Err(_) => self.delete()?,
        }
        drop(state);
        self.changed();
        Ok(())
    }

    /// A reset removes the data folder: nothing may write the file again.
    pub fn close(&self) {
        self.lock().closed = true;
    }
}

/// Tables of the catalog a successful tool call of an assistant read (`schema.table`). Only names the catalog knows: a
/// typo or the name of a CTE is no suggestion.
pub fn tables_read(
    tool: &str,
    arguments: &serde_json::Value,
    catalog: &molecp_catalog::catalog::ServerSchema,
) -> Vec<String> {
    let text = |key: &str| {
        arguments
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    };
    let by_name = |name: &str| -> Vec<String> {
        let name = name.trim().replace(['`', '"'], "").to_lowercase();
        let full: Vec<String> = catalog
            .tables
            .iter()
            .map(molecp_catalog::catalog::CatalogTable::qualified_name)
            .collect();
        let suffix = format!(".{name}");
        if let Some(exact) = full.iter().find(|f| f.to_lowercase() == name) {
            return vec![exact.clone()];
        }
        // without its schema (or the PostgreSQL database) only when that is unambiguous
        let mut hits = full.into_iter().filter(|f| f.to_lowercase().ends_with(&suffix));
        match (hits.next(), hits.next()) {
            (Some(only), None) if !name.is_empty() => vec![only],
            _ => Vec::new(),
        }
    };
    // index names contain dots: always with the catalog's schema, or `orders` would also mean `archive.orders`
    let index = |name: &str| {
        let name = name.trim();
        let schema = elastic::SCHEMA;
        by_name(&format!("{schema}.{}", name.strip_prefix("indices.").unwrap_or(name)))
    };
    match tool {
        "describe_table" | "browse_table" if catalog.database_engine() == DatabaseEngine::Elasticsearch => {
            index(text("table"))
        }
        "describe_table" | "browse_table" => by_name(text("table")),
        "query" => match catalog.database_engine() {
            DatabaseEngine::Redis => Vec::new(),
            DatabaseEngine::Elasticsearch => elastic::parse(text("sql"))
                .ok()
                .and_then(|r| r.target)
                .map(|t| t.split(',').flat_map(index).collect())
                .unwrap_or_default(),
            DatabaseEngine::Mongodb => mongo::parse(text("sql"))
                .ok()
                .and_then(|r| r.collection)
                .map(|c| match text("database") {
                    "" => by_name(&c),
                    database => by_name(&format!("{database}.{c}")),
                })
                .unwrap_or_default(),
            engine => {
                let sql = text("sql");
                let units: Vec<u16> = sql.encode_utf16().collect();
                let database = text("database");
                let postgres = engine == DatabaseEngine::Postgresql;
                let tables: Vec<molecp_sql::catalog::CatalogTable> = catalog
                    .tables
                    .iter()
                    // PostgreSQL: the catalog's schema is `database.schema`, a statement sees one database
                    .filter(|t| {
                        !postgres || database.is_empty() || t.schema.split_once('.').is_none_or(|(d, _)| d == database)
                    })
                    .map(|t| molecp_sql::catalog::CatalogTable {
                        schema: t.schema.clone(),
                        name: t.name.clone(),
                        comment: None,
                        rows: None,
                        view: None,
                        columns: Vec::new(),
                    })
                    .collect();
                let default = if postgres { "public" } else { database };
                let default = Some(default).filter(|d| !d.is_empty());
                let plain = sql.replace(['`', '"'], "").to_lowercase();
                let mut names: Vec<String> = Vec::new();
                for found in completion::references(&lexer::tokens(sql, engine), &units, engine, &tables, default) {
                    let schema = completion::sql_schema(found.table, engine);
                    // without its schema a name on several of them says nothing
                    let several = tables
                        .iter()
                        .filter(|t| t.name.eq_ignore_ascii_case(&found.table.name))
                        .count()
                        > 1;
                    if several && default != Some(schema) && !plain.contains(&format!("{}.", schema.to_lowercase())) {
                        continue;
                    }
                    let name = found.table.qualified_name();
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
                names
            }
        },
        _ => Vec::new(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    fn word(word: &str) -> Vec<Missing> {
        vec![Missing {
            word: word.into(),
            tables: 0,
        }]
    }

    #[test]
    fn sessions_and_file() {
        let dir = std::env::temp_dir().join(format!("molecp-gaps-{}", crate::ids::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = GlossaryGaps::new(&dir);
        let file = dir.join("glossary-gaps.json");

        store.search(1, Some("Claude Code"), "churn per month", word("churn"), 30);
        store.search(1, Some("Claude Code"), "churn per month", word("churn"), 30);
        store.search(2, None, "mrr", word("mrr"), 30);
        assert!(store.wants_tables(1) && !store.wants_tables(3));
        store.tables(1, &["shop.subscriptions".into()]);
        // the next search – with every word explained – ends the first one
        store.search(1, None, "orders", Vec::new(), 30);
        assert!(!store.wants_tables(1));
        store.tables(1, &["shop.orders".into()]);
        let gaps = store.list(30).unwrap();
        assert_eq!(gaps.searches.len(), 2);
        assert_eq!(gaps.searches[0].tables, ["shop.subscriptions"]);
        assert!(gaps.searches[1].tables.is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }

        // clearing keeps the ignored words, switching off nothing
        store.set_ignored("MRR", true).unwrap();
        store.clear().unwrap();
        assert_eq!(store.list(30).unwrap().ignored, ["mrr"]);
        store.apply(false, 30).unwrap();
        assert!(!file.exists());

        // unreadable: shown, never overwritten, only "Clear List" removes it
        std::fs::write(&file, "{\"version\":9}").unwrap();
        store.search(4, None, "churn", word("churn"), 30);
        assert!(store.list(30).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"version\":9}");
        store.clear().unwrap();
        assert!(!file.exists());
        store.close();
        store.search(5, None, "churn", word("churn"), 30);
        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tables_of_calls() {
        let catalog = |engine: &str, tables: &[(&str, &str)]| -> molecp_catalog::catalog::ServerSchema {
            serde_json::from_value(json!({
                "server": "a", "updated": "2026-12-01T10:00:00Z", "access": true, "engine": engine,
                "tables": tables.iter().map(|(s, t)| json!({"schema": s, "name": t, "columns": []})).collect::<Vec<_>>(),
            }))
            .unwrap()
        };
        let my = catalog("MySQL", &[("shop", "orders"), ("crm", "orders"), ("shop", "Plans")]);
        let read = |tool: &str, arguments: serde_json::Value| tables_read(tool, &arguments, &my);
        assert_eq!(
            read(
                "query",
                json!({"sql": "WITH x AS (SELECT 1) SELECT 'from crm.orders' FROM shop.orders o JOIN plans p ON 1 JOIN x JOIN shop.orders"})
            ),
            ["shop.orders", "shop.Plans"]
        );
        assert_eq!(
            read("query", json!({"sql": "SELECT 1 FROM orders", "database": "crm"})),
            ["crm.orders"]
        );
        assert!(read("query", json!({"sql": "SELECT 1 FROM orders"})).is_empty());
        assert_eq!(read("browse_table", json!({"table": "`shop`.`plans`"})), ["shop.Plans"]);
        assert!(
            read("describe_table", json!({"table": "orders"})).is_empty(),
            "ambiguous"
        );
        assert!(read("connect_server", json!({"table": "shop.orders"})).is_empty());
        let pg = catalog("PostgreSQL", &[("web.tracking", "sessions")]);
        assert_eq!(
            tables_read("query", &json!({"sql": "SELECT * FROM tracking.sessions"}), &pg),
            ["web.tracking.sessions"]
        );
        let names = [
            ("indices", "orders"),
            ("indices", "archive.orders"),
            ("indices", "logs-*"),
        ];
        let es = catalog("Elasticsearch", &names);
        for (tool, arguments, tables) in [
            (
                "query",
                json!({"sql": "GET orders,logs-*/_search {\"size\": 1}"}),
                vec!["indices.orders", "indices.logs-*"],
            ),
            ("query", json!({"sql": "GET _cat/indices"}), vec![]),
            ("browse_table", json!({"table": "orders"}), vec!["indices.orders"]),
            (
                "describe_table",
                json!({"table": "indices.archive.orders"}),
                vec!["indices.archive.orders"],
            ),
        ] {
            assert_eq!(tables_read(tool, &arguments, &es), tables, "{arguments}");
        }
        let mongo = catalog("MongoDB", &[("shop", "events")]);
        assert_eq!(
            tables_read(
                "query",
                &json!({"sql": "db.events.find({})", "database": "shop"}),
                &mongo
            ),
            ["shop.events"]
        );
    }
}
