//! Commands: Data tab, extra Data windows and MCP tab (glossary + data catalog) – contract in
//! `ui/src/lib/api-data.ts`.
//!
//! Everything that reaches a database goes through `molecp_data::browser::DataContext`: identifiers and values only via
//! `SQLQuote` (`molecp_sql::table`), the read-only check is always the last step before the client and nothing here
//! transforms a statement after it (ADR 0027, 25-rust.md → Tauri rules). Queries, exports, catalog reads and native
//! panels run off the main thread (`spawn_blocking`). Database passwords only go *in* (`db_login_save`), never out.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use molecp_auth::Auth;
use molecp_catalog::catalog::{CatalogTable, ServerSchema};
use molecp_data::TunnelInfo;
use molecp_data::browser::DataContext;
use molecp_data::glossary_store::{self, GlossaryStore, GlossaryWatcher};
use molecp_data::store::DataStore;
use molecp_sql::structure::TableStructure;
use serde::Serialize;
use tauri::{AppHandle, Emitter as _, Manager as _};

use super::Handler;
use crate::core::AppCore;

mod cache;
mod catalogs;
mod dto;
mod events;
mod export;
mod gaps;
mod glossary;
mod history;
mod logins;
mod mcp_tools;
mod queries;
mod recent;
mod tables;
mod validate;
pub(super) mod windows;

pub use cache::ResultCache;

/// Command names handled by this module (must match `tauri::generate_handler!` below).
pub const COMMANDS: &[&str] = &[
    "data_servers",
    "data_connect_tunnel",
    "data_disconnect",
    "data_catalog",
    "data_catalog_reload",
    "data_sqlite_cache",
    "data_sqlite_refresh",
    "data_sqlite_set_plain",
    "data_table_page",
    "data_table_count",
    "data_structure",
    "data_schema_overview",
    "data_add_filter",
    "data_open_in_query",
    "data_queries",
    "data_query_create",
    "data_query_update",
    "data_query_duplicate",
    "data_query_open",
    "data_table_open",
    "data_query_close",
    "data_query_select",
    "data_query_run",
    "data_query_explain",
    "data_query_history",
    "data_query_history_remove",
    "data_query_history_clear",
    "data_completions",
    "data_function_hint",
    "data_index_hints",
    "data_format_sql",
    "data_format_value",
    "data_settings",
    "data_set_row_limit",
    "data_hidden_columns",
    "data_set_hidden_columns",
    "data_filter_history",
    "data_clear_filter_history",
    "data_export_options",
    "data_set_export_options",
    "data_export_preview",
    "data_export",
    "data_open_window",
    "data_window_state",
    "data_set_window_state",
    "data_main_pending",
    "data_mcp_tools",
    "data_mcp_refresh_tools",
    "data_mcp_tool_run",
    "data_mcp_recent",
    "data_mcp_recent_clear",
    "data_mcp_set_role",
    "mcp_catalog_servers",
    "mcp_catalog",
    "mcp_catalog_update",
    "mcp_catalog_delete",
    "mcp_catalog_reveal",
    "mcp_catalog_index",
    "glossary_load",
    "glossary_save",
    "glossary_use_file",
    "glossary_save_as",
    "glossary_use_own_copy",
    "glossary_export",
    "glossary_import",
    "glossary_add_file",
    "glossary_remove_file",
    "glossary_gaps",
    "glossary_gap_ignore",
    "glossary_gaps_clear",
    "db_logins",
    "db_login_assign",
    "db_login_save",
    "db_login_delete",
];

pub fn handler() -> Handler {
    Box::new(tauri::generate_handler![
        tables::data_servers,
        tables::data_connect_tunnel,
        tables::data_disconnect,
        catalogs::data_catalog,
        catalogs::data_catalog_reload,
        tables::data_sqlite_cache,
        tables::data_sqlite_refresh,
        tables::data_sqlite_set_plain,
        tables::data_table_page,
        tables::data_table_count,
        tables::data_structure,
        tables::data_schema_overview,
        tables::data_add_filter,
        queries::data_open_in_query,
        queries::data_queries,
        queries::data_query_create,
        queries::data_query_update,
        queries::data_query_duplicate,
        queries::data_query_open,
        queries::data_table_open,
        queries::data_query_close,
        queries::data_query_select,
        queries::data_query_run,
        queries::data_query_explain,
        history::data_query_history,
        history::data_query_history_remove,
        history::data_query_history_clear,
        queries::data_completions,
        queries::data_function_hint,
        queries::data_index_hints,
        queries::data_format_sql,
        tables::data_format_value,
        tables::data_settings,
        tables::data_set_row_limit,
        tables::data_hidden_columns,
        tables::data_set_hidden_columns,
        tables::data_filter_history,
        tables::data_clear_filter_history,
        export::data_export_options,
        export::data_set_export_options,
        export::data_export_preview,
        export::data_export,
        windows::data_open_window,
        windows::data_window_state,
        windows::data_set_window_state,
        windows::data_main_pending,
        mcp_tools::data_mcp_tools,
        mcp_tools::data_mcp_refresh_tools,
        mcp_tools::data_mcp_tool_run,
        mcp_tools::data_mcp_recent,
        mcp_tools::data_mcp_recent_clear,
        mcp_tools::data_mcp_set_role,
        catalogs::mcp_catalog_servers,
        catalogs::mcp_catalog,
        catalogs::mcp_catalog_update,
        catalogs::mcp_catalog_delete,
        catalogs::mcp_catalog_reveal,
        catalogs::mcp_catalog_index,
        glossary::glossary_load,
        glossary::glossary_save,
        glossary::glossary_use_file,
        glossary::glossary_save_as,
        glossary::glossary_use_own_copy,
        glossary::glossary_export,
        glossary::glossary_import,
        glossary::glossary_add_file,
        glossary::glossary_remove_file,
        gaps::glossary_gaps,
        gaps::glossary_gap_ignore,
        gaps::glossary_gaps_clear,
        logins::db_logins,
        logins::db_login_assign,
        logins::db_login_save,
        logins::db_login_delete,
    ])
}

/// Rejection of a command (`CommandError` in api-data.ts): broken input or an internal failure. Expected outcomes
/// (refused filter, tunnel down, server error) are part of the results instead.
#[derive(Debug, Clone, Serialize)]
pub struct CommandError {
    kind: &'static str,
    pub(super) message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    problems: Option<Vec<dto::TermProblems>>,
}

impl CommandError {
    pub fn input(message: impl Into<String>) -> Self {
        Self {
            kind: "input",
            message: message.into(),
            problems: None,
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            kind: "internal",
            message: message.into(),
            problems: None,
        }
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            kind: "failed",
            message: message.into(),
            problems: None,
        }
    }

    /// `glossary_save`: problems per term (kind "invalid").
    pub fn invalid(message: impl Into<String>, problems: Vec<dto::TermProblems>) -> Self {
        Self {
            kind: "invalid",
            message: message.into(),
            problems: Some(problems),
        }
    }
}

pub type CmdResult<T> = Result<T, CommandError>;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs blocking work (database clients, catalog files, native panels, secret store) off the main thread.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| CommandError::internal(format!("Task failed: {e}")))
}

/// A parsed catalog file and the updater generation it belongs to.
type CachedCatalog = (u64, Option<Arc<ServerSchema>>);

/// State of this module (managed as [`Data`]).
pub struct DataState {
    pub app: AppHandle,
    pub data: Arc<DataContext>,
    pub auth: Arc<Auth>,
    /// Query tabs with delayed saving (flushed by a 1 s timer, on drop and by [`flush`]).
    pub store: DataStore<'static>,
    /// Last results per `resultId` (quick filters, "Open n Rows in Query", export).
    pub results: Mutex<ResultCache>,
    /// Live table structures (declared types of binary columns, primary key for "Open n Rows in Query").
    pub structures: Mutex<HashMap<(String, String), TableStructure>>,
    /// Statements run in the Query tab (ADR 0079).
    pub history: Arc<molecp_data::query_history::QueryHistory>,
    /// Words no glossary term explains (ADR 0084).
    pub gaps: Arc<molecp_data::glossary_gaps::GlossaryGaps>,
    /// Earlier arguments per tool of the MCP servers – in memory only (ADR 0075).
    pub recent: Mutex<recent::RecentArguments>,
    /// Extra Data windows: what they show (in memory – they do not survive a restart).
    pub windows: Mutex<HashMap<String, dto::DataWindowState>>,
    /// "Open in Data" / "Open in Query" while the main window does not exist: closing destroys it (its web view grew to
    /// gigabytes while only hidden, 2026-12-09), so the event would reach nobody – the new window takes it at start.
    pub main_pending: Mutex<dto::MainPending>,
    pub glossary: Arc<Mutex<GlossaryStore>>,
    /// Ids the frontend used for the entries of the last answer (kept across reloads by term).
    pub glossary_ids: Mutex<Vec<(String, String)>>,
    /// Tunnel states last sent with `data-tunnel-status`.
    pub tunnels: Mutex<HashMap<String, dto::TunnelDto>>,
    /// Ids and titles of the Data tab's sources last seen by the relay – a change sends `data-servers-changed`.
    pub sources: Mutex<Vec<(String, String)>>,
    /// Database login accounts whose password was saved / removed in this app run (`hasPassword` without reading
    /// the secret store).
    pub passwords: Mutex<HashMap<String, bool>>,
    /// Parsed catalog files by server, valid for one `CatalogUpdater::generation` (completion runs per keystroke).
    catalogs: Mutex<HashMap<String, CachedCatalog>>,
    watcher: Mutex<Option<GlossaryWatcher>>,
}

impl std::fmt::Debug for DataState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DataState").finish_non_exhaustive()
    }
}

impl Drop for DataState {
    fn drop(&mut self) {
        self.store.flush();
    }
}

impl DataState {
    pub fn tunnel_info(&self) -> &dyn TunnelInfo {
        self.data.app.as_ref()
    }

    pub fn emit<S: Serialize + Clone>(&self, name: &str, payload: S) {
        let _ = self.app.emit(name, payload);
    }

    /// The server's catalog (reads the file once per catalog change – call off the main thread).
    pub fn catalog(&self, server: &str) -> Option<Arc<ServerSchema>> {
        let generation = self.data.updater.generation();
        if let Some((cached, schema)) = locked(&self.catalogs).get(server)
            && *cached == generation
        {
            return schema.clone();
        }
        let schema = self.data.updater.store.load(server).map(Arc::new);
        let mut cache = locked(&self.catalogs);
        if cache.len() > 64 {
            cache.clear();
        }
        cache.insert(server.to_owned(), (generation, schema.clone()));
        schema
    }

    /// A table of the server's catalog by `schema.name`.
    pub fn table(&self, server: &str, qualified: &str) -> Option<CatalogTable> {
        self.catalog(server)?
            .tables
            .iter()
            .find(|t| t.qualified_name() == qualified)
            .cloned()
    }

    /// The live structure loaded for the table in this run (Structure pane / header marks).
    pub fn structure(&self, server: &str, qualified: &str) -> Option<TableStructure> {
        locked(&self.structures)
            .get(&(server.to_owned(), qualified.to_owned()))
            .cloned()
    }
}

/// Managed handle of [`DataState`].
#[derive(Debug, Clone)]
pub struct Data(pub Arc<DataState>);

/// Called once in `setup` after `AppCore` is managed: creates the state, the store flush timer, the glossary file
/// watcher, the catalog change hook and the tunnel status relay.
pub fn init(app: &AppHandle) {
    let Some(core) = app.try_state::<AppCore>() else {
        eprintln!("data commands: AppCore missing");
        return;
    };
    // `DataStore` borrows its `TunnelInfo` for its whole life; the state lives as long as the app, so one Arc clone is
    // leaked once at startup (a few bytes) instead of changing the data crate's API.
    let info: &'static Arc<dyn TunnelInfo> = Box::leak(Box::new(Arc::clone(&core.data.app)));
    let glossary_path = glossary_store::current_path(core.settings().glossary_path.as_deref());
    let state = Arc::new(DataState {
        app: app.clone(),
        data: Arc::clone(&core.data),
        auth: Arc::clone(&core.auth),
        store: DataStore::new(info.as_ref()),
        results: Mutex::new(ResultCache::default()),
        structures: Mutex::new(HashMap::new()),
        history: Arc::clone(&core.query_history),
        gaps: Arc::clone(&core.glossary_gaps),
        recent: Mutex::new(recent::RecentArguments::default()),
        windows: Mutex::new(HashMap::new()),
        main_pending: Mutex::new(dto::MainPending::default()),
        glossary: Arc::new(Mutex::new(GlossaryStore::open(glossary_path))),
        glossary_ids: Mutex::new(Vec::new()),
        tunnels: Mutex::new(HashMap::new()),
        sources: Mutex::new(Vec::new()),
        passwords: Mutex::new(HashMap::new()),
        catalogs: Mutex::new(HashMap::new()),
        watcher: Mutex::new(None),
    });
    let emitter = app.clone();
    let watcher = GlossaryWatcher::start(
        Arc::clone(&state.glossary),
        Duration::from_secs(3),
        Box::new(move |_| {
            let _ = emitter.emit("glossary-file-changed", dto::Empty {});
        }),
    );
    *locked(&state.watcher) = Some(watcher);
    start_flush_timer(Arc::downgrade(&state));
    events::start(&state);
    app.manage(Data(state));
}

/// Writes pending query tab edits now. The app shell should call this at quit (`RunEvent::Exit`) – the 1 s timer
/// covers everything else.
#[allow(dead_code)] // for main.rs (`RunEvent::Exit`) – not wired from this module
pub fn flush(app: &AppHandle) {
    if let Some(data) = app.try_state::<Data>() {
        data.0.store.flush();
    }
}

fn start_flush_timer(state: Weak<DataState>) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let Some(state) = state.upgrade() else { return };
            state.store.flush();
        }
    });
}
