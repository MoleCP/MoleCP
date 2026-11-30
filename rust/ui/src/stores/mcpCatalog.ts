// Data tab → Data Catalog (CatalogBrowser port) and the database logins (picker + sheet); the error toast and the
// Remote Servers focus of Settings → MCP. Which section shows is UI state (`dataSection` / `mcpSection`, ADR 0045).
import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { dataApi, errorText, mcpApi, onDataEvent, type CatalogServer, type DatabaseLogin, type DatabaseLogins, type Engine, type ServerSchema } from "../lib/api-data";

export interface LoginDraft {
  original: DatabaseLogin | null;
  /** Server that gets a new login */
  server: string | null;
  engine: Engine;
  name: string;
  user: string;
  database: string;
  password: string;
}

export const useMcpCatalog = defineStore("mcp-catalog", () => {
  /** Remote Servers: the server to scroll to (opened from Settings → Connections) */
  const remoteFocus = ref<string | null>(null);
  const servers = ref<CatalogServer[]>([]);
  const serverId = ref<string | null>(null);
  const schema = ref<ServerSchema | null>(null);
  const loading = ref(false);
  const filter = ref("");
  const selectedTable = ref<string | null>(null);
  const logins = ref<DatabaseLogins>({ logins: [], assignments: {} });
  const loginDraft = ref<LoginDraft | null>(null);
  const error = ref<string | null>(null);
  let started = false;
  let request = 0;

  const server = computed(() => servers.value.find((s) => s.id === serverId.value) ?? null);
  /** Tables whose name or comment contains all words of the filter */
  const rows = computed(() => {
    const tables = schema.value?.tables ?? [];
    const words = filter.value.toLowerCase().split(" ").filter(Boolean);
    if (!words.length) return tables;
    return tables.filter((t) => words.every((w) => `${t.qualifiedName} ${t.note ?? ""}`.toLowerCase().includes(w)));
  });
  const table = computed(() => schema.value?.tables.find((t) => t.qualifiedName === selectedTable.value) ?? null);

  async function start() {
    if (!started) {
      started = true;
      onDataEvent("catalog-overview-changed", () => void loadServers());
      onDataEvent("data-catalog-changed", ({ serverId: id }) => {
        void loadServers();
        if (id === serverId.value) void reload();
      });
      onDataEvent("data-tunnel-status", () => void loadServers());
      onDataEvent("db-logins-changed", () => void loadLogins());
    }
    await Promise.all([loadServers(), loadLogins()]);
    if (!serverId.value || !servers.value.some((s) => s.id === serverId.value)) await select(servers.value[0]?.id ?? null);
    else await reload();
  }

  async function loadServers() {
    try {
      servers.value = await mcpApi.catalogServers();
    } catch (e) {
      error.value = errorText(e);
    }
  }

  async function loadLogins() {
    try {
      logins.value = await mcpApi.logins();
    } catch (e) {
      error.value = errorText(e);
    }
  }

  async function select(id: string | null) {
    if (id !== serverId.value) selectedTable.value = null;
    serverId.value = id;
    await reload();
  }

  async function reload() {
    const id = serverId.value;
    if (!id) {
      schema.value = null;
      return;
    }
    const mine = ++request;
    loading.value = true;
    try {
      const loaded = await mcpApi.catalog(id);
      if (mine !== request) return;
      schema.value = loaded;
      if (selectedTable.value && !loaded?.tables.some((t) => t.qualifiedName === selectedTable.value)) selectedTable.value = null;
    } catch (e) {
      if (mine === request) error.value = errorText(e);
    } finally {
      if (mine === request) loading.value = false;
    }
  }

  async function update(id: string) {
    try {
      await mcpApi.updateCatalog(id);
      await loadServers();
    } catch (e) {
      error.value = errorText(e);
    }
  }

  /** Connects the tunnel of a database / tunnelled MCP server – the catalog is collected once it is up. */
  async function connect(id: string) {
    try {
      await dataApi.connectTunnel(id);
      await loadServers();
    } catch (e) {
      error.value = errorText(e);
    }
  }

  async function remove(id: string) {
    try {
      await mcpApi.deleteCatalog(id);
      await Promise.all([loadServers(), reload()]);
    } catch (e) {
      error.value = errorText(e);
    }
  }

  async function reveal(id: string) {
    try {
      await mcpApi.revealCatalog(id);
    } catch (e) {
      error.value = errorText(e);
    }
  }

  const loginFor = (id: string) => {
    const loginId = logins.value.assignments[id];
    return loginId ? (logins.value.logins.find((l) => l.id === loginId) ?? null) : null;
  };

  async function assign(serverIdToAssign: string, loginId: string | null) {
    try {
      await mcpApi.assignLogin(serverIdToAssign, loginId);
      await loadLogins();
    } catch (e) {
      error.value = errorText(e);
    }
  }

  function newLogin(serverIdForLogin: string | null, engine: Engine) {
    loginDraft.value = { original: null, server: serverIdForLogin, engine, name: "", user: "", database: "", password: "" };
  }

  function editLogin(login: DatabaseLogin, engine: Engine) {
    loginDraft.value = { original: login, server: null, engine, name: login.name, user: login.user, database: login.database, password: "" };
  }

  /** The password goes to the engine once (empty on edit = unchanged) and is cleared here right away. */
  async function saveLogin() {
    const draft = loginDraft.value;
    if (!draft) return;
    const password = draft.original === null || draft.password !== "" ? draft.password : null;
    draft.password = "";
    try {
      await mcpApi.saveLogin({ id: draft.original?.id ?? null, name: draft.name, user: draft.user.trim(), database: draft.database }, password, draft.original ? null : draft.server);
      loginDraft.value = null;
      await loadLogins();
    } catch (e) {
      error.value = errorText(e);
    }
  }

  async function deleteLogin(id: string) {
    try {
      await mcpApi.deleteLogin(id);
      loginDraft.value = null;
      await loadLogins();
    } catch (e) {
      error.value = errorText(e);
    }
  }

  return {
    remoteFocus,
    servers,
    serverId,
    schema,
    loading,
    filter,
    selectedTable,
    logins,
    loginDraft,
    error,
    server,
    rows,
    table,
    start,
    loadServers,
    select,
    reload,
    update,
    connect,
    remove,
    reveal,
    loginFor,
    assign,
    newLogin,
    editLogin,
    saveLogin,
    deleteLogin,
  };
});
