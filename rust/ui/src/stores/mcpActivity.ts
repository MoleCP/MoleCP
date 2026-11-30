// MCP tab → Activity (ADR 0040): the MCP activity log – live entries fed by the "mcp-log" event, older days from the
// day files, filters and the data flow of the last minute. On/off and retention are settings (settings_patch).
import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { api, type McpLogEntry, type McpLogKind, type McpLogState } from "../lib/api";
import { onDataEvent } from "../lib/api-data";
import { useSettings } from "./settings";

/** Entries the live list keeps (the app keeps the same number). */
const LIVE_LIMIT = 500;
/** Edges count calls of this window; nodes stay visible this long after their last call. */
export const FLOW_WINDOW_MS = 60_000;
const NODE_LINGER_MS = 10 * 60_000;
/** A finished call pulses back along its edge this long. */
export const PULSE_MS = 1_400;

export const isRunning = (e: McpLogEntry) => e.ms === undefined && e.status !== "unfinished";
export const endTime = (e: McpLogEntry) => e.time + (e.ms ?? 0);

/** Node key of a call's target: kind + target (catalog calls share one node). */
export function targetKey(e: McpLogEntry): string {
  return e.kind === "catalog" ? "catalog:" : `${e.kind}:${e.target ?? ""}`;
}
export function targetTitle(kind: McpLogKind, target: string): string {
  if (kind === "catalog") return "Catalog & glossary";
  if (target) return target;
  return kind === "files" ? "File sources" : kind === "remote" ? "Remote MCP" : kind === "database" ? "Databases" : "Other";
}
export const clientTitle = (e: McpLogEntry) => e.client || "AI assistant";

/** 1024-based sizes up to TB (answers, log files). */
export function bytesText(n: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = n;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return unit === 0 ? `${n} B` : `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit]}`;
}

/** List filter: empty sets = everything; several entries of one side are alternatives (client A or B). */
export interface Filter {
  clients: string[];
  targets: string[];
  text: string;
}
export type Side = "client" | "target";
/** Display name of a target key (`<kind>:<target>`). */
export function targetKeyTitle(key: string): string {
  const [kind, ...rest] = key.split(":");
  return targetTitle((kind ?? "other") as McpLogKind, rest.join(":"));
}

export const useMcpActivity = defineStore("mcp-activity", () => {
  const settings = useSettings();
  const state = ref<McpLogState | null>(null);
  const live = ref<McpLogEntry[]>([]);
  /** "live" or a day `YYYY-MM-DD` */
  const view = ref<string>("live");
  const dayEntries = ref<McpLogEntry[]>([]);
  const dayComplete = ref(false);
  const filter = ref<Filter>({ clients: [], targets: [], text: "" });
  /** The flow node under the mouse – the list outlines the rows it stands for */
  const hover = ref<{ side: Side; keys: string[] } | null>(null);
  /** Paused: the list keeps its snapshot, new entries are counted (recording goes on) */
  const paused = ref<McpLogEntry[] | null>(null);
  const expanded = ref<string | null>(null);
  const error = ref<string | null>(null);
  const now = ref(Date.now());
  let stop: (() => void) | null = null;
  let stopSessions: (() => void) | null = null;
  let users = 0;

  function merge(entries: McpLogEntry[]) {
    const list = live.value.slice();
    for (const entry of entries) {
      const index = list.findIndex((e) => e.id === entry.id);
      if (index >= 0) list[index] = entry;
      else list.push(entry);
    }
    while (list.length > LIVE_LIMIT) {
      const old = list.findIndex((e) => !isRunning(e));
      if (old < 0) break;
      list.splice(old, 1);
    }
    live.value = list;
    now.value = Date.now();
  }

  async function load() {
    try {
      const s = await api.mcpLogState();
      state.value = s;
      live.value = s.recent;
      if (view.value !== "live" && !s.files.some((f) => f.day === view.value)) view.value = "live";
    } catch (e) {
      error.value = String(e);
    }
  }

  /** The view mounts: load and follow the live event (several components may share the store). */
  function attach() {
    users += 1;
    if (users > 1) return;
    void load();
    stop = onDataEvent("mcp-log", (payload) => merge(payload.entries));
    stopSessions = onDataEvent("mcp-sessions", () => void load());
  }
  function detach() {
    users = Math.max(0, users - 1);
    if (users === 0) {
      stop?.();
      stop = null;
      stopSessions?.();
      stopSessions = null;
    }
  }

  async function showDay(day: string) {
    view.value = day;
    expanded.value = null;
    dayEntries.value = [];
    dayComplete.value = false;
    if (day === "live") return;
    await more();
  }
  async function more() {
    const day = view.value;
    if (day === "live") return;
    const last = dayEntries.value[dayEntries.value.length - 1];
    try {
      const page = await api.mcpLogDay(day, last ? last.time : null, 200);
      if (view.value !== day) return;
      dayEntries.value = [...dayEntries.value, ...page];
      dayComplete.value = page.length < 200;
    } catch (e) {
      error.value = String(e);
    }
  }

  async function setEnabled(on: boolean) {
    await settings.patch({ mcpLogEnabled: on });
    await load();
  }
  async function setDays(days: number) {
    await settings.patch({ mcpLogDays: days });
    await load();
  }
  async function deleteLog() {
    try {
      state.value = await api.mcpLogDelete();
      live.value = state.value.recent;
      dayEntries.value = [];
      view.value = "live";
    } catch (e) {
      error.value = String(e);
    }
  }
  /** "End Old Sessions": the MCP processes of a former build – the client then starts the current one */
  const ending = ref(false);
  async function endOldSessions() {
    ending.value = true;
    try {
      state.value = await api.mcpSessionsEnd();
    } catch (e) {
      error.value = String(e);
    } finally {
      ending.value = false;
    }
  }
  async function openFolder() {
    try {
      await api.mcpLogOpenFolder();
    } catch (e) {
      error.value = String(e);
    }
  }

  function togglePause() {
    paused.value = paused.value ? null : live.value.slice();
  }

  /** Newest first, filtered: the live list (or its paused snapshot) or the chosen day. */
  const rows = computed(() => {
    const source = view.value === "live" ? (paused.value ?? live.value) : dayEntries.value;
    const f = filter.value;
    const words = f.text.toLowerCase().split(/\s+/).filter(Boolean);
    return source
      .filter((e) => !f.clients.length || f.clients.includes(clientTitle(e)))
      .filter((e) => !f.targets.length || f.targets.includes(targetKey(e)))
      .filter((e) => {
        if (!words.length) return true;
        const hay = `${e.tool} ${e.target ?? ""} ${e.request ?? ""} ${clientTitle(e)} ${Object.values(e.details ?? {}).join(" ")}`.toLowerCase();
        return words.every((w) => hay.includes(w));
      })
      .slice()
      .sort((a, b) => b.time - a.time);
  });
  /** A click on a flow node: replaces the filter with the node's keys (a second click on the same node clears it);
   *  `add` (Ctrl-click / Cmd-click on macOS) adds or removes the node and keeps the rest. A "+n more" node stands for
   *  all its hidden keys. */
  function pick(side: Side, keys: string[], add: boolean) {
    if (!keys.length) return;
    const f = filter.value;
    const own = side === "client" ? f.clients : f.targets;
    const has = keys.every((k) => own.includes(k));
    if (add) {
      const next = has ? own.filter((k) => !keys.includes(k)) : [...new Set([...own, ...keys])];
      filter.value = side === "client" ? { ...f, clients: next } : { ...f, targets: next };
      return;
    }
    const other = side === "client" ? f.targets : f.clients;
    const same = has && own.length === keys.length && !other.length;
    filter.value = same ? { ...f, clients: [], targets: [] } : side === "client" ? { ...f, clients: [...keys], targets: [] } : { ...f, targets: [...keys], clients: [] };
  }
  function unpick(side: Side, key: string) {
    const f = filter.value;
    filter.value = side === "client" ? { ...f, clients: f.clients.filter((k) => k !== key) } : { ...f, targets: f.targets.filter((k) => k !== key) };
  }
  const hovered = (e: McpLogEntry) => {
    const h = hover.value;
    return !!h && h.keys.includes(h.side === "client" ? clientTitle(e) : targetKey(e));
  };
  /** Calls that ended since the Activity tab was last looked at – the badge in the tab bar */
  const seenAt = ref(Date.now());
  const unseen = computed(() => live.value.filter((e) => !isRunning(e) && endTime(e) > seenAt.value));
  const unseenProblems = computed(() => unseen.value.filter((e) => e.status !== "ok").length);
  function markSeen() {
    seenAt.value = Date.now();
  }
  const newWhilePaused = computed(() => (paused.value ? Math.max(0, live.value.length - paused.value.length) : 0));
  const running = computed(() => live.value.filter(isRunning));
  /** Something moves in the flow view: a running call or a pulse that has not faded yet. */
  const animating = computed(() => running.value.length > 0 || live.value.some((e) => !isRunning(e) && now.value - endTime(e) < PULSE_MS));

  return {
    state,
    live,
    view,
    dayEntries,
    dayComplete,
    filter,
    unseen,
    unseenProblems,
    markSeen,
    hover,
    pick,
    unpick,
    hovered,
    paused,
    expanded,
    error,
    now,
    rows,
    running,
    animating,
    newWhilePaused,
    attach,
    detach,
    load,
    showDay,
    more,
    setEnabled,
    setDays,
    deleteLog,
    openFolder,
    endOldSessions,
    ending,
    togglePause,
    NODE_LINGER_MS,
  };
});
