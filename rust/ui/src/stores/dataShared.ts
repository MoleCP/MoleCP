// State shared by every Data browser of this web view (DataStore port): Data servers with tunnel status, query tabs
// per server, hidden columns, filter history, settings. The engine persists it and announces changes from other
// windows with `data-store-changed` – this store only caches.
import { defineStore } from "pinia";
import { reactive, ref, shallowRef } from "vue";
import { dataApi, errorText, mcpApi, onDataEvent, type DataServer, type DataSettings, type DataTabState, type IndexedTable, type SavedQuery, type TunnelStatus } from "../lib/api-data";

export const useDataShared = defineStore("data-shared", () => {
  const servers = ref<DataServer[]>([]);
  const serversLoaded = ref(false);
  const serversError = ref<string | null>(null);
  const settings = ref<DataSettings>({ rowLimit: 100, defaultLimit: 100, maxLimit: 100_000, exportMaxRows: 1_000_000 });
  const queries = reactive<Record<string, SavedQuery[]>>({});
  const hidden = reactive<Record<string, string[]>>({});
  const filters = reactive<Record<string, string[]>>({});
  /** A tab the main window's Data tab is asked to show (MCP activity → "Open in Query", event data-open-query) –
   *  set by MainView, taken by the main browser once it runs */
  const openRequest = ref<{ serverId: string; query: SavedQuery } | null>(null);
  /** A Redis key group the main window's Data tab is asked to show (MCP activity → "Open in Data", event
   *  data-open-table) – set by MainView, taken by the main browser once it runs */
  const openTableRequest = ref<{ serverId: string; table: string; filter: string } | null>(null);
  /** A tab the main window's Data page is asked to open (command palette) – taken by its tabs once they run */
  const openTabRequest = ref<DataTabState | null>(null);
  /** Tables of the data catalogs on this computer (picker of the Data page, command palette) – thousands: shallow */
  const tableIndex = shallowRef<IndexedTable[]>([]);
  const tableIndexLoaded = ref(false);
  /** The active tab per Data window (ADR 0075) – only that tab reports its state to the engine (window title) */
  const activeTab = reactive<Record<string, string>>({});
  /** Query tabs whose SQL is typed right now (not yet saved) – a reload keeps the local text */
  const editing = new Set<string>();
  const saveTimers = new Map<string, number>();
  let started = false;

  async function start() {
    if (started) return;
    started = true;
    onDataEvent("data-tunnel-status", ({ serverId, tunnel }) => setTunnel(serverId, tunnel));
    onDataEvent("data-servers-changed", () => void loadServers());
    onDataEvent("data-store-changed", ({ what, serverId }) => {
      if (what === "queries" && queries[serverId]) void reloadQueries(serverId);
      if (what === "hidden") for (const key of Object.keys(hidden)) if (key.startsWith(serverId + "|")) void loadHidden(key);
      if (what === "filters") for (const key of Object.keys(filters)) if (key.startsWith(serverId + "|")) void loadFilters(key);
    });
    await Promise.all([loadServers(), loadSettings()]);
  }

  async function loadServers() {
    try {
      servers.value = await dataApi.servers();
      serversError.value = null;
    } catch (error) {
      serversError.value = errorText(error);
    } finally {
      serversLoaded.value = true;
    }
  }

  async function loadSettings() {
    try {
      settings.value = await dataApi.settings();
    } catch {
      /* defaults */
    }
  }

  /** Every database has its own module tunnel (ADR 0033): the event names the database source id. An unknown id
   *  (server list changed) reloads the list. */
  function setTunnel(id: string, tunnel: TunnelStatus) {
    const entry = servers.value.find((s) => s.id === id);
    if (entry) entry.tunnel = tunnel;
    else void loadServers();
  }

  function server(id: string | null): DataServer | undefined {
    return id ? servers.value.find((s) => s.id === id) : undefined;
  }

  async function setRowLimit(limit: number): Promise<number> {
    try {
      const value = await dataApi.setRowLimit(limit);
      settings.value = { ...settings.value, rowLimit: value };
      return value;
    } catch {
      return limit;
    }
  }

  /** What a search over tables and saved queries needs: the table index and the query tabs of connections no tab has
   *  shown yet. Reads files of this computer only – never a server, a login or the secret store. */
  async function loadSearch(windowId: string) {
    const index = mcpApi
      .catalogIndex()
      .then((list) => {
        tableIndex.value = list;
        tableIndexLoaded.value = true;
      })
      .catch(() => undefined);
    const missing = servers.value.filter((s) => s.kind !== "log" && !queries[s.id]);
    await Promise.all([index, ...missing.map((s) => loadQueries(windowId, s.id).catch(() => undefined))]);
  }

  // MARK: Query tabs

  async function loadQueries(windowId: string, serverId: string): Promise<string | null> {
    const tabs = await dataApi.queries(windowId, serverId);
    merge(serverId, tabs.queries);
    return tabs.selectedId;
  }

  async function reloadQueries(serverId: string) {
    try {
      merge(serverId, (await dataApi.queries("shared", serverId)).queries);
    } catch {
      /* keep the cache */
    }
  }

  function merge(serverId: string, list: SavedQuery[]) {
    const local = queries[serverId] ?? [];
    queries[serverId] = list.map((q) => {
      const mine = local.find((l) => l.id === q.id);
      return mine && editing.has(q.id) ? { ...q, sql: mine.sql } : q;
    });
  }

  function list(serverId: string | null): SavedQuery[] {
    return serverId ? (queries[serverId] ?? []) : [];
  }

  /** Editor text: kept locally at once, saved after typing stops (600 ms, like DataStore). */
  function setSql(serverId: string, id: string, sql: string) {
    const query = queries[serverId]?.find((q) => q.id === id);
    if (!query || query.sql === sql) return;
    query.sql = sql;
    editing.add(id);
    window.clearTimeout(saveTimers.get(id));
    saveTimers.set(
      id,
      window.setTimeout(() => {
        saveTimers.delete(id);
        void dataApi.updateQuery({ serverId, id, sql }).finally(() => editing.delete(id));
      }, 600),
    );
  }

  /** Pending editor changes now (window closes, query runs). */
  function flush() {
    for (const [id, timer] of saveTimers) {
      window.clearTimeout(timer);
      for (const [serverId, tabs] of Object.entries(queries)) {
        const query = tabs.find((q) => q.id === id);
        if (query) void dataApi.updateQuery({ serverId, id, sql: query.sql }).finally(() => editing.delete(id));
      }
    }
    saveTimers.clear();
  }

  async function rename(serverId: string, id: string, name: string) {
    const query = queries[serverId]?.find((q) => q.id === id);
    const trimmed = name.trim().slice(0, 60);
    if (!query || !trimmed) return;
    query.name = trimmed;
    await dataApi.updateQuery({ serverId, id, name: trimmed });
  }

  async function setDatabase(serverId: string, id: string, database: string | null) {
    const query = queries[serverId]?.find((q) => q.id === id);
    if (!query) return;
    query.database = database;
    await dataApi.updateQuery({ serverId, id, database });
  }

  /** "Keep" (false): a temporary tab becomes a saved one; true: not saved any more (gone at quit). */
  async function setTemporary(serverId: string, id: string, temporary: boolean) {
    const query = queries[serverId]?.find((q) => q.id === id);
    if (!query || query.temporary === temporary) return;
    query.temporary = temporary;
    await dataApi.updateQuery({ serverId, id, temporary });
  }

  function insert(serverId: string, query: SavedQuery, after?: string) {
    const tabs = queries[serverId] ?? (queries[serverId] = []);
    if (tabs.some((q) => q.id === query.id)) return;
    const index = after ? tabs.findIndex((q) => q.id === after) : -1;
    tabs.splice(index >= 0 ? index + 1 : tabs.length, 0, query);
  }

  async function close(serverId: string, id: string): Promise<SavedQuery[]> {
    window.clearTimeout(saveTimers.get(id));
    saveTimers.delete(id);
    const rest = await dataApi.closeQuery(serverId, id);
    queries[serverId] = rest;
    delete hidden[`${serverId}|query:${id}`];
    return rest;
  }

  // MARK: Hidden columns and filter history

  async function loadHidden(key: string) {
    try {
      hidden[key] = await dataApi.hiddenColumns(key);
    } catch {
      hidden[key] = hidden[key] ?? [];
    }
  }

  function hiddenOf(key: string | null): string[] {
    if (!key) return [];
    if (!(key in hidden)) {
      hidden[key] = [];
      void loadHidden(key);
    }
    return hidden[key] ?? [];
  }

  async function setHidden(key: string | null, names: string[]) {
    if (!key) return;
    hidden[key] = [...names].sort();
    await dataApi.setHiddenColumns(key, hidden[key] ?? []);
  }

  async function loadFilters(key: string) {
    try {
      filters[key] = await dataApi.filterHistory(key);
    } catch {
      filters[key] = filters[key] ?? [];
    }
  }

  function filtersOf(key: string | null): string[] {
    if (!key) return [];
    if (!(key in filters)) {
      filters[key] = [];
      void loadFilters(key);
    }
    return filters[key] ?? [];
  }

  async function clearFilters(key: string | null) {
    if (!key) return;
    filters[key] = [];
    await dataApi.clearFilterHistory(key);
  }

  return {
    servers,
    serversLoaded,
    serversError,
    settings,
    queries,
    openRequest,
    openTableRequest,
    openTabRequest,
    tableIndex,
    tableIndexLoaded,
    loadSearch,
    activeTab,
    start,
    loadServers,
    server,
    setRowLimit,
    loadQueries,
    reloadQueries,
    list,
    setSql,
    flush,
    rename,
    setDatabase,
    setTemporary,
    insert,
    close,
    hiddenOf,
    setHidden,
    loadFilters,
    filtersOf,
    clearFilters,
  };
});
