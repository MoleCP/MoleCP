// Tool browser of a remote MCP server in the Data tab (ADR 0036), one per Data browser (tab): the server's tools
// with their review state, the form values per tool and the last answer per tool. Arguments are checked against the
// input schema and tools are called by the engine – only tools confirmed for read run. Login and the review use the
// MCP tab's commands (remote_mcp_*), so one decision counts for AI assistants and the Data tab alike.
import { defineStore } from "pinia";
import { computed, reactive, ref } from "vue";
import { api, type ToolAccess } from "../lib/api";
import { dataApi, errorText, type McpDataRole, type McpRecent, type McpTool, type McpToolRun, type McpTools } from "../lib/api-data";
import { useDataShared } from "./dataShared";

export interface ToolRunState {
  run: McpToolRun | null;
  loading: boolean;
  version: number;
  /** "table" | "json" | "text" – what the answer area shows */
  view: "table" | "json" | "text";
}

let versionCounter = 0;

export function useMcpTools(windowId: string) {
  return defineStore(`mcp-tools-${windowId}`, () => {
    const shared = useDataShared();
    const serverId = ref<string | null>(null);
    const tools = ref<McpTools | null>(null);
    const error = ref<string | null>(null);
    const loading = ref(false);
    const busy = ref<"refresh" | "login" | "review" | "role" | null>(null);
    const toolName = ref<string | null>(null);
    /** Earlier arguments of the chosen tool (this app run, all windows) */
    const recent = ref<McpRecent[]>([]);
    /** Why a tool was not taken as the table list – its answer is shown to the user, nothing was changed */
    const roleProblem = ref<string | null>(null);
    /** serverId → tool → field → text */
    const values = reactive<Record<string, Record<string, Record<string, string>>>>({});
    /** "serverId|tool" → last run */
    const runs = reactive<Record<string, ToolRunState>>({});

    const tool = computed<McpTool | null>(() => tools.value?.tools.find((t) => t.name === toolName.value) ?? null);
    const pending = computed(() => tools.value?.tools.filter((t) => t.state !== "confirmed") ?? []);
    const current = computed(() => (serverId.value && toolName.value ? (runs[`${serverId.value}|${toolName.value}`] ?? null) : null));

    function apply(next: McpTools) {
      tools.value = next;
      // not chosen for the user (2026-12-22); a restored tab keeps its tool until the tools are read
      if (next.tools.length && !next.tools.some((t) => t.name === toolName.value)) toolName.value = null;
    }

    async function load(id: string | null) {
      if (id !== serverId.value) {
        serverId.value = id;
        tools.value = null;
        toolName.value = null;
        recent.value = [];
        error.value = null;
      }
      if (!id) return;
      loading.value = true;
      try {
        apply(await dataApi.mcpTools(id));
        error.value = null;
      } catch (e) {
        error.value = errorText(e);
      } finally {
        loading.value = false;
      }
    }

    async function guarded(what: "refresh" | "login" | "review" | "role", f: () => Promise<unknown>) {
      const id = serverId.value;
      if (!id || busy.value) return;
      busy.value = what;
      error.value = null;
      try {
        await f();
        // the server list carries the recognized tools (table list / structure / query) – read both again
        await Promise.all([load(id), shared.loadServers()]);
      } catch (e) {
        error.value = errorText(e);
      } finally {
        busy.value = null;
      }
    }

    const refresh = () =>
      guarded("refresh", async () => {
        if (serverId.value) apply(await dataApi.mcpRefreshTools(serverId.value));
      });
    const login = () =>
      guarded("login", async () => {
        if (tools.value) await api.remoteMcpLogin(tools.value.key);
      });
    /** The review – the same decision AI Assistants → Sources stores (it also decides what AI assistants may use). */
    const review = (decisions: { tool: string; access: ToolAccess }[]) =>
      guarded("review", async () => {
        if (tools.value && decisions.length) await api.remoteMcpReview(tools.value.key, decisions);
      });

    /** "Use as Table List" / "Not a Table List": the engine tries a table list first – no list, no change. */
    async function setRole(tool: string, role: McpDataRole, on: boolean) {
      const id = serverId.value;
      if (!id || busy.value) return;
      busy.value = "role";
      try {
        apply(await dataApi.mcpSetRole(id, tool, role, on));
        await shared.loadServers();
      } catch (e) {
        roleProblem.value = errorText(e);
      } finally {
        busy.value = null;
      }
    }

    async function loadRecent() {
      const id = serverId.value;
      const name = toolName.value;
      if (!id || !name) {
        recent.value = [];
        return;
      }
      const list = await dataApi.mcpRecent(id, name).catch(() => []);
      if (id === serverId.value && name === toolName.value) recent.value = list;
    }

    async function clearRecent() {
      if (!serverId.value || !toolName.value) return;
      await dataApi.mcpRecentClear(serverId.value, toolName.value).catch(() => undefined);
      await loadRecent();
    }

    /** Earlier arguments into the form – running stays the user's click. Fields the tool lost meanwhile are left out. */
    function fill(entry: McpRecent) {
      const t = tool.value;
      if (!t) return;
      const form = fieldValues(t.name);
      for (const f of t.fields) form[f.name] = entry.values[f.name] ?? "";
    }

    // read back through the reactive maps: `a[k] ??= {}` would return the raw object and changes would not render
    function fieldValues(name: string): Record<string, string> {
      const id = serverId.value ?? "";
      if (!values[id]) values[id] = {};
      const perServer = values[id];
      if (!perServer[name]) perServer[name] = {};
      return perServer[name];
    }

    function runState(name: string): ToolRunState {
      const key = `${serverId.value}|${name}`;
      if (!runs[key]) runs[key] = { run: null, loading: false, version: 0, view: "table" };
      return runs[key];
    }

    async function run() {
      const id = serverId.value;
      const t = tool.value;
      if (!id || !t || !t.runnable) return;
      const state = runState(t.name);
      if (state.loading) return;
      state.loading = true;
      try {
        // empty fields are left out of the call (the engine checks required ones)
        const sent: Record<string, string> = {};
        for (const [k, v] of Object.entries(fieldValues(t.name))) if (v !== "") sent[k] = v;
        const result = await dataApi.mcpToolRun(windowId, id, t.name, sent);
        state.run = result;
        state.version = ++versionCounter;
        state.view = result.result ? "table" : result.json ? "json" : "text";
      } catch (e) {
        state.run = {
          arguments: "",
          result: null,
          note: null,
          text: "",
          json: null,
          error: { kind: "input", message: errorText(e) },
          elapsedMs: null,
          resultId: null,
        };
      } finally {
        state.loading = false;
        void loadRecent();
      }
    }

    return {
      serverId,
      tools,
      error,
      loading,
      busy,
      toolName,
      tool,
      pending,
      current,
      load,
      refresh,
      login,
      review,
      recent,
      roleProblem,
      setRole,
      loadRecent,
      clearRecent,
      fill,
      fieldValues,
      runState,
      run,
    };
  })();
}

export type McpToolsBrowser = ReturnType<typeof useMcpTools>;
