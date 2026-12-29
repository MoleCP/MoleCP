//! Query history of the Query tab (ADR 0079): `query-history.json` in the data folder (0600), the only place the
//! statements are kept – never in an export, the diagnostics or an answer for AI assistants. The rules (what is kept,
//! caps, expiry, format) are in `molecp_sql::history`.
//!
//! The file is read for every change instead of being held in memory: it is small, changes only when the user runs or
//! removes something, and nothing is left to write after the switch or a reset removed it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use molecp_sql::history::{self, Entry, History};
use molecp_sql::text::{substring, utf16};

use crate::browser::{DataError, QueryOutcome, QueryRequest};

const UNREADABLE: &str = "The query history cannot be read – “Clear all” starts a new one.";

pub struct QueryHistory {
    path: PathBuf,
    /// Serializes read-modify-write; `true` = closed by a reset (ADR 0039), nothing is written any more.
    closed: Mutex<bool>,
}

impl std::fmt::Debug for QueryHistory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueryHistory").finish_non_exhaustive()
    }
}

impl QueryHistory {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join("query-history.json"),
            closed: Mutex::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, bool> {
        self.closed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `Err` = the file exists but is no readable history – it is never overwritten then.
    fn read(&self) -> Result<History, String> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => history::decode(&text).ok_or_else(|| UNREADABLE.to_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(History::new()),
            Err(_) => Err(UNREADABLE.to_owned()),
        }
    }

    fn write(&self, history: &History) -> Result<(), String> {
        if history.is_empty() {
            return self.delete();
        }
        let text = history::encode(history).ok_or_else(|| "The query history cannot be written".to_owned())?;
        molecp_platform::fs::write_private(&self.path, text.as_bytes())
            .map_err(|e| format!("The query history cannot be written: {e}"))
    }

    fn delete(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("The query history cannot be removed: {e}"))
            }
            _ => Ok(()),
        }
    }

    /// Changes the history; `change` returns whether the file must be written.
    fn change(&self, change: impl FnOnce(&mut History) -> bool) -> Result<bool, String> {
        let closed = self.lock();
        if *closed {
            return Ok(false);
        }
        let mut history = self.read()?;
        let changed = change(&mut history);
        if changed {
            self.write(&history)?;
        }
        Ok(changed)
    }

    /// The settings: off removes everything, on forgets what is older than `days`.
    pub fn apply(&self, enabled: bool, days: u32) -> Result<(), String> {
        if !enabled {
            return self.clear(None);
        }
        let now = molecp_platform::time::unix_millis();
        self.change(|h| history::expire(h, now, days)).map(|_| ())
    }

    /// Entries of a database, newest first.
    pub fn list(&self, source: &str, days: u32) -> Result<Vec<Entry>, String> {
        let _closed = self.lock();
        let mut history = self.read()?;
        history::expire(&mut history, molecp_platform::time::unix_millis(), days);
        Ok(history.remove(source).unwrap_or_default())
    }

    /// Remembers a run of the Query tab that reached the database – answered or refused by it. A statement the
    /// read-only check refused, a missing tunnel or login is no run. Returns whether the history changed.
    pub fn record(&self, request: &QueryRequest, outcome: &QueryOutcome, days: u32) -> bool {
        let rows = match &outcome.result {
            Ok(table) => Some(u64::try_from(table.rows.len()).unwrap_or(u64::MAX)),
            Err(DataError::Query(_)) => None,
            Err(_) => return false,
        };
        // the user's own text (formatting, comments, SET values), not the one line that was sent
        let script = utf16(&request.script);
        let sql = outcome
            .ranges
            .iter()
            .map(|r| substring(&script, r.location, r.length))
            .collect::<Vec<_>>()
            .join(";\n");
        let now = molecp_platform::time::unix_millis();
        let entry = Entry {
            id: crate::ids::new_uuid(),
            at: now,
            sql,
            database: request.database.clone(),
            rows,
            more: outcome.more,
            ms: u64::try_from(outcome.elapsed.as_millis()).unwrap_or(u64::MAX),
        };
        self.change(|h| {
            let expired = history::expire(h, now, days);
            history::record(h, &request.server, entry) || expired
        })
        .unwrap_or(false)
    }

    pub fn remove(&self, source: &str, id: &str) -> Result<(), String> {
        self.change(|h| history::remove(h, source, id)).map(|_| ())
    }

    /// Clears one database, or everything (`None` – also an unreadable file).
    pub fn clear(&self, source: Option<&str>) -> Result<(), String> {
        if let Some(source) = source {
            return self.change(|h| h.remove(source).is_some()).map(|_| ());
        }
        let _closed = self.lock();
        self.delete()
    }

    /// Renamed connections keep their history (best effort: an unreadable file stays as it is).
    pub fn rename(&self, renames: &BTreeMap<String, String>) {
        if !renames.is_empty() {
            let _ = self.change(|h| history::rename(h, renames));
        }
    }

    /// Databases of a connection that was merged into another one (ADR 0086).
    pub fn move_sources(&self, moved: &BTreeMap<String, String>) {
        if !moved.is_empty() {
            let _ = self.change(|h| history::move_sources(h, moved));
        }
    }

    /// A reset removes the data folder: nothing may write the file again.
    pub fn close(&self) {
        *self.lock() = true;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use molecp_sql::Utf16Range;
    use molecp_sql::tabular::TabularResult;

    use super::*;

    fn run(
        script: &str,
        ranges: &[(usize, usize)],
        result: Result<TabularResult, DataError>,
    ) -> (QueryRequest, QueryOutcome) {
        (
            QueryRequest {
                server: "shop".into(),
                script: script.into(),
                selection: Utf16Range::new(0, 0),
                cursor: 0,
                database: None,
                limit: 100,
            },
            QueryOutcome {
                sql: String::new(),
                variables: Vec::new(),
                result,
                more: false,
                elapsed: Duration::from_millis(7),
                ranges: ranges.iter().map(|(at, len)| Utf16Range::new(*at, *len)).collect(),
            },
        )
    }

    #[test]
    fn records_runs_only() {
        let dir = std::env::temp_dir().join(format!("molecp-qh-{}", crate::ids::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = QueryHistory::new(&dir);
        let file = dir.join("query-history.json");

        let (q, o) = run(
            "SET @id = 1; SELECT 'ü' /* a */;",
            &[(0, 11), (13, 18)],
            Ok(TabularResult::default()),
        );
        assert!(store.record(&q, &o, 30));
        let (q, o) = run(
            "SELECT nope",
            &[(0, 11)],
            Err(DataError::Query("Unknown column 'secret'".into())),
        );
        assert!(store.record(&q, &o, 30));
        let (q, o) = run("DELETE FROM a", &[(0, 13)], Err(DataError::Refused("no".into())));
        assert!(!store.record(&q, &o, 30));

        let list = store.list("shop", 30).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].sql.as_str(), list[0].rows), ("SELECT nope", None));
        assert_eq!(
            (list[1].sql.as_str(), list[1].rows),
            ("SET @id = 1;\nSELECT 'ü' /* a */", Some(0))
        );
        assert!(!std::fs::read_to_string(&file).unwrap().contains("secret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }

        // unreadable: shown, never overwritten, only "Clear all" removes it
        std::fs::write(&file, "{\"version\":9}").unwrap();
        let (q, o) = run("SELECT 1", &[(0, 8)], Ok(TabularResult::default()));
        assert!(store.list("shop", 30).is_err() && !store.record(&q, &o, 30));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"version\":9}");
        store.clear(None).unwrap();
        assert!(store.record(&q, &o, 30));

        // switched off: the file is gone; after a reset nothing writes it again
        store.apply(false, 30).unwrap();
        assert!(!file.exists());
        store.close();
        assert!(!store.record(&q, &o, 30) && !file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
