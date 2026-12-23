//! Data tab: servers, table pages, row count, structure, quick filters, value viewer, settings, hidden columns and
//! filter history. Statements are built and checked by `DataContext` (`TableQuery` + read-only check as last step).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use molecp_catalog::catalog::CatalogTable;
use molecp_data::browser::{self, PageRequest, binary_columns};
use molecp_data::store;
use molecp_sql::format::{self, ValueFormat};
use molecp_sql::kind::ColumnKind;
use molecp_sql::structure::TableStructure;
use molecp_sql::table::{self, SortKey, TableQuery};
use tauri::{Manager as _, State};

use super::cache::KeptResult;
use super::dto::{
    AddFilterResultDto, CountDto, DataErrorDto, DataServerDto, DataSettingsDto, FormattedValueDto, SchemaOverviewDto,
    SchemaOverviewResultDto, SortKeyDto, SqliteCacheDto, StoreEvent, StructureResultDto, TablePageDto,
    TableStructureDto, TabularDto, TunnelDto,
};
use super::{CmdResult, CommandError, Data, DataState, blocking, events, locked, validate};

/// Value viewer input at most (bytes) – the hex dump is capped by the format code itself.
const MAX_VALUE: usize = 64 * 1024 * 1024;

fn millis(elapsed: Duration) -> Option<u64> {
    u64::try_from(elapsed.as_millis()).ok()
}

/// Declared column types: catalog, overridden by the live structure (`DataBrowser.columnTypes`).
pub fn column_types(table: &CatalogTable, structure: Option<&TableStructure>) -> HashMap<String, String> {
    let mut types: HashMap<String, String> = table.columns.iter().map(|c| (c.name.clone(), c.kind.clone())).collect();
    for column in structure.map_or(&[][..], |s| s.columns.as_slice()) {
        types.insert(column.name.clone(), column.type_name.clone());
    }
    types
}

pub fn sort_keys(order: &[SortKeyDto]) -> CmdResult<Vec<SortKey>> {
    if order.len() > validate::MAX_ORDER {
        return Err(CommandError::input("Too many sort columns"));
    }
    for key in order {
        validate::text("Sort column", &key.column, validate::MAX_NAME, false)?;
    }
    Ok(order.iter().map(SortKey::from).collect())
}

/// Store key of a table ("server|schema.table").
pub fn table_key(server: &str, table: &str) -> String {
    format!("{server}|{table}")
}

#[tauri::command]
pub async fn data_servers(data: State<'_, Data>) -> CmdResult<Vec<DataServerDto>> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let info = state.tunnel_info();
        let blocker = info.connection_blocker();
        let mut list: Vec<DataServerDto> = state
            .data
            .sources()
            .into_iter()
            .map(|s| {
                let engine = s.db.engine.dialect_name();
                DataServerDto {
                    kind: engine,
                    engine: Some(engine),
                    // a SQLite file has no tunnel and counts as connected (ADR 0052) – asking the tunnel showed it
                    // as disconnected and "Connect" had nothing to start (Linux test 2026-12-03)
                    tunnel: TunnelDto::new(molecp_data::db::source_state(info, &s.db), || blocker.clone()),
                    title: s.db.title(),
                    server: s.server.id,
                    id: s.db.id,
                    mcp: None,
                }
            })
            .collect();
        // remote MCP servers (ADR 0036) after the databases
        for source in molecp_data::mcp_data::sources(info, &state.data.remote) {
            list.push(DataServerDto {
                kind: "mcp",
                engine: Some(source.engine.dialect_name()),
                tunnel: TunnelDto::new(
                    molecp_data::mcp_data::connection_state(info, &state.data.remote, &source),
                    || blocker.clone(),
                ),
                title: source.title(),
                server: source.endpoint.connection.clone(),
                mcp: Some(super::mcp_tools::info(&state, &source)),
                id: source.id,
            });
        }
        // log modules (ADR 0062) – files only (a log table is read through its database); the Data tab has a session
        // of its own per log, "connected" while it is open
        if let Some(core) = state.app.try_state::<crate::core::AppCore>() {
            for source in core.logs.sources() {
                if !source.connect || source.module.format == molecp_core::log_format::LogFormat::Table {
                    continue;
                }
                list.push(DataServerDto {
                    kind: "log",
                    engine: None,
                    tunnel: if core.logs.data_is_open(&source.id) {
                        TunnelDto::Connected
                    } else {
                        TunnelDto::Disconnected { blocker: None }
                    },
                    title: source.title(),
                    server: source.connection.clone(),
                    mcp: None,
                    id: source.id,
                });
            }
        }
        list
    })
    .await
}

/// The user clicked "Connect" / confirmed "Connect to …?" – the normal tunnel path (queue, askpass, status events).
/// `server_id`: a database source id; it has its own module tunnel (ADR 0033). An MCP server connects in the
/// background: its tunnel (if any), the login in the browser when needed, the session (ADR 0036 addendum).
#[tauri::command]
pub fn data_connect_tunnel(data: State<'_, Data>, server_id: String) -> CmdResult<()> {
    match validate::data_source(&data.0.data, &server_id)? {
        validate::AnySource::Mcp(source) => super::mcp_tools::connect(&data.0, *source),
        source @ validate::AnySource::Database(_) => {
            if let Some(tunnel) = source.tunnel() {
                data.0.tunnel_info().note_user(tunnel);
                data.0.tunnel_info().connect(tunnel);
            }
        }
    }
    Ok(())
}

/// A `SQLite` file on a server read as a copy on this computer (ADR 0052) – `None` for every other source.
fn sqlite_copy(data: &DataState, server_id: &str) -> CmdResult<Option<(String, molecp_core::models::SqliteFile)>> {
    let validate::AnySource::Database(source) = validate::data_source(&data.data, server_id)? else {
        return Ok(None);
    };
    Ok(source
        .db
        .sqlite
        .filter(|(_, file)| {
            !source.server.host.is_empty() && molecp_data::sqlite::reads_copy(&source.db.id, file.process)
        })
        .map(|(_, file)| (source.db.id.clone(), file)))
}

/// Cache state and running download of a `SQLite` copy – the Data tab polls it while it reads (progress bar).
#[tauri::command]
pub async fn data_sqlite_cache(data: State<'_, Data>, server_id: String) -> CmdResult<Option<SqliteCacheDto>> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let Some((source, file)) = sqlite_copy(&state, &server_id)? else {
            return Ok(None);
        };
        let plain = state.tunnel_info().settings().sqlite_cache_plain.contains(&source);
        let download = molecp_data::sqlite::download(&source);
        Ok(Some(SqliteCacheDto {
            hours: file.cache_hours,
            plain,
            stored_at: molecp_data::sqlite::SqliteCache::new(molecp_data::sqlite::cache_dir()).stored_at(&source),
            download_done: download.map(|d| d.done),
            download_total: download.and_then(|d| d.total),
        }))
    })
    .await?
}

/// "Fetch fresh copy" / Reload: drops the cached copy – the next read downloads the file again.
#[tauri::command]
pub async fn data_sqlite_refresh(data: State<'_, Data>, server_id: String) -> CmdResult<()> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        if let Some((source, _)) = sqlite_copy(&state, &server_id)? {
            molecp_data::sqlite::SqliteCache::new(molecp_data::sqlite::cache_dir()).remove(&source);
        }
        Ok(())
    })
    .await?
}

/// Your settings (Connections): cache the copy of this database without encryption on this device.
/// The existing copy is removed either way – it never stays in the form the user just switched away from.
#[tauri::command]
pub async fn data_sqlite_set_plain(data: State<'_, Data>, server_id: String, plain: bool) -> CmdResult<()> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let Some((source, _)) = sqlite_copy(&state, &server_id)? else {
            return Err(CommandError::input(format!(
                "{server_id} is no SQLite database read on this computer"
            )));
        };
        state.tunnel_info().update_settings(&mut |s| {
            if plain {
                s.sqlite_cache_plain.insert(source.clone());
            } else {
                s.sqlite_cache_plain.remove(&source);
            }
        });
        molecp_data::sqlite::SqliteCache::new(molecp_data::sqlite::cache_dir()).remove(&source);
        Ok(())
    })
    .await?
}

/// "Disconnect" of an MCP server in the Data tab: ends the session (a tunnel stays – it belongs to the Connect tab).
#[tauri::command]
pub fn data_disconnect(data: State<'_, Data>, server_id: String) -> CmdResult<()> {
    match validate::data_source(&data.0.data, &server_id)? {
        validate::AnySource::Mcp(source) => {
            data.0.data.remote.disconnect(&source.endpoint);
            Ok(())
        }
        validate::AnySource::Database(_) => Err(CommandError::input(format!("{server_id} is not an MCP server"))),
    }
}

/// Request parts shared by page, count and export.
fn page_request(
    state: &DataState,
    server: &str,
    table: &str,
    filter: &str,
    order: Vec<SortKey>,
) -> CmdResult<Option<PageRequest>> {
    validate::data_source(&state.data, server)?;
    validate::text("Table", table, validate::MAX_NAME, false)?;
    validate::text("Filter", filter, validate::MAX_FILTER, true)?;
    Ok(state.table(server, table).map(|catalog_table| PageRequest {
        server: server.to_owned(),
        structure: state.structure(server, table),
        table: catalog_table,
        filter: filter.to_owned(),
        order,
        limit: TableQuery::DEFAULT_LIMIT,
        offset: 0,
    }))
}

fn unknown_table(table: &str) -> String {
    format!("Unknown table {table} – the table list is read again.")
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // the command's arguments are the contract (api-data.ts)
pub async fn data_table_page(
    data: State<'_, Data>,
    window_id: String,
    server_id: String,
    table: String,
    filter: String,
    order: Vec<SortKeyDto>,
    limit: i64,
    offset: i64,
) -> CmdResult<TablePageDto> {
    validate::window_id(&window_id)?;
    let state = Arc::clone(&data.0);
    let order = sort_keys(&order)?;
    let worker = Arc::clone(&state);
    let (server, name) = (server_id.clone(), table.clone());
    let filtered = !molecp_sql::text::trim_ws_nl(&filter).is_empty();
    let outcome = blocking(move || -> CmdResult<Option<(TablePageDto, bool)>> {
        let Some(mut request) = page_request(&worker, &server, &name, &filter, order)? else {
            return Ok(None);
        };
        request.limit = limit.clamp(1, TableQuery::MAX_LIMIT);
        request.offset = offset.max(0);
        let page = worker.data.load_page(&request);
        let mut dto = TablePageDto {
            sql: page.sql,
            result: None,
            error: None,
            elapsed_ms: millis(page.elapsed),
            has_next_page: false,
            result_id: None,
        };
        match page.result {
            Ok(result) => {
                let types = column_types(&request.table, request.structure.as_ref());
                let kinds = ColumnKind::kinds(&result.columns, &result.rows, &types);
                dto.result = Some(TabularDto::new(&result, &kinds));
                dto.has_next_page = page.has_next;
                let engine = validate::data_source(&worker.data, &server).ok().map(|s| s.engine());
                if let Some(engine) = engine {
                    let kept = KeptResult {
                        server: server.clone(),
                        engine,
                        result,
                        kinds,
                        source: browser::ExportSource::Table {
                            table: request.table.clone(),
                            structure: request.structure.clone().map(Box::new),
                            filter: request.filter.clone(),
                            order: request.order.clone(),
                        },
                    };
                    dto.result_id = Some(locked(&worker.results).insert(kept));
                }
            }
            Err(error) => dto.error = Some(DataErrorDto::from(&error)),
        }
        // an unknown table/column makes `load_page` collect the catalog again
        let collecting = worker.data.updater.is_running(&server);
        Ok(Some((dto, collecting)))
    })
    .await??;
    let Some((page, collecting)) = outcome else {
        // the frontend's table list is older than the catalog file, or the table is gone – read it again
        let worker = Arc::clone(&state);
        let id = server_id.clone();
        blocking(move || worker.data.collect_catalog(&id)).await?;
        events::watch_catalog(&state, &server_id);
        return Ok(TablePageDto {
            sql: String::new(),
            result: None,
            error: Some(DataErrorDto::input(unknown_table(&table))),
            elapsed_ms: None,
            has_next_page: false,
            result_id: None,
        });
    };
    if page.error.is_none() && filtered {
        // `load_page` remembered the filter in the history
        state.emit(
            "data-store-changed",
            StoreEvent {
                what: "filters",
                server_id: server_id.clone(),
            },
        );
    }
    if collecting {
        events::watch_catalog(&state, &server_id);
    }
    Ok(page)
}

#[tauri::command]
pub async fn data_table_count(
    data: State<'_, Data>,
    server_id: String,
    table: String,
    filter: String,
) -> CmdResult<CountDto> {
    let state = Arc::clone(&data.0);
    blocking(move || -> CmdResult<CountDto> {
        let Some(request) = page_request(&state, &server_id, &table, &filter, Vec::new())? else {
            return Ok(CountDto {
                total: None,
                text: unknown_table(&table),
            });
        };
        Ok(match state.data.count_rows(&request) {
            Ok(text) => match text.trim().parse::<i64>() {
                Ok(total) => CountDto {
                    total: Some(total),
                    text: validate::grouped(total),
                },
                Err(_) => CountDto { total: None, text },
            },
            Err(error) => CountDto {
                total: None,
                text: error.to_string(),
            },
        })
    })
    .await?
}

#[tauri::command]
pub async fn data_structure(data: State<'_, Data>, server_id: String, table: String) -> CmdResult<StructureResultDto> {
    let state = Arc::clone(&data.0);
    validate::data_source(&state.data, &server_id)?;
    validate::text("Table", &table, validate::MAX_NAME, false)?;
    blocking(move || {
        let Some(catalog_table) = state.table(&server_id, &table) else {
            return StructureResultDto {
                structure: None,
                error: Some(DataErrorDto::input(unknown_table(&table))),
            };
        };
        match state.data.load_structure(&server_id, &catalog_table) {
            Ok(structure) => {
                let dto = TableStructureDto::from(&structure);
                let mut cache = locked(&state.structures);
                if cache.len() > 256 {
                    cache.clear();
                }
                cache.insert((server_id, table), structure);
                StructureResultDto {
                    structure: Some(dto),
                    error: None,
                }
            }
            Err(error) => StructureResultDto {
                structure: None,
                error: Some(DataErrorDto::from(&error)),
            },
        }
    })
    .await
}

/// Schema overview (click on a schema in the sidebar): tables with engine, rows, sizes, collation, times, comment.
/// `schema` is a catalog schema (MySQL database / PostgreSQL "database.schema") – only schemas of the catalog.
#[tauri::command]
pub async fn data_schema_overview(
    data: State<'_, Data>,
    server_id: String,
    schema: String,
) -> CmdResult<SchemaOverviewResultDto> {
    let state = Arc::clone(&data.0);
    validate::data_source(&state.data, &server_id)?;
    validate::text("Schema", &schema, validate::MAX_NAME, false)?;
    blocking(move || {
        let known = state
            .catalog(&server_id)
            .is_some_and(|c| c.tables.iter().any(|t| t.schema == schema));
        if !known {
            return SchemaOverviewResultDto {
                overview: None,
                error: Some(DataErrorDto::input(format!(
                    "Unknown schema {schema} – reload the table list."
                ))),
            };
        }
        match state.data.load_schema_overview(&server_id, &schema) {
            Ok(overview) => SchemaOverviewResultDto {
                overview: Some(SchemaOverviewDto::new(&schema, &overview)),
                error: None,
            },
            Err(error) => SchemaOverviewResultDto {
                overview: None,
                error: Some(DataErrorDto::from(&error)),
            },
        }
    })
    .await
}

/// Quick filter from cell values (grid context menu): `col = v` / `IN (…)` / `IS NULL`, appended with AND. Binary
/// columns (UUID / 0x… in the grid) filter with the hex literal.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // the command's arguments are the contract (api-data.ts)
pub async fn data_add_filter(
    data: State<'_, Data>,
    server_id: String,
    table: String,
    filter: String,
    column: String,
    values: Vec<Option<String>>,
    result_id: Option<String>,
) -> CmdResult<AddFilterResultDto> {
    let state = Arc::clone(&data.0);
    let engine = validate::data_source(&state.data, &server_id)?.engine();
    validate::text("Table", &table, validate::MAX_NAME, false)?;
    validate::text("Filter", &filter, validate::MAX_FILTER, true)?;
    validate::text("Column", &column, validate::MAX_NAME, false)?;
    if values.is_empty() || values.len() > validate::MAX_VALUES {
        return Err(CommandError::input("No values or too many values for a filter"));
    }
    blocking(move || {
        let declared: BTreeSet<String> = state
            .table(&server_id, &table)
            .map(|t| binary_columns(&t, state.structure(&server_id, &table).as_ref()))
            .unwrap_or_default();
        let shown_binary = result_id
            .and_then(|id| locked(&state.results).get(&id))
            .is_some_and(|kept| {
                kept.server == server_id
                    && kept
                        .result
                        .columns
                        .iter()
                        .position(|c| *c == column)
                        .and_then(|i| kept.kinds.get(i))
                        .is_some_and(|k| *k == ColumnKind::Binary)
            });
        match table::quick_filter(&column, &values, engine, declared.contains(&column) || shown_binary) {
            Ok(condition) => AddFilterResultDto::Filter {
                filter: table::appended_filter(&filter, &condition),
            },
            Err(error) => AddFilterResultDto::Error {
                error: error.to_owned(),
            },
        }
    })
    .await
}

fn value_format(id: &str) -> Option<ValueFormat> {
    [ValueFormat::Text, ValueFormat::Json, ValueFormat::Xml, ValueFormat::Hex]
        .into_iter()
        .find(|f| f.id() == id)
}

#[tauri::command]
pub async fn data_format_value(value: String, format: Option<String>) -> CmdResult<FormattedValueDto> {
    if value.len() > MAX_VALUE {
        return Err(CommandError::input("The value is too large for the viewer"));
    }
    let wanted = match format.as_deref() {
        Some(id) => Some(value_format(id).ok_or_else(|| CommandError::input(format!("Unknown format: {id}")))?),
        None => None,
    };
    blocking(move || {
        let formats = format::formats(&value);
        let chosen = wanted
            .filter(|f| formats.contains(f))
            .or_else(|| formats.first().copied())
            .unwrap_or(ValueFormat::Text);
        FormattedValueDto {
            formats: formats.iter().map(|f| f.id()).collect(),
            format: chosen.id(),
            text: format::render(&value, chosen),
        }
    })
    .await
}

#[tauri::command]
pub fn data_settings(data: State<'_, Data>) -> DataSettingsDto {
    DataSettingsDto {
        row_limit: store::row_limit(&data.0.tunnel_info().settings().ui),
        default_limit: TableQuery::DEFAULT_LIMIT,
        max_limit: TableQuery::MAX_LIMIT,
        export_max_rows: browser::EXPORT_MAX_ROWS,
    }
}

#[tauri::command]
pub fn data_set_row_limit(data: State<'_, Data>, limit: f64) -> i64 {
    let value = validate::limit(limit, TableQuery::DEFAULT_LIMIT, TableQuery::MAX_LIMIT);
    let info = data.0.tunnel_info();
    if store::row_limit(&info.settings().ui) != value {
        info.update_settings(&mut |s| store::set_row_limit(&mut s.ui, value));
    }
    value
}

#[tauri::command]
pub fn data_hidden_columns(data: State<'_, Data>, key: String) -> CmdResult<Vec<String>> {
    validate::store_key(&key)?;
    Ok(store::hidden(&data.0.tunnel_info().settings().ui, &key)
        .into_iter()
        .collect())
}

#[tauri::command]
pub fn data_set_hidden_columns(data: State<'_, Data>, key: String, names: Vec<String>) -> CmdResult<()> {
    validate::store_key(&key)?;
    if names.len() > 10_000 {
        return Err(CommandError::input("Too many columns"));
    }
    for name in &names {
        validate::text("Column", name, validate::MAX_NAME, false)?;
    }
    let names: BTreeSet<String> = names.into_iter().collect();
    let info = data.0.tunnel_info();
    if store::hidden(&info.settings().ui, &key) != names {
        info.update_settings(&mut |s| store::set_hidden(&mut s.ui, &key, &names));
    }
    let server_id = validate::server_of_key(&key).to_owned();
    data.0.emit(
        "data-store-changed",
        StoreEvent {
            what: "hidden",
            server_id,
        },
    );
    Ok(())
}

#[tauri::command]
pub fn data_filter_history(data: State<'_, Data>, key: String) -> CmdResult<Vec<String>> {
    validate::store_key(&key)?;
    Ok(store::filters(&data.0.tunnel_info().settings().ui, &key))
}

#[tauri::command]
pub fn data_clear_filter_history(data: State<'_, Data>, key: String) -> CmdResult<()> {
    validate::store_key(&key)?;
    let info = data.0.tunnel_info();
    if !store::filters(&info.settings().ui, &key).is_empty() {
        info.update_settings(&mut |s| store::clear_filters(&mut s.ui, &key));
    }
    let server_id = validate::server_of_key(&key).to_owned();
    data.0.emit(
        "data-store-changed",
        StoreEvent {
            what: "filters",
            server_id,
        },
    );
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use molecp_catalog::catalog::CatalogColumn;
    use molecp_sql::structure::Column;

    #[test]
    fn declared_types_prefer_the_live_structure() {
        let table = CatalogTable {
            schema: "db".into(),
            name: "t".into(),
            comment: None,
            rows: None,
            view: None,
            columns: vec![
                CatalogColumn {
                    name: "id".into(),
                    kind: "int".into(),
                    comment: None,
                },
                CatalogColumn {
                    name: "uid".into(),
                    kind: "varchar(36)".into(),
                    comment: None,
                },
            ],
        };
        let structure = TableStructure {
            columns: vec![Column::new("uid", "binary(16)", false, "")],
            ..Default::default()
        };
        let types = column_types(&table, Some(&structure));
        assert_eq!(types["id"], "int");
        assert_eq!(types["uid"], "binary(16)");
        assert_eq!(column_types(&table, None)["uid"], "varchar(36)");
        assert_eq!(table_key("s", "db.t"), "s|db.t");
        let order = sort_keys(&[SortKeyDto {
            column: "id".into(),
            descending: true,
        }])
        .unwrap();
        assert_eq!(order, vec![SortKey::desc("id")]);
        assert!(
            sort_keys(&[SortKeyDto {
                column: "a\nb".into(),
                descending: false
            }])
            .is_err()
        );
        assert_eq!(value_format("hex"), Some(ValueFormat::Hex));
        assert_eq!(value_format("yaml"), None);
    }
}
