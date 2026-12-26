//! Collects data catalogs in the app – one catalog per database source (ADR 0031: a server id names its first
//! database, `<server>/<forward>` further ones), one run per source at a time, on its own thread. A tunnel connect
//! collects the databases behind that tunnel when their catalog is missing or older than a day (non-interactive – a
//! locked password is never asked for, ADR 0027); Reload, `refresh_catalog` and an unknown table force an update.
//! A failed update keeps the previous catalog and is remembered as the server's last failure.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use molecp_catalog::catalog::{self, CatalogSummary, ServerSchema, Timestamp};
use molecp_core::models::{DatabaseSource, ServerEntry};

use crate::access::{SecretAccess, TunnelInfo, TunnelStatus};
use crate::catalog_store::{self, CatalogStore};
use crate::data_rules::{DataRuleStore, Rules};
use crate::db::{self, DatabaseConnection};

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Local `yyyy-MM-dd HH:mm` (the summary and `list_servers`).
pub fn date_text(time: Timestamp) -> String {
    let text = molecp_platform::time::local_timestamp(time.0);
    text.get(..16).unwrap_or(&text).to_owned()
}

/// Runs the catalog flow (`molecp_catalog::catalog::collect`) through a connection. Blocking.
/// `Ok` = save it (may be a "no access" catalog); `Err` = keep the previous catalog.
pub fn collect(server: &str, connection: &DatabaseConnection) -> Result<ServerSchema, String> {
    // MongoDB / Redis (ADR 0054): collections / key groups without SQL
    if connection.engine.is_nosql() {
        return crate::nosql::collect(server, connection, catalog_store::now());
    }
    let mut run = |statement: &str, database: Option<&str>, max_rows: usize| {
        connection.run(statement, database, i64::try_from(max_rows).unwrap_or(i64::MAX), None)
    };
    catalog::collect(server, connection.engine, catalog_store::now(), &mut run, &|e| {
        connection.is_access_denied(e)
    })
}

/// Called after every collected, failed or deleted catalog update (the UI reloads; `generation` changes only when a
/// catalog was saved or deleted). Failures count: a pane showing "Reading tables…" waits for this call – the tunnel
/// connect hook's run is watched by nobody else (spinner forever after a failed run, Linux test 2026-11-24).
pub type ChangeHandler = Box<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct UpdaterState {
    running: BTreeSet<String>,
    failures: BTreeMap<String, String>,
    /// Databases whose last table list run was denied (ADR 0077) → whether a password was sent (`None` = unknown,
    /// read from a stored list).
    denied: BTreeMap<String, Option<bool>>,
    generation: u64,
}

/// Shared by the Data tab, the MCP control socket and the tunnel connect hook.
pub struct CatalogUpdater {
    pub store: CatalogStore,
    /// Data rules for AI assistants (ADR 0083): the confirmed structures, next to the catalogs.
    pub rules: DataRuleStore,
    state: Mutex<UpdaterState>,
    on_change: Mutex<Option<ChangeHandler>>,
}

impl std::fmt::Debug for CatalogUpdater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CatalogUpdater")
            .field("store", &self.store)
            .finish_non_exhaustive()
    }
}

impl CatalogUpdater {
    pub fn new(store: CatalogStore) -> Arc<Self> {
        Arc::new(Self {
            rules: DataRuleStore::new(store.dir.with_file_name("data-rules")),
            store,
            state: Mutex::new(UpdaterState::default()),
            on_change: Mutex::new(None),
        })
    }

    pub fn set_on_change(&self, handler: ChangeHandler) {
        *locked(&self.on_change) = Some(handler);
    }

    fn changed(&self, server: &str) {
        locked(&self.state).generation += 1;
        self.notify(server);
    }

    fn notify(&self, server: &str) {
        if let Some(handler) = locked(&self.on_change).as_ref() {
            handler(server);
        }
    }

    pub fn is_running(&self, server: &str) -> bool {
        locked(&self.state).running.contains(server)
    }

    pub fn running(&self) -> BTreeSet<String> {
        locked(&self.state).running.clone()
    }

    /// Changes after every collected or deleted catalog.
    pub fn generation(&self) -> u64 {
        locked(&self.state).generation
    }

    /// Last failed update of a server (tunnel gone, timeout, locked password, …) – the previous catalog was kept.
    pub fn failure(&self, server: &str) -> Option<String> {
        locked(&self.state).failures.get(server).cloned()
    }

    /// Databases that denied the login when their table list was read – Connect offers "Set Up Login…" there.
    pub fn denied(&self) -> BTreeMap<String, Option<bool>> {
        locked(&self.state).denied.clone()
    }

    /// Another login or password: the denial belonged to the old one. A stored "no access" list goes too – it counted
    /// as fresh for a day, so a login set up while the tunnel was down stayed "no access" after connecting.
    pub fn login_changed(&self, server: &str) {
        let known = locked(&self.state).denied.remove(server).is_some();
        if self.store.load(server).is_some_and(|c| !c.access) {
            self.delete(server);
        } else if known {
            self.notify(server);
        }
    }

    /// The update could not start (e.g. locked password) – shown like a failed update.
    pub fn note_failure(&self, server: &str, error: &str) {
        locked(&self.state).failures.insert(server.to_owned(), error.to_owned());
        self.notify(server);
    }

    pub fn delete(&self, server: &str) {
        self.store.delete(server);
        {
            let mut state = locked(&self.state);
            state.failures.remove(server);
            state.denied.remove(server);
        }
        self.changed(server);
    }

    /// "24 servers, oldest from … · no database access: …" plus the per-server overview (reads every file).
    pub fn summary(&self) -> CatalogSummary {
        catalog::summary(&self.store.load_all(), &date_text)
    }

    /// Starts a background update unless one runs for this server or (without `force`) the catalog is fresh.
    /// Returns whether a run was started.
    pub fn update(self: &Arc<Self>, server: &str, connection: DatabaseConnection, force: bool) -> bool {
        {
            let mut state = locked(&self.state);
            if !catalog::needs_update(
                state.running.contains(server),
                force,
                self.store.modified(server),
                catalog_store::now(),
            ) {
                return false;
            }
            state.running.insert(server.to_owned());
        }
        let this = Arc::clone(self);
        let server = server.to_owned();
        std::thread::spawn(move || {
            let _ = this.run_update(&server, &connection); // failures are kept in `failures`
        });
        true
    }

    /// Like [`Self::update`] with another way to collect (remote MCP servers, ADR 0036): runs `collect` on its own
    /// thread unless an update of this source runs or (without `force`) the catalog is fresh.
    pub fn update_with(
        self: &Arc<Self>,
        server: &str,
        force: bool,
        collect: Box<dyn FnOnce() -> Result<ServerSchema, String> + Send>,
    ) -> bool {
        {
            let mut state = locked(&self.state);
            if !catalog::needs_update(
                state.running.contains(server),
                force,
                self.store.modified(server),
                catalog_store::now(),
            ) {
                return false;
            }
            state.running.insert(server.to_owned());
        }
        let this = Arc::clone(self);
        let server = server.to_owned();
        std::thread::spawn(move || {
            let _ = this.finish_update(&server, collect(), None); // failures are kept in `failures`
        });
        true
    }

    /// The update on the calling thread (the background run and `--collect-catalog`).
    pub fn run_update(&self, server: &str, connection: &DatabaseConnection) -> Result<ServerSchema, String> {
        locked(&self.state).running.insert(server.to_owned());
        self.finish_update(server, collect(server, connection), Some(connection.password.is_some()))
    }

    /// Saves a collected catalog, records the outcome and tells the UI. `password`: whether the login had one.
    fn finish_update(
        &self,
        server: &str,
        collected: Result<ServerSchema, String>,
        password: Option<bool>,
    ) -> Result<ServerSchema, String> {
        let access = collected.as_ref().ok().map(|schema| schema.access);
        let result = collected.and_then(|schema| {
            self.store
                .save(&schema)
                .map(|()| schema)
                .map_err(|e| format!("Could not save the catalog of {server}: {e}"))
        });
        {
            let mut state = locked(&self.state);
            state.running.remove(server);
            match access {
                Some(true) => {
                    state.denied.remove(server);
                }
                Some(false) => {
                    state.denied.insert(server.to_owned(), password);
                }
                // tunnel gone, timeout: says nothing about the login
                None => {}
            }
            match &result {
                Ok(_) => state.failures.remove(server),
                Err(e) => state.failures.insert(server.to_owned(), e.clone()),
            };
        }
        if result.is_ok() {
            self.changed(server);
        } else {
            self.notify(server);
        }
        result
    }

    /// Updates one database (source id, ADR 0031) of a connected server, at most once a day unless forced.
    /// `interactive` (usually `force`): a locked database password may be unlocked – automatic updates pass
    /// `false` and never cause a prompt.
    pub fn update_source(
        self: &Arc<Self>,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        id: &str,
        force: bool,
        interactive: bool,
    ) {
        let Some((server, source)) = db::find_source(app, id) else {
            return;
        };
        self.update_found(app, secrets, &server, &source, force, interactive);
    }

    /// Updates the databases behind a tunnel that just connected: a module key `<server>+<module>` (ADR 0033) names
    /// only its own databases, a plain server id all of the server's. Before 2026-12-01 every module tunnel of a
    /// server (and every automatic reconnect) forced a run for all its connected databases – the table list
    /// reloaded "out of nowhere" while the user worked.
    /// `SQLite` files on this computer (ADR 0052): the catalog is collected when missing and again whenever the file
    /// changed after it – the user's wish, changes are noticed without a click. Never prompts, never logs in anywhere.
    pub fn update_local_files(self: &Arc<Self>, app: &dyn TunnelInfo, secrets: &dyn SecretAccess) {
        let catalog = app.servers();
        let settings = app.settings();
        for server in &catalog.local_databases {
            for source in server.database_sources() {
                // a file switched off on this device is not read (ADR 0053 addendum 2026-12-15)
                if settings.module_off(&server.id, &source.label) {
                    continue;
                }
                let Some((path, _)) = &source.sqlite else { continue };
                let changed = match (crate::sqlite::local_modified(path), self.store.modified(&source.id)) {
                    (Some(file), Some(catalog)) => file > catalog.0,
                    (Some(_), None) => true,
                    (None, _) => false,
                };
                if changed {
                    self.update_found(app, secrets, server, &source, true, false);
                }
            }
        }
    }

    pub fn update_tunnel(
        self: &Arc<Self>,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        tunnel: &str,
        force: bool,
        interactive: bool,
    ) {
        let server_id = molecp_core::models::server_of(tunnel);
        let whole_server = server_id == tunnel;
        let catalog = app.servers();
        let Some(server) = catalog.database_servers().find(|s| s.id == server_id) else {
            return;
        };
        for source in server.database_sources() {
            if whole_server || source.tunnel == tunnel {
                self.update_found(app, secrets, server, &source, force, interactive);
            }
        }
    }

    /// A list read before this app run may say "no access": Connect shows it again without another login attempt
    /// (a rejected password is never sent again on its own).
    fn recall_denied(&self, server: &str) {
        if locked(&self.state).denied.contains_key(server) || self.store.load(server).is_none_or(|c| c.access) {
            return;
        }
        locked(&self.state).denied.insert(server.to_owned(), None);
        self.notify(server);
    }

    fn update_found(
        self: &Arc<Self>,
        app: &dyn TunnelInfo,
        secrets: &dyn SecretAccess,
        server: &ServerEntry,
        source: &DatabaseSource,
        force: bool,
        interactive: bool,
    ) {
        if crate::db::source_state(app, source) != TunnelStatus::Connected
            || (source.sqlite.is_none() && db::source_port(app, source).is_none())
        {
            return;
        }
        if !force && self.store.is_fresh(&source.id) {
            self.recall_denied(&source.id);
            return;
        }
        match db::database_connection(app, secrets, server, source, interactive) {
            Ok(connection) => {
                // a disappeared column shows up right after connecting, not at an assistant's next statement
                // (SQL only; a SQLite file is not fetched a second time for it)
                if source.sqlite.is_none()
                    && let Ok(Some(rules)) = Rules::of(&app.settings(), source)
                    && rules.keys.is_empty()
                {
                    let (this, id, look) = (Arc::clone(self), source.rules_key(), connection.clone());
                    std::thread::spawn(move || {
                        let _ = this.rules.guard(&id, &rules, &look, None); // a failure refuses the statement itself
                    });
                }
                self.update(&source.id, connection, force);
            }
            Err(error) => self.note_failure(&source.id, &error.message),
        }
    }

    /// AI Assistants → Access → "Update Now": every database of every connected server, regardless of age.
    pub fn update_all(self: &Arc<Self>, app: &dyn TunnelInfo, secrets: &dyn SecretAccess) {
        for (server, source) in db::all_sources(app) {
            self.update_found(app, secrets, &server, &source, true, true);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A stored "no access" counted as fresh for a day – after a new login it must go, a readable list must stay.
    #[test]
    fn new_login_drops_no_access() {
        let dir = std::env::temp_dir().join(format!("molecp-denied-{}", std::process::id()));
        let updater = CatalogUpdater::new(CatalogStore::new(dir.join("catalog")));
        let schema = |server: &str, access| ServerSchema {
            server: server.into(),
            updated: catalog_store::now(),
            access,
            error: None,
            tables: Vec::new(),
            engine: None,
        };
        updater.finish_update("a", Ok(schema("a", false)), Some(true)).unwrap();
        updater.finish_update("b", Ok(schema("b", true)), Some(true)).unwrap();
        assert_eq!(updater.denied(), BTreeMap::from([("a".to_owned(), Some(true))]));
        // a lost tunnel says nothing about the login
        updater
            .finish_update("a", Err("timeout".into()), Some(true))
            .unwrap_err();
        assert!(updater.denied().contains_key("a"));
        updater.login_changed("a");
        updater.login_changed("b");
        assert!(updater.denied().is_empty());
        assert!(!updater.store.is_fresh("a"));
        assert!(updater.store.is_fresh("b"));
        // from before this app run: shown again without another login
        updater.store.save(&schema("a", false)).unwrap();
        updater.recall_denied("a");
        assert_eq!(updater.denied().get("a"), Some(&None));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
