// Typed command contract of the Data tab, extra Data windows and AI Assistants → Glossary / Data Catalog.
//
// Conventions (same as src/lib/api.ts):
// - Command names are snake_case (`#[tauri::command] fn data_table_page(...)`), arguments and results camelCase
//   (`#[serde(rename_all = "camelCase")]`). Optional arguments may be absent; `null` is a value.
// - Text positions (`cursor`, `selection`, completion ranges) are **UTF-16 code units** – CodeMirror/JS string
//   indices. The engine converts them before using Rust byte offsets.
// - The frontend never builds SQL that reaches a server: filters are user text the engine checks
//   (`ReadOnlySQL.check`), quick filters / "Open in Query" / COUNT / structure / export statements are built by the
//   engine (`molecp-core::data_query`), query text goes through `QueryVariables.prepare` → `ReadOnlySQL.checkSelect`
//   in the engine (25-rust.md "Tauri rules", ADR 0027). Completion, function help, value formats and export rendering
//   are pure core logic too – one implementation, the frontend only displays.
// - Secrets never come back: a database login password is sent once with `db_login_save`, results only say
//   `hasPassword`.
// - Errors: commands reject with `{ kind, message }` (`CommandError`) for broken input / internal failures; expected
//   outcomes (refused filter, tunnel down, server error) come back inside the result (`DataError`) so the pane can
//   show them next to the SQL that was built.
//
// Commands – Data tab
//   data_servers               {}                                              → DataServer[]
//   data_connect_tunnel        { serverId }                                    → void   (user confirmed "Connect";
//                                                                                     MCP: tunnel + login + session)
//   data_disconnect            { serverId }                                    → void   (MCP server: end the session)
//   data_catalog               { serverId, collectIfMissing }                  → CatalogState
//   data_catalog_reload        { serverId }                                    → void   (event data-catalog-changed)
//   data_table_page            { windowId, serverId, table, filter, order, limit, offset } → TablePage
//   data_table_count           { serverId, table, filter }                     → CountResult
//   data_structure             { serverId, table }                             → StructureResult
//   data_schema_overview       { serverId, schema }                            → SchemaOverviewResult (catalog schema)
//   data_add_filter            { serverId, table, filter, column, values, resultId? } → AddFilterResult
//   data_open_in_query         { windowId, serverId, table, filter?, order?, limit, offset?, resultId?, rowIndexes? }
//                                                                              → SavedQuery (new tab, selected)
//   data_queries               { windowId, serverId }                          → QueryTabs
//   data_query_create          { windowId, serverId, sql?, database?, after?, temporary? } → SavedQuery
//   data_query_update          { serverId, id, sql?, name?, database?, temporary? } → void (database: null = login
//                                                                                default; temporary: false = "Keep")
//   data_query_open            { serverId, sql, database?, name? }             → SavedQuery (temporary tab, main window
//                                                                                to the front on Data → Query; event
//                                                                                data-open-query)
//   data_table_open            { serverId, table, filter }                     → void (MCP activity → "Open in Data" of a
//                                                                                Redis key group: main window or a new Data
//                                                                                window shows it, filter applied; event
//                                                                                data-open-table)
//   data_query_duplicate       { windowId, serverId, id }                      → SavedQuery
//   data_query_close           { serverId, id }                                → SavedQuery[] (never empty)
//   data_query_select          { windowId, serverId, id }                      → void   (main window remembers it)
//   data_query_run             { windowId, serverId, queryId, sql, selectionFrom, selectionTo, database, limit }
//                                                                              → QueryRun
//   data_query_explain         { …like data_query_run without limit }          → QueryRun with `plan` (ADR 0080 – EXPLAIN
//                                                                                of the checked SELECT, it does not run)
//   data_query_history         { serverId }                                    → QueryHistory (ADR 0079, newest first)
//   data_query_history_remove  { serverId, id }                                → void
//   data_query_history_clear   { serverId }                                    → void (null = every database)
//                                                                                event data-store-changed "history"
//   data_completions           { serverId, text, cursor, manual, database, contextTable } → Suggestions | null
//   data_index_hints           { serverId, text, filter, load, database, contextTable } → IndexHint[]
//   data_function_hint         { engine, text, cursor }                        → FunctionHint | null
//   data_format_sql            { engine, sql }                                 → string (readable layout; refused when
//                                                                                it would change the SQL)
//   data_format_value          { value, format? }                              → FormattedValue
//   data_settings              {}                                              → DataSettings
//   data_set_row_limit         { limit }                                       → number (clamped 1…maxLimit)
//   data_hidden_columns        { key }                                         → string[]
//   data_set_hidden_columns    { key, names }                                  → void   (event data-store-changed)
//   data_filter_history        { key }                                         → string[] (newest first, max 10)
//   data_clear_filter_history  { key }                                         → void
//   data_export_options        {}                                              → ExportOptions
//   data_set_export_options    { options }                                     → void
//   data_export_preview        { request }                                     → string (first 12 rows)
//   data_export                { request, target }                             → ExportOutcome
//   data_open_window           { serverId?, table?, pane?, start? }            → { windowId } (start: DataTabStart)
//   data_window_state          { windowId }                                    → DataWindowState ("main": remembered server)
//   data_main_pending          {}                                              → MainPending (taken once: "Open in …"
//                                                                                requests made while no main window existed)
//   data_set_window_state      { windowId, state }                             → void   (main: remembers the server;
//                                                                                extra windows: engine sets the title
//                                                                                "Data – <server>" / subtitle table or "Query")
//
// Commands – remote MCP servers in the Data tab (ADR 0036; source id "mcp:<connection>/<module>"). Table list, data
// pages, structure, COUNT and the Query tab work through the server's tools (list tables / describe / query, only
// tools confirmed for read; statements still pass the read-only check). Login and review: remote_mcp_* in api.ts.
//   data_mcp_tools             { serverId }                                    → McpTools
//   data_mcp_refresh_tools     { serverId }                                    → McpTools (tools/list; rejects with the reason)
//   data_mcp_tool_run          { windowId, serverId, tool, values }            → McpToolRun (values: field → text)
//   data_mcp_recent            { serverId, tool }                              → McpRecent[] (newest first, this app run)
//   data_mcp_recent_clear      { serverId, tool }                              → void
//   data_mcp_set_role          { serverId, tool, role, on }                    → McpTools (rejects with the reason, e.g.
//                                the answer is no table list – then nothing changed)
//
// Commands – MCP tab
//   mcp_catalog_servers        {}                                              → CatalogServer[]
//   mcp_catalog                { serverId }                                    → ServerSchema | null
//   mcp_catalog_update         { serverId }                                    → void   (event catalog-overview-changed)
//   mcp_catalog_delete         { serverId }                                    → void
//   mcp_catalog_reveal         { serverId }                                    → void   (Finder / file manager)
//   mcp_catalog_index          {}                                              → IndexedTable[]
//   glossary_load              { index? }                                      → GlossaryState (index = file to edit, 0 = main)
//   glossary_save              { entries, scopes }                             → GlossaryState (rejects kind "invalid")
//   glossary_use_file          {}                                              → GlossaryState | null (null = cancelled; replaces the edited file)
//   glossary_save_as           { entries, scopes }                             → GlossaryState | null
//   glossary_use_own_copy      {}                                              → GlossaryState (main glossary)
//   glossary_add_file          { create }                                      → GlossaryState | null (further file, ADR 0044)
//   glossary_remove_file       {}                                              → GlossaryState (edited further file off the list)
//   glossary_export            { entries, scopes }                             → boolean (false = cancelled)
//   glossary_import            {}                                              → GlossaryEntry[] | null
//   glossary_gaps              {}                                              → GlossaryGaps (ADR 0084)
//   glossary_gap_ignore        { word, ignored }                               → void
//   glossary_gaps_clear        {}                                              → void (ignored words stay)
//   db_logins                  {}                                              → DatabaseLogins
//   db_login_assign            { serverId, loginId }                           → void   (loginId null = SSH user)
//   db_login_save              { login, password, assignTo? }                  → DatabaseLogin
//   db_login_delete            { id }                                          → void
//
// Events (engine → all windows, payload camelCase)
//   data-tunnel-status         { serverId, tunnel }                 tunnel state of a Data server changed
//   data-servers-changed       {}                                   the list of sources changed (connections saved /
//                                                                   imported, Connect ticks, MCP modules) – reload it
//   data-catalog-changed       { serverId }                         catalog collected / failed / deleted
//   data-store-changed         { what: "queries"|"hidden"|"filters", serverId }  shared state changed in another window
//   data-open-query            { serverId, query }                  main window's Data tab shows this tab (data_query_open)
//   data-open-table            { serverId, table, filter }          main window's Data tab shows this key group with the
//                                                                   pattern in the filter field (data_table_open)
//   catalog-overview-changed   {}                                   MCP catalog list (updated, running, failures)
//   glossary-gaps-changed      {}                                   a search was noted, ignored words or the switch changed
//   glossary-file-changed      {}                                   glossary.yaml changed on disk (git pull, sync)
//   db-logins-changed          {}


// MARK: Shared types

import type { McpLogEntry, MonitorView, UpdateView } from "./api";

/** SQL dialect of a Data source – MariaDB is "mysql" (ADR 0051), ClickHouse its own (ADR 0052); MongoDB requests and
 *  Redis commands are no SQL (ADR 0054). */
export type Engine = "mysql" | "postgresql" | "clickhouse" | "sqlite" | "mongodb" | "redis" | "elasticsearch";
/** MongoDB / Redis / Elasticsearch: no SQL editor features (completion, function help, Format, WHERE quick filters). */
export const isNoSql = (engine: Engine | null | undefined) => engine === "mongodb" || engine === "redis" || engine === "elasticsearch";
/** Badge of a Data server: MY / PG / SQL (engine of the forward, ADR 0027) */
export type SourceKind = "mysql" | "postgresql" | "clickhouse" | "sqlite" | "mongodb" | "redis" | "elasticsearch" | "sql" | "mcp" | "log";
export type ColumnKind = "integer" | "decimal" | "text" | "date" | "json" | "binary" | "enumeration" | "bool" | "other";

export type TunnelStatus =
  | { state: "connected" }
  | { state: "connecting"; text: string }
  | { state: "failed"; message: string }
  /** blocker: why connecting is impossible right now (no user set, …) – null = "Connect" possible */
  | { state: "disconnected"; blocker: string | null };

/** One database of a server (ADR 0031): a server with several MySQL/PostgreSQL forwards has one entry per forward. */
export interface DataServer {
  /** Source id: the server id for its first database, "<server>/<forward>" for further ones. */
  id: string;
  /** The server – tunnel and Connect selection belong to it. */
  server: string;
  /** "dev-password1" / "dev-password1 · postgres" */
  title: string;
  kind: SourceKind;
  /** null = no MySQL/PostgreSQL forward recognized (badge "SQL"); MCP servers: the dialect the tools name (else mysql) */
  engine: Engine | null;
  /** MCP servers: "connected" only while a session is open – the user connects them (tunnel if any, login,
   *  session), never just because the URL is reachable (ADR 0036 addendum 2026-11-27) */
  tunnel: TunnelStatus;
  /** Remote MCP servers only (kind "mcp") */
  mcp?: McpInfo;
}

/** What the Data tab can do with a remote MCP server: the recognized tools (null = none confirmed for read). */
export interface McpInfo {
  /** Endpoint key "<connection id>#<module>" – login, review (MCP tab / Connections) */
  key: string;
  tables: string | null;
  structure: string | null;
  query: string | null;
  /** Tools waiting for the review */
  pending: number;
  toolCount: number;
  oauth: boolean;
  loggedIn: boolean;
  /** No tool names MySQL or PostgreSQL – MySQL is assumed */
  engineGuessed: boolean;
  /** When the tools were fetched ("" = never) */
  fetched: string;
  /** Reached by its URL without a tunnel (MCP-only connection) */
  direct: boolean;
}

export type McpFieldKind = "text" | "multiline" | "integer" | "number" | "boolean" | "choice" | "json";

export interface McpField {
  name: string;
  kind: McpFieldKind;
  required: boolean;
  description: string;
  defaultValue: string | null;
  options: string[];
}

export type McpToolAccess = "read" | "write" | "excluded";

export interface McpTool {
  name: string;
  description: string;
  state: "new" | "changed" | "confirmed";
  /** Decision (confirmed / changed) or suggestion (new) */
  access: McpToolAccess;
  /** Confirmed for read – only these run in the Data tab */
  runnable: boolean;
  role: "tables" | "structure" | "query" | null;
  /** Could be chosen as the table list (needs no argument) / query tool (has an SQL argument) – ADR 0075 */
  canList: boolean;
  canQuery: boolean;
  fields: McpField[];
}

export interface McpTools {
  serverId: string;
  title: string;
  /** Endpoint key for remote_mcp_* (login, review) */
  key: string;
  info: McpInfo;
  tunnel: TunnelStatus;
  tools: McpTool[];
}

/** Roles the user can choose a tool for (ADR 0075). */
export type McpDataRole = "tables" | "query";

/** Earlier arguments of a tool – the engine keeps them in memory until the app quits. */
export interface McpRecent {
  values: Record<string, string>;
  /** Rows of the answer, null when it was no table */
  rows: number | null;
  /** Unix seconds */
  at: number;
}

export interface McpToolRun {
  /** Arguments as sent (pretty JSON) */
  arguments: string;
  /** The answer as a table when it has a known shape (JSON list, TSV, Markdown, CSV) */
  result: TabularResult | null;
  /** Text after the table ("… more than 500 rows") */
  note: string | null;
  text: string;
  /** structuredContent or a JSON answer, pretty printed */
  json: string | null;
  error: DataError | null;
  elapsedMs: number | null;
  /** Export of the shown rows */
  resultId: string | null;
}

export interface CatalogColumn {
  name: string;
  type: string;
  comment: string | null;
}

export interface CatalogTable {
  /** MySQL: database; PostgreSQL: "database.schema" */
  schema: string;
  name: string;
  /** `schema.name` – the table id everywhere in this contract */
  qualifiedName: string;
  /** Comment without MySQL's "VIEW" marker (CatalogTable.note) */
  note: string | null;
  /** Row estimate (InnoDB statistics / reltuples) */
  rows: number | null;
  view: boolean;
  columns: CatalogColumn[];
}

export interface ServerSchema {
  server: string;
  /** ISO 8601 */
  updated: string;
  access: boolean;
  error: string | null;
  engine: Engine;
  tables: CatalogTable[];
}

export interface CatalogState {
  catalog: ServerSchema | null;
  /** Last collect failure or a denied login */
  error: DataError | null;
  collecting: boolean;
}

export interface SortKey {
  column: string;
  descending: boolean;
}

/** Rows as the client printed them: NULL = null. Binary columns already as UUID / 0x… (BinaryValue). */
export interface TabularResult {
  columns: string[];
  rows: (string | null)[][];
  /** Per column: declared type if known, else guessed from the values (ColumnKind.kinds) */
  kinds: ColumnKind[];
}

export interface DataError {
  kind: "tunnel" | "refused" | "server" | "login" | "input" | "mcpLogin" | "databaseLogin";
  /** Ready to show, e.g. "Filter refused: …", "The tunnel of x is not connected." */
  message: string;
  /** kind "tunnel": connecting = runs once connected, disconnected = ask "Connect to …?", blocked = message says why */
  tunnel?: "connecting" | "disconnected" | "blocked";
  /** kind "mcpLogin": required = offer "Log in…", locked = the saved login could not be read now – offer "Try again" */
  login?: "required" | "locked";
  /** kind "databaseLogin": the database denied the login (ADR 0077) – offer the matching action */
  databaseLogin?: LoginProblem;
}

export interface LoginProblem {
  /** missing = no login assigned, password = none saved for it, rejected = the database refused it */
  issue: "missing" | "password" | "rejected";
  /** Database source id (ADR 0031) */
  source: string;
  title: string;
  text: string;
  /** The server's own words */
  detail: string;
}

export interface TablePage {
  /** The statement as built (also when refused or the tunnel is down) – footer */
  sql: string;
  result: TabularResult | null;
  error: DataError | null;
  elapsedMs: number | null;
  /** rows.length reached the limit (the engine read limit + 1 rows) */
  hasNextPage: boolean;
  /** Handle of this result in the engine: export, quick filter on binary columns, "Open n Rows in Query" */
  resultId: string | null;
}

export interface CountResult {
  /** null = failed (text says so) */
  total: number | null;
  text: string;
}

export interface StructureColumn {
  name: string;
  type: string;
  nullable: boolean;
  defaultValue: string | null;
  extra: string;
  comment: string;
  /** PRI / UNI / MUL / "" */
  key: string;
  /** Text columns only; PostgreSQL "default" = the database's collation */
  collation: string | null;
  /** Not the table's default collation – joins with other columns may need COLLATE (MySQL) */
  collationDiffers: boolean;
}

export interface StructureKey {
  name: string;
  /** PRIMARY / UNIQUE / INDEX */
  kind: string;
  /** PRIMARY / UNIQUE / FULLTEXT / SPATIAL / INDEX */
  displayKind: string;
  columns: string[];
  type: string;
}

export interface StructureForeignKey {
  name: string;
  columns: string[];
  referencedTable: string;
  referencedColumns: string[];
}

export interface ColumnMarks {
  primary: boolean;
  unique: boolean;
  /** First column of a non-unique index */
  indexed: boolean;
  /** Later column of a multi-column index only */
  inIndex: boolean;
  fulltext: boolean;
  spatial: boolean;
  /** "schema.table (column)" */
  foreignKey: string | null;
  /** Tooltip lines ("Primary key", "Index idx_a (column 1 of 2)", …) */
  notes: string[];
}

export interface TableStructure {
  columns: StructureColumn[];
  keys: StructureKey[];
  foreignKeys: StructureForeignKey[];
  /** TableStructure.columnMarks – header symbols of the Data grid */
  columnMarks: Record<string, ColumnMarks>;
  /** Engine, sizes, collation, times – null when not readable */
  table: TableInfo | null;
  /** Collation columns are compared with: the table's (MySQL) / "default" (PostgreSQL) */
  defaultCollation: string | null;
}

/** data_index_hints: a column the table does not have (`unknownColumn` – an error), or a column reference no index can
 *  serve / one that keeps an index from being used (notices) – `molecp_sql::index_use`. `from` / `to` are UTF-16
 *  offsets in the text the hints were asked for. */
export interface IndexHint {
  from: number;
  to: number;
  table: string;
  column: string;
  kind: "noIndex" | "laterIndexColumn" | "function" | "leadingWildcard" | "unknownColumn";
  message: string;
}

/** Hints and the text they belong to – the editor shows them only while it holds that text (or edits of it). */
export interface IndexHintSet {
  text: string;
  hints: IndexHint[];
}

export interface StructureResult {
  structure: TableStructure | null;
  error: DataError | null;
}

/** Metadata of a table or view (information_schema.TABLES / pg_class) – rows and sizes are the server's estimates. */
export interface TableInfo {
  name: string;
  /** BASE TABLE / VIEW / SYSTEM VIEW / MATERIALIZED VIEW / FOREIGN TABLE */
  kind: string;
  view: boolean;
  /** MySQL storage engine / PostgreSQL access method */
  engine: string | null;
  rows: number | null;
  dataBytes: number | null;
  indexBytes: number | null;
  freeBytes: number | null;
  autoIncrement: number | null;
  /** MySQL only – PostgreSQL has no collation per table */
  collation: string | null;
  rowFormat: string | null;
  /** Server's local time text, MySQL only */
  created: string | null;
  updated: string | null;
  comment: string;
}

/** A column whose collation is not its table's default (PostgreSQL: not the database's). */
export interface ColumnCollation {
  table: string;
  column: string;
  collation: string;
}

export interface CollationUse {
  collation: string;
  /** Tables with this default collation */
  tables: number;
  /** Columns using it although their table's default is another one */
  columns: number;
}

export interface SchemaOverview {
  /** Catalog schema (MySQL database / PostgreSQL "database.schema") */
  schema: string;
  charset: string | null;
  /** Default collation of the schema (MySQL) / database (PostgreSQL) */
  collation: string | null;
  tables: TableInfo[];
  otherCollations: ColumnCollation[];
  /** Most used first; more than one = mixed collations */
  collations: CollationUse[];
  /** More tables than the cap (20,000) */
  truncated: boolean;
}

export interface SchemaOverviewResult {
  overview: SchemaOverview | null;
  error: DataError | null;
}

export type AddFilterResult = { filter: string } | { error: string };

export interface SavedQuery {
  id: string;
  name: string;
  sql: string;
  /** MySQL schema / PostgreSQL database; null = default of the login */
  database: string | null;
  /** Not saved – gone when the app quits; "Keep" saves it */
  temporary: boolean;
}

export interface QueryTabs {
  queries: SavedQuery[];
  /** Tab remembered for this server (main window only), else the first */
  selectedId: string | null;
}

/** Explain (ADR 0080): the plan as text (empty = the grid shows it) and what it says for certain, with the line */
export interface QueryPlan {
  lines: string[];
  facts: { text: string; line: number }[];
}

/** A statement run in the Query tab (ADR 0079) – never its rows or error text */
export interface QueryHistoryEntry {
  id: string;
  /** Last run, Unix ms */
  at: number;
  sql: string;
  database?: string | null;
  /** absent = the server reported an error */
  rows?: number | null;
  more?: boolean;
  ms: number;
}

export interface QueryHistory {
  enabled: boolean;
  days: number;
  entries: QueryHistoryEntry[];
}

export interface QueryRun {
  /** Explain only */
  plan: QueryPlan | null;
  /** As sent (one line, comments dropped), or the prepared statement when refused before sending */
  sql: string;
  /** "@name = value" put into the query (QueryVariables) */
  variables: string[];
  result: TabularResult | null;
  /** More rows than the limit exist */
  more: boolean;
  error: DataError | null;
  elapsedMs: number | null;
  resultId: string | null;
  /** Statements taken from the editor (UTF-16 positions): SETs used, then the query – outlined in the editor */
  ranges: { from: number; to: number }[];
}

/** What a run took from the editor (QueryRun.ranges) in the text it ran on – the Query editor frames it */
export interface RanStatements {
  ranges: { from: number; to: number }[];
  failed: boolean;
  text: string;
}

export type CompletionKind = "column" | "table" | "schema" | "function" | "keyword";

export interface CompletionItem {
  kind: CompletionKind;
  /** Inserted text (quoted when needed) */
  text: string;
  detail: string;
}

export interface Suggestions {
  /** Range of the typed word a chosen item replaces (UTF-16) */
  from: number;
  to: number;
  items: CompletionItem[];
}

export interface FunctionHint {
  name: string;
  arguments: string[];
  /** Highlighted argument; null = cursor on the name */
  argument: number | null;
  summary: string;
  engines: "both" | "mysql" | "postgresql";
  example: string | null;
}

export type ValueFormat = "text" | "json" | "xml" | "hex";

export interface FormattedValue {
  /** Formats that make sense for the value – the first is the default view */
  formats: ValueFormat[];
  format: ValueFormat;
  text: string;
}

export interface DataSettings {
  rowLimit: number;
  defaultLimit: number;
  maxLimit: number;
  /** Rows of an "all rows" export at most */
  exportMaxRows: number;
}

export type ExportFormat = "csv" | "json" | "sql" | "markdown";

export interface ExportOptions {
  format: ExportFormat;
  /** "," ";" "\t" "|" */
  delimiter: string;
  header: boolean;
  quoteAll: boolean;
  /** "" | "NULL" | "\\N" */
  nullText: string;
  bom: boolean;
  crlf: boolean;
  rowsPerInsert: number;
  tableName: string;
}

export interface ExportRequest {
  resultId: string;
  /** File name / SQL INSERT table: table name or query tab name */
  name: string;
  rows: "selected" | "shown" | "all";
  /** rows "selected": indexes into the shown rows (display order) */
  rowIndexes: number[];
  /** Locally sorted query result: the shown rows as indexes into the kept result, in display order */
  rowOrder?: number[] | null;
  /** The local sort (column index) – applied to "all" rows, which come again in server order */
  sort?: { column: number; descending: boolean } | null;
  /** Indexes into result.columns, in order (visible only or all) */
  columns: number[];
  options: ExportOptions;
}

export type ExportOutcome =
  | { done: true; rows: number; capped: boolean; path: string | null }
  | { done: false; cancelled: true }
  | { done: false; cancelled: false; error: string };

export type DataPaneKind = "data" | "structure" | "query" | "tools";

/** Open requests that arrived while the main window did not exist (closing destroys it). */
export interface MainPending {
  openQuery: { serverId: string; query: SavedQuery } | null;
  openTable: { serverId: string; table: string; filter: string } | null;
}

export interface DataWindowState {
  serverId: string | null;
  table: string | null;
  pane: DataPaneKind;
  /** A Data window opened by MCP activity → "Open in Data" (Redis key group + pattern) – sent by the
   *  engine only, ignored when the frontend sends it */
  openTable?: { table: string; filter: string } | null;
  /** A tab moved into this window: the rest of its state – sent by the engine only */
  start?: DataTabStart | null;
}

/** What a Data tab shows besides connection, table and pane (ADR 0075). Filters and arguments may hold personal data:
 *  they stay in memory. */
export interface DataTabStart {
  /** Query tab */
  query?: string | null;
  tool?: string | null;
  values?: Record<string, string>;
  filter?: string;
  order?: SortKey[];
}

/** One tab of the Data page – how it starts, and what closing or moving it keeps. */
export interface DataTabState extends DataTabStart {
  serverId: string | null;
  table: string | null;
  pane: DataPaneKind;
  openTable?: { table: string; filter: string } | null;
}

/** `ui.dataTabs`: the main window's tabs over a restart – names only, never filters or arguments. */
export interface SavedDataTabs {
  active: number;
  tabs: Pick<DataTabState, "serverId" | "table" | "pane" | "query" | "tool">[];
}

// MARK: MCP types

export interface CatalogOverview {
  updated: string;
  access: boolean;
  tables: number;
  databases: number;
}

export interface CatalogServer {
  /** Database source id (ADR 0031) or "mcp:<connection>/<module>" (remote MCP server, ADR 0036). */
  id: string;
  /** mcp: collected through the server's reviewed tools – no database login */
  kind: "database" | "mcp";
  /** MCP server reached by its URL – no tunnel */
  direct: boolean;
  server: string;
  /** Module label of a database ("mysql"); "" for MCP servers – glossary scopes name `<connection>/<module>` */
  module: string;
  title: string;
  engine: Engine;
  tunnel: TunnelStatus;
  /** every database has `ai: named` – AI assistants use it only when the user names it */
  aiNamed: boolean;
  overview: CatalogOverview | null;
  running: boolean;
  failure: string | null;
  /** SSH user (fallback login: MySQL auth_socket / PostgreSQL without password) */
  sshUser: string;
}

export interface IndexedTable {
  /** schema.table */
  name: string;
  servers: string[];
  columns: string[];
}

export interface GlossaryColumn {
  id: string;
  name: string;
  description: string;
}

/** A table of a term (ADR 0042). */
export interface GlossaryTable {
  /** schema.table */
  name: string;
  /** Bound database source: "<connection>" or "<connection>/<module>"; "" = any server (found by the catalog) */
  source: string;
}

export interface GlossaryEntry {
  id: string;
  topic: string;
  term: string;
  /** Comma separated, as in the editor and the file */
  aliases: string;
  description: string;
  /** "<connection>" / "<connection>/<module>" the term is used for; empty = everywhere (ADR 0042) */
  scopes: string[];
  tables: GlossaryTable[];
  columns: GlossaryColumn[];
  example: string;
  instructions: string;
  always: boolean;
}

export interface GlossaryState {
  /** e.g. ~/Library/Application Support/MoleCP/glossary.yaml */
  displayPath: string;
  isOwnCopy: boolean;
  /** The whole file is for these connections/databases (ADR 0044); [] = global glossary */
  scopes: string[];
  entries: GlossaryEntry[];
  loadError: string | null;
  /** Every glossary file, the main one first; fileIndex = the one being edited */
  files: GlossaryFileInfo[];
  fileIndex: number;
}

/** A word AI assistants searched for that no glossary term explains (ADR 0084) */
export interface GlossaryGap {
  word: string;
  /** Searches with it in the kept days */
  count: number;
  /** Last search (Unix ms) and the assistant */
  at: number;
  client: string | null;
  /** Search texts, newest first (at most 3) */
  texts: string[];
  /** Tables of the data catalog with the word in their name */
  namedTables: number;
  /** Tables read after these searches, most often first */
  tables: { name: string; count: number }[];
  /** Term the word probably belongs to as an alias */
  guess: string | null;
}

export interface GlossaryGaps {
  enabled: boolean;
  days: number;
  /** Most asked first */
  words: GlossaryGap[];
  ignored: string[];
}

export interface GlossaryFileInfo {
  displayPath: string;
  name: string;
  scopes: string[];
  count: number;
}

export interface DatabaseLogin {
  id: string;
  name: string;
  user: string;
  database: string;
  engine: Engine | null;
  /** A password is saved in the Keychain / Secret Service – the value never comes back */
  hasPassword: boolean;
  /** Servers using this login */
  usedBy: string[];
  /** "name (user)" */
  title: string;
}

export interface DatabaseLogins {
  logins: DatabaseLogin[];
  /** serverId → loginId */
  assignments: Record<string, string>;
}

export interface DatabaseLoginInput {
  /** null = new login */
  id: string | null;
  name: string;
  user: string;
  database: string;
}

export interface CommandError {
  kind: string;
  message: string;
  /** glossary_save kind "invalid": problems per term */
  problems?: { term: string; problems: string[] }[];
}

// MARK: Transport

type Payload = Record<string, unknown>;

/** True inside the Tauri web view (the Rust side is there). */
export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function call<T>(command: string, args: Payload = {}): Promise<T> {
  if (inTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<T>(command, args);
  }
  // dev in a plain browser only – loaded lazily so the mock never runs inside the app
  const { mockInvoke } = await import("./mock-data");
  return mockInvoke(command, args) as Promise<T>;
}

export type DataEvent =
  | { name: "data-tunnel-status"; payload: { serverId: string; tunnel: TunnelStatus } }
  | { name: "data-servers-changed"; payload: Record<string, never> }
  | { name: "data-catalog-changed"; payload: { serverId: string } }
  | { name: "data-store-changed"; payload: { what: "queries" | "hidden" | "filters" | "history"; serverId: string } }
  | { name: "data-open-query"; payload: { serverId: string; query: SavedQuery } }
  | { name: "data-open-table"; payload: { serverId: string; table: string; filter: string } }
  | { name: "catalog-overview-changed"; payload: Record<string, never> }
  | { name: "glossary-gaps-changed"; payload: Record<string, never> }
  | { name: "glossary-file-changed"; payload: Record<string, never> }
  | { name: "db-logins-changed"; payload: Record<string, never> }
  /** File sources (ADR 0037): access, metadata walk, summaries changed */
  | { name: "files-changed"; payload: Record<string, never> }
  /** MCP activity log (ADR 0040): entries started, changed or finished */
  | { name: "mcp-log"; payload: { entries: McpLogEntry[] } }
  /** MCP processes of a former build appeared or ended (reload mcp_log_state) */
  /** Update check (ADR 0057): checking, result or error changed */
  | { name: "app-update"; payload: UpdateView }
  | { name: "monitor"; payload: MonitorView }
  /** API device login (ADR 0060): the code to confirm in the browser */
  | { name: "api-device-code"; payload: { key: string; userCode: string; url: string } };

type EventPayload<N extends DataEvent["name"]> = Extract<DataEvent, { name: N }>["payload"];

/** Subscribes to an engine event; returns the unsubscribe function (call it on unmount). */
export function onDataEvent<N extends DataEvent["name"]>(name: N, handler: (payload: EventPayload<N>) => void): () => void {
  let stop: (() => void) | null = null;
  let stopped = false;
  if (!inTauri) {
    void import("./mock-data").then(({ mockListen }) => {
      const unlisten = mockListen(name, handler as (payload: unknown) => void);
      if (stopped) unlisten();
      else stop = unlisten;
    });
    return () => {
      stopped = true;
      stop?.();
    };
  }
  void import("@tauri-apps/api/event").then(({ listen }) =>
    listen<EventPayload<N>>(name, (event) => handler(event.payload)).then((unlisten) => {
      if (stopped) unlisten();
      else stop = unlisten;
    }),
  );
  return () => {
    stopped = true;
    stop?.();
  };
}

/** Key of hidden columns / filter history in the settings ("server|table", "server|query:<id>"). */
export function tableKey(serverId: string, table: string): string {
  return `${serverId}|${table}`;
}
export function queryKey(serverId: string, queryId: string): string {
  return `${serverId}|query:${queryId}`;
}

/** The copy of a SQLite file read on this computer (ADR 0052): cache state and a running download. */
export interface SqliteCache {
  /** Hours a copy is kept (0 = fetched for every query). */
  hours: number;
  /** Encryption switched off on this device (Your settings). */
  plain: boolean;
  /** When the cached copy was stored (Unix seconds); null = no copy. */
  storedAt: number | null;
  /** Bytes fetched so far / file size of a running download. */
  downloadDone: number | null;
  downloadTotal: number | null;
}

// MARK: Commands

export const dataApi = {
  servers: () => call<DataServer[]>("data_servers"),
  connectTunnel: (serverId: string) => call<void>("data_connect_tunnel", { serverId }),
  disconnect: (serverId: string) => call<void>("data_disconnect", { serverId }),
  catalog: (serverId: string, collectIfMissing: boolean) => call<CatalogState>("data_catalog", { serverId, collectIfMissing }),
  reloadCatalog: (serverId: string) => call<void>("data_catalog_reload", { serverId }),
  /** SQLite copy on this computer: cache state + download progress; null for every other source. */
  sqliteCache: (serverId: string) => call<SqliteCache | null>("data_sqlite_cache", { serverId }),
  /** Drops the cached copy – the next read fetches the file again. */
  sqliteRefresh: (serverId: string) => call<void>("data_sqlite_refresh", { serverId }),
  /** Your settings: cache the copy without encryption on this device (the existing copy is removed). */
  sqliteSetPlain: (serverId: string, plain: boolean) => call<void>("data_sqlite_set_plain", { serverId, plain }),
  tablePage: (args: {
    windowId: string;
    serverId: string;
    table: string;
    filter: string;
    order: SortKey[];
    limit: number;
    offset: number;
  }) => call<TablePage>("data_table_page", args),
  count: (serverId: string, table: string, filter: string) => call<CountResult>("data_table_count", { serverId, table, filter }),
  structure: (serverId: string, table: string) => call<StructureResult>("data_structure", { serverId, table }),
  schemaOverview: (serverId: string, schema: string) => call<SchemaOverviewResult>("data_schema_overview", { serverId, schema }),
  addFilter: (args: { serverId: string; table: string; filter: string; column: string; values: (string | null)[]; resultId: string | null }) =>
    call<AddFilterResult>("data_add_filter", args),
  openInQuery: (args: {
    windowId: string;
    serverId: string;
    table: string;
    filter?: string;
    order?: SortKey[];
    limit: number;
    offset?: number;
    resultId?: string | null;
    rowIndexes?: number[];
  }) => call<SavedQuery>("data_open_in_query", args),
  queries: (windowId: string, serverId: string) => call<QueryTabs>("data_queries", { windowId, serverId }),
  createQuery: (args: { windowId: string; serverId: string; sql?: string; database?: string | null; after?: string; temporary?: boolean }) =>
    call<SavedQuery>("data_query_create", args),
  updateQuery: (args: { serverId: string; id: string; sql?: string; name?: string; database?: string | null; temporary?: boolean }) =>
    call<void>("data_query_update", args),
  openQuery: (args: { serverId: string; sql: string; database?: string | null; name?: string }) => call<SavedQuery>("data_query_open", args),
  openTable: (args: { serverId: string; table: string; filter: string }) => call<void>("data_table_open", args),
  duplicateQuery: (windowId: string, serverId: string, id: string) => call<SavedQuery>("data_query_duplicate", { windowId, serverId, id }),
  closeQuery: (serverId: string, id: string) => call<SavedQuery[]>("data_query_close", { serverId, id }),
  selectQuery: (windowId: string, serverId: string, id: string) => call<void>("data_query_select", { windowId, serverId, id }),
  runQuery: (args: {
    windowId: string;
    serverId: string;
    queryId: string;
    sql: string;
    selectionFrom: number;
    selectionTo: number;
    database: string | null;
    limit: number;
  }) => call<QueryRun>("data_query_run", args),
  explainQuery: (args: { windowId: string; serverId: string; queryId: string; sql: string; selectionFrom: number; selectionTo: number; database: string | null }) =>
    call<QueryRun>("data_query_explain", args),
  queryHistory: (serverId: string) => call<QueryHistory>("data_query_history", { serverId }),
  removeQueryHistory: (serverId: string, id: string) => call<void>("data_query_history_remove", { serverId, id }),
  /** null = every database */
  clearQueryHistory: (serverId: string | null) => call<void>("data_query_history_clear", { serverId }),
  completions: (args: {
    serverId: string;
    text: string;
    cursor: number;
    manual: boolean;
    database: string | null;
    contextTable: string | null;
  }) => call<Suggestions | null>("data_completions", args),
  indexHints: (args: { serverId: string; text: string; filter: boolean; load: boolean; database: string | null; contextTable: string | null }) =>
    call<IndexHint[]>("data_index_hints", args),
  functionHint: (engine: Engine, text: string, cursor: number) => call<FunctionHint | null>("data_function_hint", { engine, text, cursor }),
  formatSql: (engine: Engine, sql: string) => call<string>("data_format_sql", { engine, sql }),
  formatValue: (value: string, format?: ValueFormat) => call<FormattedValue>("data_format_value", { value, format }),
  settings: () => call<DataSettings>("data_settings"),
  setRowLimit: (limit: number) => call<number>("data_set_row_limit", { limit }),
  hiddenColumns: (key: string) => call<string[]>("data_hidden_columns", { key }),
  setHiddenColumns: (key: string, names: string[]) => call<void>("data_set_hidden_columns", { key, names }),
  filterHistory: (key: string) => call<string[]>("data_filter_history", { key }),
  clearFilterHistory: (key: string) => call<void>("data_clear_filter_history", { key }),
  exportOptions: () => call<ExportOptions>("data_export_options"),
  setExportOptions: (options: ExportOptions) => call<void>("data_set_export_options", { options }),
  exportPreview: (request: ExportRequest) => call<string>("data_export_preview", { request }),
  export: (request: ExportRequest, target: "file" | "clipboard") => call<ExportOutcome>("data_export", { request, target }),
  openWindow: (args: { serverId: string | null; table?: string | null; pane?: DataPaneKind; start?: DataTabStart }) =>
    call<{ windowId: string }>("data_open_window", args),
  windowState: (windowId: string) => call<DataWindowState>("data_window_state", { windowId }),
  mainPending: () => call<MainPending>("data_main_pending"),
  setWindowState: (windowId: string, state: DataWindowState) => call<void>("data_set_window_state", { windowId, state }),
  mcpTools: (serverId: string) => call<McpTools>("data_mcp_tools", { serverId }),
  mcpRefreshTools: (serverId: string) => call<McpTools>("data_mcp_refresh_tools", { serverId }),
  mcpToolRun: (windowId: string, serverId: string, tool: string, values: Record<string, string>) =>
    call<McpToolRun>("data_mcp_tool_run", { windowId, serverId, tool, values }),
  mcpRecent: (serverId: string, tool: string) => call<McpRecent[]>("data_mcp_recent", { serverId, tool }),
  mcpRecentClear: (serverId: string, tool: string) => call<void>("data_mcp_recent_clear", { serverId, tool }),
  mcpSetRole: (serverId: string, tool: string, role: McpDataRole, on: boolean) => call<McpTools>("data_mcp_set_role", { serverId, tool, role, on }),
};

export const mcpApi = {
  catalogServers: () => call<CatalogServer[]>("mcp_catalog_servers"),
  catalog: (serverId: string) => call<ServerSchema | null>("mcp_catalog", { serverId }),
  updateCatalog: (serverId: string) => call<void>("mcp_catalog_update", { serverId }),
  deleteCatalog: (serverId: string) => call<void>("mcp_catalog_delete", { serverId }),
  revealCatalog: (serverId: string) => call<void>("mcp_catalog_reveal", { serverId }),
  catalogIndex: () => call<IndexedTable[]>("mcp_catalog_index"),
  glossaryLoad: (index?: number) => call<GlossaryState>("glossary_load", index === undefined ? {} : { index }),
  glossarySave: (entries: GlossaryEntry[], scopes: string[]) => call<GlossaryState>("glossary_save", { entries, scopes }),
  glossaryUseFile: () => call<GlossaryState | null>("glossary_use_file"),
  glossarySaveAs: (entries: GlossaryEntry[], scopes: string[]) => call<GlossaryState | null>("glossary_save_as", { entries, scopes }),
  glossaryUseOwnCopy: () => call<GlossaryState>("glossary_use_own_copy"),
  glossaryAddFile: (create: boolean) => call<GlossaryState | null>("glossary_add_file", { create }),
  glossaryRemoveFile: () => call<GlossaryState>("glossary_remove_file"),
  glossaryExport: (entries: GlossaryEntry[], scopes: string[]) => call<boolean>("glossary_export", { entries, scopes }),
  glossaryImport: () => call<GlossaryEntry[] | null>("glossary_import"),
  glossaryGaps: () => call<GlossaryGaps>("glossary_gaps"),
  glossaryGapIgnore: (word: string, ignored: boolean) => call<void>("glossary_gap_ignore", { word, ignored }),
  glossaryGapsClear: () => call<void>("glossary_gaps_clear"),
  logins: () => call<DatabaseLogins>("db_logins"),
  assignLogin: (serverId: string, loginId: string | null) => call<void>("db_login_assign", { serverId, loginId }),
  saveLogin: (login: DatabaseLoginInput, password: string | null, assignTo: string | null) =>
    call<DatabaseLogin>("db_login_save", { login, password, assignTo }),
  deleteLogin: (id: string) => call<void>("db_login_delete", { id }),
};

/** Message of a rejected command (CommandError or anything else). */
export function errorText(error: unknown): string {
  if (error && typeof error === "object" && "message" in error) return String((error as { message: unknown }).message);
  return String(error);
}

/** Clipboard: the web view's API (user gesture), fallback for older engines. */
export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const area = document.createElement("textarea");
    area.value = text;
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    document.execCommand("copy");
    area.remove();
  }
}
