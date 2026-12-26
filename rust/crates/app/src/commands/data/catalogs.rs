//! Table lists (= the per-user data catalog, ADR 0016/0027): Data tab tree, MCP tab Data Catalog.

use std::sync::Arc;

use molecp_catalog::glossary::catalog_index;
use molecp_core::models::{AiAccess, DatabaseEngine, DatabaseSource, source_server_id};
use molecp_data::{TunnelStatus, mcp_data};
use molecp_engine::servers::View;
use tauri::State;
use tauri_plugin_opener::OpenerExt as _;

use super::dto::{
    CatalogOverviewDto, CatalogServerDto, CatalogStateDto, DataErrorDto, IndexedTableDto, ServerSchemaDto, TunnelDto,
};
use super::{CmdResult, CommandError, Data, DataState, blocking, events, validate};

/// `collectCatalog` of the Data tab / "Update" of AI Assistants → Access: interactive (the user clicked – a locked password may
/// be unlocked), forced. `source`: database source id (ADR 0031). Returns whether a run is going on now.
fn collect(state: &DataState, source: &str) -> bool {
    let info = state.tunnel_info();
    let connected = match validate::data_source(&state.data, source) {
        // an MCP server is read only while the user connected it (ADR 0036 addendum 2026-11-27)
        Ok(validate::AnySource::Mcp(mcp)) => {
            mcp_data::connection_state(info, &state.data.remote, &mcp) == TunnelStatus::Connected
        }
        // a SQLite file has no tunnel (ADR 0052): its ssh login runs with the read – Reload and opening it in the Data
        // tab read the table list (user 2026-12-03: "read the files automatically", translated)
        Ok(validate::AnySource::Database(found)) => {
            molecp_data::db::source_state(info, &found.db) == TunnelStatus::Connected
        }
        Err(_) => info.tunnel_state(source_server_id(source)) == TunnelStatus::Connected,
    };
    if connected && !state.data.updater.is_running(source) {
        state.data.collect_catalog(source);
    }
    state.data.updater.is_running(source)
}

/// Collects in the background and sends the change events when the run ended (also when it failed or did not start).
async fn collect_and_watch(state: Arc<DataState>, server: String) -> CmdResult<()> {
    let worker = Arc::clone(&state);
    let id = server.clone();
    blocking(move || collect(&worker, &id)).await?;
    events::watch_catalog(&state, &server);
    Ok(())
}

#[tauri::command]
pub async fn data_catalog(
    data: State<'_, Data>,
    server_id: String,
    collect_if_missing: bool,
) -> CmdResult<CatalogStateDto> {
    let state = Arc::clone(&data.0);
    validate::data_source(&state.data, &server_id)?;
    let worker = Arc::clone(&state);
    let id = server_id.clone();
    let (catalog, error, started) = blocking(move || {
        let (catalog, error) = worker.data.catalog(&id);
        let started = catalog.is_none() && collect_if_missing && collect(&worker, &id);
        (catalog, error, started)
    })
    .await?;
    if started {
        events::watch_catalog(&state, &server_id);
    }
    Ok(CatalogStateDto {
        catalog: catalog.as_ref().map(ServerSchemaDto::from),
        error: error.as_ref().map(DataErrorDto::from),
        collecting: state.data.updater.is_running(&server_id),
    })
}

#[tauri::command]
pub async fn data_catalog_reload(data: State<'_, Data>, server_id: String) -> CmdResult<()> {
    let state = Arc::clone(&data.0);
    validate::data_source(&state.data, &server_id)?;
    collect_and_watch(state, server_id).await
}

/// MCP tab server list: every database (ADR 0031) of the servers, plus collected catalogs of a server whose forward is
/// gone (so they can be deleted), then the remote MCP servers of the Data tab (2026-11-26: they were missing).
#[tauri::command]
pub async fn mcp_catalog_servers(data: State<'_, Data>) -> CmdResult<Vec<CatalogServerDto>> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let info = state.tunnel_info();
        let summary = state.data.updater.summary();
        let catalogs = info.servers();
        let settings = info.settings();
        let view = View::new(&catalogs, &settings);
        let blocker = info.connection_blocker();
        let mut list = Vec::new();
        for server in catalogs.selectable() {
            let mut sources = server.database_sources();
            // catalogs of databases this server no longer has (forward removed or renamed)
            for id in summary.overview.keys() {
                if source_server_id(id) == server.id && !sources.iter().any(|s| &s.id == id) {
                    let engine = state
                        .data
                        .updater
                        .store
                        .load(id)
                        .map_or(DatabaseEngine::Mysql, |c| c.database_engine());
                    sources.push(DatabaseSource {
                        id: id.clone(),
                        server: server.id.clone(),
                        forward: usize::MAX,
                        engine,
                        label: id[server.id.len()..]
                            .trim_start_matches(DatabaseSource::SEPARATOR)
                            .to_owned(),
                        primary: id == &server.id,
                        data_tab: false,
                        ai: AiAccess::Off,
                        tunnel: String::new(),
                        sqlite: None,
                        tls: molecp_core::models::DatabaseTls::Prefer,
                        tls_name: String::new(),
                        protocol: molecp_core::models::DatabaseProtocol::Native,
                        rules: molecp_core::data_rule::DataRules::default(),
                    });
                }
            }
            for source in sources {
                let overview = summary.overview.get(&source.id);
                list.push(CatalogServerDto {
                    kind: "database",
                    direct: false,
                    title: source.title(),
                    server: server.id.clone(),
                    module: source.label.clone(),
                    engine: source.engine.dialect_name(),
                    tunnel: TunnelDto::new(
                        if source.sqlite.is_some() {
                            molecp_data::db::source_state(info, &source)
                        } else {
                            info.tunnel_state(if source.tunnel.is_empty() {
                                &server.id
                            } else {
                                &source.tunnel
                            })
                        },
                        || blocker.clone(),
                    ),
                    ai_named: source.ai != AiAccess::Auto,
                    overview: overview.map(|o| CatalogOverviewDto {
                        updated: o.updated.iso8601(),
                        access: o.access,
                        tables: o.tables,
                        databases: o.databases,
                    }),
                    running: state.data.updater.is_running(&source.id),
                    failure: state.data.updater.failure(&source.id),
                    ssh_user: view.ssh_user(server),
                    id: source.id,
                });
            }
        }
        // remote MCP servers (ADR 0036): their table list comes from the server's tools. It is not in the summary
        // (find_data leaves it out – assistants reach these servers through the gateway), so it is read here.
        for source in mcp_data::sources(info, &state.data.remote) {
            let overview = state
                .data
                .updater
                .store
                .load(&source.id)
                .map(|c| molecp_catalog::catalog::summary(std::slice::from_ref(&c), &|_| String::new()))
                .and_then(|s| s.overview.into_values().next());
            let overview = overview.as_ref();
            list.push(CatalogServerDto {
                kind: "mcp",
                direct: source.tunnel().is_none(),
                title: source.title(),
                server: source.endpoint.connection.clone(),
                module: String::new(),
                engine: source.engine.dialect_name(),
                tunnel: TunnelDto::new(mcp_data::connection_state(info, &state.data.remote, &source), || {
                    blocker.clone()
                }),
                ai_named: false,
                overview: overview.map(|o| CatalogOverviewDto {
                    updated: o.updated.iso8601(),
                    access: o.access,
                    tables: o.tables,
                    databases: o.databases,
                }),
                running: state.data.updater.is_running(&source.id),
                failure: state.data.updater.failure(&source.id),
                ssh_user: String::new(),
                id: source.id,
            });
        }
        list
    })
    .await
}

#[tauri::command]
pub async fn mcp_catalog(data: State<'_, Data>, server_id: String) -> CmdResult<Option<ServerSchemaDto>> {
    let state = Arc::clone(&data.0);
    validate::text("Server", &server_id, validate::MAX_NAME, false)?;
    blocking(move || {
        state
            .data
            .updater
            .store
            .load(&server_id)
            .as_ref()
            .map(ServerSchemaDto::from)
    })
    .await
}

#[tauri::command]
pub async fn mcp_catalog_update(data: State<'_, Data>, server_id: String) -> CmdResult<()> {
    let state = Arc::clone(&data.0);
    // databases and remote MCP servers (their catalog is collected through the reviewed tools)
    validate::data_source(&state.data, &server_id)?;
    collect_and_watch(state, server_id).await
}

/// A database whose catalog file may be touched: in connections.yaml, or a file exists for it (server removed since).
fn catalog_server(state: &DataState, id: &str) -> CmdResult<()> {
    validate::text("Server", id, validate::MAX_NAME, false)?;
    if validate::data_source(&state.data, id).is_ok() || state.data.updater.store.path(id).is_file() {
        Ok(())
    } else {
        Err(CommandError::input(format!("Unknown server: {id}")))
    }
}

#[tauri::command]
pub fn mcp_catalog_delete(data: State<'_, Data>, server_id: String) -> CmdResult<()> {
    catalog_server(&data.0, &server_id)?;
    // the updater's change hook sends data-catalog-changed / catalog-overview-changed
    data.0.data.updater.delete(&server_id);
    Ok(())
}

#[tauri::command]
pub fn mcp_catalog_reveal(data: State<'_, Data>, server_id: String) -> CmdResult<()> {
    catalog_server(&data.0, &server_id)?;
    let store = &data.0.data.updater.store;
    let file = store.path(&server_id);
    let target = if file.is_file() { file } else { store.dir.clone() };
    data.0
        .app
        .opener()
        .reveal_item_in_dir(&target)
        .map_err(|e| CommandError::failed(format!("Could not show {}: {e}", target.display())))
}

/// All tables of all catalogs with access (glossary table picker, column menu) – sorted by name.
#[tauri::command]
pub async fn mcp_catalog_index(data: State<'_, Data>) -> CmdResult<Vec<IndexedTableDto>> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let mut tables: Vec<IndexedTableDto> = catalog_index(&state.data.updater.store.load_all())
            .into_values()
            .map(|t| IndexedTableDto {
                name: t.name,
                servers: t.servers,
                columns: t.columns,
            })
            .collect();
        tables.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        tables
    })
    .await
}
