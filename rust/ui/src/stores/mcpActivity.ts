// Activity tab (ADR 0040): the MCP activity – live entries fed by the "mcp-log" event (whenever MCP is on), older days
// from the day files, filters and the data flow of the last minute. Log files and their retention are settings
// (AI Assistants → Access).
import { defineStore } from "pinia";
import { computed, ref, watch } from "vue";
import { api, type ActivityDayFilter, type ActivityOverview, type McpLogEntry, type McpLogKind, type McpLogState } from "../lib/api";
import { byUser, CHIPS, isProblem, undoneCalls, type Chip } from "../lib/activityFilter";
import { onDataEvent } from "../lib/api-data";
import { wordsQuery } from "../lib/search";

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
  return kind === "files" ? "File sources" : kind === "remote" ? "Remote MCP" : kind === "database" ? "Databases" : kind === "monitor" ? "Monitor" : kind === "config" ? "Configuration" : kind === "api" ? "APIs" : kind === "logs" ? "Logs" : kind === "batch" ? "Parallel calls" : "Other";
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
  chip: Chip | null;
  clients: string[];
  targets: string[];
  text: string;
  /** From the overview of a day: one local hour, one request, one call (its start time) */
  hour: number | null;
  request: string | null;
  moment: number | null;
}
const noFilter = (): Filter => ({ chip: null, clients: [], targets: [], text: "", hour: null, request: null, moment: null });
export const isFiltered = (f: Filter) => !!(f.chip || f.clients.length || f.targets.length || f.text || f.hour !== null || f.request !== null || f.moment !== null);
/** Calls loaded at once from a day file; the task view needs whole tasks. */
const PAGE = 200;
const TASK_PAGE = 1000;
export type Side = "client" | "target";
/** Display name of a target key (`<kind>:<target>`). */
export function targetKeyTitle(key: string): string {
  const [kind, ...rest] = key.split(":");
  return targetTitle((kind ?? "other") as McpLogKind, rest.join(":"));
}

export const useMcpActivity = defineStore("mcp-activity", () => {
  const state = ref<McpLogState | null>(null);
  const live = ref<McpLogEntry[]>([]);
  /** "live" or a day `YYYY-MM-DD` */
  const view = ref<string>("live");
  const dayEntries = ref<McpLogEntry[]>([]);
  const dayComplete = ref(false);
  const filter = ref<Filter>(noFilter());
  /** The day at a glance; `null` = live, or still loading */
  const overview = ref<ActivityOverview | null>(null);
  /** The task view is on (a setting of the page) – a day is loaded in larger pages then */
  const byTask = ref(false);
  /** What just happened, with Undo where there is one */
  const notice = ref<{ text: string; undo?: () => void } | null>(null);
  /** The flow node under the mouse – the list outlines the rows it stands for */
  const hover = ref<{ side: Side; keys: string[] } | null>(null);
  /** Paused: the list keeps its snapshot, new entries are counted (recording goes on) */
  const paused = ref<McpLogEntry[] | null>(null);
  const expanded = ref<string | null>(null);
  const error = ref<string | null>(null);
  const now = ref(Date.now());
  let stop: (() => void) | null = null;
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
  }
  function detach() {
    users = Math.max(0, users - 1);
    if (users === 0) {
      stop?.();
      stop = null;
    }
  }

  async function showDay(day: string) {
    view.value = day;
    expanded.value = null;
    overview.value = null;
    dayEntries.value = [];
    filter.value = { ...filter.value, hour: null, request: null, moment: null, chip: filter.value.chip === "running" ? null : filter.value.chip };
    if (day === "live") return;
    await Promise.all([reloadDay(), loadOverview(day)]);
  }
  async function loadOverview(day: string) {
    try {
      const loaded = await api.mcpLogOverview(day);
      if (view.value === day) overview.value = loaded;
    } catch (e) {
      error.value = String(e);
    }
  }
  /** The filter of a day runs in Rust over the whole file – never only over the pages loaded so far. */
  function dayFilter(): ActivityDayFilter {
    const f = filter.value;
    const hour = (h: number) => {
      const [y, m, d] = view.value.split("-").map(Number);
      return new Date(y ?? 0, (m ?? 1) - 1, d ?? 1, h).getTime();
    };
    const from = f.moment ?? (f.hour === null ? null : hour(f.hour));
    const to = f.moment !== null ? f.moment + 1 : f.hour === null ? null : hour(f.hour + 1);
    return { text: f.text, chip: f.chip, clients: f.clients, targets: f.targets, request: f.request, from, to };
  }
  let request = 0;
  async function loadPage(before: McpLogEntry[]) {
    const day = view.value;
    if (day === "live") return;
    const mine = ++request;
    const limit = byTask.value ? TASK_PAGE : PAGE;
    const last = before[before.length - 1];
    try {
      const page = await api.mcpLogDay(day, dayFilter(), last ? last.time : null, limit);
      if (view.value !== day || mine !== request) return;
      dayEntries.value = [...before, ...page];
      dayComplete.value = page.length < limit;
    } catch (e) {
      error.value = String(e);
    }
  }
  const more = () => loadPage(dayEntries.value);
  const reloadDay = () => loadPage([]);
  let typing: number | undefined;
  watch([filter, byTask], () => {
    window.clearTimeout(typing);
    if (view.value !== "live") typing = window.setTimeout(() => void reloadDay(), 150);
  });

  async function deleteLog() {
    try {
      state.value = await api.mcpLogDelete();
      live.value = state.value.recent;
      dayEntries.value = [];
      overview.value = null;
      view.value = "live";
    } catch (e) {
      error.value = String(e);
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

  /** The live list (or its paused snapshot) or the chosen day – unfiltered. */
  const source = computed(() => (view.value === "live" ? (paused.value ?? live.value) : dayEntries.value));
  /** Newest first, filtered. */
  const rows = computed(() => {
    const newest = (list: McpLogEntry[]) => list.slice().sort((a, b) => b.time - a.time);
    if (view.value !== "live") return newest(source.value); // filtered in Rust
    const f = filter.value;
    const query = wordsQuery(f.text);
    const chip = CHIPS.find((c) => c.id === f.chip);
    const list = source.value
      .filter((e) => !chip || chip.matches(e))
      .filter((e) => !f.clients.length || f.clients.includes(clientTitle(e)))
      .filter((e) => !f.targets.length || f.targets.includes(targetKey(e)))
      .filter((e) => query.matches(e.tool, e.target, e.request, clientTitle(e), e.error, ...Object.values(e.details ?? {})));
    return newest(list);
  });
  /** Calls per quick filter: live from the list, of a day from its overview */
  const counts = computed<Record<Chip | "all", number>>(() => {
    const o = overview.value;
    if (view.value !== "live") return { all: o?.calls ?? 0, problems: o?.problems ?? 0, running: 0, writes: o?.writes ?? 0, changes: o?.changes ?? 0 };
    const of = (id: Chip) => source.value.filter(CHIPS.find((c) => c.id === id)!.matches).length;
    return { all: source.value.length, problems: of("problems"), running: of("running"), writes: of("writes"), changes: of("changes") };
  });
  /** Changes that are undone now (their latest undo / apply again; live entries count for an open day too) */
  const undone = computed(() => undoneCalls(view.value === "live" ? live.value : [...dayEntries.value, ...live.value]));

  function setChip(chip: Chip | null) {
    filter.value = { ...filter.value, chip };
  }
  function setText(text: string) {
    filter.value = { ...filter.value, text };
  }
  function clearFilter() {
    filter.value = noFilter();
  }
  function pickHour(hour: number | null) {
    filter.value = { ...filter.value, moment: null, hour: filter.value.hour === hour ? null : hour };
  }
  function pickRequest(r: { client: string; target: string; request: string } | null) {
    filter.value = r ? { ...noFilter(), clients: [r.client], targets: [r.target], request: r.request } : { ...filter.value, request: null };
  }
  /** One call of the overview, opened in the list */
  function showCall(e: McpLogEntry | null) {
    filter.value = e ? { ...noFilter(), moment: e.time } : { ...filter.value, moment: null };
    expanded.value = e?.id ?? null;
  }
  /** The red badge of the sidebar: exactly the calls it counts */
  function showProblems() {
    if (view.value !== "live") void showDay("live");
    filter.value = { ...noFilter(), chip: "problems" };
  }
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
  const unseen = computed(() => live.value.filter((e) => !isRunning(e) && !byUser(e) && endTime(e) > seenAt.value));
  const unseenProblems = computed(() => unseen.value.filter(isProblem).length);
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
    overview,
    byTask,
    notice,
    counts,
    undone,
    setChip,
    setText,
    clearFilter,
    pickHour,
    pickRequest,
    showCall,
    showProblems,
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
    source,
    rows,
    running,
    animating,
    newWhilePaused,
    attach,
    detach,
    load,
    showDay,
    more,
    deleteLog,
    openFolder,
    togglePause,
    NODE_LINGER_MS,
  };
});
