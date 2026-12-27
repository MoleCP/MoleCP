//! Query tab: tabs per server (shared by all Data windows, `DataStore`), "Open in Query", temporary tabs (not saved,
//! e.g. a statement copied from the MCP activity log – `data_query_open`), running a query
//! (`QueryVariables.prepare` → `ReadOnlySQL.checkSelect` as the last step → client, in `DataContext::run_query`),
//! completion, index hints and function help (pure `molecp-sql` logic, positions in UTF-16).

use std::sync::Arc;

use molecp_core::models::DatabaseEngine;
use molecp_data::browser::{self, QueryRequest, binary_columns};
use molecp_data::store;
use molecp_sql::completion::{self, Context, ItemKind};
use molecp_sql::functions;
use molecp_sql::index_use;
use molecp_sql::kind::ColumnKind;
use molecp_sql::saved::{self, SavedQuery};
use molecp_sql::structure::TableStructure;
use molecp_sql::table::{TableQuery, TableRef};
use tauri::ipc::{InvokeBody, Request};
use tauri::{Manager as _, State};

use super::cache::KeptResult;
use super::dto::{
    self, CompletionItemDto, DataErrorDto, DataWindowState, FunctionHintDto, IndexHintDto, OpenQueryEvent,
    OpenTableEvent, Pane, QueryRunDto, QueryTabsDto, SavedQueryDto, SortKeyDto, StoreEvent, SuggestionsDto, TabularDto,
    TextRangeDto,
};
use super::tables::{sort_keys, table_key};
use super::{CmdResult, CommandError, Data, DataState, blocking, locked, validate};

/// Longest query tab name (rename field).
const MAX_TAB_NAME: usize = 60;
/// Longest plan shown by Explain (lines).
const MAX_PLAN_ROWS: i64 = 5000;

fn queries_changed(state: &DataState, server: &str) {
    state.emit(
        "data-store-changed",
        StoreEvent {
            what: "queries",
            server_id: server.to_owned(),
        },
    );
}

/// The main window remembers the chosen tab per server (settings); an extra window only for the server it shows, in
/// memory (`DataWindowState::query`) – it starts with the first tab unless opened on one.
fn remember_tab(state: &DataState, window_id: &str, server: &str, id: &str) {
    if window_id == "main" {
        let info = state.tunnel_info();
        if store::query_tab(&info.settings().ui, server).as_deref() != Some(id) {
            info.update_settings(&mut |s| store::set_query_tab(&mut s.ui, server, Some(id)));
        }
    } else if let Some(window) = locked(&state.windows).get_mut(window_id)
        && window.server_id.as_deref() == Some(server)
    {
        window.query = Some(id.to_owned());
    }
}

fn database_arg(database: Option<String>) -> CmdResult<Option<String>> {
    match database {
        Some(db) => {
            validate::text("Database", &db, validate::MAX_NAME, false)?;
            Ok(Some(db).filter(|d| !d.is_empty()))
        }
        None => Ok(None),
    }
}

fn name_arg(name: Option<String>) -> CmdResult<Option<String>> {
    match name {
        Some(name) => {
            validate::text("Name", &name, validate::MAX_NAME, false)?;
            let trimmed: String = molecp_core::text::trim_blank(&name)
                .chars()
                .take(MAX_TAB_NAME)
                .collect();
            Ok(Some(trimmed).filter(|n| !n.is_empty()))
        }
        None => Ok(None),
    }
}

/// A new tab: fresh id, next free "Query n" name.
fn new_tab(existing: &[SavedQuery], sql: &str, database: Option<&str>) -> SavedQuery {
    let id = store::empty_tab().id;
    SavedQuery::new(&id, &saved::new_name(existing), sql, database)
}

/// "Open in Query": the shown data as a readable statement (visible columns, filter, sort, limit, page) – or the
/// selected rows by their single-column primary key. The statement only goes into the editor; running it passes the
/// Query tab's checks.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // the command's arguments are the contract (api-data.ts)
pub async fn data_open_in_query(
    data: State<'_, Data>,
    window_id: String,
    server_id: String,
    table: String,
    filter: Option<String>,
    order: Option<Vec<SortKeyDto>>,
    limit: i64,
    offset: Option<i64>,
    result_id: Option<String>,
    row_indexes: Option<Vec<usize>>,
) -> CmdResult<SavedQueryDto> {
    validate::window_id(&window_id)?;
    let state = Arc::clone(&data.0);
    let engine = validate::data_source(&state.data, &server_id)?.engine();
    let filter = filter.unwrap_or_default();
    validate::text("Filter", &filter, validate::MAX_FILTER, true)?;
    let order = sort_keys(&order.unwrap_or_default())?;
    let rows = row_indexes.unwrap_or_default();
    if rows.len() > validate::MAX_VALUES {
        return Err(CommandError::input("Too many rows selected"));
    }
    let worker = Arc::clone(&state);
    let changed_id = server_id.clone();
    let query = blocking(move || -> CmdResult<SavedQuery> {
        let catalog_table = worker
            .table(&server_id, &table)
            .ok_or_else(|| CommandError::input(format!("Unknown table {table}")))?;
        let structure = worker.structure(&server_id, &table);
        let reference = TableRef::new(engine, &catalog_table.schema, &catalog_table.name);
        let hidden = store::hidden(&worker.tunnel_info().settings().ui, &table_key(&server_id, &table));
        let all: Vec<String> = catalog_table.columns.iter().map(|c| c.name.clone()).collect();
        let binary = binary_columns(&catalog_table, structure.as_ref());
        let mut query = TableQuery::new(reference.clone());
        molecp_sql::text::trim_ws_nl(&filter).clone_into(&mut query.filter);
        query.order = order;
        query.limit = limit.clamp(1, TableQuery::MAX_LIMIT);
        query.offset = offset.unwrap_or(0).max(0);
        if !hidden.is_empty() {
            query.columns = Some(all.iter().filter(|c| !hidden.contains(*c)).cloned().collect());
        }
        let mut query = query.with_binary(binary.clone(), all);
        // selected rows: `pk IN (…)` with the key values as the grid shows them (single-column primary key only)
        let key = structure.as_ref().and_then(|s| {
            let primary: Vec<_> = s.keys.iter().filter(|k| k.kind == "PRIMARY").collect();
            match primary.as_slice() {
                [key] if key.columns.len() == 1 => key.columns.first().cloned(),
                _ => None,
            }
        });
        if let (Some(key), Some(id), false) = (key, result_id, rows.is_empty())
            && let Some(kept) = locked(&worker.results).get(&id)
            && kept.server == server_id
            && let Some(index) = kept.result.columns.iter().position(|c| *c == key)
        {
            let values: Vec<Option<String>> = rows
                .iter()
                .filter_map(|&r| kept.result.rows.get(r))
                .map(|row| row.get(index).cloned().flatten())
                .collect();
            query = query.selecting_rows(&key, &values, binary.contains(&key));
        }
        let mut tab = new_tab(
            &worker.store.queries(&server_id),
            &query.script(),
            Some(reference.connection_database()),
        );
        tab.name.clone_from(&catalog_table.name);
        worker.store.insert(&server_id, tab.clone(), None);
        remember_tab(&worker, &window_id, &server_id, &tab.id);
        Ok(tab)
    })
    .await??;
    queries_changed(&state, &changed_id);
    Ok(SavedQueryDto::from(&query))
}

#[tauri::command]
pub fn data_queries(data: State<'_, Data>, window_id: String, server_id: String) -> CmdResult<QueryTabsDto> {
    validate::window_id(&window_id)?;
    validate::data_source(&data.0.data, &server_id)?;
    let list = data.0.store.queries(&server_id);
    let remembered = if window_id == "main" {
        store::query_tab(&data.0.tunnel_info().settings().ui, &server_id)
    } else {
        locked(&data.0.windows)
            .get(&window_id)
            .filter(|w| w.server_id.as_deref() == Some(server_id.as_str()))
            .and_then(|w| w.query.clone())
    };
    let selected_id = remembered
        .filter(|id| list.iter().any(|q| &q.id == id))
        .or_else(|| list.first().map(|q| q.id.clone()));
    Ok(QueryTabsDto {
        queries: dto::saved_queries(&list),
        selected_id,
    })
}

#[tauri::command]
pub fn data_query_create(
    data: State<'_, Data>,
    window_id: String,
    server_id: String,
    sql: Option<String>,
    database: Option<String>,
    after: Option<String>,
    temporary: Option<bool>,
) -> CmdResult<SavedQueryDto> {
    validate::window_id(&window_id)?;
    validate::data_source(&data.0.data, &server_id)?;
    let sql = sql.unwrap_or_default();
    validate::text("SQL", &sql, validate::MAX_SQL, true)?;
    let database = database_arg(database)?;
    let mut tab = new_tab(&data.0.store.queries(&server_id), &sql, database.as_deref());
    tab.temporary = temporary.unwrap_or(false);
    data.0.store.insert(&server_id, tab.clone(), after.as_deref());
    remember_tab(&data.0, &window_id, &server_id, &tab.id);
    queries_changed(&data.0, &server_id);
    Ok(SavedQueryDto::from(&tab))
}

/// `database: null` = the login's default; an absent key leaves it unchanged – told apart via the raw payload
/// (Tauri maps both to `None` for an `Option` argument).
#[tauri::command]
pub fn data_query_update(
    data: State<'_, Data>,
    request: Request<'_>,
    server_id: String,
    id: String,
    sql: Option<String>,
    name: Option<String>,
    temporary: Option<bool>,
) -> CmdResult<()> {
    validate::data_source(&data.0.data, &server_id)?;
    validate::text("Query id", &id, validate::MAX_NAME, false)?;
    let database = match request.body() {
        InvokeBody::Json(body) => match body.get("database") {
            None => None,
            Some(serde_json::Value::Null) => Some(None),
            Some(serde_json::Value::String(db)) => Some(database_arg(Some(db.clone()))?),
            Some(_) => return Err(CommandError::input("database must be a string or null")),
        },
        InvokeBody::Raw(_) => return Err(CommandError::input("Unexpected payload")),
    };
    if let Some(sql) = &sql {
        validate::text("SQL", sql, validate::MAX_SQL, true)?;
    }
    let name = name_arg(name)?;
    if !data.0.store.queries(&server_id).iter().any(|q| q.id == id) {
        return Ok(()); // closed in another window meanwhile
    }
    // typing (sql only) is saved delayed; name and database changes right away (DataStore)
    data.0.store.update(&server_id, &id, false, |query| {
        if let Some(sql) = sql {
            query.sql = sql;
        }
        if let Some(name) = name {
            query.name = name;
        }
        if let Some(database) = database {
            query.database = database;
        }
        // "Keep" (temporary → saved) or "Make Temporary"; saved right away either way (DataStore)
        if let Some(temporary) = temporary {
            query.temporary = temporary;
        }
    });
    queries_changed(&data.0, &server_id);
    Ok(())
}

#[tauri::command]
pub fn data_query_duplicate(
    data: State<'_, Data>,
    window_id: String,
    server_id: String,
    id: String,
) -> CmdResult<SavedQueryDto> {
    validate::window_id(&window_id)?;
    validate::data_source(&data.0.data, &server_id)?;
    let list = data.0.store.queries(&server_id);
    let source = list
        .iter()
        .find(|q| q.id == id)
        .ok_or_else(|| CommandError::input("Unknown query tab"))?;
    let mut copy = new_tab(&list, &source.sql, source.database.as_deref());
    copy.name = format!("{} copy", source.name).chars().take(MAX_TAB_NAME).collect();
    copy.temporary = source.temporary;
    data.0.store.insert(&server_id, copy.clone(), Some(&id));
    remember_tab(&data.0, &window_id, &server_id, &copy.id);
    queries_changed(&data.0, &server_id);
    Ok(SavedQueryDto::from(&copy))
}

/// The Data tab's source id of a name from the MCP activity log: the log keeps the name the AI assistant passed (any
/// alias, any case) – tab, event and the main window's server need the source id, or the Data tab cannot find the
/// server and stays on the one shown before. A database the Data tab does not list would open on another one (main
/// window) or not at all – say why instead.
fn logged_source(data: &State<'_, Data>, server_id: String, what: &str) -> CmdResult<String> {
    let server_id = match validate::data_source(&data.0.data, &server_id) {
        Ok(validate::AnySource::Database(source)) => source.db.id,
        Ok(validate::AnySource::Mcp(_)) => server_id,
        Err(error) => molecp_data::db::find_source_by_name(data.0.data.app.as_ref(), &server_id)
            .map(|(_, source)| source.id)
            .ok_or(error)?,
    };
    if !molecp_data::mcp_data::is_mcp(&server_id) && !data.0.data.sources().iter().any(|s| s.db.id == server_id) {
        return Err(CommandError::input(format!(
            "“{server_id}” is not in the Data tab – select it for Connect (or turn on its Data tab) to open {what}."
        )));
    }
    Ok(server_id)
}

/// MCP activity → "Open in Data" of a Redis `browse_table` (ADR 0054 addendum 2026-12-02 – Redis has no Query pane):
/// the key group with the pattern the AI assistant used in the filter field, read by the Data tab like a click on the
/// group (user 2026-12-03). Where it opens follows `data_query_open`: the main
/// window when it shows that database already or is not open, otherwise an extra Data window.
#[tauri::command]
pub async fn data_table_open(
    app: tauri::AppHandle,
    data: State<'_, Data>,
    server_id: String,
    table: String,
    filter: String,
) -> CmdResult<()> {
    let server_id = logged_source(&data, server_id, "the key group")?;
    if !data
        .0
        .data
        .sources()
        .iter()
        .any(|s| s.db.id == server_id && s.db.engine == DatabaseEngine::Redis)
    {
        return Err(CommandError::input(
            "“Open in Data” is for Redis key groups – use “Open in Query”.",
        ));
    }
    validate::text("Table", &table, validate::MAX_NAME, false)?;
    validate::text("Filter", &filter, validate::MAX_FILTER, false)?;
    let open = OpenTableEvent {
        server_id: server_id.clone(),
        table,
        filter,
    };
    let info = data.0.tunnel_info();
    let main_open = app
        .get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false));
    let main_server = store::data_server(&info.settings().ui);
    if main_open && main_server.is_some_and(|s| s != server_id) {
        let initial = DataWindowState {
            server_id: Some(server_id),
            table: None,
            pane: Pane::Data,
            query: None,
            open_table: Some(open),
            start: None,
        };
        super::windows::open_window(&data.0, initial)?;
        return Ok(());
    }
    if store::data_server(&info.settings().ui).as_deref() != Some(server_id.as_str()) {
        info.update_settings(&mut |s| store::set_data_server(&mut s.ui, Some(&server_id)));
    }
    if app.get_webview_window("main").is_some() {
        data.0.emit("data-open-table", open);
    } else {
        locked(&data.0.main_pending).open_table = Some(open);
    }
    crate::commands::open_main(&app, Some("data"), None);
    Ok(())
}

/// A statement from elsewhere (MCP activity log → "Open in Query") as a temporary query tab of its database. Only the
/// editor gets the text – running it passes the Query tab's checks like anything typed.
/// Where it opens (user 2026-12-01, translated: "otherwise we shift the scope of connection a in the main window"):
/// - the main window's Data tab when it shows that database already or is not open: it remembers server and tab,
///   comes to the front on the Data tab and its browser shows the tab (`data-open-query`);
/// - otherwise an extra Data window on that database and tab – the main window keeps its server, table and results.
#[tauri::command]
pub async fn data_query_open(
    app: tauri::AppHandle,
    data: State<'_, Data>,
    server_id: String,
    sql: String,
    database: Option<String>,
    name: Option<String>,
) -> CmdResult<SavedQueryDto> {
    let server_id = logged_source(&data, server_id, "the query")?;
    // Redis has no Query pane (ADR 0054 addendum 2026-12-02) – the activity offers "Open in Data" for its key browser
    if data
        .0
        .data
        .sources()
        .iter()
        .any(|s| s.db.id == server_id && s.db.engine == DatabaseEngine::Redis)
    {
        return Err(CommandError::input(
            "Redis has no Query tab – copy the command, or open a key group in the Data tab.",
        ));
    }
    validate::text("SQL", &sql, validate::MAX_SQL, true)?;
    let database = database_arg(database)?;
    let name = name_arg(name)?;
    let mut tab = new_tab(&data.0.store.queries(&server_id), &sql, database.as_deref());
    if let Some(name) = name {
        tab.name = name;
    }
    tab.temporary = true;
    data.0.store.insert(&server_id, tab.clone(), None);
    let info = data.0.tunnel_info();
    let main_open = app
        .get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false));
    let main_server = store::data_server(&info.settings().ui);
    if main_open && main_server.is_some_and(|s| s != server_id) {
        queries_changed(&data.0, &server_id);
        let initial = DataWindowState {
            server_id: Some(server_id),
            table: None,
            pane: Pane::Query,
            query: Some(tab.id.clone()),
            open_table: None,
            start: None,
        };
        super::windows::open_window(&data.0, initial)?;
        return Ok(SavedQueryDto::from(&tab));
    }
    remember_tab(&data.0, "main", &server_id, &tab.id);
    if store::data_server(&info.settings().ui).as_deref() != Some(server_id.as_str()) {
        info.update_settings(&mut |s| store::set_data_server(&mut s.ui, Some(&server_id)));
    }
    queries_changed(&data.0, &server_id);
    let query = SavedQueryDto::from(&tab);
    let open = OpenQueryEvent {
        server_id,
        query: query.clone(),
    };
    if app.get_webview_window("main").is_some() {
        data.0.emit("data-open-query", open);
    } else {
        locked(&data.0.main_pending).open_query = Some(open);
    }
    crate::commands::open_main(&app, Some("data"), None);
    Ok(query)
}

#[tauri::command]
pub fn data_query_close(data: State<'_, Data>, server_id: String, id: String) -> CmdResult<Vec<SavedQueryDto>> {
    validate::data_source(&data.0.data, &server_id)?;
    validate::text("Query id", &id, validate::MAX_NAME, false)?;
    // removes the tab's hidden columns too; a server never has no tab
    data.0.store.remove(&server_id, &id);
    queries_changed(&data.0, &server_id);
    data.0.emit(
        "data-store-changed",
        StoreEvent {
            what: "hidden",
            server_id: server_id.clone(),
        },
    );
    Ok(dto::saved_queries(&data.0.store.queries(&server_id)))
}

#[tauri::command]
pub fn data_query_select(data: State<'_, Data>, window_id: String, server_id: String, id: String) -> CmdResult<()> {
    validate::window_id(&window_id)?;
    validate::data_source(&data.0.data, &server_id)?;
    if data.0.store.queries(&server_id).iter().any(|q| q.id == id) {
        remember_tab(&data.0, &window_id, &server_id, &id);
    }
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // the command's arguments are the contract (api-data.ts)
pub async fn data_query_run(
    data: State<'_, Data>,
    window_id: String,
    server_id: String,
    query_id: String,
    sql: String,
    selection_from: usize,
    selection_to: usize,
    database: Option<String>,
    limit: i64,
) -> CmdResult<QueryRunDto> {
    let request = query_request(
        &data,
        &window_id,
        server_id,
        &query_id,
        sql,
        (selection_from, selection_to),
        database,
    )?;
    run(
        &data,
        QueryRequest {
            limit: limit.clamp(1, TableQuery::MAX_LIMIT),
            ..request
        },
        false,
    )
    .await
}

/// "Explain" (ADR 0080): the plan of the statement – it does not run, and it is no entry of the query history.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // the command's arguments are the contract (api-data.ts)
pub async fn data_query_explain(
    data: State<'_, Data>,
    window_id: String,
    server_id: String,
    query_id: String,
    sql: String,
    selection_from: usize,
    selection_to: usize,
    database: Option<String>,
) -> CmdResult<QueryRunDto> {
    let request = query_request(
        &data,
        &window_id,
        server_id,
        &query_id,
        sql,
        (selection_from, selection_to),
        database,
    )?;
    run(&data, request, true).await
}

/// The validated request of a run or an Explain (`limit`: plan lines at most – a run sets its own).
fn query_request(
    data: &State<'_, Data>,
    window_id: &str,
    server_id: String,
    query_id: &str,
    sql: String,
    (from, to): (usize, usize),
    database: Option<String>,
) -> CmdResult<QueryRequest> {
    validate::window_id(window_id)?;
    validate::text("Query id", query_id, validate::MAX_NAME, false)?;
    validate::data_source(&data.0.data, &server_id)?;
    validate::text("SQL", &sql, validate::MAX_SQL, true)?;
    let (selection, cursor) = validate::selection(&sql, from, to)?;
    Ok(QueryRequest {
        server: server_id,
        script: sql,
        selection,
        cursor,
        database: database_arg(database)?,
        limit: MAX_PLAN_ROWS,
    })
}

async fn run(data: &State<'_, Data>, request: QueryRequest, explain: bool) -> CmdResult<QueryRunDto> {
    let state = Arc::clone(&data.0);
    let engine = validate::data_source(&state.data, &request.server)?.engine();
    let watched = request.server.clone();
    let worker = Arc::clone(&state);
    let run = blocking(move || {
        let outcome = if explain {
            state.data.explain_query(&request)
        } else {
            state.data.run_query(&request)
        };
        let settings = state.tunnel_info().settings();
        if !explain && settings.query_history && state.history.record(&request, &outcome, settings.query_history_days) {
            super::history::changed(&state, &request.server);
        }
        let mut run = QueryRunDto {
            plan: match &outcome.result {
                Ok(result) if explain => Some(molecp_sql::explain::plan(result, engine).into()),
                _ => None,
            },
            sql: outcome.sql.clone(),
            ranges: outcome.ranges.iter().copied().map(TextRangeDto::from).collect(),
            variables: outcome.variables,
            result: None,
            more: outcome.more,
            error: None,
            elapsed_ms: u64::try_from(outcome.elapsed.as_millis()).ok(),
            result_id: None,
        };
        match outcome.result {
            Ok(result) => {
                let kinds = ColumnKind::kinds(&result.columns, &result.rows, &std::collections::HashMap::new());
                run.result = Some(TabularDto::new(&result, &kinds));
                let kept = KeptResult {
                    server: request.server,
                    engine,
                    result,
                    kinds,
                    // "export all rows" runs the statement as it was sent (checked again there); a plan is shown whole
                    source: if explain {
                        browser::ExportSource::Shown
                    } else {
                        browser::ExportSource::Query {
                            sql: outcome.sql,
                            database: request.database,
                        }
                    },
                };
                run.result_id = Some(locked(&state.results).insert(kept));
            }
            Err(error) => run.error = Some(DataErrorDto::from(&error)),
        }
        run
    })
    .await?;
    // a table the list still names is gone: `run_query` reads the list again – the sidebar follows when it is done
    if run.error.is_some() && worker.data.updater.is_running(&watched) {
        super::events::watch_catalog(&worker, &watched);
    }
    Ok(run)
}

fn item_kind(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Column => "column",
        ItemKind::Table => "table",
        ItemKind::Schema => "schema",
        ItemKind::Function => "function",
        ItemKind::Keyword => "keyword",
    }
}

/// Completion from the catalog (`DataBrowser.completions`): PostgreSQL only offers the tables of the statement's
/// database; tables of the default schema come without schema.
/// Catalog tables of the server, the context table (Data pane) and the tables / default schema a statement sees:
/// PostgreSQL only the chosen (or the context table's) database, the others every table.
struct Scope {
    context: Option<molecp_sql::catalog::CatalogTable>,
    tables: Vec<molecp_sql::catalog::CatalogTable>,
    default_schema: Option<String>,
}

fn scope(
    state: &DataState,
    server_id: &str,
    engine: DatabaseEngine,
    context_table: Option<String>,
    database: Option<String>,
) -> Option<Scope> {
    let catalog = state.catalog(server_id)?;
    let tables: Vec<molecp_sql::catalog::CatalogTable> = catalog.tables.iter().map(dto::sql_table).collect();
    if tables.is_empty() {
        return None;
    }
    let context: Option<molecp_sql::catalog::CatalogTable> =
        context_table.and_then(|name| tables.iter().find(|t| t.qualified_name() == name).cloned());
    let (scoped, default_schema) = match engine {
        DatabaseEngine::Postgresql => {
            let db = database.or_else(|| {
                context
                    .as_ref()
                    .map(|t| t.schema.split('.').next().unwrap_or_default().to_owned())
            });
            let scoped = match &db {
                Some(db) => tables
                    .iter()
                    .filter(|t| t.schema.starts_with(&format!("{db}.")))
                    .cloned()
                    .collect(),
                None => tables.clone(),
            };
            let schema = context
                .as_ref()
                .map_or_else(|| "public".to_owned(), |t| completion::sql_schema(t, engine).to_owned());
            (scoped, Some(schema))
        }
        // a schema is a database (ClickHouse) or the file's `main` (SQLite) – like MySQL
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb | DatabaseEngine::Clickhouse | DatabaseEngine::Sqlite => {
            (tables.clone(), context.as_ref().map(|t| t.schema.clone()).or(database))
        }
        DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => return None,
    };
    Some(Scope {
        context,
        tables: scoped,
        default_schema,
    })
}

#[tauri::command]
pub async fn data_completions(
    data: State<'_, Data>,
    server_id: String,
    text: String,
    cursor: usize,
    manual: bool,
    database: Option<String>,
    context_table: Option<String>,
) -> CmdResult<Option<SuggestionsDto>> {
    let state = Arc::clone(&data.0);
    let engine = validate::data_source(&state.data, &server_id)?.engine();
    validate::text("SQL", &text, validate::MAX_SQL, true)?;
    let cursor = validate::cursor(&text, cursor)?;
    let database = database_arg(database)?;
    if let Some(table) = &context_table {
        validate::text("Table", table, validate::MAX_NAME, false)?;
    }
    // MongoDB requests and Redis commands are no SQL – no SQL completion (ADR 0054)
    if engine.is_nosql() {
        return Ok(None);
    }
    blocking(move || {
        let Scope {
            context,
            tables: scoped,
            default_schema,
        } = scope(&state, &server_id, engine, context_table, database)?;
        let context_tables: Vec<molecp_sql::catalog::CatalogTable> = context.into_iter().collect();
        let ctx = Context {
            engine,
            tables: &scoped,
            context_tables: &context_tables,
            default_schema: default_schema.as_deref(),
            manual,
        };
        completion::suggestions(&text, cursor, &ctx).map(|s| SuggestionsDto {
            from: s.range.location,
            to: s.range.end(),
            items: s
                .items
                .into_iter()
                .map(|i| CompletionItemDto {
                    kind: item_kind(i.kind),
                    text: i.text,
                    detail: i.detail,
                })
                .collect(),
        })
    })
    .await
}

/// Most tables of one statement whose structure an index check reads after a run (each one 3 small catalog queries).
const MAX_HINT_TABLES: usize = 8;

/// Index hints of the WHERE filter (`filter`: the text is a condition on `context_table`) or of a query
/// (`molecp_sql::index_use`): unknown columns (errors), columns no index can serve, functions / leading wildcards that
/// keep one from being used (notices).
/// Structures come from this run's cache (Structure pane, header marks); `load` (after a query ran) reads the missing
/// ones of the statement's tables – never while typing, a structure read is a database round trip.
#[tauri::command]
pub async fn data_index_hints(
    data: State<'_, Data>,
    server_id: String,
    text: String,
    filter: bool,
    load: bool,
    database: Option<String>,
    context_table: Option<String>,
) -> CmdResult<Vec<IndexHintDto>> {
    let state = Arc::clone(&data.0);
    let source = validate::data_source(&state.data, &server_id)?;
    let engine = source.engine();
    validate::text("SQL", &text, validate::MAX_SQL, true)?;
    let database = database_arg(database)?;
    if let Some(table) = &context_table {
        validate::text("Table", table, validate::MAX_NAME, false)?;
    }
    if !index_use::supported(engine) || text.trim().is_empty() {
        return Ok(Vec::new());
    }
    // MCP servers: only a structure their describe tool already gave – no tool calls for hints
    let load = load && !molecp_data::mcp_data::is_mcp(&server_id);
    blocking(move || {
        let Some(Scope {
            context,
            tables,
            default_schema,
        }) = scope(&state, &server_id, engine, context_table, database)
        else {
            return Vec::new();
        };
        let read: Vec<(molecp_sql::catalog::CatalogTable, Option<String>)> = if filter {
            context.into_iter().map(|t| (t, None)).collect()
        } else {
            let u = molecp_sql::text::utf16(&text);
            let tokens = molecp_sql::lexer::tokens_utf16(&u, engine);
            let mut seen = std::collections::HashSet::new();
            completion::references(&tokens, &u, engine, &tables, default_schema.as_deref())
                .into_iter()
                // the same table twice (self join) needs its alias each time, but one structure read
                .filter(|r| seen.insert((r.table.qualified_name(), r.alias.clone())))
                .take(MAX_HINT_TABLES)
                .map(|r| (r.table.clone(), r.alias))
                .collect()
        };
        let structures: Vec<Option<TableStructure>> = read
            .iter()
            .map(|(table, _)| {
                let qualified = table.qualified_name();
                state.structure(&server_id, &qualified).or_else(|| {
                    let catalog_table = state.table(&server_id, &qualified).filter(|_| load)?;
                    let structure = state.data.load_structure(&server_id, &catalog_table).ok()?;
                    let mut cache = locked(&state.structures);
                    if cache.len() > 256 {
                        cache.clear();
                    }
                    cache.insert((server_id.clone(), qualified), structure.clone());
                    Some(structure)
                })
            })
            .collect();
        // a table without a known structure stays out – its columns then resolve to no table (no false hints)
        let indexed: Vec<index_use::IndexedTable<'_>> = read
            .iter()
            .zip(&structures)
            .filter_map(|((table, alias), structure)| {
                Some(index_use::IndexedTable {
                    name: &table.name,
                    alias: alias.as_deref(),
                    structure: structure.as_ref()?,
                    rows: table.rows,
                })
            })
            .collect();
        if indexed.len() < read.len() && !filter {
            // unknown columns of a missing table could be taken for the other table's – no hints rather than wrong ones
            return Vec::new();
        }
        index_use::hints(&text, engine, &indexed, filter)
            .into_iter()
            .map(|h| IndexHintDto {
                from: h.range.location,
                to: h.range.end(),
                table: h.table,
                column: h.column,
                kind: match h.kind {
                    index_use::HintKind::NoIndex => "noIndex",
                    index_use::HintKind::LaterIndexColumn => "laterIndexColumn",
                    index_use::HintKind::Function => "function",
                    index_use::HintKind::LeadingWildcard => "leadingWildcard",
                    index_use::HintKind::UnknownColumn => "unknownColumn",
                },
                message: h.message,
            })
            .collect()
    })
    .await
}

/// "Format" in the Query tab: the text (selection or whole editor) laid out readably – whitespace and reserved words
/// only (`molecp_sql::pretty`); a text it cannot format without changing it is refused and stays.
#[tauri::command]
pub fn data_format_sql(engine: String, sql: String) -> CmdResult<String> {
    let engine = DatabaseEngine::from_dialect(&engine)
        .ok_or_else(|| CommandError::input(format!("Unknown engine: {engine}")))?;
    validate::text("SQL", &sql, validate::MAX_SQL, true)?;
    molecp_sql::pretty::format(&sql, engine).map_err(CommandError::input)
}

#[tauri::command]
pub fn data_function_hint(engine: String, text: String, cursor: usize) -> CmdResult<Option<FunctionHintDto>> {
    let engine = DatabaseEngine::from_dialect(&engine)
        .ok_or_else(|| CommandError::input(format!("Unknown engine: {engine}")))?;
    validate::text("SQL", &text, validate::MAX_SQL, true)?;
    let cursor = validate::cursor(&text, cursor)?;
    Ok(functions::hint(&text, cursor, engine).map(|hint| FunctionHintDto {
        name: hint.entry.name,
        arguments: hint.entry.arguments.to_vec(),
        argument: hint.argument,
        summary: hint.entry.summary,
        engines: hint.entry.engines.to_string(),
        example: hint.entry.example,
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn new_tabs_get_free_names_and_ids() {
        let first = new_tab(&[], "", None);
        assert_eq!(first.name, "Query 1");
        let second = new_tab(std::slice::from_ref(&first), "SELECT 1", Some("db"));
        assert_eq!(second.name, "Query 2");
        assert_ne!(first.id, second.id);
        assert_eq!(second.database.as_deref(), Some("db"));
        assert_eq!(database_arg(Some(String::new())).unwrap(), None);
        assert!(database_arg(Some("a\nb".into())).is_err());
        assert_eq!(item_kind(ItemKind::Keyword), "keyword");
    }
}
