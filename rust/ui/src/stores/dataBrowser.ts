// One Data browser: chosen server and table, Data grid (filter, order, limit, paging),
// Structure, query tabs with their results, export / value viewer requests. The main window's Data tab is
// `useDataBrowser("main")` (the engine remembers its server and query tab); every extra Data window has its own id.
// Statements are built and checked by the engine – this store only sends user text and positions (ADR 0027).
import { defineStore } from "pinia";
import { computed, reactive, ref, watch } from "vue";
import {
  dataApi,
  errorText,
  onDataEvent,
  queryKey,
  tableKey,
  type CatalogTable,
  type ColumnKind,
  type DataError,
  type DataPaneKind,
  type DataTabState,
  type FunctionHint,
  type QueryPlan,
  type RanStatements,
  type SavedQuery,
  type SchemaOverview,
  type ServerSchema,
  type SortKey,
  type SqliteCache,
  type Suggestions,
  type TableStructure,
  type TabularResult,
} from "../lib/api-data";
import { useDataShared } from "./dataShared";
import { useMcpTools } from "./mcpTools";
import { api, type LogDataState } from "../lib/api";
import { phraseQuery } from "../lib/search";

export interface QueryOutcome {
  /** The last run was "Explain" (ADR 0080): `result` is the plan, not rows of the query */
  plan: QueryPlan | null;
  result: TabularResult | null;
  /** Result as it came from the server (local sort keeps it) */
  original: TabularResult | null;
  error: DataError | null;
  loading: boolean;
  elapsedMs: number | null;
  more: boolean;
  sql: string;
  variables: string[];
  resultId: string | null;
  version: number;
  request: number;
  sortColumn: string | null;
  descending: boolean;
  /** Local sort: the shown rows as indexes into `original` (the engine's order) – sent with an export */
  rowOrder: number[] | null;
  /** What the last run took from the editor – framed there (SqlEditor `ran`) */
  ran: RanStatements | null;
}

export interface ExportSheetRequest {
  source: "table" | "query";
  name: string;
  result: TabularResult;
  resultId: string;
  /** Visible columns (indexes into result.columns) */
  visible: number[];
  selected: number[] | null;
  /** "All rows" possible (a page, or the query hit the limit) */
  canFetchAll: boolean;
  /** Local sort of a query result: display order as engine row indexes, and the sort for "All rows" */
  rowOrder?: number[] | null;
  sort?: { column: number; descending: boolean } | null;
}

/** What the Data sidebar asks the LogPane to do with a field (ADR 0062). */
export interface LogAction {
  kind: "condition" | "cidr" | "top" | "topPerHour" | "group" | "perHour" | "avgPerHour";
  field: string;
  seq: number;
}

export interface ValueViewRequest {
  column: string;
  context: string;
  row: number;
  value: string | null;
  kind: ColumnKind;
  type: string | null;
}

let versionCounter = 0;
const nextVersion = () => ++versionCounter;

/** Tables grouped by schema, filtered by the search text (table, schema or column names). */
function grouped(catalog: ServerSchema | null, search: string): { name: string; tables: CatalogTable[] }[] {
  const query = phraseQuery(search);
  const out: { name: string; tables: CatalogTable[] }[] = [];
  for (const table of catalog?.tables ?? []) {
    if (!query.matches(table.name, table.schema, ...table.columns.map((c) => c.name))) continue;
    const group = out.find((g) => g.name === table.schema);
    if (group) group.tables.push(table);
    else out.push({ name: table.schema, tables: [table] });
  }
  return out;
}

/** One browser per tab (ADR 0075): `windowId` is the tab's id, `host` the Data window it is in – the engine knows only
 *  windows (query tab it remembers, title). */
export function useDataBrowser(windowId: string, host: string = windowId) {
  return defineStore(`data-browser-${windowId}`, () => {
    const shared = useDataShared();
    const tools = useMcpTools(windowId);

    const serverId = ref<string | null>(null);
    const search = ref("");
    const catalog = ref<ServerSchema | null>(null);
    const catalogError = ref<DataError | null>(null);
    /** The login window of a denied database (ADR 0077): its source id. Kept here, not in the error – a table list
     *  arriving meanwhile replaces the error and would close the window while the user types. */
    const loginEdit = ref<string | null>(null);
    /** A short confirmation at the bottom ("Login saved"). */
    const notice = ref<string | null>(null);
    const collecting = ref(false);
    const expanded = ref<string[]>([]);
    const tableId = ref<string | null>(null);
    /** Schema chosen in the sidebar (no table): the panes show its overview */
    const schemaId = ref<string | null>(null);
    const pane = ref<DataPaneKind>("data");

    const filter = ref("");
    const appliedFilter = ref("");
    const limitText = ref(String(shared.settings.rowLimit));
    const offset = ref(0);
    const order = ref<SortKey[]>([]);
    const result = ref<TabularResult | null>(null);
    const error = ref<DataError | null>(null);
    const loading = ref(false);
    /** SQLite file read as a copy on this computer: cache state and download progress (null for other sources). */
    const sqliteCopy = ref<SqliteCache | null>(null);
    /** Reload / "Fetch fresh copy" dropped the copy: open the table again once the table list is read. */
    let reloadTableAfterCollect = false;
    const sql = ref("");
    const elapsedMs = ref<number | null>(null);
    const total = ref<string | null>(null);
    const hasNextPage = ref(false);
    const resultId = ref<string | null>(null);
    const resultVersion = ref(0);

    const structure = ref<TableStructure | null>(null);
    const structureError = ref<DataError | null>(null);
    const loadingStructure = ref(false);
    const structureSearch = ref("");
    const overview = ref<SchemaOverview | null>(null);
    const overviewError = ref<DataError | null>(null);
    const loadingOverview = ref(false);
    const overviewSearch = ref("");
    const functionHint = ref<FunctionHint | null>(null);

    const sortingOpen = ref(false);
    const columnsOpen = ref(false);
    const columnSearch = ref("");

    /** Server whose tunnel the user is asked to connect – only set by actions the user started */
    const connectPrompt = ref<string | null>(null);
    let pendingQuery = false;
    /** The user connected from the Data tab: read the table list again once the tunnel is up – the automatic update
     *  on connect skips a list younger than a day, and the user expects what is on the server now (user 2026-12-16). */
    let refreshOnConnect: string | null = null;

    const queryId = ref<string | null>(null);
    /** Set when a tab was opened for the user (MCP activity → "Open in Query", "Open in Query" of the Data pane): the
     *  Query pane puts the caret into the editor once it shows it – the pane is often mounted only now, so the
     *  editor's own focus on a tab switch never fired and the first keystroke went nowhere (user 2026-12-02).
     *  Never runs anything. */
    const focusEditor = ref(false);
    /** Same for the Data pane's filter field (MCP activity → "Open in Data" of a Redis key group – to refine the pattern). */
    const focusFilter = ref(false);
    const outcomes = reactive<Record<string, QueryOutcome>>({});
    const editorSelection = ref({ from: 0, to: 0 });

    const exportRequest = ref<ExportSheetRequest | null>(null);
    const valueView = ref<ValueViewRequest | null>(null);
    const message = ref<string | null>(null);

    let request = 0;
    let structureRequest = 0;
    let overviewRequest = 0;
    let catalogRequest = 0;
    const stops: (() => void)[] = [];

    // MARK: Derived

    const server = computed(() => shared.server(serverId.value));
    /** Remote MCP server whose tools are known but none is confirmed as query tool: data pages and the Query tab can
     *  only fail (each with its own error) – the panes show one message pointing to the Tools pane instead ("fetched"
     *  empty = tools not read yet, the query tool may still come). Structure uses the describe tool and stays. */
    const noQueryTool = computed(() => {
      const mcp = server.value?.mcp;
      return !!mcp && mcp.fetched !== "" && mcp.query === null;
    });
    const engine = computed(() => server.value?.engine ?? null);
    /** Redis has no Query pane (ADR 0054 addendum 2026-12-02, user: the key browser is enough): one command per line
     *  of an allowlist is what an expert types into redis-cli – the browser covers what the Data tab is for. */
    const hasQueryPane = computed(() => engine.value !== "redis");
    /** An MCP server whose tools are known and none of them lists tables: the sidebar shows only its tools and there is
     *  no Data / Structure pane (user 2026-12-22 – an error over an empty table list helped nobody). */
    const toolsOnly = computed(() => {
      const mcp = server.value?.mcp;
      return !!mcp && mcp.fetched !== "" && mcp.tables === null;
    });
    const panes = computed<DataPaneKind[]>(() => {
      const mcp = server.value?.mcp;
      if (toolsOnly.value) return mcp?.query ? ["query", "tools"] : ["tools"];
      const list: DataPaneKind[] = ["data", "structure"];
      if (hasQueryPane.value && !noQueryTool.value) list.push("query");
      if (server.value?.kind === "mcp") list.push("tools");
      return list;
    });
    const tunnelConnected = computed(() => server.value?.tunnel.state === "connected");
    const table = computed(() => (tableId.value ? (catalog.value?.tables.find((t) => t.qualifiedName === tableId.value) ?? null) : null));
    const schemas = computed(() => grouped(catalog.value, search.value));
    const limit = computed(() => {
      const value = parseInt(limitText.value.trim(), 10);
      return Math.min(Math.max(isNaN(value) ? shared.settings.defaultLimit : value, 1), shared.settings.maxLimit);
    });
    const allColumns = computed(() => (result.value?.columns.length ? result.value.columns : (table.value?.columns.map((c) => c.name) ?? [])));
    /** Declared types: live structure if loaded, else the catalog */
    const columnTypes = computed(() => {
      const types: Record<string, string> = {};
      for (const c of table.value?.columns ?? []) types[c.name] = c.type;
      for (const c of structure.value?.columns ?? []) types[c.name] = c.type;
      return types;
    });
    const tableHiddenKey = computed(() => (serverId.value && tableId.value ? tableKey(serverId.value, tableId.value) : null));
    const queries = computed(() => shared.list(serverId.value));
    const currentQuery = computed(() => queries.value.find((q) => q.id === queryId.value) ?? queries.value[0] ?? null);
    const currentOutcome = computed(() => (currentQuery.value ? (outcomes[currentQuery.value.id] ?? null) : null));
    const queryHiddenKey = computed(() => (serverId.value && currentQuery.value ? queryKey(serverId.value, currentQuery.value.id) : null));
    /** MySQL schemas / PostgreSQL databases (catalog "database.schema") a query can run in */
    const databases = computed(() => {
      const names: string[] = [];
      for (const t of catalog.value?.tables ?? []) {
        const name = engine.value === "postgresql" ? (t.schema.split(".")[0] ?? "") : t.schema;
        if (name && !names.includes(name)) names.push(name);
      }
      return names;
    });
    /** Database the table's statements connect to (TableRef.connectionDatabase) */
    const tableDatabase = computed(() => {
      if (!table.value) return null;
      return engine.value === "postgresql" ? (table.value.schema.split(".")[0] ?? null) : table.value.schema;
    });
    const isReset = computed(() => !appliedFilter.value && !filter.value && !order.value.length && offset.value === 0);

    /** The table shown before the tab's connection was changed. Nothing is loaded by itself then (user 2026-12-22);
     *  when this connection has it too, "Choose a table" offers it. */
    const previousTable = ref<CatalogTable | null>(null);
    const sameTable = computed(() => {
      const before = previousTable.value;
      if (!before || tableId.value) return null;
      const tables = catalog.value?.tables ?? [];
      const exact = tables.find((t) => t.qualifiedName === before.qualifiedName);
      const named = tables.filter((t) => t.name === before.name);
      return exact ?? (named.length === 1 ? (named[0] ?? null) : null);
    });

    // MARK: Lifecycle

    let ready: Promise<void> | null = null;
    /** `quiet`: a tab restored after a restart – it never asks to connect. */
    function start(initial: DataTabState, quiet = false): Promise<void> {
      ready ??= begin(initial, quiet);
      return ready;
    }

    async function begin(initial: DataTabState, quiet: boolean) {
      await shared.start();
      limitText.value = String(shared.settings.rowLimit);
      // The tunnel state comes from the shared server list – watched instead of the raw event, so the reaction
      // never depends on which event handler ran first (a Connect left "not connected" errors standing).
      stops.push(
        watch(
          () => [serverId.value, server.value?.tunnel.state] as const,
          ([id, state], [previousId, previousState]) => {
            if (id === previousId && state !== previousState) tunnelStatusChanged();
          },
        ),
        onDataEvent("data-catalog-changed", ({ serverId: id }) => {
          if (id === serverId.value) void loadCatalog(false);
        }),
        // MCP server: a table list tool became usable (login + review in the Tools pane) – read the tables now
        // instead of leaving the error of the attempt without it
        watch(
          () => [serverId.value, server.value?.mcp?.tables ?? null] as const,
          ([id, tool], [previousId, before]) => {
            if (id !== previousId || tool === before) return;
            if (tool && !catalog.value) void loadCatalog(true);
            else if (!tool) {
              // "Not a Table List", or the tool was reviewed again: its tables are gone with it
              catalog.value = null;
              if (tableId.value) selectTable(null);
            }
          },
        ),
        // tools fetched, reviewed or logged in elsewhere (another tab, AI Assistants → Sources)
        watch(
          () => [serverId.value, JSON.stringify(server.value?.mcp ?? null), server.value?.tunnel.state] as const,
          ([id, info], [previousId]) => {
            if (id === previousId && info !== "null") void tools.load(id);
          },
        ),
        // a pane can go away (MCP tools reviewed or fetched)
        watch(panes, () => fitPane()),
        // the source list changed (connections saved / imported, Connect ticks): pick a server when there was none,
        // leave one that is gone – the chosen one stays as long as it exists
        watch(
          () => shared.servers.map((s) => s.id).join("\n"),
          () => {
            const ids = shared.servers.map((s) => s.id);
            if (!serverId.value || !ids.includes(serverId.value)) void setServer(ids[0] ?? null);
          },
        ),
      );
      stops.push(
        // a SQLite copy: its state when the source changes, and progress while something reads (a big file takes a
        // while to fetch – the sidebar shows a bar instead of a spinner without end)
        watch(
          () => [serverId.value, engine.value, collecting.value || loading.value] as const,
          ([id, eng, busy]) => {
            if (sqlitePoll) window.clearInterval(sqlitePoll);
            sqlitePoll = 0;
            if (!id || eng !== "sqlite") {
              sqliteCopy.value = null;
              return;
            }
            void readSqliteCopy();
            if (busy) sqlitePoll = window.setInterval(() => void readSqliteCopy(), 400);
          },
          { immediate: true },
        ),
        watch(collecting, (now, before) => {
          if (before && !now && reloadTableAfterCollect) {
            reloadTableAfterCollect = false;
            if (tableId.value) loadTable();
          }
        }),
        () => {
          if (sqlitePoll) window.clearInterval(sqlitePoll);
        },
      );
      const choices = shared.servers;
      const wanted = initial.serverId && choices.some((s) => s.id === initial.serverId) ? initial.serverId : (choices[0]?.id ?? null);
      await setServer(wanted);
      if (wanted !== initial.serverId) return; // the rest belongs to another connection
      if (initial.query && queries.value.some((q) => q.id === initial.query)) selectQuery(initial.query);
      if (initial.tool && wanted) {
        tools.toolName = initial.tool;
        Object.assign(tools.fieldValues(initial.tool), initial.values);
      }
      // the picker's index names PostgreSQL tables without their database
      const table = initial.table;
      const known = table === null ? undefined : (catalog.value?.tables.find((t) => t.qualifiedName === table) ?? catalog.value?.tables.find((t) => t.qualifiedName.endsWith(`.${table}`)));
      if (known) {
        tableId.value = known.qualifiedName;
        unfold(known.schema);
        reset();
        filter.value = initial.filter ?? "";
        order.value = initial.order ?? [];
        void loadData(!quiet);
        void loadStructure(false);
      }
      setPane(initial.pane, !quiet);
      if (initial.openTable) showTable(initial.openTable.table, initial.openTable.filter);
      else rememberWindow();
    }

    /** What closing, duplicating or moving this tab keeps. */
    function snapshot(): DataTabState {
      const tool = tools.toolName;
      return {
        serverId: serverId.value,
        table: tableId.value,
        pane: pane.value,
        query: queryId.value,
        tool,
        values: tool ? { ...tools.fieldValues(tool) } : {},
        filter: appliedFilter.value,
        order: order.value.map((k) => ({ ...k })),
      };
    }

    function stop() {
      shared.flush();
      stops.splice(0).forEach((s) => s());
    }

    function rememberWindow() {
      if (shared.activeTab[host] !== windowId) return;
      void dataApi.setWindowState(host, { serverId: serverId.value, table: tableId.value, pane: pane.value }).catch(() => undefined);
    }

    async function setServer(id: string | null) {
      if (id === serverId.value && catalog.value) return;
      serverId.value = id;
      tableId.value = null;
      schemaId.value = null;
      reset();
      connectPrompt.value = null;
      pendingQuery = false;
      refreshOnConnect = null;
      catalog.value = null;
      catalogError.value = null;
      // the spinner belonged to the previous server – the new one reports its own state with its catalog
      collecting.value = false;
      for (const key of Object.keys(outcomes)) delete outcomes[key];
      fitPane();
      rememberWindow();
      if (!id) return;
      logState.value = null;
      logError.value = null;
      logAction.value = null;
      // a log (ADR 0062) has its own pane – no table list, no query tabs; the sidebar shows its fields and files
      if (server.value?.kind === "log") {
        void loadLogState();
        return;
      }
      await Promise.all([toolsOnly.value ? undefined : loadCatalog(true), loadQueries(), tools.load(server.value?.kind === "mcp" ? id : null)]);
    }

    /** The Tools pane exists only for remote MCP servers (ADR 0036), Query not for Redis. */
    function fitPane() {
      if (server.value && server.value.kind !== "log" && !panes.value.includes(pane.value)) pane.value = toolsOnly.value ? "tools" : "data";
    }

    function setPane(next: DataPaneKind, userAction = true) {
      if (server.value?.kind === "log" || !panes.value.includes(next)) return;
      pane.value = next;
      if (next === "structure" && tableId.value && !structure.value && !structureError.value) void loadStructure(userAction);
      // rows skipped while the MCP server had no query tool (confirmed in the Tools pane meanwhile)
      if (next === "data" && tableId.value && !result.value && !error.value && !loading.value) void loadData(userAction);
      rememberWindow();
    }

    function reset() {
      request++;
      structureRequest++;
      filter.value = "";
      appliedFilter.value = "";
      offset.value = 0;
      order.value = [];
      result.value = null;
      error.value = null;
      sql.value = "";
      elapsedMs.value = null;
      total.value = null;
      hasNextPage.value = false;
      resultId.value = null;
      structure.value = null;
      structureError.value = null;
      loading.value = false;
      loadingStructure.value = false;
      overviewRequest++;
      overview.value = null;
      overviewError.value = null;
      loadingOverview.value = false;
      resultVersion.value = nextVersion();
    }

    function selectTable(id: string | null) {
      if (id && pane.value === "tools") pane.value = "data";
      if (id === tableId.value && !schemaId.value) return;
      previousTable.value = null;
      const chosen = catalog.value?.tables.find((t) => t.qualifiedName === id);
      if (chosen) unfold(chosen.schema);
      tableId.value = id;
      schemaId.value = null;
      reset();
      rememberWindow();
      if (id) loadTable();
    }

    /** Sidebar click on a schema: its overview (tables with engine, rows, sizes, collations) instead of a table.
     *  A second click on the chosen schema folds it. */
    function selectSchema(name: string) {
      if (schemaId.value === name && !tableId.value) {
        toggleSchema(name);
        return;
      }
      if (!expanded.value.includes(name)) expanded.value = [...expanded.value, name];
      tableId.value = null;
      reset();
      schemaId.value = name;
      overviewSearch.value = "";
      rememberWindow();
      void loadOverview(true);
    }

    // MARK: Tunnel

    /** A tunnel error of an action the user started: ask to connect (once while the question is open). */
    function noteTunnel(problem: DataError | null, query = false) {
      if (!problem || problem.kind !== "tunnel") return;
      if (problem.tunnel === "connecting") {
        if (query) pendingQuery = true;
      } else if (problem.tunnel === "disconnected") {
        if (query) pendingQuery = true;
        if (!connectPrompt.value) connectPrompt.value = serverId.value;
      }
    }

    function confirmConnect() {
      const id = connectPrompt.value;
      connectPrompt.value = null;
      if (id && id === serverId.value) connect();
    }

    /** The server pull-down: choosing a source that is not connected asks to connect it right away (user 2026-12-16)
     *  – only for this click, never when a source is chosen for the user (start, removed source, MCP activity). */
    async function chooseServer(id: string) {
      const before = table.value ?? null;
      const wasTool = pane.value === "tools";
      await setServer(id);
      previousTable.value = before;
      // from a tool to a database: back to its tables, a query stays a query
      if (wasTool && !panes.value.includes("tools")) pane.value = "data";
      if (id === serverId.value) askToConnect();
    }

    /** Asks to connect the chosen source when it is not and can be. */
    function askToConnect() {
      const s = server.value;
      if (!s || s.kind === "log" || connectPrompt.value) return;
      const tunnel = s.tunnel;
      const possible = tunnel.state === "failed" || (tunnel.state === "disconnected" && (tunnel.blocker === null || (s.kind === "mcp" && !!s.mcp?.direct)));
      if (possible) connectPrompt.value = s.id;
    }

    function cancelConnect() {
      connectPrompt.value = null;
      pendingQuery = false;
    }

    function connect() {
      const id = serverId.value;
      if (!id) return;
      refreshOnConnect = id;
      void dataApi.connectTunnel(id).catch((e) => {
        refreshOnConnect = null;
        message.value = errorText(e);
      });
    }

    /** MCP server: ends the session (the dot turns grey; the next action asks to connect again). */
    function disconnect() {
      if (serverId.value) void dataApi.disconnect(serverId.value).catch((e) => (message.value = errorText(e)));
    }

    /** Tunnel state changed: reload what failed or waited for it (data, structure, overview, query), or forget the
     *  waiting query when the login failed. Connect = tunnel + database login, so everything shown is read again. */
    function tunnelStatusChanged() {
      const state = server.value?.tunnel.state;
      if (state === "connected") {
        const fresh = refreshOnConnect !== null && refreshOnConnect === serverId.value;
        refreshOnConnect = null;
        // a SQLite copy is not fetched again here – that is "Fetch fresh" (a big file takes a while)
        // an MCP server's tools were read by the connect – what they can do is part of the server list
        if (server.value?.kind === "mcp") void shared.loadServers();
        if (fresh && !toolsOnly.value) void collectCatalog(false);
        reloadMissing(!fresh);
      } else if (state === "failed" || state === "disconnected") {
        pendingQuery = false;
        refreshOnConnect = null;
      }
    }

    /** Reads again what failed or is missing (after connect, after an MCP login / unlock). `catalog`: false when a
     *  forced table list update runs already. */
    function reloadMissing(catalogToo = true) {
      if (!catalog.value && catalogToo && !toolsOnly.value) void loadCatalog(true);
      if (tableId.value) {
        if (!result.value || error.value) void loadData(false);
        if (!structure.value) void loadStructure(false);
      }
      if (schemaId.value && !overview.value) void loadOverview(false);
      if (pendingQuery) {
        pendingQuery = false;
        void runQuery();
      }
    }

    // MARK: Logs (ADR 0062) – the sidebar shows the fields and files of the log catalog and hands its actions to the
    // LogPane (user 2026-12-17, mockup `.ai/plan/mockups/data-sidebar.html` A)

    const logState = ref<LogDataState | null>(null);
    const logError = ref<string | null>(null);
    const logBusy = ref<"connect" | "refresh" | null>(null);
    /** A sidebar action the LogPane carries out: fill the form, Top Values runs at once. `seq` makes a repeat new. */
    const logAction = ref<LogAction | null>(null);
    let logActionSeq = 0;
    /** Fields shown as the columns of Rows, per log source, in the order chosen (none = every field) – this app run. */
    const logColumns = reactive<Record<string, string[]>>({});

    async function loadLogState() {
      const id = serverId.value;
      if (!id) return;
      try {
        const state = await api.logDataState(id);
        if (id === serverId.value) logState.value = state;
      } catch (e) {
        if (id === serverId.value) logError.value = errorText(e);
      }
    }

    /** Connect (the user's click): logs in, then reads the field list fresh – like the table list of a database. */
    async function logConnect() {
      const id = serverId.value;
      if (!id || logBusy.value) return;
      logBusy.value = "connect";
      logError.value = null;
      try {
        let state = await api.logDataOpen(id);
        if (id === serverId.value) logState.value = state;
        logBusy.value = "refresh";
        state = await api.logDataRefresh(id);
        if (id === serverId.value) logState.value = state;
      } catch (e) {
        if (id === serverId.value) logError.value = errorText(e);
      } finally {
        logBusy.value = null;
        void shared.loadServers();
      }
    }

    /** Reload: fields and files read again (logs in when the session is closed – the user clicked). */
    async function logRefresh() {
      const id = serverId.value;
      if (!id || logBusy.value) return;
      logBusy.value = "refresh";
      logError.value = null;
      try {
        const state = await api.logDataRefresh(id);
        if (id === serverId.value) logState.value = state;
      } catch (e) {
        if (id === serverId.value) logError.value = errorText(e);
      } finally {
        logBusy.value = null;
        void shared.loadServers();
      }
    }

    async function logDisconnect() {
      const id = serverId.value;
      if (!id) return;
      const state = await api.logDataClose(id).catch(() => null);
      if (state && id === serverId.value) logState.value = state;
      void shared.loadServers();
    }

    function logDo(kind: LogAction["kind"], field: string) {
      logAction.value = { kind, field, seq: ++logActionSeq };
    }

    /** Double-click on a field: shown as a column of Rows – or not any more. */
    function toggleLogColumn(field: string) {
      const id = serverId.value;
      if (!id) return;
      const list = logColumns[id] ?? [];
      logColumns[id] = list.includes(field) ? list.filter((f) => f !== field) : [...list, field];
    }

    function setLogColumns(fields: string[]) {
      if (serverId.value) logColumns[serverId.value] = fields;
    }

    // MARK: MCP login (ADR 0036) – right where the error is shown, not only in AI Assistants → Sources / Connections

    const mcpLoggingIn = ref(false);

    /** OAuth login in the browser (fetches the tools too), then reads again what failed. */
    async function mcpLogin() {
      const key = server.value?.mcp?.key;
      if (!key || mcpLoggingIn.value) return;
      mcpLoggingIn.value = true;
      try {
        await api.remoteMcpLogin(key);
        await shared.loadServers();
        reloadMissing();
      } catch (e) {
        message.value = errorText(e);
      } finally {
        mcpLoggingIn.value = false;
      }
    }

    // MARK: Database login (ADR 0077) – set up where the denied login is shown

    function editLogin(source: string) {
      loginEdit.value = source;
    }

    /** Another login or password was saved: reads again what the old one was denied, the query too. */
    function loginChanged() {
      const text = "Login saved – only on this computer. Reading again…";
      notice.value = text;
      window.setTimeout(() => {
        if (notice.value === text) notice.value = null;
      }, 5000);
      const query = currentOutcome.value?.error?.kind === "databaseLogin";
      catalogError.value = null;
      if (!catalog.value?.access) catalog.value = null;
      else void loadCatalog(false);
      reloadMissing();
      if (query) void runQuery();
    }

    // MARK: Catalog

    async function loadCatalog(collectIfMissing: boolean) {
      const id = serverId.value;
      if (!id) return;
      const mine = ++catalogRequest;
      try {
        const state = await dataApi.catalog(id, collectIfMissing);
        if (mine !== catalogRequest || id !== serverId.value) return;
        catalog.value = state.catalog;
        catalogError.value = state.error;
        collecting.value = state.collecting;
        // a table that is gone after an update: deselect it
        if (tableId.value && state.catalog && !state.catalog.tables.some((t) => t.qualifiedName === tableId.value)) selectTable(null);
        // a schema that is gone: back to "choose a table"
        if (schemaId.value && state.catalog && !state.catalog.tables.some((t) => t.schema === schemaId.value)) {
          schemaId.value = null;
          reset();
        }
      } catch (e) {
        if (mine === catalogRequest) {
          catalogError.value = { kind: "input", message: errorText(e) };
          // an error must not stay hidden behind "Reading tables…"
          collecting.value = false;
        }
      }
    }

    let sqlitePoll = 0;
    async function readSqliteCopy() {
      const id = serverId.value;
      if (!id) return;
      try {
        const copy = await dataApi.sqliteCache(id);
        if (id === serverId.value) sqliteCopy.value = copy;
      } catch {
        if (id === serverId.value) sqliteCopy.value = null;
      }
    }

    /** Reload: the table list again – for a SQLite copy always from a freshly fetched file (user 2026-12-03), unless
     *  `freshCopy` is false (after a connect). */
    async function collectCatalog(freshCopy = true) {
      const id = serverId.value;
      if (!id || collecting.value) return;
      catalogError.value = null;
      collecting.value = true;
      try {
        if (sqliteCopy.value && freshCopy) {
          await dataApi.sqliteRefresh(id);
          error.value = null;
          reloadTableAfterCollect = true;
        }
        await dataApi.reloadCatalog(id);
      } catch (e) {
        collecting.value = false;
        catalogError.value = { kind: "input", message: errorText(e) };
      }
    }

    /** The chosen table is visible in the tree – also when a tab opened it. */
    function unfold(name: string) {
      if (!expanded.value.includes(name)) expanded.value = [...expanded.value, name];
    }

    function toggleSchema(name: string) {
      expanded.value = expanded.value.includes(name) ? expanded.value.filter((n) => n !== name) : [...expanded.value, name];
    }

    // MARK: Data grid

    function loadTable() {
      void loadData(true);
      void loadStructure(false); // also for the Data pane: index markers in the column headers
    }

    async function loadData(userAction = true) {
      const id = serverId.value;
      const t = tableId.value;
      if (!id || !t || noQueryTool.value) return;
      const mine = ++request;
      appliedFilter.value = filter.value;
      loading.value = true;
      try {
        const page = await dataApi.tablePage({ windowId: host, serverId: id, table: t, filter: filter.value, order: order.value, limit: limit.value, offset: offset.value });
        if (mine !== request) return;
        sql.value = page.sql;
        elapsedMs.value = page.elapsedMs;
        error.value = page.error;
        if (page.error?.kind === "tunnel" || page.error?.kind === "refused") {
          if (page.error.kind === "refused") result.value = null;
        } else {
          result.value = page.result;
        }
        if (page.result) {
          hasNextPage.value = page.hasNextPage;
          resultId.value = page.resultId;
          if (appliedFilter.value.trim() && tableHiddenKey.value) void shared.loadFilters(tableHiddenKey.value);
        }
        if (userAction) noteTunnel(page.error);
        resultVersion.value = nextVersion();
      } catch (e) {
        if (mine === request) error.value = { kind: "input", message: errorText(e) };
      } finally {
        if (mine === request) loading.value = false;
      }
    }

    function applyFilter() {
      offset.value = 0;
      total.value = null;
      void loadData();
    }

    function clearFilter() {
      filter.value = "";
      applyFilter();
    }

    /** Header click (additive = ⇧-click): TableQuery.toggled */
    function sort(column: string, additive: boolean) {
      const current = order.value;
      let next: SortKey[];
      if (additive) {
        next = current.map((k) => ({ ...k }));
        const index = next.findIndex((k) => k.column === column);
        const key = next[index];
        if (!key) next.push({ column, descending: false });
        else if (key.descending) next.splice(index, 1);
        else key.descending = true;
      } else if (current.length === 1 && current[0]?.column === column) {
        next = current[0].descending ? [] : [{ column, descending: true }];
      } else next = [{ column, descending: false }];
      setOrder(next);
    }

    function setOrder(next: SortKey[]) {
      order.value = next;
      offset.value = 0;
      void loadData();
    }

    function firstPage() {
      offset.value = 0;
      void loadData();
    }
    function nextPage() {
      offset.value += limit.value;
      void loadData();
    }
    function previousPage() {
      offset.value = Math.max(0, offset.value - limit.value);
      void loadData();
    }

    /** Filter, sort and paging back to the plain table. */
    function resetView() {
      filter.value = "";
      order.value = [];
      offset.value = 0;
      total.value = null;
      void loadData();
    }

    async function applyLimit() {
      const value = await shared.setRowLimit(limit.value);
      limitText.value = String(value);
      offset.value = 0;
      void loadData();
    }

    /** Limit field of the Query tab: remembered, nothing reloaded. */
    async function storeLimit() {
      limitText.value = String(await shared.setRowLimit(limit.value));
    }

    /** Context menu "Filter: col = value" – the engine quotes the values and appends the condition. */
    async function addFilter(column: string, values: (string | null)[]) {
      const id = serverId.value;
      const t = tableId.value;
      if (!id || !t) return;
      try {
        const answer = await dataApi.addFilter({ serverId: id, table: t, filter: filter.value, column, values, resultId: resultId.value });
        if ("error" in answer) {
          error.value = { kind: "input", message: answer.error };
          return;
        }
        filter.value = answer.filter;
        applyFilter();
      } catch (e) {
        error.value = { kind: "input", message: errorText(e) };
      }
    }

    /** COUNT(*) with the applied filter – only on request (can be slow). */
    async function countRows() {
      const id = serverId.value;
      const t = tableId.value;
      if (!id || !t || !tunnelConnected.value) return;
      const mine = request;
      total.value = "counting…";
      try {
        const answer = await dataApi.count(id, t, appliedFilter.value);
        if (mine === request) total.value = answer.text;
      } catch {
        if (mine === request) total.value = "count failed";
      }
    }

    // MARK: Structure

    async function loadStructure(userAction: boolean) {
      const id = serverId.value;
      const t = tableId.value;
      if (!id || !t) return;
      const mine = ++structureRequest;
      loadingStructure.value = true;
      structureError.value = null;
      try {
        const answer = await dataApi.structure(id, t);
        if (mine !== structureRequest) return;
        structure.value = answer.structure;
        structureError.value = answer.error;
        if (userAction) noteTunnel(answer.error);
      } catch (e) {
        if (mine === structureRequest) structureError.value = { kind: "input", message: errorText(e) };
      } finally {
        if (mine === structureRequest) loadingStructure.value = false;
      }
    }

    // MARK: Schema overview

    async function loadOverview(userAction: boolean) {
      const id = serverId.value;
      const name = schemaId.value;
      if (!id || !name) return;
      const mine = ++overviewRequest;
      loadingOverview.value = true;
      overviewError.value = null;
      try {
        const answer = await dataApi.schemaOverview(id, name);
        if (mine !== overviewRequest) return;
        overview.value = answer.overview;
        overviewError.value = answer.error;
        if (userAction) noteTunnel(answer.error);
      } catch (e) {
        if (mine === overviewRequest) overviewError.value = { kind: "input", message: errorText(e) };
      } finally {
        if (mine === overviewRequest) loadingOverview.value = false;
      }
    }

    // MARK: Query tabs

    async function loadQueries() {
      const id = serverId.value;
      if (!id) {
        queryId.value = null;
        return;
      }
      try {
        const selected = await shared.loadQueries(host, id);
        if (id === serverId.value) queryId.value = selected;
      } catch (e) {
        message.value = errorText(e);
      }
    }

    function selectQuery(id: string) {
      queryId.value = id;
      if (serverId.value) void dataApi.selectQuery(host, serverId.value, id).catch(() => undefined);
    }

    function updateSql(id: string, text: string) {
      if (serverId.value) shared.setSql(serverId.value, id, text);
    }

    /** `temporary`: not saved – gone when the app quits ("Keep" saves it). */
    async function newQuery(sqlText = "", database?: string | null, temporary = false) {
      const id = serverId.value;
      if (!id) return;
      const query = await dataApi.createQuery({
        windowId: host,
        serverId: id,
        sql: sqlText,
        database: database !== undefined ? database : (currentQuery.value?.database ?? tableDatabase.value),
        temporary,
      });
      shared.insert(id, query);
      queryId.value = query.id;
    }

    async function duplicateQuery(queryIdToCopy: string) {
      const id = serverId.value;
      if (!id) return;
      shared.flush();
      const copy = await dataApi.duplicateQuery(host, id, queryIdToCopy);
      shared.insert(id, copy, queryIdToCopy);
      queryId.value = copy.id;
    }

    async function closeQuery(queryIdToClose: string) {
      const id = serverId.value;
      if (!id) return;
      const index = queries.value.findIndex((q) => q.id === queryIdToClose);
      const rest = await shared.close(id, queryIdToClose);
      delete outcomes[queryIdToClose];
      if (queryId.value === queryIdToClose || !rest.some((q) => q.id === queryId.value)) {
        const next = rest[Math.min(Math.max(index, 0), rest.length - 1)];
        if (next) selectQuery(next.id);
      }
    }

    async function renameQuery(id: string, name: string) {
      if (serverId.value) await shared.rename(serverId.value, id, name);
    }

    async function setQueryDatabase(id: string, database: string | null) {
      if (serverId.value) await shared.setDatabase(serverId.value, id, database);
    }

    /** "Format": the selection (or the whole tab) laid out readably by the engine; refused text stays as it is. */
    async function formatQuery() {
      const query = currentQuery.value;
      if (!serverId.value || !query) return;
      const text = query.sql;
      const from = Math.min(editorSelection.value.from, editorSelection.value.to);
      const to = Math.max(editorSelection.value.from, editorSelection.value.to);
      const selected = from < to && to <= text.length;
      try {
        const formatted = await dataApi.formatSql(engine.value ?? "mysql", selected ? text.slice(from, to) : text);
        // typed meanwhile: keep the user's text
        if (query.sql !== text) return;
        updateSql(query.id, selected ? text.slice(0, from) + formatted + text.slice(to) : formatted);
      } catch (e) {
        message.value = errorText(e);
      }
    }

    /** "Keep": a temporary tab is saved from now on (false: "Make Temporary"). */
    async function setQueryTemporary(id: string, temporary: boolean) {
      if (!serverId.value) return;
      try {
        await shared.setTemporary(serverId.value, id, temporary);
      } catch (e) {
        message.value = errorText(e);
      }
    }

    /** MCP activity → "Open in Query" (`stores/dataTabs.ts` finds or opens the tab): the new temporary query tab. */
    function showQuery(query: SavedQuery) {
      const id = serverId.value;
      if (!id) return;
      shared.insert(id, query);
      queryId.value = query.id;
      setPane("query");
      focusEditor.value = true;
    }

    /** MCP activity → "Open in Data" (main window or a new Data window): a Redis key group with the pattern the AI
     *  assistant used in the filter field, read right away – a key browser page is the same read as a click on the
     *  group (ADR 0054 addendum, user 2026-12-03). A pattern that is no group of the catalog opens the group of its
     *  prefix (the part before the first ":"); with no such group nothing is read and the filter field keeps the
     *  pattern. */
    function showTable(table: string, pattern: string) {
      const tables = catalog.value?.tables ?? [];
      let id = tables.some((t) => t.qualifiedName === table) ? table : null;
      if (!id) {
        const dot = table.indexOf(".");
        const database = dot > 0 ? table.slice(0, dot) : "";
        const colon = pattern.indexOf(":");
        const group = `${database}.${colon >= 0 ? pattern.slice(0, colon + 1) : ""}*`;
        id = tables.some((t) => t.qualifiedName === group) ? group : null;
      }
      tableId.value = id;
      schemaId.value = null;
      reset();
      const groupPattern = id ? id.slice(id.indexOf(".") + 1) : "";
      filter.value = pattern === groupPattern ? "" : pattern;
      pane.value = "data";
      rememberWindow();
      if (!id) return;
      loadTable();
      focusFilter.value = true;
    }

    /** "Open in Query": shown data (visible columns, filter, sort, limit, page) – or selected rows by primary key. */
    async function openDataInQuery(rowIndexes?: number[]) {
      const id = serverId.value;
      const t = tableId.value;
      if (!id || !t) return;
      try {
        const query = await dataApi.openInQuery(
          result.value
            ? { windowId: host, serverId: id, table: t, filter: appliedFilter.value, order: order.value, limit: limit.value, offset: offset.value, resultId: resultId.value, rowIndexes }
            : { windowId: host, serverId: id, table: t, limit: limit.value },
        );
        shared.insert(id, query);
        queryId.value = query.id;
        setPane("query");
        focusEditor.value = true;
      } catch (e) {
        message.value = errorText(e);
      }
    }

    /** The reactive outcome of a tab – `??=` alone would hand back the plain object (changes not tracked) */
    function outcome(id: string): QueryOutcome {
      const existing = outcomes[id];
      if (existing) return existing;
      outcomes[id] = {
        plan: null,
        result: null,
        original: null,
        error: null,
        loading: false,
        elapsedMs: null,
        more: false,
        sql: "",
        variables: [],
        resultId: null,
        version: nextVersion(),
        request: 0,
        sortColumn: null,
        descending: false,
        rowOrder: null,
        ran: null,
      };
      return outcomes[id] as QueryOutcome;
    }

    /** Runs the selection, or the statement under the cursor (engine: variables → SELECT-only check → server). */
    async function runQuery(explain = false) {
      const id = serverId.value;
      const query = currentQuery.value;
      if (!id || !query) return;
      const state = outcome(query.id);
      const mine = ++state.request;
      state.loading = true;
      const selection = editorSelection.value;
      const text = query.sql;
      try {
        const args = {
          windowId: host,
          serverId: id,
          queryId: query.id,
          sql: query.sql,
          selectionFrom: selection.from,
          selectionTo: selection.to,
          database: query.database,
        };
        const run = await (explain ? dataApi.explainQuery(args) : dataApi.runQuery({ ...args, limit: limit.value }));
        if (mine !== state.request) return;
        state.ran = run.ranges.length ? { ranges: run.ranges, failed: run.error !== null, text } : null;
        state.sql = run.sql;
        state.variables = run.variables;
        state.elapsedMs = run.elapsedMs;
        state.error = run.error;
        if (run.error) {
          if (run.error.kind !== "tunnel") {
            state.result = null;
            state.original = null;
            state.plan = null;
          }
          noteTunnel(run.error, true);
          // a table the list still names is gone: the engine reads the list again – show the spinner meanwhile
          if (run.error.kind === "server" && id === serverId.value) void loadCatalog(false);
        } else {
          state.plan = run.plan;
          state.result = run.result;
          state.original = run.result;
          state.more = run.more;
          state.resultId = run.resultId;
        }
        state.sortColumn = null;
        state.descending = false;
        state.rowOrder = null;
        state.version = nextVersion();
      } catch (e) {
        if (mine === state.request) {
          state.error = { kind: "input", message: errorText(e) };
          state.ran = null;
        }
      } finally {
        if (mine === state.request) state.loading = false;
      }
    }

    /** "Explain": the plan of the statement a run would take – it does not run and is no history entry (ADR 0080). */
    const explainQuery = () => runQuery(true);

    /** History (ADR 0079): the text goes into the shown tab when that is empty, else into a new temporary tab. */
    async function useHistory(sqlText: string, database?: string | null) {
      const id = serverId.value;
      const query = currentQuery.value;
      try {
        if (id && query && !query.sql.trim()) {
          updateSql(query.id, sqlText);
          await setQueryDatabase(query.id, database ?? null);
        } else await newQuery(sqlText, database ?? null, true);
        focusEditor.value = true;
      } catch (e) {
        message.value = errorText(e);
      }
    }

    /** Header click in a query result: sorts the shown rows locally (third click: original order). */
    function sortQueryResult(column: string) {
      const query = currentQuery.value;
      const state = query ? outcomes[query.id] : undefined;
      const original = state?.original;
      if (!state || !original) return;
      const index = original.columns.indexOf(column);
      if (index < 0) return;
      if (state.sortColumn === column && state.descending) {
        state.sortColumn = null;
        state.descending = false;
        state.rowOrder = null;
        state.result = original;
      } else {
        const descending = state.sortColumn === column;
        state.sortColumn = column;
        state.descending = descending;
        const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
        // sorted as indexes: the export sends them (the engine keeps the server's order)
        const order = original.rows.map((_r, i) => i).sort((i, j) => {
          const x = original.rows[i]?.[index] ?? null;
          const y = original.rows[j]?.[index] ?? null;
          let c: number;
          if (x === null || y === null) c = x === y ? 0 : x === null ? -1 : 1;
          else {
            const nx = Number(x);
            const ny = Number(y);
            c = x.trim() !== "" && y.trim() !== "" && !isNaN(nx) && !isNaN(ny) ? nx - ny : collator.compare(x, y);
          }
          return descending ? -c : c;
        });
        state.rowOrder = order;
        state.result = { ...original, rows: order.map((i) => original.rows[i] ?? []) };
      }
    }

    // MARK: Hidden columns, completion, export, value viewer

    function hidden(key: string | null): string[] {
      return shared.hiddenOf(key);
    }

    function setHidden(key: string | null, names: string[]) {
      void shared.setHidden(key, names);
    }

    function completer(database: () => string | null, context: () => string | null) {
      return async (text: string, cursor: number, manual: boolean): Promise<Suggestions | null> => {
        const id = serverId.value;
        if (!id) return null;
        try {
          return await dataApi.completions({ serverId: id, text, cursor, manual, database: database(), contextTable: context() });
        } catch {
          return null;
        }
      };
    }

    function exportTable(selected: number[] | null = null) {
      const shown = result.value;
      if (!shown || !resultId.value || !table.value) return;
      const hiddenNames = hidden(tableHiddenKey.value);
      exportRequest.value = {
        source: "table",
        name: table.value.name,
        result: shown,
        resultId: resultId.value,
        visible: shown.columns.map((_c, i) => i).filter((i) => !hiddenNames.includes(shown.columns[i] ?? "")),
        selected,
        canFetchAll: offset.value > 0 || hasNextPage.value,
      };
    }

    function exportQuery(selected: number[] | null = null) {
      const query = currentQuery.value;
      const state = currentOutcome.value;
      const shown = state?.result;
      if (!query || !state || !shown || !state.resultId) return;
      const hiddenNames = state.plan ? [] : hidden(queryHiddenKey.value);
      exportRequest.value = {
        source: "query",
        name: query.name,
        result: shown,
        resultId: state.resultId,
        visible: shown.columns.map((_c, i) => i).filter((i) => !hiddenNames.includes(shown.columns[i] ?? "")),
        selected,
        canFetchAll: state.more && !state.plan,
        rowOrder: state.rowOrder,
        sort:
          state.sortColumn !== null && state.original
            ? { column: state.original.columns.indexOf(state.sortColumn), descending: state.descending }
            : null,
      };
    }

    function showValue(request: ValueViewRequest) {
      valueView.value = request;
    }

    /** Sidebar click on a tool of the MCP server: its form – it runs only with Run. */
    function selectTool(name: string) {
      tools.toolName = name;
      setPane("tools");
    }

    return {
      windowId,
      host,
      serverId,
      search,
      catalog,
      catalogError,
      loginEdit,
      notice,
      editLogin,
      loginChanged,
      collecting,
      expanded,
      tableId,
      schemaId,
      pane,
      filter,
      appliedFilter,
      limitText,
      offset,
      order,
      result,
      error,
      loading,
      sql,
      elapsedMs,
      total,
      hasNextPage,
      resultId,
      resultVersion,
      structure,
      structureError,
      loadingStructure,
      structureSearch,
      overview,
      overviewError,
      loadingOverview,
      overviewSearch,
      functionHint,
      sortingOpen,
      columnsOpen,
      columnSearch,
      connectPrompt,
      queryId,
      outcomes,
      editorSelection,
      exportRequest,
      logState,
      logError,
      logBusy,
      logAction,
      logColumns,
      loadLogState,
      logConnect,
      logRefresh,
      logDisconnect,
      logDo,
      toggleLogColumn,
      setLogColumns,
      valueView,
      message,
      server,
      noQueryTool,
      engine,
      tunnelConnected,
      mcpLoggingIn,
      mcpLogin,
      reloadMissing,
      table,
      schemas,
      limit,
      allColumns,
      columnTypes,
      tableHiddenKey,
      queries,
      currentQuery,
      currentOutcome,
      queryHiddenKey,
      databases,
      tableDatabase,
      isReset,
      toolsOnly,
      panes,
      sameTable,
      previousTable,
      snapshot,
      rememberWindow,
      showQuery,
      showTable,
      start,
      stop,
      setServer,
      chooseServer,
      askToConnect,
      setPane,
      selectTable,
      selectSchema,
      loadOverview,
      confirmConnect,
      cancelConnect,
      connect,
      disconnect,
      loadCatalog,
      collectCatalog,
      sqliteCopy,
      toggleSchema,
      loadData,
      applyFilter,
      clearFilter,
      sort,
      setOrder,
      firstPage,
      nextPage,
      previousPage,
      resetView,
      applyLimit,
      storeLimit,
      addFilter,
      countRows,
      loadStructure,
      selectQuery,
      updateSql,
      newQuery,
      duplicateQuery,
      closeQuery,
      renameQuery,
      setQueryDatabase,
      setQueryTemporary,
      formatQuery,
      openDataInQuery,
      focusEditor,
      focusFilter,
      hasQueryPane,
      runQuery,
      explainQuery,
      useHistory,
      sortQueryResult,
      hidden,
      setHidden,
      completer,
      exportTable,
      exportQuery,
      showValue,
      selectTool,
    };
  })();
}

export type DataBrowser = ReturnType<typeof useDataBrowser>;
