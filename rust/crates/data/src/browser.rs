//! Backend of the Data tab (ADR 0027): table pages, row count, structure,
//! free queries and "export all rows". The UI keeps the view state (chosen server/table, filter text, sort, page) and
//! calls these blocking functions off its main thread.
//!
//! Every statement passes the read-only check as the **last** step before the client: table pages via
//! `TableQuery::checked` (the WHERE filter is user text), the Query tab via `variables::prepare` → `check_select`
//! (nothing is replaced after it; Explain: `explain::statement`, which checks its fixed prefix too – ADR 0080). The
//! client then runs it inside a read-only transaction. A tunnel is never started here – `TunnelMissing` lets the UI ask the user ("Connect" button).

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use molecp_catalog::catalog::{CatalogTable, ServerSchema};
use molecp_core::models::{DatabaseEngine, DatabaseSource, ServerEntry};
use molecp_sql::explain;
use molecp_sql::export::{self, ExportOptions};
use molecp_sql::kind::ColumnKind;
use molecp_sql::lexer::Utf16Range;
use molecp_sql::overview::{SchemaOverview, TableInfo};
use molecp_sql::read_only;
use molecp_sql::structure::TableStructure;
use molecp_sql::table::{self, SortKey, TableQuery, TableRef};
use molecp_sql::tabular::TabularResult;
use molecp_sql::{binary, variables};

use crate::access::{SecretAccess, TunnelInfo, TunnelStatus};
use crate::db::{self, DatabaseConnection};
use crate::mcp_data;
use crate::remote::Remote;
use crate::store;
use crate::updater::CatalogUpdater;

/// Runs the three structure queries (columns, keys, foreign keys – `TableStructure::*_query`) and, with
/// `table_info`, the table's metadata (optional: the structure stands without it). Shared by the Data tab and the
/// MCP `describe_table` keys (control socket).
pub(crate) fn read_structure(
    connection: &DatabaseConnection,
    reference: &TableRef,
    [columns, keys, foreign]: [String; 3],
    table_info: bool,
) -> Result<TableStructure, DataError> {
    let database = Some(reference.connection_database());
    let run = |sql: &str| {
        connection
            .run_table(sql, database, STRUCTURE_MAX_ROWS)
            .map_err(DataError::Query)
    };
    let (c, k, f) = (run(&columns), run(&keys), run(&foreign));
    let info = table_info
        .then(|| TableInfo::query(reference.engine, &reference.schema, Some(&reference.table)))
        .flatten()
        .and_then(|sql| run(&sql).ok())
        .and_then(|rows| TableInfo::parse(&rows).into_iter().next());
    Ok(TableStructure::parse(&c?, &k?, &f?).with_table(info, reference.engine))
}

/// Rows of an export of "all rows" at most (client row cap; the export runs in memory).
pub const EXPORT_MAX_ROWS: i64 = 1_000_000;
/// Row cap of the structure queries.
const STRUCTURE_MAX_ROWS: i64 = 10_000;
/// Tables of one schema overview at most (and columns with another collation).
const OVERVIEW_MAX_ROWS: usize = 20_000;

/// Why something did not run. `Display` is the text the pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataError {
    /// The tunnel is down. `connecting`: it is coming up – run again when connected; otherwise the UI asks the user
    /// to connect (only for actions the user started) unless `blocker` says why connections cannot start.
    TunnelMissing {
        server: String,
        connecting: bool,
        blocker: Option<String>,
    },
    /// Refused by the read-only check or `SET @var` handling (no statement was sent).
    Refused(String),
    /// No connection could be built (client missing, password locked, …).
    Connection(String),
    /// The server or client reported an error.
    Query(String),
    /// The database denied the login (ADR 0077) – the UI offers to set it up right there.
    LoginDenied(Box<db::LoginProblem>),
    /// Server or table unknown / no database forward.
    Unavailable(String),
    /// Remote MCP server (ADR 0036): no login, or the saved one cannot be read now (`locked`) – the UI offers
    /// "Log in…" / "Try again" right there instead of sending the user to AI Assistants → Sources.
    McpLogin { message: String, locked: bool },
    /// Remote MCP server without an open session (ADR 0036 addendum 2026-11-27): the user connects it in the Data
    /// tab (tunnel if any, login, session) – `connecting`: a Connect is running, run again when it is done.
    McpDisconnected { server: String, connecting: bool },
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TunnelMissing {
                server,
                connecting: true,
                ..
            } => {
                write!(
                    f,
                    "Waiting for the tunnel of {server} – this runs as soon as it is connected."
                )
            }
            Self::TunnelMissing {
                server,
                blocker: Some(blocker),
                ..
            } => {
                write!(f, "The tunnel of {server} is not connected: {blocker}")
            }
            Self::TunnelMissing { server, .. } => write!(f, "The tunnel of {server} is not connected."),
            Self::McpDisconnected {
                server,
                connecting: true,
            } => write!(f, "Connecting to {server} – this runs as soon as it is connected."),
            Self::McpDisconnected { server, .. } => write!(f, "{server} is not connected."),
            Self::LoginDenied(problem) => write!(f, "{}\n\n{}", problem.text, problem.detail),
            Self::Refused(text)
            | Self::Connection(text)
            | Self::Query(text)
            | Self::Unavailable(text)
            | Self::McpLogin { message: text, .. } => f.write_str(text),
        }
    }
}

impl std::error::Error for DataError {}

/// What the Data tab works with.
#[derive(Clone)]
pub struct DataContext {
    pub app: Arc<dyn TunnelInfo>,
    pub secrets: Arc<dyn SecretAccess>,
    pub updater: Arc<CatalogUpdater>,
    /// Remote MCP servers as Data tab sources (ADR 0036).
    pub remote: Arc<Remote>,
}

impl fmt::Debug for DataContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataContext")
            .field("updater", &self.updater)
            .finish_non_exhaustive()
    }
}

/// A database of the Data tab: the server (tunnel, SSH user) and which of its database forwards (ADR 0031).
#[derive(Debug, Clone)]
pub struct Source {
    pub server: ServerEntry,
    pub db: DatabaseSource,
}

/// Binary columns of a table: declared types of the catalog, overridden by the live structure.
pub fn binary_columns(table: &CatalogTable, structure: Option<&TableStructure>) -> BTreeSet<String> {
    let mut types: HashMap<&str, &str> = table
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.kind.as_str()))
        .collect();
    for column in structure.map_or(&[][..], |s| s.columns.as_slice()) {
        types.insert(&column.name, &column.type_name);
    }
    table::binary_columns(types)
}

/// Hidden-columns / filter-history key of a table ("server|schema.table").
pub fn table_key(server: &str, table: &CatalogTable) -> String {
    format!("{server}|{}", table.qualified_name())
}

/// One page of the Data grid.
#[derive(Debug, Clone)]
pub struct PageRequest {
    /// Database source id (ADR 0031) – a server id names the server's first database.
    pub server: String,
    pub table: CatalogTable,
    /// Live structure if loaded (declared types for the binary columns).
    pub structure: Option<TableStructure>,
    pub filter: String,
    pub order: Vec<SortKey>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone)]
pub struct Page {
    /// The statement as built (shown in the footer, also when it failed).
    pub sql: String,
    pub result: Result<TabularResult, DataError>,
    pub elapsed: Duration,
    /// The page is full – there may be more rows (the grid enables "next").
    pub has_next: bool,
}

/// One query tab run.
#[derive(Debug, Clone)]
pub struct QueryRequest {
    /// Database source id (ADR 0031).
    pub server: String,
    pub script: String,
    /// Selection / cursor in UTF-16 units (the editor's offsets).
    pub selection: Utf16Range,
    pub cursor: usize,
    pub database: Option<String>,
    pub limit: i64,
}

#[derive(Debug, Clone)]
pub struct QueryOutcome {
    /// The statement as sent (one line, comments dropped) or, when refused, after the variable substitution.
    pub sql: String,
    /// "@name = value" of the SET statements put into the query.
    pub variables: Vec<String>,
    pub result: Result<TabularResult, DataError>,
    /// More rows than the limit – only the first ones are returned.
    pub more: bool,
    pub elapsed: Duration,
    /// What was taken from the editor (UTF-16): the SET statements used and the query – the Query tab outlines them,
    /// also when the server or the check refused it. Empty when nothing could be taken (e.g. two queries selected).
    pub ranges: Vec<Utf16Range>,
}

/// What "export all rows" runs again.
#[derive(Debug, Clone)]
pub enum ExportSource {
    /// The Data grid: filter and order of the shown data, no LIMIT/OFFSET.
    Table {
        table: CatalogTable,
        /// Boxed: a structure is much larger than the `Query` variant
        structure: Option<Box<TableStructure>>,
        filter: String,
        order: Vec<SortKey>,
    },
    /// A query tab: the statement as it was sent last time.
    Query { sql: String, database: Option<String> },
    /// A tool answer of the MCP tool browser (ADR 0036): only the shown rows exist.
    Shown,
}

impl DataContext {
    /// Databases of the Data tab: every MySQL/PostgreSQL module of the Connect servers (or active ones) that is
    /// meant for the Data tab (`data-tab`, ADR 0033).
    pub fn sources(&self) -> Vec<Source> {
        // local SQLite files: a changed file gets a fresh table list (ADR 0052) – cheap when nothing changed
        self.updater
            .update_local_files(self.app.as_ref(), self.secrets.as_ref());
        let settings = self.app.settings();
        db::all_sources(self.app.as_ref())
            .into_iter()
            // a SQLite file on this computer (no host) is always there, like a local folder (ADR 0052)
            .filter(|(s, db)| {
                db.data_tab
                    && !settings.module_off(&s.id, &db.label)
                    && (s.host.is_empty() || settings.connect_servers.contains(&s.id) || self.app.is_active(&s.id))
            })
            .map(|(server, db)| Source { server, db })
            .collect()
    }

    /// A database by source id (a server id names its first database).
    pub fn source(&self, id: &str) -> Result<Source, DataError> {
        db::find_source(self.app.as_ref(), id)
            .map(|(server, db)| Source { server, db })
            .ok_or_else(|| DataError::Unavailable(format!("Unknown database server: {id}")))
    }

    /// The database's own module tunnel must be connected (ADR 0033); the error names the server.
    fn require_tunnel(&self, source: &Source) -> Result<(), DataError> {
        let server = source.server.id.clone();
        match crate::db::source_state(self.app.as_ref(), &source.db) {
            TunnelStatus::Connected => Ok(()),
            TunnelStatus::Connecting(_) => Err(DataError::TunnelMissing {
                server,
                connecting: true,
                blocker: None,
            }),
            TunnelStatus::Disconnected | TunnelStatus::Failed(_) => Err(DataError::TunnelMissing {
                server,
                connecting: false,
                blocker: self.app.connection_blocker(),
            }),
        }
    }

    /// Client, port and login (may unlock saved passwords – the user asked for it).
    fn connection(&self, source: &Source) -> Result<DatabaseConnection, DataError> {
        self.app.note_user(&source.db.tunnel);
        db::database_connection(
            self.app.as_ref(),
            self.secrets.as_ref(),
            &source.server,
            &source.db,
            true,
        )
        .map_err(|e| DataError::Connection(e.message))
    }

    fn table_ref(source: &Source, table: &CatalogTable) -> TableRef {
        TableRef::new(source.db.engine, &table.schema, &table.name)
    }

    /// The table list (= the data catalog) of a database and the last failed update. "No access" says what is wrong
    /// with the login.
    pub fn catalog(&self, server: &str) -> (Option<ServerSchema>, Option<DataError>) {
        let catalog = self.updater.store.load(server);
        let error = match &catalog {
            Some(c) if c.access => c.error.clone().map(DataError::Query),
            Some(c) => {
                let text = c.error.clone().unwrap_or_else(|| "No database access".to_owned());
                Some(match self.source(server) {
                    Ok(source) => DataError::LoginDenied(Box::new(self.login_problem(&source, None, &text))),
                    Err(_) => DataError::Query(text),
                })
            }
            None => self.updater.failure(server).map(DataError::Query),
        };
        (catalog, error)
    }

    /// What is wrong with the login (shown after "Access denied").
    fn login_problem(
        &self,
        source: &Source,
        connection: Option<&DatabaseConnection>,
        detail: &str,
    ) -> db::LoginProblem {
        let settings = self.app.settings();
        let user = if let Some(c) = connection {
            c.user.clone()
        } else {
            let catalog = self.app.servers();
            molecp_engine::servers::View::new(&catalog, &settings).ssh_user(&source.server)
        };
        let password = match connection {
            Some(c) => Some(c.password.is_some()),
            None => self.updater.denied().get(&source.db.id).copied().flatten(),
        };
        db::login_problem(&settings, &source.db, &user, password, detail)
    }

    /// The client's error; "Access denied" says what is wrong with the login.
    fn query_error(&self, source: &Source, connection: &DatabaseConnection, error: String) -> DataError {
        if connection.is_access_denied(&error) {
            return DataError::LoginDenied(Box::new(self.login_problem(source, Some(connection), &error)));
        }
        DataError::Query(error)
    }

    /// The server says a table is unknown that the stored table list still names: the list is outdated (ADR 0027
    /// addendum 2026-12-17). A name the list does not know – a typo in a query – is no reason to read it again.
    /// Columns count only for a table page ([`Self::column_gone`]): in a query an unknown column may belong to another
    /// table of the list.
    fn table_gone(&self, source: &Source, error: &str) -> bool {
        let Some(molecp_sql::client::UnknownName::Table(name)) =
            molecp_sql::client::unknown_name(source.db.engine, error)
        else {
            return false;
        };
        self.updater
            .store
            .load(&source.db.id)
            .is_some_and(|catalog| catalog.tables.iter().any(|t| t.name.eq_ignore_ascii_case(&name)))
    }

    /// A table page failed on a column the table list gives this table (the page lists binary columns by name, and
    /// the filter may name one): the column was dropped or renamed – the list is outdated.
    fn column_gone(source: &Source, table: &CatalogTable, error: &str) -> bool {
        matches!(
            molecp_sql::client::unknown_name(source.db.engine, error),
            Some(molecp_sql::client::UnknownName::Column(name)) if table.columns.iter().any(|c| c.name.eq_ignore_ascii_case(&name))
        )
    }

    /// "Reload": collects the catalog again (interactive – the user clicked).
    pub fn collect_catalog(&self, source: &str) {
        if mcp_data::is_mcp(source) {
            if let Ok(mcp) = self.mcp_source(source) {
                self.mcp_collect_catalog(mcp);
            }
            return;
        }
        self.updater
            .update_source(self.app.as_ref(), self.secrets.as_ref(), source, true, true);
    }

    fn page_query(source: &Source, request: &PageRequest) -> (TableQuery, BTreeSet<String>) {
        let mut query = TableQuery::new(Self::table_ref(source, &request.table));
        query.filter.clone_from(&request.filter);
        query.order.clone_from(&request.order);
        query.limit = request.limit.clamp(1, TableQuery::MAX_LIMIT);
        query.offset = request.offset.max(0);
        let binary = binary_columns(&request.table, request.structure.as_ref());
        let all = request.table.columns.iter().map(|c| c.name.clone()).collect();
        (query.with_binary(binary.clone(), all), binary)
    }

    /// One page; a filter that ran without error goes into the table's filter history, an unknown
    /// table refreshes the catalog.
    pub fn load_page(&self, request: &PageRequest) -> Page {
        let started = Instant::now();
        let done = |sql: String, result: Result<TabularResult, DataError>, has_next: bool| Page {
            sql,
            result,
            elapsed: started.elapsed(),
            has_next,
        };
        if mcp_data::is_mcp(&request.server) {
            return match self.mcp_source(&request.server) {
                Ok(mcp) => self.mcp_load_page(&mcp, request),
                Err(e) => done(String::new(), Err(e), false),
            };
        }
        let source = match self.source(&request.server) {
            Ok(s) => s,
            Err(e) => return done(String::new(), Err(e), false),
        };
        if source.db.engine.is_nosql() {
            return self.nosql_load_page(&source, request, started);
        }
        let (query, binary) = Self::page_query(&source, request);
        let statement = query.select();
        if let Err(e) = self.require_tunnel(&source) {
            return done(statement, Err(e), false);
        }
        let checked = match query.checked(&statement) {
            Ok(text) => text,
            Err(rejection) => {
                return done(
                    statement,
                    Err(DataError::Refused(format!("Filter refused: {rejection}"))),
                    false,
                );
            }
        };
        let connection = match self.connection(&source) {
            Ok(c) => c,
            Err(e) => return done(statement, Err(e), false),
        };
        // one row more than the limit: the client's "row limit reached" note never ends up in the data
        match connection.run_table(&checked, Some(query.table.connection_database()), query.limit + 1) {
            Ok(parsed) => {
                let (rows, _) = parsed.limited(usize::try_from(query.limit).unwrap_or(usize::MAX));
                // the statement carries LIMIT itself: a full page means there may be more
                let more = i64::try_from(rows.rows.len()).unwrap_or(i64::MAX) >= query.limit;
                let result = binary::format(&rows, &binary);
                let key = table_key(&source.db.id, &request.table);
                let filter = request.filter.clone();
                self.app.update_settings(&mut |s| {
                    store::remember_filter(&mut s.ui, &key, &filter);
                });
                done(statement, Ok(result), more)
            }
            Err(error) => {
                if connection.is_unknown_object(&error) || Self::column_gone(&source, &request.table, &error) {
                    self.collect_catalog(&source.db.id);
                }
                done(statement, Err(self.query_error(&source, &connection, error)), false)
            }
        }
    }

    /// `COUNT(*)` with the filter (slow on big tables – only on request).
    pub fn count_rows(&self, request: &PageRequest) -> Result<String, DataError> {
        if mcp_data::is_mcp(&request.server) {
            return self.mcp_count_rows(&self.mcp_source(&request.server)?, request);
        }
        let source = self.source(&request.server)?;
        if source.db.engine.is_nosql() {
            return self.nosql_count(&source, request);
        }
        let (query, _) = Self::page_query(&source, request);
        self.require_tunnel(&source)?;
        let checked = query
            .checked(&query.count())
            .map_err(|r| DataError::Refused(r.message))?;
        let connection = self.connection(&source)?;
        let result = connection
            .run_table(&checked, Some(query.table.connection_database()), 2)
            .map_err(|e| self.query_error(&source, &connection, e))?;
        Ok(result
            .rows
            .first()
            .and_then(|r| r.first().cloned().flatten())
            .unwrap_or_else(|| "count failed".into()))
    }

    /// Columns, keys and foreign keys (three small metadata queries) plus the table's metadata (engine, sizes,
    /// collation – optional: the structure is shown without it when that query fails).
    pub fn load_structure(&self, server: &str, table: &CatalogTable) -> Result<TableStructure, DataError> {
        if mcp_data::is_mcp(server) {
            return self.mcp_structure(&self.mcp_source(server)?, table);
        }
        let source = self.source(server)?;
        if source.db.engine == DatabaseEngine::Redis {
            return Ok(crate::nosql::redis_structure());
        }
        let reference = Self::table_ref(&source, table);
        self.require_tunnel(&source)?;
        if source.db.engine == DatabaseEngine::Elasticsearch {
            let connection = self.connection(&source)?;
            return crate::nosql::elastic_structure(&connection, &table.name)
                .map_err(|e| self.query_error(&source, &connection, e));
        }
        if source.db.engine == DatabaseEngine::Mongodb {
            let connection = self.connection(&source)?;
            return crate::nosql::mongo_structure(&connection, &table.schema, &table.name)
                .map_err(|e| self.query_error(&source, &connection, e));
        }
        let (Some(columns), Some(keys), Some(foreign)) = (
            TableStructure::columns_query(&reference),
            TableStructure::keys_query(&reference),
            TableStructure::foreign_keys_query(&reference),
        ) else {
            return Err(DataError::Refused("Unsupported characters in the table name".into()));
        };
        let connection = self
            .connection(&source)
            .map_err(|_| DataError::Connection("No database connection".into()))?;
        read_structure(&connection, &reference, [columns, keys, foreign], true)
    }

    /// Schema overview: every table of a MySQL database / PostgreSQL schema (catalog schema name) with engine, row
    /// estimate, sizes, collation, times and comment, plus columns with another collation than their table.
    pub fn load_schema_overview(&self, server: &str, schema: &str) -> Result<SchemaOverview, DataError> {
        if mcp_data::is_mcp(server) {
            return Err(DataError::Unavailable(
                "The schema overview needs a database connection – MCP servers only show their table list.".into(),
            ));
        }
        let source = self.source(server)?;
        if source.db.engine.is_nosql() {
            return Err(DataError::Unavailable(format!(
                "The schema overview is for SQL databases – {} lists its {} in the sidebar.",
                source.db.engine.title(),
                match source.db.engine {
                    DatabaseEngine::Redis => "key groups",
                    DatabaseEngine::Elasticsearch => "indexes",
                    _ => "collections",
                }
            )));
        }
        let reference = TableRef::new(source.db.engine, schema, "");
        self.require_tunnel(&source)?;
        let engine = reference.engine;
        let (Some(schema_sql), Some(tables_sql), Some(collations_sql)) = (
            SchemaOverview::schema_query(engine, &reference.schema),
            TableInfo::query(engine, &reference.schema, None),
            SchemaOverview::collations_query(engine, &reference.schema),
        ) else {
            return Err(DataError::Refused("Unsupported characters in the schema name".into()));
        };
        let connection = self.connection(&source)?;
        let database = Some(reference.connection_database());
        let cap = i64::try_from(OVERVIEW_MAX_ROWS).unwrap_or(i64::MAX) + 1;
        let run = |sql: &str| {
            connection
                .run_table(sql, database, cap)
                .map_err(|e| self.query_error(&source, &connection, e))
        };
        let tables = run(&tables_sql)?;
        let (tables, truncated) = tables.limited(OVERVIEW_MAX_ROWS);
        // charset and other collations are extras: an error there leaves them empty
        let empty = TabularResult::default();
        let schema_rows = run(&schema_sql).unwrap_or_else(|_| empty.clone());
        let collations = run(&collations_sql)
            .map(|r| r.limited(OVERVIEW_MAX_ROWS).0)
            .unwrap_or(empty);
        Ok(SchemaOverview::parse(&schema_rows, &tables, &collations, truncated))
    }

    /// Query tab: SET @variables → values put into the query → `check_select` (last step) → client.
    pub fn run_query(&self, request: &QueryRequest) -> QueryOutcome {
        self.run_statement(request, false)
    }

    /// "Explain" (ADR 0080): the plan of the statement under the cursor – the same way as a run, only the last step is
    /// `explain::statement` (`check_select`, the fixed prefix, `check`). Never `ANALYZE`: the statement does not run.
    pub fn explain_query(&self, request: &QueryRequest) -> QueryOutcome {
        self.run_statement(request, true)
    }

    fn run_statement(&self, request: &QueryRequest, explain: bool) -> QueryOutcome {
        let started = Instant::now();
        let mut outcome = QueryOutcome {
            sql: String::new(),
            variables: Vec::new(),
            result: Err(DataError::Unavailable(String::new())),
            more: false,
            elapsed: Duration::ZERO,
            ranges: Vec::new(),
        };
        let finish = |mut outcome: QueryOutcome, result: Result<TabularResult, DataError>| {
            outcome.result = result;
            outcome.elapsed = started.elapsed();
            outcome
        };
        if mcp_data::is_mcp(&request.server) {
            if explain {
                let text = "Explain is not available for MCP servers – their query tool runs SELECT only";
                return finish(outcome, Err(DataError::Refused(text.into())));
            }
            return match self.mcp_source(&request.server) {
                Ok(mcp) => self.mcp_run_query(&mcp, request),
                Err(e) => finish(outcome, Err(e)),
            };
        }
        let source = match self.source(&request.server) {
            Ok(s) => s,
            Err(e) => return finish(outcome, Err(e)),
        };
        let engine = source.db.engine;
        let prepared = match variables::prepare(&request.script, request.selection, request.cursor, engine) {
            Ok(p) => p,
            Err(r) => return finish(outcome, Err(DataError::Refused(format!("Query refused: {r}")))),
        };
        outcome.sql.clone_from(&prepared.statement);
        outcome.ranges.clone_from(&prepared.ranges);
        outcome.variables = prepared
            .variables
            .iter()
            .map(|v| format!("{} = {}", v.name, v.value))
            .collect();
        if let Err(e) = self.require_tunnel(&source) {
            return finish(outcome, Err(e));
        }
        // last step before the server: SELECT only (nothing is replaced after this)
        let checked = if explain {
            explain::statement(&prepared.statement, engine)
        } else {
            read_only::check_select(&prepared.statement, engine)
        };
        let checked = match checked {
            Ok(text) => text,
            Err(r) => return finish(outcome, Err(DataError::Refused(format!("Query refused: {r}")))),
        };
        outcome.sql.clone_from(&checked);
        let connection = match self.connection(&source) {
            Ok(c) => c,
            Err(e) => return finish(outcome, Err(e)),
        };
        let limit = request.limit.clamp(1, TableQuery::MAX_LIMIT);
        match connection.run_table(&checked, request.database.as_deref(), limit + 1) {
            Ok(table) => {
                let (rows, more) = table.limited(usize::try_from(limit).unwrap_or(usize::MAX));
                outcome.more = more;
                finish(outcome, Ok(rows))
            }
            Err(error) => {
                if self.table_gone(&source, &error) {
                    self.collect_catalog(&source.db.id);
                }
                let error = self.query_error(&source, &connection, error);
                finish(outcome, Err(error))
            }
        }
    }

    /// "Export all rows": runs the statement again without the page limit through the same read-only path, capped
    /// at [`EXPORT_MAX_ROWS`]. Returns the rows and whether the cap was reached.
    pub fn fetch_all(&self, server: &str, export: &ExportSource) -> Result<(TabularResult, bool), DataError> {
        if mcp_data::is_mcp(server) {
            return self.mcp_fetch_all(&self.mcp_source(server)?, export);
        }
        let source = self.source(server)?;
        let engine = source.db.engine;
        if crate::db::source_state(self.app.as_ref(), &source.db) != TunnelStatus::Connected {
            return Err(DataError::TunnelMissing {
                server: source.server.id.clone(),
                connecting: false,
                blocker: None,
            });
        }
        let (statement, database, binary) = match export {
            ExportSource::Table {
                table, filter, order, ..
            } if engine.is_nosql() => {
                let connection = self.connection(&source)?;
                return self.nosql_export(&source, &connection, table, filter, order);
            }
            ExportSource::Table {
                table,
                structure,
                filter,
                order,
            } => {
                let request = PageRequest {
                    server: source.db.id.clone(),
                    table: table.clone(),
                    structure: structure.as_deref().cloned(),
                    filter: filter.clone(),
                    order: order.clone(),
                    limit: TableQuery::DEFAULT_LIMIT,
                    offset: 0,
                };
                let (query, all_binary) = Self::page_query(&source, &request);
                let shown: BTreeSet<String> = if engine == DatabaseEngine::Postgresql {
                    query.binary.union(&all_binary).cloned().collect()
                } else {
                    query.binary.clone()
                };
                let checked = query
                    .checked(&query.unlimited())
                    .map_err(|r| DataError::Refused(r.message))?;
                (checked, Some(query.table.connection_database().to_owned()), shown)
            }
            ExportSource::Shown => {
                return Err(DataError::Refused("Only the shown rows can be exported".into()));
            }
            ExportSource::Query { sql, database } => {
                if sql.is_empty() {
                    return Err(DataError::Refused("Run the query first".into()));
                }
                let checked = read_only::check_select(sql, engine).map_err(|r| DataError::Refused(r.message))?;
                (checked, database.clone(), BTreeSet::new())
            }
        };
        let connection = self.connection(&source)?;
        let table = connection
            .run_table(&statement, database.as_deref(), EXPORT_MAX_ROWS + 1)
            .map_err(|e| self.query_error(&source, &connection, e))?;
        let (rows, capped) = binary::format(&table, &binary).limited(usize::try_from(EXPORT_MAX_ROWS).unwrap_or(0));
        Ok((rows, capped))
    }
}

// MARK: MongoDB / Redis / Elasticsearch (ADR 0054, 0084)

impl DataContext {
    fn order_pairs(order: &[SortKey]) -> Vec<(String, bool)> {
        order.iter().map(|k| (k.column.clone(), k.descending)).collect()
    }

    /// A page of a collection (`find` with the filter document) or of a key group (the key browser – a filter is a
    /// glob pattern that replaces the group's).
    fn nosql_load_page(&self, source: &Source, request: &PageRequest, started: Instant) -> Page {
        let limit = request.limit.clamp(1, TableQuery::MAX_LIMIT);
        let offset = request.offset.max(0);
        let done = |sql: String, result: Result<TabularResult, DataError>, has_next: bool| Page {
            sql,
            result,
            elapsed: started.elapsed(),
            has_next,
        };
        let table = &request.table;
        if source.db.engine == DatabaseEngine::Redis {
            let pattern = redis_pattern(table, &request.filter);
            let descending = request.order.first().is_some_and(|k| k.column == "key" && k.descending);
            let statement = format!(
                "SCAN … MATCH {} (keys {}–{})",
                molecp_sql::redis::quote(pattern.as_bytes()),
                offset + 1,
                offset + limit
            );
            if let Err(e) = self.require_tunnel(source) {
                return done(statement, Err(e), false);
            }
            let connection = match self.connection(source) {
                Ok(c) => c,
                Err(e) => return done(statement, Err(e), false),
            };
            let limit = usize::try_from(limit).unwrap_or(100).min(REDIS_PAGE_MAX);
            let offset = usize::try_from(offset).unwrap_or(0);
            return match crate::nosql::redis_page(&connection, &table.schema, &pattern, descending, offset, limit, None)
            {
                Ok((mut rows, more)) => {
                    // other columns sort the page only (SCAN has no order)
                    if let Some(key) = request.order.first().filter(|k| k.column != "key")
                        && let Some(index) = rows.columns.iter().position(|c| *c == key.column)
                    {
                        rows = rows.sorted(index, key.descending);
                    }
                    self.remember_filter(source, request);
                    done(statement, Ok(rows), more)
                }
                Err(e) => done(statement, Err(self.query_error(source, &connection, e)), false),
            };
        }
        let order = Self::order_pairs(&request.order);
        let built = if source.db.engine == DatabaseEngine::Elasticsearch {
            let order = crate::nosql::elastic_order(&table.columns, &order);
            molecp_sql::elastic::page_request(&table.name, &request.filter, &order, offset, limit).map(|r| r.text())
        } else {
            molecp_sql::mongo::page_request(&table.name, &request.filter, &order, offset, Some(limit))
                .map(|r| r.shell())
        };
        let statement = match built {
            Ok(statement) => statement,
            Err(rejection) => {
                return done(
                    String::new(),
                    Err(DataError::Refused(format!("Filter refused: {rejection}"))),
                    false,
                );
            }
        };
        if let Err(e) = self.require_tunnel(source) {
            return done(statement, Err(e), false);
        }
        let connection = match self.connection(source) {
            Ok(c) => c,
            Err(e) => return done(statement, Err(e), false),
        };
        match connection.run_table(&statement, Some(&table.schema), limit) {
            Ok(rows) => {
                let more = i64::try_from(rows.rows.len()).unwrap_or(i64::MAX) >= limit;
                self.remember_filter(source, request);
                done(statement, Ok(rows), more)
            }
            Err(error) => {
                if connection.is_unknown_object(&error) {
                    self.collect_catalog(&source.db.id);
                }
                done(statement, Err(self.query_error(source, &connection, error)), false)
            }
        }
    }

    fn remember_filter(&self, source: &Source, request: &PageRequest) {
        let key = table_key(&source.db.id, &request.table);
        let filter = request.filter.clone();
        self.app.update_settings(&mut |s| {
            store::remember_filter(&mut s.ui, &key, &filter);
        });
    }

    fn nosql_count(&self, source: &Source, request: &PageRequest) -> Result<String, DataError> {
        self.require_tunnel(source)?;
        let table = &request.table;
        if source.db.engine == DatabaseEngine::Redis {
            let connection = self.connection(source)?;
            return crate::nosql::redis_count(&connection, &table.schema, &redis_pattern(table, &request.filter))
                .map_err(|e| self.query_error(source, &connection, e));
        }
        let statement = if source.db.engine == DatabaseEngine::Elasticsearch {
            molecp_sql::elastic::count_request(&table.name, &request.filter).map(|r| r.text())
        } else {
            molecp_sql::mongo::count_request(&table.name, &request.filter).map(|r| r.shell())
        }
        .map_err(|r| DataError::Refused(format!("Filter refused: {r}")))?;
        let connection = self.connection(source)?;
        let result = connection
            .run_table(&statement, Some(&table.schema), 2)
            .map_err(|e| self.query_error(source, &connection, e))?;
        Ok(result
            .rows
            .first()
            .and_then(|r| r.first().cloned().flatten())
            .unwrap_or_else(|| "count failed".into()))
    }

    fn nosql_export(
        &self,
        source: &Source,
        connection: &DatabaseConnection,
        table: &CatalogTable,
        filter: &str,
        order: &[SortKey],
    ) -> Result<(TabularResult, bool), DataError> {
        if source.db.engine == DatabaseEngine::Redis {
            let descending = order.first().is_some_and(|k| k.column == "key" && k.descending);
            let max = molecp_sql::redis::BROWSE_MAX_KEYS;
            let (rows, more) = crate::nosql::redis_page(
                connection,
                &table.schema,
                &redis_pattern(table, filter),
                descending,
                0,
                max,
                None,
            )
            .map_err(|e| self.query_error(source, connection, e))?;
            return Ok((rows, more));
        }
        if source.db.engine == DatabaseEngine::Elasticsearch {
            let max = molecp_sql::elastic::MAX_WINDOW;
            let order = crate::nosql::elastic_order(&table.columns, &Self::order_pairs(order));
            let statement = molecp_sql::elastic::page_request(&table.name, filter, &order, 0, max)
                .map_err(|r| DataError::Refused(r.message))?
                .text();
            let rows = connection
                .run_table(&statement, None, max)
                .map_err(|e| self.query_error(source, connection, e))?;
            // the server stops there (`index.max_result_window`)
            let capped = i64::try_from(rows.rows.len()).unwrap_or(i64::MAX) >= max;
            return Ok((rows, capped));
        }
        let statement = molecp_sql::mongo::page_request(&table.name, filter, &Self::order_pairs(order), 0, None)
            .map_err(|r| DataError::Refused(r.message))?
            .shell();
        let rows = connection
            .run_table(&statement, Some(&table.schema), EXPORT_MAX_ROWS + 1)
            .map_err(|e| self.query_error(source, connection, e))?;
        Ok(rows.limited(usize::try_from(EXPORT_MAX_ROWS).unwrap_or(0)))
    }
}

/// Keys of one page of the Redis key browser at most (each key costs a few commands).
const REDIS_PAGE_MAX: usize = 1000;

/// The key pattern of a Redis page: the filter (a glob) or the group (`user:*`).
fn redis_pattern(table: &CatalogTable, filter: &str) -> String {
    let filter = filter.trim();
    if filter.is_empty() {
        table.name.clone()
    } else {
        filter.to_owned()
    }
}

/// Writes an export to the file the user chose in the save dialog (the only way row data reaches the disk – only by
/// the user's explicit Save). `columns`: visible columns (indexes into `result.columns`); `kinds`: per result column.
pub fn export_to_file(
    path: &Path,
    result: &TabularResult,
    columns: &[usize],
    kinds: &[ColumnKind],
    options: &ExportOptions,
    engine: DatabaseEngine,
) -> std::io::Result<()> {
    let text = export::render(result, columns, kinds, options, engine);
    molecp_platform::fs::write_private(path, &export::data(&text, options))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_texts() {
        let missing = |connecting, blocker: Option<&str>| DataError::TunnelMissing {
            server: "a".into(),
            connecting,
            blocker: blocker.map(str::to_owned),
        };
        assert_eq!(
            missing(true, None).to_string(),
            "Waiting for the tunnel of a – this runs as soon as it is connected."
        );
        assert_eq!(
            missing(false, Some("User: Required")).to_string(),
            "The tunnel of a is not connected: User: Required"
        );
        assert_eq!(missing(false, None).to_string(), "The tunnel of a is not connected.");
    }

    #[test]
    fn export_file_with_bom() {
        let dir = std::env::temp_dir().join(format!("molecp-exp-{}", std::process::id()));
        let path = dir.join("x.csv");
        let result = TabularResult::new(vec!["id".into(), "name".into()], vec![vec![Some("1".into()), None]]);
        let options = ExportOptions::excel();
        export_to_file(
            &path,
            &result,
            &[0, 1],
            &[ColumnKind::Integer, ColumnKind::Text],
            &options,
            DatabaseEngine::Mysql,
        )
        .unwrap();
        let data = std::fs::read(&path).unwrap();
        assert!(data.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(String::from_utf8_lossy(&data).contains("id;name\r\n1;"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
