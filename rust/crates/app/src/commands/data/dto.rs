//! Wire types of api-data.ts (camelCase JSON) and the conversions from the data/sql/catalog crates. No logic beyond
//! mapping – what is built or checked lives in those crates.

use std::collections::BTreeMap;

use molecp_catalog::catalog::{CatalogTable, ServerSchema};
use molecp_core::models::DatabaseEngine;
use molecp_data::TunnelStatus;
use molecp_data::browser::DataError;
use molecp_sql::export::ExportOptions;
use molecp_sql::kind::ColumnKind;
use molecp_sql::overview::{SchemaOverview, TableInfo};
use molecp_sql::saved::SavedQuery;
use molecp_sql::structure::TableStructure;
use molecp_sql::table::SortKey;
use molecp_sql::tabular::TabularResult;
use serde::{Deserialize, Serialize};

/// `{}` payload of events without data.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Empty {}

/// The dialect name the Data tab works with (MariaDB = `mysql`, ADR 0051).
pub fn engine_name(engine: DatabaseEngine) -> &'static str {
    engine.dialect_name()
}

// MARK: Tunnel / servers

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum TunnelDto {
    Connected,
    Connecting {
        text: String,
    },
    Failed {
        message: String,
    },
    /// `blocker`: why connecting is impossible right now – `None` = "Connect" possible.
    Disconnected {
        blocker: Option<String>,
    },
}

impl TunnelDto {
    pub fn new(status: TunnelStatus, blocker: impl FnOnce() -> Option<String>) -> Self {
        match status {
            TunnelStatus::Connected => Self::Connected,
            TunnelStatus::Connecting(text) => Self::Connecting { text },
            TunnelStatus::Failed(message) => Self::Failed { message },
            TunnelStatus::Disconnected => Self::Disconnected { blocker: blocker() },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataServerDto {
    /// Database source id (ADR 0031): the server id for its first database, `<server>/<forward>` for further ones.
    pub id: String,
    /// The server (tunnel, Connect selection).
    pub server: String,
    /// "dev-password1" / "dev-password1 · postgres".
    pub title: String,
    /// `mysql` / `postgresql`, or `mcp` for a remote MCP server (ADR 0036).
    pub kind: &'static str,
    pub engine: Option<&'static str>,
    pub tunnel: TunnelDto,
    /// Remote MCP servers only: what the Data tab can do with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp: Option<super::mcp_tools::McpInfoDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelEvent {
    pub server_id: String,
    pub tunnel: TunnelDto,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerEvent {
    pub server_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreEvent {
    pub what: &'static str,
    pub server_id: String,
}

// MARK: Catalog

#[derive(Debug, Clone, Serialize)]
pub struct CatalogColumnDto {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogTableDto {
    pub schema: String,
    pub name: String,
    pub qualified_name: String,
    pub note: Option<String>,
    pub rows: Option<i64>,
    pub view: bool,
    pub columns: Vec<CatalogColumnDto>,
}

impl From<&CatalogTable> for CatalogTableDto {
    fn from(table: &CatalogTable) -> Self {
        Self {
            schema: table.schema.clone(),
            name: table.name.clone(),
            qualified_name: table.qualified_name(),
            note: table.note().map(str::to_owned),
            rows: table.rows,
            view: table.is_view(),
            columns: table
                .columns
                .iter()
                .map(|c| CatalogColumnDto {
                    name: c.name.clone(),
                    type_name: c.kind.clone(),
                    comment: c.comment.clone(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSchemaDto {
    pub server: String,
    pub updated: String,
    pub access: bool,
    pub error: Option<String>,
    pub engine: &'static str,
    pub tables: Vec<CatalogTableDto>,
}

impl From<&ServerSchema> for ServerSchemaDto {
    fn from(schema: &ServerSchema) -> Self {
        Self {
            server: schema.server.clone(),
            updated: schema.updated.iso8601(),
            access: schema.access,
            error: schema.error.clone(),
            engine: engine_name(schema.database_engine()),
            tables: schema.tables.iter().map(CatalogTableDto::from).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogStateDto {
    pub catalog: Option<ServerSchemaDto>,
    pub error: Option<DataErrorDto>,
    pub collecting: bool,
}

/// The completion's table model (same JSON as the catalog file, `molecp_sql::catalog`).
pub fn sql_table(table: &CatalogTable) -> molecp_sql::catalog::CatalogTable {
    molecp_sql::catalog::CatalogTable {
        schema: table.schema.clone(),
        name: table.name.clone(),
        comment: table.comment.clone(),
        rows: table.rows,
        view: table.view,
        columns: table
            .columns
            .iter()
            .map(|c| molecp_sql::catalog::CatalogColumn {
                name: c.name.clone(),
                type_name: c.kind.clone(),
                comment: c.comment.clone(),
            })
            .collect(),
    }
}

// MARK: Results

#[derive(Debug, Clone, Serialize)]
pub struct TabularDto {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    pub kinds: Vec<&'static str>,
}

impl TabularDto {
    pub fn new(result: &TabularResult, kinds: &[ColumnKind]) -> Self {
        Self {
            columns: result.columns.clone(),
            rows: result.rows.clone(),
            kinds: kinds.iter().map(|k| k.as_str()).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DataErrorDto {
    pub kind: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<&'static str>,
    /// kind `mcpLogin`: `required` (offer "Log in…") or `locked` (saved login not readable now – offer "Try again").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login: Option<&'static str>,
    /// kind `databaseLogin`: what is wrong and which database it is – the UI offers the matching action.
    #[serde(rename = "databaseLogin", skip_serializing_if = "Option::is_none")]
    pub database_login: Option<LoginProblemDto>,
}

/// A denied database login (ADR 0077).
#[derive(Debug, Clone, Serialize)]
pub struct LoginProblemDto {
    /// `missing`, `password` or `rejected`
    pub issue: &'static str,
    /// Database source id (ADR 0031).
    pub source: String,
    pub title: String,
    pub text: String,
    /// The server's own words.
    pub detail: String,
}

impl DataErrorDto {
    pub fn input(message: impl Into<String>) -> Self {
        Self {
            kind: "input",
            message: message.into(),
            tunnel: None,
            login: None,
            database_login: None,
        }
    }
}

impl From<&DataError> for DataErrorDto {
    fn from(error: &DataError) -> Self {
        let message = error.to_string();
        if let DataError::McpLogin { locked, .. } = error {
            return Self {
                kind: "mcpLogin",
                message,
                tunnel: None,
                login: Some(if *locked { "locked" } else { "required" }),
                database_login: None,
            };
        }
        let (kind, tunnel) = match error {
            DataError::TunnelMissing { connecting: true, .. } | DataError::McpDisconnected { connecting: true, .. } => {
                ("tunnel", Some("connecting"))
            }
            DataError::TunnelMissing { blocker: Some(_), .. } => ("tunnel", Some("blocked")),
            DataError::TunnelMissing { .. } | DataError::McpDisconnected { .. } => ("tunnel", Some("disconnected")),
            DataError::Refused(_) => ("refused", None),
            DataError::Connection(_) => ("login", None),
            DataError::Query(_) => ("server", None),
            DataError::LoginDenied(_) => ("databaseLogin", None),
            DataError::Unavailable(_) | DataError::McpLogin { .. } => ("input", None),
        };
        Self {
            kind,
            message,
            tunnel,
            login: None,
            database_login: match error {
                DataError::LoginDenied(p) => Some(LoginProblemDto {
                    issue: p.issue.as_str(),
                    source: p.source.clone(),
                    title: p.title.clone(),
                    text: p.text.clone(),
                    detail: p.detail.clone(),
                }),
                _ => None,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TablePageDto {
    pub sql: String,
    pub result: Option<TabularDto>,
    pub error: Option<DataErrorDto>,
    pub elapsed_ms: Option<u64>,
    pub has_next_page: bool,
    pub result_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CountDto {
    pub total: Option<i64>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortKeyDto {
    pub column: String,
    pub descending: bool,
}

impl From<&SortKeyDto> for SortKey {
    fn from(key: &SortKeyDto) -> Self {
        Self {
            column: key.column.clone(),
            descending: key.descending,
        }
    }
}

// MARK: Structure

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureColumnDto {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub nullable: bool,
    pub default_value: Option<String>,
    pub extra: String,
    pub comment: String,
    pub key: String,
    pub collation: Option<String>,
    /// Not the table's default collation (`TableStructure::collation_differs`)
    pub collation_differs: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureKeyDto {
    pub name: String,
    pub kind: String,
    pub display_kind: String,
    pub columns: Vec<String>,
    #[serde(rename = "type")]
    pub index_type: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureForeignKeyDto {
    pub name: String,
    pub columns: Vec<String>,
    pub referenced_table: String,
    pub referenced_columns: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // one flag per header symbol, as in api-data.ts
pub struct ColumnMarksDto {
    pub primary: bool,
    pub unique: bool,
    pub indexed: bool,
    pub in_index: bool,
    pub fulltext: bool,
    pub spatial: bool,
    pub foreign_key: Option<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableStructureDto {
    pub columns: Vec<StructureColumnDto>,
    pub keys: Vec<StructureKeyDto>,
    pub foreign_keys: Vec<StructureForeignKeyDto>,
    pub column_marks: BTreeMap<String, ColumnMarksDto>,
    pub table: Option<TableInfoDto>,
    pub default_collation: Option<String>,
}

impl From<&TableStructure> for TableStructureDto {
    fn from(s: &TableStructure) -> Self {
        Self {
            columns: s
                .columns
                .iter()
                .map(|c| StructureColumnDto {
                    name: c.name.clone(),
                    type_name: c.type_name.clone(),
                    nullable: c.nullable,
                    default_value: c.default_value.clone(),
                    extra: c.extra.clone(),
                    comment: c.comment.clone(),
                    key: c.key.clone(),
                    collation: c.collation.clone(),
                    collation_differs: s.collation_differs(c),
                })
                .collect(),
            keys: s
                .keys
                .iter()
                .map(|k| StructureKeyDto {
                    name: k.name.clone(),
                    kind: k.kind.clone(),
                    display_kind: k.display_kind().to_owned(),
                    columns: k.columns.clone(),
                    index_type: k.index_type.clone(),
                })
                .collect(),
            foreign_keys: s
                .foreign_keys
                .iter()
                .map(|f| StructureForeignKeyDto {
                    name: f.name.clone(),
                    columns: f.columns.clone(),
                    referenced_table: f.referenced_table.clone(),
                    referenced_columns: f.referenced_columns.clone(),
                })
                .collect(),
            column_marks: s
                .column_marks()
                .into_iter()
                .map(|(name, m)| {
                    let marks = ColumnMarksDto {
                        primary: m.primary,
                        unique: m.unique,
                        indexed: m.indexed,
                        in_index: m.in_index,
                        fulltext: m.fulltext,
                        spatial: m.spatial,
                        foreign_key: m.foreign_key,
                        notes: m.notes,
                    };
                    (name, marks)
                })
                .collect(),
            table: s.table.as_deref().map(TableInfoDto::from),
            default_collation: s.default_collation.clone(),
        }
    }
}

// MARK: Schema overview

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableInfoDto {
    pub name: String,
    pub kind: String,
    pub view: bool,
    pub engine: Option<String>,
    pub rows: Option<i64>,
    pub data_bytes: Option<i64>,
    pub index_bytes: Option<i64>,
    pub free_bytes: Option<i64>,
    pub auto_increment: Option<i64>,
    pub collation: Option<String>,
    pub row_format: Option<String>,
    pub created: Option<String>,
    pub updated: Option<String>,
    pub comment: String,
}

impl From<&TableInfo> for TableInfoDto {
    fn from(t: &TableInfo) -> Self {
        Self {
            name: t.name.clone(),
            kind: t.kind.clone(),
            view: t.view,
            engine: t.engine.clone(),
            rows: t.rows,
            data_bytes: t.data_bytes,
            index_bytes: t.index_bytes,
            free_bytes: t.free_bytes,
            auto_increment: t.auto_increment,
            collation: t.collation.clone(),
            row_format: t.row_format.clone(),
            created: t.created.clone(),
            updated: t.updated.clone(),
            comment: t.comment.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnCollationDto {
    pub table: String,
    pub column: String,
    pub collation: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollationUseDto {
    pub collation: String,
    pub tables: usize,
    pub columns: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaOverviewDto {
    pub schema: String,
    pub charset: Option<String>,
    pub collation: Option<String>,
    pub tables: Vec<TableInfoDto>,
    pub other_collations: Vec<ColumnCollationDto>,
    pub collations: Vec<CollationUseDto>,
    pub truncated: bool,
}

impl SchemaOverviewDto {
    pub fn new(schema: &str, o: &SchemaOverview) -> Self {
        Self {
            schema: schema.to_owned(),
            charset: o.charset.clone(),
            collation: o.collation.clone(),
            tables: o.tables.iter().map(TableInfoDto::from).collect(),
            other_collations: o
                .other_collations
                .iter()
                .map(|c| ColumnCollationDto {
                    table: c.table.clone(),
                    column: c.column.clone(),
                    collation: c.collation.clone(),
                })
                .collect(),
            collations: o
                .collation_uses()
                .into_iter()
                .map(|u| CollationUseDto {
                    collation: u.collation,
                    tables: u.tables,
                    columns: u.columns,
                })
                .collect(),
            truncated: o.truncated,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SchemaOverviewResultDto {
    pub overview: Option<SchemaOverviewDto>,
    pub error: Option<DataErrorDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StructureResultDto {
    pub structure: Option<TableStructureDto>,
    pub error: Option<DataErrorDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum AddFilterResultDto {
    Filter { filter: String },
    Error { error: String },
}

// MARK: Query tabs

#[derive(Debug, Clone, Serialize)]
pub struct SavedQueryDto {
    pub id: String,
    pub name: String,
    pub sql: String,
    pub database: Option<String>,
    /// Not saved – gone when the app quits; "Keep" saves it
    pub temporary: bool,
}

impl From<&SavedQuery> for SavedQueryDto {
    fn from(q: &SavedQuery) -> Self {
        Self {
            id: q.id.clone(),
            name: q.name.clone(),
            sql: q.sql.clone(),
            database: q.database.clone(),
            temporary: q.temporary,
        }
    }
}

pub fn saved_queries(list: &[SavedQuery]) -> Vec<SavedQueryDto> {
    list.iter().map(SavedQueryDto::from).collect()
}

/// Event `data-open-table`: the main window's Data tab shows this Redis key group with `filter` in the filter field
/// (MCP activity → "Open in Data", ADR 0054 addendum 2026-12-02). Also an extra window's start state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenTableEvent {
    pub server_id: String,
    pub table: String,
    pub filter: String,
}

/// Event `data-open-query`: the main window's Data tab shows this new tab (MCP activity → "Open in Query").
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenQueryEvent {
    pub server_id: String,
    pub query: SavedQueryDto,
}

/// Open requests for a main window that does not exist yet (taken once by `data_main_pending`).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MainPending {
    pub open_table: Option<OpenTableEvent>,
    pub open_query: Option<OpenQueryEvent>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryTabsDto {
    pub queries: Vec<SavedQueryDto>,
    pub selected_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryRunDto {
    /// Explain (ADR 0080) only: the plan's text (empty = the grid shows it) and what is certain about it
    pub plan: Option<PlanDto>,
    pub sql: String,
    /// Statements taken from the editor (UTF-16 `from`/`to`), outlined in the Query tab
    pub ranges: Vec<TextRangeDto>,
    pub variables: Vec<String>,
    pub result: Option<TabularDto>,
    pub more: bool,
    pub error: Option<DataErrorDto>,
    pub elapsed_ms: Option<u64>,
    pub result_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanDto {
    pub lines: Vec<String>,
    pub facts: Vec<PlanFactDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanFactDto {
    pub text: String,
    pub line: usize,
}

impl From<molecp_sql::explain::Plan> for PlanDto {
    fn from(p: molecp_sql::explain::Plan) -> Self {
        Self {
            lines: p.lines,
            facts: p
                .facts
                .into_iter()
                .map(|f| PlanFactDto {
                    text: f.text,
                    line: f.line,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TextRangeDto {
    pub from: usize,
    pub to: usize,
}

impl From<molecp_sql::lexer::Utf16Range> for TextRangeDto {
    fn from(r: molecp_sql::lexer::Utf16Range) -> Self {
        Self {
            from: r.location,
            to: r.end(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CompletionItemDto {
    pub kind: &'static str,
    pub text: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SuggestionsDto {
    pub from: usize,
    pub to: usize,
    pub items: Vec<CompletionItemDto>,
}

/// A column reference no index can serve (or that keeps an index from being used) – `molecp_sql::index_use`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexHintDto {
    /// UTF-16 range in the text
    pub from: usize,
    pub to: usize,
    pub table: String,
    pub column: String,
    /// noIndex | laterIndexColumn | function | leadingWildcard (notices) | unknownColumn (error)
    pub kind: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FunctionHintDto {
    pub name: &'static str,
    pub arguments: Vec<&'static str>,
    pub argument: Option<usize>,
    pub summary: &'static str,
    pub engines: String,
    pub example: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FormattedValueDto {
    pub formats: Vec<&'static str>,
    pub format: &'static str,
    pub text: String,
}

/// The copy of a `SQLite` file read on this computer (ADR 0052): cache state and a running download.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SqliteCacheDto {
    /// Hours a copy is kept (0 = fetched for every query).
    pub hours: u32,
    /// Encryption switched off on this device.
    pub plain: bool,
    /// When the cached copy was stored (Unix seconds); `None` = no copy.
    pub stored_at: Option<i64>,
    /// Bytes fetched so far / file size of a running download.
    pub download_done: Option<u64>,
    pub download_total: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSettingsDto {
    pub row_limit: i64,
    pub default_limit: i64,
    pub max_limit: i64,
    pub export_max_rows: i64,
}

// MARK: Export

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportRows {
    Selected,
    Shown,
    All,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequestDto {
    pub result_id: String,
    pub name: String,
    pub rows: ExportRows,
    /// rows "selected": indexes into the shown rows (display order, see `row_order`)
    #[serde(default)]
    pub row_indexes: Vec<usize>,
    /// A locally sorted query result (header click): the shown rows as indexes into the kept result, in display
    /// order – the engine keeps the server's order. `None` = shown as kept.
    #[serde(default)]
    pub row_order: Option<Vec<usize>>,
    /// The local sort, applied to "All rows" (run again in server order).
    #[serde(default)]
    pub sort: Option<ExportSort>,
    pub columns: Vec<usize>,
    pub options: ExportOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSort {
    /// Index into the result's columns
    pub column: usize,
    pub descending: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum ExportOutcomeDto {
    Done {
        done: bool,
        rows: usize,
        capped: bool,
        path: Option<String>,
    },
    Cancelled {
        done: bool,
        cancelled: bool,
    },
    Failed {
        done: bool,
        cancelled: bool,
        error: String,
    },
}

impl ExportOutcomeDto {
    pub fn done(rows: usize, capped: bool, path: Option<String>) -> Self {
        Self::Done {
            done: true,
            rows,
            capped,
            path,
        }
    }

    pub fn cancelled() -> Self {
        Self::Cancelled {
            done: false,
            cancelled: true,
        }
    }

    pub fn failed(error: impl Into<String>) -> Self {
        Self::Failed {
            done: false,
            cancelled: false,
            error: error.into(),
        }
    }
}

// MARK: Windows

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pane {
    #[default]
    Data,
    Structure,
    Query,
    /// Tool browser of a remote MCP server (ADR 0036).
    Tools,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataWindowState {
    pub server_id: Option<String>,
    pub table: Option<String>,
    #[serde(default)]
    pub pane: Pane,
    /// Query tab an extra window shows for `server_id` (MCP activity → "Open in Query" opens one on its new tab).
    /// Engine-side only: never sent to the frontend, and what the frontend sends is ignored.
    #[serde(default, skip_serializing)]
    pub query: Option<String>,
    /// Redis key group + pattern an extra window opened by MCP activity → "Open in Data" shows (ADR 0054
    /// addendum 2026-12-02). Engine-side: sent to the frontend once, what the frontend sends is ignored.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub open_table: Option<OpenTableEvent>,
    /// What a tab moved to a window of its own keeps (ADR 0075). Engine-side like `open_table`.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub start: Option<TabStart>,
}

/// The state of a Data tab that travels with it into another window – in memory only (filters and arguments may hold
/// personal data).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TabStart {
    /// Query tab shown in the Query pane
    pub query: Option<String>,
    /// Tool of an MCP server and its form
    pub tool: Option<String>,
    pub values: BTreeMap<String, String>,
    pub filter: String,
    pub order: Vec<SortKeyDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenWindowDto {
    pub window_id: String,
}

// MARK: MCP tab

#[derive(Debug, Clone, Serialize)]
pub struct CatalogOverviewDto {
    pub updated: String,
    pub access: bool,
    pub tables: usize,
    pub databases: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogServerDto {
    /// Database source id (ADR 0031) or `mcp:<connection>/<module>` (ADR 0036).
    pub id: String,
    /// `database` or `mcp` (remote MCP server: no database login, collected through its tools).
    pub kind: &'static str,
    /// MCP server reached by its URL – no tunnel to connect.
    pub direct: bool,
    pub server: String,
    /// Module label of a database (`mysql`) – the glossary's scope picker offers `<connection>/<module>` (ADR 0042).
    pub module: String,
    pub title: String,
    pub engine: &'static str,
    pub tunnel: TunnelDto,
    /// Every database has `ai: named`: AI assistants use the source only when the user names it.
    pub ai_named: bool,
    pub overview: Option<CatalogOverviewDto>,
    pub running: bool,
    pub failure: Option<String>,
    pub ssh_user: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexedTableDto {
    pub name: String,
    pub servers: Vec<String>,
    pub columns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlossaryColumnDto {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// A table of a term; `source` "" = any server (ADR 0042).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlossaryTableDto {
    pub name: String,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlossaryEntryDto {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub topic: String,
    pub term: String,
    #[serde(default)]
    pub aliases: String,
    #[serde(default)]
    pub description: String,
    /// `connection` / `connection/module`; empty = global (ADR 0042)
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub tables: Vec<GlossaryTableDto>,
    #[serde(default)]
    pub columns: Vec<GlossaryColumnDto>,
    #[serde(default)]
    pub example: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub always: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlossaryStateDto {
    pub display_path: String,
    pub is_own_copy: bool,
    /// Scope of the whole file (ADR 0044); empty = global glossary.
    pub scopes: Vec<String>,
    pub entries: Vec<GlossaryEntryDto>,
    pub load_error: Option<String>,
    /// Every glossary file (main first); `file_index` = the one being edited.
    pub files: Vec<GlossaryFileDto>,
    pub file_index: usize,
}

/// One glossary file of the list (AI Assistants → Glossary file menu).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlossaryFileDto {
    pub display_path: String,
    pub name: String,
    pub scopes: Vec<String>,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct TermProblems {
    pub term: String,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseLoginDto {
    pub id: String,
    pub name: String,
    pub user: String,
    pub database: String,
    pub engine: Option<&'static str>,
    pub has_password: bool,
    pub used_by: Vec<String>,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DatabaseLoginsDto {
    pub logins: Vec<DatabaseLoginDto>,
    pub assignments: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DatabaseLoginInput {
    pub id: Option<String>,
    pub name: String,
    pub user: String,
    #[serde(default)]
    pub database: String,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wire_shapes() {
        let t = |s| serde_json::to_value(s).unwrap();
        assert_eq!(t(TunnelDto::Connected), json!({"state": "connected"}));
        assert_eq!(
            t(TunnelDto::Disconnected { blocker: None }),
            json!({"state": "disconnected", "blocker": null})
        );
        assert_eq!(
            t(TunnelDto::Connecting { text: "x".into() }),
            json!({"state": "connecting", "text": "x"})
        );
        let missing = DataError::TunnelMissing {
            server: "a".into(),
            connecting: false,
            blocker: Some("b".into()),
        };
        assert_eq!(
            serde_json::to_value(DataErrorDto::from(&missing)).unwrap()["tunnel"],
            "blocked"
        );
        let denied = DataError::LoginDenied(Box::new(molecp_data::db::LoginProblem {
            issue: molecp_data::db::LoginIssue::Missing,
            source: "s/db".into(),
            title: "t".into(),
            text: "x".into(),
            detail: "NOAUTH".into(),
        }));
        assert_eq!(
            serde_json::to_value(DataErrorDto::from(&denied)).unwrap(),
            json!({"kind": "databaseLogin", "message": "x\n\nNOAUTH", "databaseLogin":
                {"issue": "missing", "source": "s/db", "title": "t", "text": "x", "detail": "NOAUTH"}})
        );
        let refused = serde_json::to_value(DataErrorDto::from(&DataError::Refused("no".into()))).unwrap();
        assert_eq!(refused, json!({"kind": "refused", "message": "no"}));
        // MCP login errors carry what the UI offers: "Log in…" or "Try again" (locked saved login)
        let login = |locked| {
            serde_json::to_value(DataErrorDto::from(&DataError::McpLogin {
                message: "m".into(),
                locked,
            }))
            .unwrap()
        };
        assert_eq!(
            login(false),
            json!({"kind": "mcpLogin", "message": "m", "login": "required"})
        );
        assert_eq!(
            login(true),
            json!({"kind": "mcpLogin", "message": "m", "login": "locked"})
        );
        assert_eq!(
            serde_json::to_value(ExportOutcomeDto::cancelled()).unwrap(),
            json!({"done": false, "cancelled": true})
        );
        assert_eq!(
            serde_json::to_value(AddFilterResultDto::Filter { filter: "a = 1".into() }).unwrap(),
            json!({"filter": "a = 1"})
        );
        let q = SavedQueryDto::from(&SavedQuery::new("1", "Q", "", None));
        assert_eq!(serde_json::to_value(q).unwrap()["database"], json!(null));
        let state: DataWindowState =
            serde_json::from_value(json!({"serverId": "s", "table": null, "pane": "query"})).unwrap();
        assert_eq!(state.pane, Pane::Query);
        let request: ExportRequestDto = serde_json::from_value(json!({
            "resultId": "r1", "name": "t", "rows": "all", "rowIndexes": [], "columns": [0],
            "options": {"format": "csv", "delimiter": ";", "header": true, "quoteAll": false, "nullText": "",
                        "bom": true, "crlf": true, "rowsPerInsert": 100, "tableName": "t"}
        }))
        .unwrap();
        assert_eq!(request.rows, ExportRows::All);
        assert!(request.options.bom);
    }
}
