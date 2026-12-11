// Tool browser of a remote MCP server in the Data tab (ADR 0036), one per Data browser (window): the server's tools
// with their review state, the form values per tool and the last answer per tool. Arguments are checked against the
// input schema and tools are called by the engine – only tools confirmed for read run. Login and the review use the
// MCP tab's commands (remote_mcp_*), so one decision counts for AI assistants and the Data tab alike.
import { defineStore } from "pinia";
import { computed, reactive, ref } from "vue";
import { api, type ToolAccess } from "../lib/api";
import { dataApi, errorText, type McpTool, type McpToolRun, type McpTools } from "../lib/api-data";
import { useDataShared } from "./dataShared";
import { phraseQuery } from "../lib/search";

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
    const busy = ref<"refresh" | "login" | "review" | null>(null);
    const toolName = ref<string | null>(null);
    const search = ref("");
    /** serverId → tool → field → text */
    const values = reactive<Record<string, Record<string, Record<string, string>>>>({});
    /** "serverId|tool" → last run */
    const runs = reactive<Record<string, ToolRunState>>({});

    const tool = computed<McpTool | null>(() => tools.value?.tools.find((t) => t.name === toolName.value) ?? null);
    const filtered = computed(() => {
      const query = phraseQuery(search.value);
      const list = tools.value?.tools ?? [];
      return query.empty ? list : list.filter((t) => query.matches(t.name, t.description));
    });
    const pending = computed(() => tools.value?.tools.filter((t) => t.state !== "confirmed") ?? []);
    const current = computed(() => (serverId.value && toolName.value ? (runs[`${serverId.value}|${toolName.value}`] ?? null) : null));

    function apply(next: McpTools) {
      tools.value = next;
      if (!next.tools.some((t) => t.name === toolName.value)) {
        toolName.value = next.tools.find((t) => t.runnable)?.name ?? next.tools[0]?.name ?? null;
      }
    }

    async function load(id: string | null) {
      if (id !== serverId.value) {
        serverId.value = id;
        tools.value = null;
        toolName.value = null;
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

    async function guarded(what: "refresh" | "login" | "review", f: () => Promise<unknown>) {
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
      }
    }

    return {
      serverId,
      tools,
      error,
      loading,
      busy,
      toolName,
      search,
      tool,
      filtered,
      pending,
      current,
      load,
      refresh,
      login,
      review,
      fieldValues,
      runState,
      run,
    };
  })();
}

export type McpToolsBrowser = ReturnType<typeof useMcpTools>;
