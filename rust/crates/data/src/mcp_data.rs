//! Remote MCP servers in the Data tab (ADR 0036): an `mcp` module whose tools can list tables, describe a table and
//! run a query is a Data tab source (`mcp:<connection>/<module>`) – table list, data pages, structure, Query tab and
//! COUNT go through those tools; the tool browser calls any tool with a form built from its input schema.
//!
//! Only tools the user confirmed for **read** in AI Assistants → Sources are called (the same review as for AI assistants,
//! ADR 0034); write tools are never called from here. Statements built or typed in the Data tab still pass
//! `read_only::check` / `check_select` as the last step – the remote server's own read-only guarantees are unknown.
//! The table list is stored like a data catalog (`catalog/mcp:<connection>@<module>.json`) but left out of the
//! catalog summary and `find_data` (AI assistants reach these servers through the gateway's tools).

use std::time::{Duration, Instant};

use molecp_catalog::catalog::{CatalogTable, ServerSchema};
use molecp_catalog::remote::{Access, RemoteTool, ToolState};
use molecp_catalog::remote_data::{self as pure, DataTools, RoleChoice, ToolAnswer, ToolCall};
use molecp_core::models::DatabaseEngine;
use molecp_sql::structure::{Column, Key, TableStructure};
use molecp_sql::table::{TableQuery, TableRef};
use molecp_sql::tabular::TabularResult;
use molecp_sql::variables;
use molecp_sql::{qualify, read_only};
use serde_json::Value;

use crate::access::{TunnelInfo, TunnelStatus};
use crate::browser::{DataContext, DataError, ExportSource, Page, PageRequest, QueryOutcome, QueryRequest};
use crate::catalog_store;
use crate::remote::{self, Endpoint, Progress, Remote, RemoteError};

/// Source ids of MCP servers start with this (database sources are server ids, which never contain `:`).
pub const PREFIX: &str = "mcp:";
/// Tables described while collecting the table list (one tool call each) – the rest get their columns when opened.
const DESCRIBE_AT_MOST: usize = 60;

pub fn is_mcp(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// `mcp:<connection>/<module>`.
pub fn source_id(ep: &Endpoint) -> String {
    format!("{PREFIX}{}/{}", ep.connection, ep.module)
}

/// An MCP server as a Data tab source.
#[derive(Debug, Clone)]
pub struct McpSource {
    pub id: String,
    pub endpoint: Endpoint,
    /// Every cached tool with its review state.
    pub tools: Vec<(RemoteTool, ToolState)>,
    /// The tools the Data tab may call: confirmed for read and unchanged since.
    pub readable: Vec<RemoteTool>,
    /// Which readable tools list tables / describe / query.
    pub data: DataTools,
    pub engine: DatabaseEngine,
    /// Neither MySQL nor PostgreSQL is mentioned by the tools – MySQL is assumed.
    pub engine_guessed: bool,
    /// When the tools were fetched ("" = never).
    pub fetched: String,
}

impl McpSource {
    pub fn title(&self) -> String {
        self.endpoint.title()
    }

    /// Module tunnel key, `None` for a direct URL.
    pub fn tunnel(&self) -> Option<&str> {
        self.endpoint.tunnel.as_ref().map(|(_, _, key)| key.as_str())
    }

    /// Tools waiting for the user's review (new or changed).
    pub fn pending(&self) -> usize {
        self.tools
            .iter()
            .filter(|(_, s)| !matches!(s, ToolState::Confirmed(_)))
            .count()
    }

    fn may_call(&self, tool: &str) -> bool {
        self.readable.iter().any(|t| t.name == tool)
    }
}

fn source(app: &dyn TunnelInfo, remote: &Remote, ep: Endpoint) -> McpSource {
    let settings = app.settings();
    let cache = remote.cached_tools(&ep);
    let device = settings.mcp_remote.get(&ep.key);
    let roles = device.map(|d| d.roles.clone()).unwrap_or_default();
    let tools = remote::review_states(&cache, device);
    let readable: Vec<RemoteTool> = tools
        .iter()
        .filter(|(_, s)| *s == ToolState::Confirmed(Access::Read))
        .map(|(t, _)| t.clone())
        .collect();
    let (engine, engine_guessed) = pure::engine(&cache.tools);
    McpSource {
        id: source_id(&ep),
        data: pure::data_tools(&readable, &roles),
        endpoint: ep,
        tools,
        readable,
        engine,
        engine_guessed,
        fetched: cache.fetched,
    }
}

/// The MCP servers of the Data tab: modules of connections ticked for Connect, with an active tunnel, or reached
/// directly (no tunnel to start).
pub fn sources(app: &dyn TunnelInfo, remote: &Remote) -> Vec<McpSource> {
    let settings = app.settings();
    remote::endpoints(&app.servers())
        .into_iter()
        .filter(|ep| {
            !settings.module_off(&ep.connection, &ep.module)
                && ep
                    .tunnel
                    .as_ref()
                    .is_none_or(|(server, _, key)| settings.connect_servers.contains(server) || app.is_active(key))
        })
        .map(|ep| source(app, remote, ep))
        .collect()
}

/// An MCP source by id (also when it is not in the Data tab's list – an extra window may still show it).
pub fn find(app: &dyn TunnelInfo, remote: &Remote, id: &str) -> Option<McpSource> {
    if !is_mcp(id) {
        return None;
    }
    remote::endpoints(&app.servers())
        .into_iter()
        .find(|ep| source_id(ep) == id)
        .map(|ep| source(app, remote, ep))
}

/// Connection state of the source as the Data tab shows it (ADR 0036 addendum 2026-11-27): connected only while a
/// session with the server is open – a reachable URL is not "connected" (the dot was green all the time). A tunnel
/// that is coming up or failed shows its own state; then the Connect's progress or failure; then the session.
pub fn connection_state(app: &dyn TunnelInfo, remote: &Remote, source: &McpSource) -> TunnelStatus {
    endpoint_state(app, remote, &source.endpoint)
}

/// [`connection_state`] of an endpoint.
pub fn endpoint_state(app: &dyn TunnelInfo, remote: &Remote, ep: &Endpoint) -> TunnelStatus {
    if let Some((_, _, key)) = &ep.tunnel {
        match app.tunnel_state(key) {
            TunnelStatus::Connected => {}
            // a Connect waits for the tunnel to be queued / reports why it ended
            TunnelStatus::Disconnected => {
                return match remote.progress(ep) {
                    Some(Progress::Connecting(text)) => TunnelStatus::Connecting(text),
                    Some(Progress::Failed(text)) => TunnelStatus::Failed(text),
                    None => TunnelStatus::Disconnected,
                };
            }
            other => return other,
        }
    }
    match remote.progress(ep) {
        Some(Progress::Connecting(text)) => TunnelStatus::Connecting(text),
        _ if remote.session_open(ep) => TunnelStatus::Connected,
        Some(Progress::Failed(text)) => TunnelStatus::Failed(text),
        None => TunnelStatus::Disconnected,
    }
}

/// At most `max` characters of a server text shown in an error.
fn shortened(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// A role a tool can be chosen for (ADR 0075).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DataRole {
    Tables,
    Query,
}

/// What a tool call returned (tool browser).
#[derive(Debug, Clone)]
pub struct ToolRun {
    pub answer: Result<ToolAnswer, DataError>,
    pub elapsed: Duration,
}

impl DataContext {
    pub fn mcp_source(&self, id: &str) -> Result<McpSource, DataError> {
        find(self.app.as_ref(), &self.remote, id)
            .ok_or_else(|| DataError::Unavailable(format!("Unknown MCP server: {id}")))
    }

    fn mcp_error(source: &McpSource, error: &RemoteError, app: &dyn TunnelInfo) -> DataError {
        match error {
            RemoteError::TunnelDown => DataError::TunnelMissing {
                server: source.endpoint.connection.clone(),
                connecting: false,
                blocker: app.connection_blocker(),
            },
            RemoteError::NeedsLogin => DataError::McpLogin {
                message: format!("Not logged in to {}.", source.title()),
                locked: false,
            },
            RemoteError::LoginLocked => DataError::McpLogin {
                message: format!(
                    "The saved login of {} could not be read – the saved passwords stay locked (unlock prompt \
                     cancelled) or the keychain access was denied.",
                    source.title()
                ),
                locked: true,
            },
            RemoteError::Failed(text) | RemoteError::Unreachable(text) => {
                DataError::Query(format!("{}: {text}", source.title()))
            }
        }
    }

    /// The Data tab calls a server only after the user connected it (tunnel, login, session).
    fn mcp_require_connected(&self, source: &McpSource) -> Result<(), DataError> {
        match connection_state(self.app.as_ref(), &self.remote, source) {
            TunnelStatus::Connected => Ok(()),
            TunnelStatus::Connecting(_) => Err(DataError::McpDisconnected {
                server: source.title(),
                connecting: true,
            }),
            TunnelStatus::Disconnected | TunnelStatus::Failed(_) => Err(DataError::McpDisconnected {
                server: source.title(),
                connecting: false,
            }),
        }
    }

    /// Calls a tool the user confirmed for read. An `isError` answer becomes a server error.
    pub fn mcp_call(&self, source: &McpSource, tool: &str, arguments: &Value) -> Result<ToolAnswer, DataError> {
        if !source.may_call(tool) {
            return Err(DataError::Refused(format!(
                "“{tool}” is not confirmed for reading – review the tools of {} in AI Assistants → Sources → Remote Servers \
                 (write tools are only offered to AI assistants, with your approval per call).",
                source.title()
            )));
        }
        self.mcp_require_connected(source)?;
        let result = self
            .remote
            .call_tool(
                self.app.as_ref(),
                self.secrets.as_ref(),
                &source.endpoint,
                tool,
                arguments,
            )
            .map_err(|e| Self::mcp_error(source, &e, self.app.as_ref()))?;
        let answer = pure::answer(&result);
        if answer.is_error {
            let text = if answer.text.trim().is_empty() {
                "The tool reported an error".to_owned()
            } else {
                answer.text
            };
            return Err(DataError::Query(text));
        }
        Ok(answer)
    }

    /// Tool browser: one call with the arguments from the form.
    pub fn mcp_run_tool(&self, id: &str, tool: &str, arguments: &Value) -> ToolRun {
        let started = Instant::now();
        let answer = self
            .mcp_source(id)
            .and_then(|source| self.mcp_call(&source, tool, arguments));
        ToolRun {
            answer,
            elapsed: started.elapsed(),
        }
    }

    fn query_call(source: &McpSource) -> Result<&ToolCall, DataError> {
        source.data.query.as_ref().ok_or_else(|| {
            DataError::Unavailable(format!(
                "{} has no read-only query tool (a tool like “query” with one SQL argument, confirmed for read in \
                 AI Assistants → Sources) – use the Tools pane.",
                source.title()
            ))
        })
    }

    /// Runs a statement that already passed the read-only check through the query tool (`database`: the Query tab's
    /// choice, for a tool with a database argument).
    fn mcp_rows(
        &self,
        source: &McpSource,
        checked: &str,
        database: Option<&str>,
    ) -> Result<(TabularResult, bool), DataError> {
        let call = Self::query_call(source)?;
        let answer = self.mcp_call(source, &call.tool, &pure::query_arguments(call, checked, database))?;
        let Some(rows) = pure::query_rows(&answer) else {
            let text = answer.text.trim();
            return Err(DataError::Query(if text.is_empty() {
                "The query tool returned no rows".to_owned()
            } else {
                format!("The answer is not a table:\n{}", shortened(text, 2000))
            }));
        };
        Ok((TabularResult::new(rows.columns, rows.rows), rows.note.is_some()))
    }

    /// Table reference without a connection database: the remote server's connection decides that.
    fn mcp_table_ref(source: &McpSource, table: &CatalogTable) -> TableRef {
        TableRef {
            engine: source.engine,
            database: None,
            schema: table.schema.clone(),
            table: table.name.clone(),
        }
    }

    fn mcp_query(source: &McpSource, request: &PageRequest) -> TableQuery {
        let mut query = TableQuery::new(Self::mcp_table_ref(source, &request.table));
        query.filter.clone_from(&request.filter);
        query.order.clone_from(&request.order);
        query.limit = request.limit.clamp(1, TableQuery::MAX_LIMIT);
        query.offset = request.offset.max(0);
        // `SELECT *`: the HEX conversion of binary columns needs the full column list and a known dialect
        query.with_binary(std::collections::BTreeSet::default(), Vec::new())
    }

    pub(crate) fn mcp_load_page(&self, source: &McpSource, request: &PageRequest) -> Page {
        let started = Instant::now();
        let query = Self::mcp_query(source, request);
        let statement = query.select();
        let result = query
            .checked(&statement)
            .map_err(|r| DataError::Refused(format!("Filter refused: {r}")))
            .and_then(|checked| self.mcp_rows(source, &checked, None));
        let (result, has_next) = match result {
            Ok((rows, cut)) => {
                let more = cut || i64::try_from(rows.rows.len()).unwrap_or(i64::MAX) >= query.limit;
                let key = crate::browser::table_key(&source.id, &request.table);
                let filter = request.filter.clone();
                self.app.update_settings(&mut |s| {
                    crate::store::remember_filter(&mut s.ui, &key, &filter);
                });
                (Ok(rows), more)
            }
            Err(e) => (Err(e), false),
        };
        Page {
            sql: statement,
            result,
            elapsed: started.elapsed(),
            has_next,
        }
    }

    pub(crate) fn mcp_count_rows(&self, source: &McpSource, request: &PageRequest) -> Result<String, DataError> {
        let query = Self::mcp_query(source, request);
        let checked = query
            .checked(&query.count())
            .map_err(|r| DataError::Refused(r.message))?;
        let (rows, _) = self.mcp_rows(source, &checked, None)?;
        Ok(rows
            .rows
            .first()
            .and_then(|r| r.first().cloned().flatten())
            .unwrap_or_else(|| "count failed".into()))
    }

    /// Columns from the describe tool; a single-column primary key from `PRI` marks (no indexes, no foreign keys).
    pub(crate) fn mcp_structure(&self, source: &McpSource, table: &CatalogTable) -> Result<TableStructure, DataError> {
        let columns = self.mcp_describe(source, table)?;
        let primary: Vec<&str> = columns
            .iter()
            .filter(|c| c.key == "PRI")
            .map(|c| c.name.as_str())
            .collect();
        let keys = if primary.is_empty() {
            Vec::new()
        } else {
            vec![Key::new("PRIMARY", "PRIMARY", &primary, "")]
        };
        Ok(TableStructure {
            columns: columns
                .iter()
                .map(|c| Column {
                    default_value: c.default_value.clone(),
                    extra: c.extra.clone(),
                    key: c.key.clone(),
                    ..Column::new(&c.name, &c.kind, c.nullable, &c.comment)
                })
                .collect(),
            keys,
            ..Default::default()
        })
    }

    fn mcp_describe(&self, source: &McpSource, table: &CatalogTable) -> Result<Vec<pure::DescribedColumn>, DataError> {
        let call = source.data.describe.as_ref().ok_or_else(|| {
            DataError::Unavailable(format!(
                "{} has no read-only tool to describe a table – the columns show in the Data pane.",
                source.title()
            ))
        })?;
        let answer = self.mcp_call(
            source,
            &call.tool,
            &pure::describe_arguments(call, &table.schema, &table.name),
        )?;
        let columns = answer.table.as_ref().map(pure::columns_from).unwrap_or_default();
        if columns.is_empty() {
            return Err(DataError::Query(format!(
                "The columns could not be read from the answer:\n{}",
                shortened(answer.text.trim(), 2000)
            )));
        }
        Ok(columns)
    }

    pub(crate) fn mcp_run_query(&self, source: &McpSource, request: &QueryRequest) -> QueryOutcome {
        let started = Instant::now();
        let mut outcome = QueryOutcome {
            sql: String::new(),
            variables: Vec::new(),
            result: Err(DataError::Unavailable(String::new())),
            more: false,
            elapsed: Duration::ZERO,
            ranges: Vec::new(),
        };
        let prepared = match variables::prepare(&request.script, request.selection, request.cursor, source.engine) {
            Ok(p) => p,
            Err(r) => {
                outcome.result = Err(DataError::Refused(format!("Query refused: {r}")));
                outcome.elapsed = started.elapsed();
                return outcome;
            }
        };
        outcome.sql.clone_from(&prepared.statement);
        outcome.ranges.clone_from(&prepared.ranges);
        outcome.variables = prepared
            .variables
            .iter()
            .map(|v| format!("{} = {}", v.name, v.value))
            .collect();
        // the chosen database: as the tool's argument, else as the prefix of its table names (the tool has no default
        // database and MySQL runs one statement – no USE). Before the check, which stays the last step.
        let database = request.database.as_deref().filter(|d| !d.is_empty());
        let by_argument = Self::query_call(source).is_ok_and(|c| c.schema_argument.is_some());
        let statement = match database {
            Some(db) if !by_argument => {
                let tables: Vec<String> = self
                    .updater
                    .store
                    .load(&source.id)
                    .map(|c| {
                        c.tables
                            .into_iter()
                            .filter(|t| t.schema == db)
                            .map(|t| t.name)
                            .collect()
                    })
                    .unwrap_or_default();
                qualify::tables(&prepared.statement, db, &tables, source.engine)
            }
            _ => prepared.statement.clone(),
        };
        // last step before the server: SELECT only (nothing is replaced after this)
        outcome.result = match read_only::check_select(&statement, source.engine) {
            Ok(checked) => {
                outcome.sql.clone_from(&checked);
                self.mcp_rows(source, &checked, database.filter(|_| by_argument))
                    .map(|(rows, cut)| {
                        let limit =
                            usize::try_from(request.limit.clamp(1, TableQuery::MAX_LIMIT)).unwrap_or(usize::MAX);
                        let (rows, more) = rows.limited(limit);
                        outcome.more = more || cut;
                        rows
                    })
            }
            Err(r) => Err(DataError::Refused(format!("Query refused: {r}"))),
        };
        outcome.elapsed = started.elapsed();
        outcome
    }

    /// "Export all rows" through the query tool – the remote server's own row cap applies (`true` = cut).
    pub(crate) fn mcp_fetch_all(
        &self,
        source: &McpSource,
        export: &ExportSource,
    ) -> Result<(TabularResult, bool), DataError> {
        let checked = match export {
            ExportSource::Table {
                table, filter, order, ..
            } => {
                let request = PageRequest {
                    server: source.id.clone(),
                    table: table.clone(),
                    structure: None,
                    filter: filter.clone(),
                    order: order.clone(),
                    limit: TableQuery::DEFAULT_LIMIT,
                    offset: 0,
                };
                let query = Self::mcp_query(source, &request);
                query
                    .checked(&query.unlimited())
                    .map_err(|r| DataError::Refused(r.message))?
            }
            ExportSource::Query { sql, database } => {
                if sql.is_empty() {
                    return Err(DataError::Refused("Run the query first".into()));
                }
                // `sql` is the statement as sent (database prefix included); a database argument goes along again
                let checked = read_only::check_select(sql, source.engine).map_err(|r| DataError::Refused(r.message))?;
                return self.mcp_rows(source, &checked, database.as_deref());
            }
            ExportSource::Shown => {
                return Err(DataError::Refused(
                    "A tool's answer cannot be fetched again – export the rows shown".into(),
                ));
            }
        };
        self.mcp_rows(source, &checked, None)
    }

    /// The tables in the answer of `tool`, called without arguments; an answer that is no table list is an error.
    fn mcp_tables(&self, source: &McpSource, tool: &str) -> Result<Vec<CatalogTable>, DataError> {
        let answer = self.mcp_call(source, tool, &Value::Object(serde_json::Map::new()))?;
        let tables = answer.table.as_ref().map(pure::tables_from).unwrap_or_default();
        if tables.is_empty() {
            return Err(DataError::Query(format!(
                "No tables could be read from the answer of “{tool}” (schema-qualified names are needed):\n{}",
                shortened(answer.text.trim(), 1000)
            )));
        }
        Ok(tables)
    }

    /// "Use as Table List" / "Use as Query Tool" and their opposites (ADR 0075): the choice is stored on this device.
    /// A table list is tried first – an answer that is no list changes nothing.
    pub fn mcp_set_role(&self, source: &McpSource, tool: &str, role: DataRole, on: bool) -> Result<(), DataError> {
        let choice = if on {
            let Some(found) = source.readable.iter().find(|t| t.name == tool) else {
                return Err(DataError::Refused(format!("“{tool}” is not confirmed for reading.")));
            };
            let usable = match role {
                DataRole::Tables => pure::list_call(found),
                DataRole::Query => pure::query_call(found),
            };
            if usable.is_none() {
                return Err(DataError::Refused(match role {
                    DataRole::Tables => format!("“{tool}” needs arguments – a table list is called without any."),
                    DataRole::Query => format!("“{tool}” has no SQL argument, or needs further ones."),
                }));
            }
            if role == DataRole::Tables {
                self.mcp_tables(source, tool)?;
            }
            RoleChoice::Tool(tool.to_owned())
        } else {
            RoleChoice::Off
        };
        self.app.update_settings(&mut |s| {
            let roles = &mut s.mcp_remote.entry(source.endpoint.key.clone()).or_default().roles;
            match role {
                DataRole::Tables => roles.tables = Some(choice.clone()),
                DataRole::Query => roles.query = Some(choice.clone()),
            }
        });
        if role == DataRole::Tables {
            if on {
                self.collect_catalog(&source.id);
            } else {
                self.updater.delete(&source.id);
            }
        }
        Ok(())
    }

    /// Reads the table list through the list tool (and the columns of the first tables through the describe tool).
    pub(crate) fn mcp_collect(&self, source: &McpSource) -> Result<ServerSchema, String> {
        let call = source.data.list_tables.as_ref().ok_or_else(|| {
            // a list tool that only waits for the review: say so – "has no tool" sent users looking for a server
            // problem (dev-mcp-open-direct, 2026-11-28)
            let all: Vec<RemoteTool> = source.tools.iter().map(|(t, _)| t.clone()).collect();
            match pure::data_tools(&all, &pure::DataRoles::default()).list_tables {
                Some(waiting) => format!(
                    "“{}” of {} lists the tables but is not confirmed for reading yet – review the tools in the \
                     Tools pane (or AI Assistants → Sources → Remote Servers), then the tables are read.",
                    waiting.tool,
                    source.title()
                ),
                None => format!(
                    "{} has no read-only tool to list tables (e.g. “list_tables”, confirmed for read in AI Assistants → Sources) \
                     – use the Tools pane.",
                    source.title()
                ),
            }
        })?;
        let mut tables = self.mcp_tables(source, &call.tool).map_err(|e| e.to_string())?;
        if source.data.describe.is_some() {
            for table in tables.iter_mut().take(DESCRIBE_AT_MOST) {
                if let Ok(columns) = self.mcp_describe(source, table) {
                    table.columns = pure::catalog_columns(&columns);
                }
            }
        }
        Ok(ServerSchema {
            server: source.id.clone(),
            updated: catalog_store::now(),
            access: true,
            error: None,
            tables,
            engine: (source.engine == DatabaseEngine::Postgresql).then(|| source.engine.title().to_owned()),
        })
    }

    /// "Reload" of an MCP source: collects in the background (the updater's running state and change events).
    pub(crate) fn mcp_collect_catalog(&self, source: McpSource) {
        let context = self.clone();
        let id = source.id.clone();
        self.updater
            .update_with(&id, true, Box::new(move || context.mcp_collect(&source)));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        let ep = Endpoint {
            key: "U/common".into(),
            connection: "dev-mysql1".into(),
            module: "common".into(),
            url: "http://mcp.example.test/mcp".into(),
            login: molecp_core::connections::HttpLogin::default(),
            tunnel: None,
        };
        assert_eq!(source_id(&ep), "mcp:dev-mysql1/common");
        assert!(is_mcp("mcp:dev-mysql1/common"));
        assert!(!is_mcp("dev-mysql1/postgres"));
        assert_eq!(shortened("abcdef", 3), "abc…");
    }
}
