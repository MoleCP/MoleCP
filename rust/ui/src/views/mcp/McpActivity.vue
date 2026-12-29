<script setup lang="ts">
// Activity tab / window (ADR 0040): what AI assistants do through MoleCP – live whenever MCP access is on (memory
// only; log files are optional – AI Assistants → Access, addendum 2026-11-30), the data flow view (McpFlow) and the list: time, client, tool, target, request, status, duration; a row opens to
// the full request, the error text of a failed call and what the app executed (database, approval, file size +
// SHA-256); the answer's size in bytes is a column. SQL of a database call opens as a temporary tab in the Data tab's
// Query pane ("Open in Query" – data_query_open); row buttons open / copy the request without opening the row. Requests and outcome only –
// answers are never recorded. Older days come from the day files (paged) while log files exist.
// ADR 0087: quick filters, calls grouped by the user's task, actions on a call (end the access, block, data rule), the
// overview of a past day and Undo of applied configuration changes – all of it only in an opened row, a menu or on a day.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, type McpLogEntry } from "../../lib/api";
import { CHIPS } from "../../lib/activityFilter";
import { reasonOf } from "../../lib/activityReason";
import { groupTasks, taskKey, type TaskGroup } from "../../lib/activityTasks";
import { showContextMenu } from "../../lib/contextMenu";
import { hasTableRules } from "../../lib/ruleSuggestions";
import { groupBatches } from "../../lib/mcpBatches";
import { copyText, dataApi, errorText } from "../../lib/api-data";
import { vDtip } from "../../components/data/tooltip";
import { bytesText, clientTitle, isFiltered, isRunning, targetKeyTitle, targetTitle, useMcpActivity } from "../../stores/mcpActivity";
import { useSettings } from "../../stores/settings";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import { goTo } from "../../stores/navigation";
import Segmented from "../../components/ui/Segmented.vue";
import DIcon from "../../components/data/DIcon.vue";
import DModal from "../../components/data/DModal.vue";
import Icon from "../../components/ui/Icon.vue";
import type { IconName } from "../../components/ui/Icon.vue";
import type { MenuItem } from "../../components/ui/MenuButton.vue";
import ActivityChange from "../../components/activity/ActivityChange.vue";
import ActivityOverview from "../../components/activity/ActivityOverview.vue";
import ActivityRuleDialog from "../../components/activity/ActivityRuleDialog.vue";
import { useOverview } from "../../stores/overview";
import { showConnection } from "../../stores/navigation";
import McpFlow from "./McpFlow.vue";

/** Shown in its own window – no "open in a window" button there. */
defineProps<{ standalone?: boolean }>();
const act = useMcpActivity();
async function openWindow() {
  try {
    await api.openActivityWindow();
  } catch (e) {
    act.error = String(e);
  }
}
const confirmDelete = ref(false);
const st = useSettings();

const state = computed(() => act.state);
/** Live recording: MCP access on (no log files needed). The settings store follows changes made in Settings. */
const recording = computed(() => st.settings?.mcpEnabled ?? !!state.value?.mcpEnabled);
/** "Write log files" (AI Assistants → Access) and its retention */
const logFiles = computed(() => st.settings?.mcpLogEnabled ?? !!state.value?.enabled);
const logDays = computed(() => st.settings?.mcpLogDays ?? state.value?.days ?? 7);
// the day list follows the setting (files start with the next call)
watch(() => [logFiles.value, recording.value] as const, () => void act.load());
function openLogSettings() {
  void api.openMainWindow("access");
}
/** MCP processes of a former build (still running after an app update): their calls are missing below */
const totalBytes = computed(() => (state.value?.files ?? []).reduce((sum, f) => sum + f.bytes, 0));

// `now` drives pulses and the one-minute window: fast while something moves, slow otherwise, never while hidden
let timer: number | undefined;
function schedule() {
  window.clearInterval(timer);
  if (document.visibilityState !== "visible") return;
  timer = window.setInterval(() => (act.now = Date.now()), act.animating ? 250 : 5000);
}
watch(() => act.animating, schedule);
const onVisibility = () => schedule();
onMounted(() => {
  act.attach();
  schedule();
  document.addEventListener("visibilitychange", onVisibility);
});
onBeforeUnmount(() => {
  act.detach();
  window.clearInterval(timer);
  document.removeEventListener("visibilitychange", onVisibility);
});

const KIND_ICON: Record<string, IconName> = { catalog: "table", database: "database", files: "folder", remote: "sparkles", api: "braces", monitor: "heartbeat", config: "gear", logs: "log", batch: "list", other: "ellipsis" };
const STATUS_TEXT: Record<string, string> = { ok: "OK", error: "Error", denied: "Denied", rejected: "Rejected", excluded: "Excluded", unfinished: "Unfinished", cancelled: "Cancelled" };
const statusClass = (e: McpLogEntry) => (e.status === "ok" ? "ok" : e.status === "denied" || e.status === "rejected" || e.status === "excluded" || e.status === "cancelled" ? "warn" : "bad");
/** Connecting a tunnel and proposing a change wait for a dialog the user answers – they are not stopped here; a
 *  batch is stopped through its parts. */
const stoppable = (e: McpLogEntry) => isRunning(e) && e.tool !== "connect_server" && e.kind !== "config" && e.kind !== "batch";
/** Calls a Stop was sent for (the row shows "stopping…" until the end arrives) */
const stopping = ref(new Set<string>());
async function stop(e: McpLogEntry) {
  stopping.value = new Set([...stopping.value, e.id]);
  try {
    if (!(await api.mcpLogCancel(e.id))) act.error = `${toolText(e)} could not be stopped – it has ended or waits for a dialog.`;
  } catch (err) {
    act.error = errorText(err);
  }
}
const timeText = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
const durationText = (ms?: number) => (ms === undefined ? "" : ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`);
const sizeText = bytesText;
const dayLabel = (day: string) => new Date(`${day}T12:00:00`).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" });
/** Remote tools by their own name (the gateway name `<connection>__<module>__<tool>` is in the tooltip). */
function openCatalog(e: McpLogEntry) {
  void useMcpCatalog().select(e.target ?? null);
  goTo("catalog");
}
const toolText = (e: McpLogEntry) => (e.kind === "remote" ? (e.details?.tool ?? e.tool.split("__").pop() ?? e.tool) : e.tool);
const targetText = (e: McpLogEntry) => (e.kind === "catalog" ? (e.target ?? "") : targetTitle(e.kind, e.target ?? ""));
const DETAIL_LABEL: Record<string, string> = {
  outcome: "Decision",
  change: "Kind of change",
  differences: "Differences",
  excluded: "Excluded by",
  calls: "Calls",
  "of call": "Belongs to call",
  engine: "Engine",
  table: "Key group",
  pattern: "Key pattern",
  database: "Database",
  user: "Database user",
  approval: "Your answer",
  size: "File size",
  sha256: "SHA-256",
  tool: "Remote tool",
  write: "Write access",
  mode: "Mode",
  files: "Files read",
  transferred: "Transferred",
};

/** Tools whose request is the SQL that ran (`browse_table`: the statement the app built) */
const SQL_TOOLS = ["query", "browse_table"];
const TRUNCATED = " … (truncated)";
/** Redis call: logged engine, or – entries before 2026-12-02 – the key browser's request text */
const REDIS_SCAN = "SCAN … MATCH ";
const isRedis = (e: McpLogEntry) => e.details?.engine === "redis" || (e.tool === "browse_table" && !!e.request?.startsWith(REDIS_SCAN));
/** Redis has no Query pane (ADR 0054 addendum 2026-12-02): its key browser calls open the key group instead */
const hasSql = (e: McpLogEntry) => e.kind === "database" && SQL_TOOLS.includes(e.tool) && !!e.request && !!e.target && !isRedis(e);
const hasKeyGroup = (e: McpLogEntry) => e.kind === "database" && e.tool === "browse_table" && !!e.target && isRedis(e);
/** Pattern of a Redis browse: logged since 2026-12-02, else read back from `SCAN … MATCH <pattern>` (quoted when it
 *  has unusual characters – then only its plain form is taken) */
function keyPattern(e: McpLogEntry): string {
  if (e.details?.pattern) return e.details.pattern;
  const text = (e.request ?? "").slice(REDIS_SCAN.length).trim();
  return text.startsWith('"') && text.endsWith('"') ? text.slice(1, -1).replace(/\\(["\\])/g, "$1") : text;
}
const isCut = (e: McpLogEntry) => !!e.request?.endsWith(TRUNCATED);
/** The request as a temporary query tab of its database in the Data tab (main window comes to the front). */
async function openInQuery(e: McpLogEntry) {
  if (!hasSql(e) || isCut(e) || !e.target || !e.request) return;
  const time = new Date(e.time).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  try {
    await dataApi.openQuery({ serverId: e.target, sql: e.request, database: e.details?.database ?? null, name: `${clientTitle(e)} ${time}` });
  } catch (error) {
    act.error = errorText(error);
  }
}

/** A Redis `browse_table`: the key group in the Data tab with the pattern in the filter field, read right away */
async function openInData(e: McpLogEntry) {
  if (!hasKeyGroup(e) || !e.target) return;
  const pattern = keyPattern(e);
  const table = e.details?.table ?? `${e.details?.database ?? "db0"}.${pattern}`;
  try {
    await dataApi.openTable({ serverId: e.target, table, filter: pattern });
  } catch (error) {
    act.error = errorText(error);
  }
}

/** The row whose request was just copied (check mark for a moment) */
const copied = ref<string | null>(null);
let copiedTimer: number | undefined;
async function copyRequest(e: McpLogEntry) {
  if (!e.request) return;
  await copyText(e.request);
  copied.value = e.id;
  window.clearTimeout(copiedTimer);
  copiedTimer = window.setTimeout(() => (copied.value = null), 1200);
}
const copyTip = (e: McpLogEntry) =>
  copied.value === e.id ? "Copied" : isCut(e) ? "Copy the request (the log kept only its start)" : hasSql(e) ? "Copy the SQL" : "Copy the request";
const OPEN_DATA_TIP = "Open in Data – the key group in the Data tab with this pattern in the filter field";
const openTip = (e: McpLogEntry) =>
  isCut(e) ? "The log keeps only the start of this statement – it cannot be opened" : "Open in Query – a temporary query tab of this database in the Data tab";

// Actions on a call (ADR 0087)
const o = useOverview();
const isBlocked = (e: McpLogEntry) => !!e.connection && o.blockedSince(e.connection) !== null;
const ruleFor = ref<McpLogEntry | null>(null);
const canAddRule = (e: McpLogEntry) => hasSql(e) && !isCut(e) && hasTableRules(e.details?.engine) && e.status !== "excluded";
async function attempt(action: () => Promise<unknown>) {
  try {
    await action();
    return true;
  } catch (err) {
    act.error = errorText(err);
    return false;
  }
}
async function endAccess(name: string) {
  if (await attempt(() => api.aiEndConnection(name))) act.notice = { text: `Access to ${name} ended – the next request asks you again.` };
}
async function allowAgain(name: string) {
  if (await attempt(() => api.aiBlock(name, false))) act.notice = { text: `${name} is allowed again – assistants still ask first.` };
}
async function block(name: string) {
  if (await attempt(() => api.aiBlock(name, true))) act.notice = { text: `${name} is blocked for AI assistants.`, undo: () => void allowAgain(name) };
}
async function askAgain(name: string) {
  if (await attempt(() => api.aiAskAgain(name))) act.notice = { text: `The next request for ${name} shows the dialog again.` };
}
const running = computed(() => (act.view === "live" ? act.live.filter((e) => stoppable(e) && !stopping.value.has(e.id)) : []));
async function stopAll() {
  await Promise.all(running.value.map(stop));
}
function showExcluded(e: McpLogEntry) {
  if (e.kind === "database") openCatalog(e);
  else goTo("sources", e.kind === "api" ? "apis" : "remote");
}
const openMenu = (event: MouseEvent, e: McpLogEntry) => showContextMenu(event, menuOf(e));
function menuOf(e: McpLogEntry): MenuItem[] {
  const list: MenuItem[] = [];
  const name = e.connection;
  if (stoppable(e) && !stopping.value.has(e.id)) list.push({ label: "Stop This Call", icon: "stop", action: () => void stop(e) }, { divider: true });
  if (hasSql(e)) list.push({ label: "Open in Query", icon: "openExternal", disabled: isCut(e), action: () => void openInQuery(e) });
  else if (hasKeyGroup(e)) list.push({ label: "Open in Data", icon: "openExternal", action: () => void openInData(e) });
  if (e.request) list.push({ label: hasSql(e) ? "Copy SQL" : "Copy Request", icon: "copy", action: () => void copyRequest(e) });
  list.push({ label: act.expanded === e.id ? "Hide Details" : "Show Details", icon: "info", action: () => toggle(e) });
  if (!name) return list;
  list.push({ divider: true }, { label: "Open Connection", icon: "rack", action: () => showConnection(name) });
  if (canAddRule(e)) list.push({ label: "Add Data Rule…", icon: "eyeOff", action: () => (ruleFor.value = e) });
  list.push(
    { label: "End AI Access", icon: "stop", tip: "Assistants ask again; tunnels they opened for this task are closed", action: () => void endAccess(name) },
    isBlocked(e)
      ? { label: "Allow for AI Assistants", icon: "lockOpen", action: () => void allowAgain(name) }
      : { label: "Block for AI Assistants", icon: "lock", danger: true, tip: "Refused without a dialog, even while the tunnel is up – only on this computer", action: () => void block(name) },
  );
  return list;
}

function toggle(e: McpLogEntry) {
  act.expanded = act.expanded === e.id ? null : e.id;
}

// Parallel calls (ADR 0068): a run_parallel call shows its parts below it, each with a bar on the batch's time line –
// grey while it waited for a free place (the limits), then its run; the parts carry the batch id and their number.
interface BatchGroup {
  parent: McpLogEntry;
  parts: McpLogEntry[];
  /** Start of the time line (the run_parallel call) and its length, ms */
  start: number;
  span: number;
}
interface TaskRow {
  task: TaskGroup;
  /** Calls the filter shows */
  shown: number;
}
interface ListRow {
  e: McpLogEntry;
  /** Inside a task: no client column */
  inTask?: boolean;
  /** A part shown under its batch */
  part: boolean;
  group?: BatchGroup;
}
/** Batches the user folded (by the run_parallel call's id) */
const folded = ref(new Set<string>());
function fold(e: McpLogEntry) {
  const next = new Set(folded.value);
  if (next.has(e.id)) next.delete(e.id);
  else next.add(e.id);
  folded.value = next;
}
const endOf = (e: McpLogEntry) => e.time + (e.ms ?? Math.max(0, act.now - e.time));
/** List or by task – remembered */
const byTask = computed(() => st.ui("activityView") === "tasks");
watch(byTask, (on) => (act.byTask = on), { immediate: true });
const overviewOn = computed(() => st.ui("activityOverviewHidden") !== true);
/** Tasks the user folded or opened; the others: the latest one is open */
const taskOpen = ref(new Map<string, boolean>());
const isOpen = (key: string, index: number) => taskOpen.value.get(key) ?? (index === 0 || act.filter.moment !== null);
const listRows = computed<(ListRow | TaskRow)[]>(() => {
  if (!byTask.value) return rowsOf(act.rows);
  const shown = new Map<string, McpLogEntry[]>();
  for (const e of act.rows) shown.set(taskKey(e), [...(shown.get(taskKey(e)) ?? []), e]);
  const out: (ListRow | TaskRow)[] = [];
  groupTasks(act.source)
    .filter((t) => shown.has(t.key))
    .forEach((task, index) => {
      const calls = shown.get(task.key) ?? [];
      out.push({ task, shown: calls.length });
      if (isOpen(task.key, index)) out.push(...rowsOf(calls).map((r) => ({ ...r, inTask: true })));
    });
  return out;
});
function toggleTask(key: string, index: number) {
  taskOpen.value = new Map(taskOpen.value).set(key, !isOpen(key, index));
}
const taskIndex = computed(() => new Map(listRows.value.filter((r): r is TaskRow => "task" in r).map((r, i) => [r.task.key, i])));
const shortTime = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
const taskTime = (t: TaskGroup) => `${shortTime(t.from)}–${t.running ? "now" : shortTime(t.to)}`;
const taskTip = (t: TaskGroup) =>
  t.session === 0
    ? "What you did on this page"
    : t.reported
      ? `Session ${t.session} – one message of yours and what the assistant did for it`
      : `Session ${t.session} – the assistant reported no task for these calls, so they are grouped by session`;
const strip = (t: TaskGroup) => t.calls.slice(0, 18).reverse();

function rowsOf(rows: McpLogEntry[]): ListRow[] {
  const shown = new Set(rows.map((e) => e.id));
  // grouped before the filter: a batch that matches shows all its calls
  const { parts, parent } = groupBatches(act.source);
  const out: ListRow[] = [];
  for (const e of rows) {
    const call = parent.get(e.id);
    if (call && shown.has(call.id)) continue;
    const list = parts.get(e.id) ?? [];
    if (!list.length) {
      out.push({ e, part: false });
      continue;
    }
    const end = Math.max(endOf(e), ...list.map(endOf));
    const group: BatchGroup = { parent: e, parts: list, start: e.time, span: Math.max(1000, end - e.time) };
    out.push({ e, part: false, group });
    if (!folded.value.has(e.id)) for (const p of list) out.push({ e: p, part: true, group });
  }
  return out;
}
/** Calls of a batch: the logged count, else the parts seen */
const callsOf = (g: BatchGroup) => Number(g.parent.details?.calls ?? 0) || g.parts.length;
const doneOf = (g: BatchGroup) => g.parts.filter((p) => !isRunning(p)).length;
const groupRunning = (g: BatchGroup) => g.parts.some(isRunning) || doneOf(g) < callsOf(g);
/** The bar of a part: where it starts, how long it waited, how long it ran (percent of the batch's time line) */
function barOf(g: BatchGroup, e: McpLogEntry) {
  const pct = (ms: number) => `${Math.max(0, Math.min(100, (ms / g.span) * 100))}%`;
  const offset = e.time - g.start;
  const total = endOf(e) - e.time;
  const waited = Math.min(total, e.waitedMs ?? 0);
  return {
    wait: waited ? { left: pct(offset), width: pct(waited) } : null,
    run: { left: pct(offset + waited), width: pct(Math.max(total - waited, g.span / 200)) },
  };
}
const barClass = (e: McpLogEntry) => (isRunning(e) ? "run" : e.status === "ok" ? "ok" : statusClass(e));
const ticks = (g: BatchGroup) => {
  const step = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600].find((s) => g.span / 1000 / s <= 6) ?? 600;
  return Array.from({ length: Math.floor(g.span / 1000 / step) + 1 }, (_, i) => ({ left: `${((i * step * 1000) / g.span) * 100}%`, text: `${i * step} s` }));
};
const chips = computed(() => CHIPS.filter((c) => act.counts[c.id] > 0 || act.filter.chip === c.id));
const countText = computed(() => {
  const n = act.rows.length;
  if (!isFiltered(act.filter)) return `${act.counts.all} call(s)`;
  // a day is loaded in pages: "200+" until all of it is here
  return `${n}${act.view !== "live" && !act.dayComplete ? "+" : ""} of ${act.counts.all} calls`;
});
async function doDelete() {
  confirmDelete.value = false;
  await act.deleteLog();
}
</script>

<template>
  <div class="d-col d-grow" style="min-height: 0">
    <div class="d-row head">
      <span class="d-row live-dot" :class="{ on: recording }" v-dtip="recording ? 'Every tool call of your AI assistants shows up here as it happens – requests only, never the answers' : null">
        <span class="dot" />{{ recording ? "Live" : "Off" }}
      </span>
      <span class="d-caption d-muted d-ellipsis">
        {{ logFiles ? `Log files kept ${logDays === 1 ? "for today only" : `${logDays} days`}` : "In memory only – no log files" }}
      </span>
      <button class="d-link d-caption" v-dtip="'Log files and how long they are kept: AI Assistants → Access'" @click="openLogSettings">Log Settings…</button>
      <span class="d-grow" />
      <button v-if="act.view !== 'live'" class="d-link d-caption" @click="st.setUi('activityOverviewHidden', overviewOn)">{{ overviewOn ? "Hide Overview" : "Show Overview" }}</button>
      <button v-if="running.length > 1" class="d-btn d-danger" v-dtip="'Stops every running call – the assistants get “Cancelled by the user”'" @click="stopAll"><Icon name="stop" :size="11" />Stop All ({{ running.length }})</button>
      <Segmented :model-value="byTask ? 'tasks' : 'list'" :options="[{ value: 'list', label: 'List' }, { value: 'tasks', label: 'Tasks' }]" @update:model-value="st.setUi('activityView', $event)" />
      <select v-if="state?.files.length" class="d-input" :value="act.view" v-dtip="'Live: this session as it happens · a day: the log file of that day'" @change="act.showDay(($event.target as HTMLSelectElement).value)">
        <option value="live">Live</option>
        <option v-for="f in state?.files ?? []" :key="f.day" :value="f.day">{{ dayLabel(f.day) }} · {{ sizeText(f.bytes) }}</option>
      </select>
      <button v-if="act.view === 'live'" class="d-btn" :class="{ 'd-primary': act.paused }" v-dtip="act.paused ? 'Show new calls again' : 'Freeze the list (recording goes on)'" @click="act.togglePause()">
        {{ act.paused ? `Resume${act.newWhilePaused ? ` (${act.newWhilePaused} new)` : ""}` : "Pause" }}
      </button>
      <button v-if="!standalone" class="d-icon-btn" v-dtip="'Open in its own window – activity and connections side by side'" aria-label="Open in Window" @click="openWindow"><Icon name="window" :size="14" /></button>
      <button v-if="logFiles || state?.files.length" class="d-icon-btn" v-dtip="`Open the log folder (${state?.folder ?? ''})`" aria-label="Open Log Folder" @click="act.openFolder()"><Icon name="folder" :size="14" /></button>
      <button class="d-icon-btn" :disabled="!state?.files.length && !act.live.length" v-dtip="state?.files.length ? `Delete the log (${sizeText(totalBytes)})` : 'Clear the calls shown here'" aria-label="Delete Log" @click="confirmDelete = true"><Icon name="trash" :size="14" /></button>
    </div>


    <div v-if="state && !recording && !act.live.length && act.view === 'live'" class="d-center d-col off">
      <Icon name="eye" :size="22" class="d-muted" />
      <strong>AI assistant access is off</strong>
      <span class="d-muted">
        Allow AI assistants (Claude, Grok Build) in AI Assistants → Access – then this page shows live which tools they call through
        MoleCP: the SQL they send, what they search, which files they read and which remote MCP tools they use – never the
        answers.
      </span>
      <button class="d-btn" @click="openLogSettings">Show Access</button>
    </div>

    <template v-else>
      <McpFlow v-if="act.view === 'live'" />
      <ActivityOverview v-else-if="overviewOn && act.overview" :data="act.overview" />
      <div class="d-row filters">
        <button class="quick" :aria-pressed="!act.filter.chip" @click="act.setChip(null)">All <i>{{ act.counts.all }}</i></button>
        <button v-for="c in chips" :key="c.id" class="quick" :class="c.id" :aria-pressed="act.filter.chip === c.id" v-dtip="c.tip" @click="act.setChip(act.filter.chip === c.id ? null : c.id)">
          <Icon :name="c.icon" :size="11" />{{ c.label }} <i>{{ act.counts[c.id] }}</i>
        </button>
        <input :value="act.filter.text" class="d-input d-grow text" placeholder="Filter (tool, server, SQL, path, error…)" aria-label="Filter" @input="act.setText(($event.target as HTMLInputElement).value)" />
        <button v-if="act.filter.hour !== null" class="chip" v-dtip="'Remove this filter'" @click="act.pickHour(null)">{{ act.filter.hour }}:00–{{ act.filter.hour + 1 }}:00<Icon name="x" :size="10" /></button>
        <button v-if="act.filter.request !== null" class="chip" v-dtip="'Remove this filter'" @click="act.pickRequest(null)">Same request<Icon name="x" :size="10" /></button>
        <button v-if="act.filter.moment !== null" class="chip" v-dtip="'Remove this filter'" @click="act.showCall(null)">One call<Icon name="x" :size="10" /></button>
        <button v-for="c in act.filter.clients" :key="`c-${c}`" class="chip" v-dtip="'Remove this filter'" @click="act.unpick('client', c)">
          <Icon name="window" :size="11" />{{ c }}<Icon name="x" :size="10" />
        </button>
        <button v-for="t in act.filter.targets" :key="`t-${t}`" class="chip" v-dtip="'Remove this filter'" @click="act.unpick('target', t)">
          {{ targetKeyTitle(t) }}<Icon name="x" :size="10" />
        </button>
        <button v-if="isFiltered(act.filter)" class="d-link d-caption" @click="act.clearFilter()">Clear filter</button>
        <span class="d-caption d-muted count">{{ countText }}</span>
      </div>
      <div class="d-grow list">
        <template v-for="row in listRows" :key="'task' in row ? row.task.key : row.e.id">
        <button
          v-if="'task' in row"
          class="task"
          :aria-expanded="isOpen(row.task.key, taskIndex.get(row.task.key) ?? 0)"
          v-dtip="taskTip(row.task)"
          @click="toggleTask(row.task.key, taskIndex.get(row.task.key) ?? 0)"
        >
          <span class="d-muted">{{ isOpen(row.task.key, taskIndex.get(row.task.key) ?? 0) ? "▾" : "▸" }}</span>
          <span class="who d-ellipsis"><strong>{{ row.task.client || "AI assistant" }}</strong> <span class="d-caption d-muted">{{ taskTime(row.task) }}{{ row.task.reported || row.task.session === 0 ? "" : " · whole session" }}</span></span>
          <span class="on">
            <span v-for="t in row.task.targets.slice(0, 3)" :key="t.kind + t.name" class="pill"><Icon :name="KIND_ICON[t.kind] ?? 'ellipsis'" :size="10" /><span class="d-ellipsis">{{ t.name }}</span></span>
            <span v-if="row.task.targets.length > 3" class="pill">+{{ row.task.targets.length - 3 }}</span>
          </span>
          <span class="strip" aria-hidden="true"><i v-for="c in strip(row.task)" :key="c.id" :class="isRunning(c) ? 'run' : statusClass(c)" /></span>
          <span class="d-caption calls">{{ row.shown < row.task.calls.length ? `${row.shown} of ` : "" }}{{ row.task.calls.length }} call(s)</span>
          <span v-if="row.task.running" class="status d-row"><span class="d-spinner" />running</span>
          <span v-else class="status" :class="row.task.problems ? 'warn' : 'ok'">{{ row.task.problems ? `${row.task.problems} not OK` : "OK" }}</span>
        </button>
        <div
          v-for="{ e, part, group, inTask } in 'task' in row ? [] : [row]"
          :key="e.id"
          class="entry"
          :class="{ open: act.expanded === e.id, hl: act.hovered(e), part, batch: !part && !!group, intask: inTask }"
          @contextmenu="openMenu($event, e)"
        >
          <div v-if="part && group && group.parts[0] === e" class="d-row axis d-caption d-muted">
            <span class="time" /><span class="tool" /><span class="target" />
            <span class="bar"><span v-for="t in ticks(group)" :key="t.text" class="tick" :style="{ left: t.left }">{{ t.text }}</span></span>
            <span class="status" /><span class="bytes" /><span class="dur" />
          </div>
          <div class="d-row line" @click="toggle(e)">
            <template v-if="part && group">
              <span class="d-caption d-muted time">#{{ e.part }}</span>
              <span class="tool d-row" :title="e.tool"><Icon :name="KIND_ICON[e.kind] ?? 'ellipsis'" :size="13" class="d-muted" /><span class="d-ellipsis">{{ toolText(e) }}</span></span>
              <span class="d-caption target d-ellipsis">{{ targetText(e) }}</span>
              <span class="bar" v-dtip="e.waitedMs ? `Waited ${durationText(e.waitedMs)} for a free place (limits of parallel calls), then ran ${durationText((e.ms ?? 0) - e.waitedMs)}` : null">
                <span v-if="barOf(group, e).wait" class="seg wait" :style="barOf(group, e).wait!" />
                <span class="seg" :class="barClass(e)" :style="barOf(group, e).run" />
              </span>
            </template>
            <template v-else>
            <span class="d-caption d-muted time">{{ timeText(e.time) }}</span>
            <span v-if="!inTask" class="d-caption client d-ellipsis" :title="`${clientTitle(e)} · session ${e.session}`">{{ clientTitle(e) }}</span>
            <span class="tool d-row" :title="e.tool">
              <button v-if="group" class="fold" :aria-label="folded.has(e.id) ? 'Show the calls' : 'Hide the calls'" v-dtip="folded.has(e.id) ? 'Show the calls of this batch' : 'Hide the calls of this batch'" @click.stop="fold(e)">{{ folded.has(e.id) ? "▸" : "▾" }}</button>
              <Icon v-else :name="KIND_ICON[e.kind] ?? 'ellipsis'" :size="13" class="d-muted" />
              <span class="d-ellipsis">{{ group ? `Batch · ${callsOf(group)} calls` : toolText(e) }}</span>
            </span>
            <span class="d-caption target d-ellipsis">{{ group ? `${new Set(group.parts.map((p) => p.target ?? p.tool)).size} target(s)` : targetText(e) }}</span>
            <span class="request d-ellipsis" :class="{ mono: e.kind === 'database' || e.kind === 'remote' || e.kind === 'api' || e.kind === 'logs' || e.kind === 'batch' }">{{ e.request ?? "" }}</span>
            <span v-if="group" class="prog" v-dtip="`${doneOf(group)} of ${callsOf(group)} calls finished`"><span :style="{ width: `${(doneOf(group) / callsOf(group)) * 100}%` }" /></span>
            </template>
            <span class="acts d-row">
              <button v-if="hasSql(e)" class="d-icon-btn" :disabled="isCut(e)" v-dtip="openTip(e)" aria-label="Open in Query" @click.stop="openInQuery(e)">
                <DIcon name="open-query" :size="12" />
              </button>
              <button v-else-if="hasKeyGroup(e)" class="d-icon-btn" v-dtip="OPEN_DATA_TIP" aria-label="Open in Data" @click.stop="openInData(e)">
                <DIcon name="open-query" :size="12" />
              </button>
              <button v-if="e.request" class="d-icon-btn" v-dtip="copyTip(e)" :aria-label="hasSql(e) ? 'Copy SQL' : 'Copy Request'" @click.stop="copyRequest(e)">
                <DIcon :name="copied === e.id ? 'check' : 'copy'" :size="12" />
              </button>
              <button class="d-icon-btn" v-dtip="'Actions for this call'" aria-label="Actions" @click.stop="openMenu($event, e)"><Icon name="ellipsis" :size="12" /></button>
            </span>
            <span v-if="!part && group && groupRunning(group)" class="status d-row"><span class="d-spinner" />{{ doneOf(group) }}/{{ callsOf(group) }} done</span>
            <span v-else-if="isRunning(e)" class="status d-row"><span class="d-spinner" />{{ stopping.has(e.id) ? "stopping…" : "running" }}</span>
            <span v-else class="status" :class="statusClass(e)" v-dtip="e.error ?? null">{{ act.undone.has(e.id) ? "Undone" : (STATUS_TEXT[e.status] ?? e.status) }}</span>
            <span class="d-caption d-muted d-num bytes" v-dtip="e.bytes !== undefined ? 'Size of the answer (its content is not recorded)' : null">{{ e.bytes !== undefined ? bytesText(e.bytes) : "" }}</span>
            <span v-if="stoppable(e)" class="dur d-row stop-cell">
              <button v-if="!stopping.has(e.id)" class="d-icon-btn stop" v-dtip="'Stop this call – the assistant gets “Cancelled by the user”'" aria-label="Stop" @click.stop="stop(e)">
                <Icon name="stop" :size="11" filled />
              </button>
            </span>
            <span v-else class="d-caption d-muted d-num dur">{{ durationText(e.ms) }}</span>
          </div>
          <div v-if="act.expanded === e.id" class="detail">
            <div v-if="reasonOf(e)" class="why">
              <Icon :name="reasonOf(e)!.icon" :size="15" /><span class="d-grow"><strong>{{ reasonOf(e)!.title }}</strong><br />{{ reasonOf(e)!.text }}</span>
              <button v-if="reasonOf(e)!.action === 'rule'" class="d-btn" @click="showExcluded(e)"><DIcon name="table" :size="12" />Show in Data Catalog</button>
              <button v-else-if="reasonOf(e)!.action === 'review'" class="d-btn" @click="showExcluded(e)"><Icon name="plug" :size="12" />Show in Sources</button>
              <button v-else-if="reasonOf(e)!.action === 'askAgain' && e.connection" class="d-btn" @click="askAgain(e.connection)"><Icon name="undo" :size="12" />Let It Ask Again</button>
            </div>
            <pre v-if="e.error" class="selectable error">{{ e.error }}</pre>
            <ActivityChange v-if="e.change" :entry="e" />
            <pre v-else-if="e.request" class="selectable">{{ e.request }}</pre>
            <div v-if="hasSql(e)" class="d-row wrap" style="gap: 8px">
              <button
                class="d-btn"
                :disabled="isCut(e)"
                v-dtip="isCut(e) ? openTip(e) : 'Copy the SQL into a temporary query tab of this database in the Data tab (not saved unless you keep it)'"
                @click="openInQuery(e)"
              >
                <DIcon name="open-query" :size="12" />Open in Query
              </button>
              <button class="d-btn" v-dtip="copyTip(e)" @click="copyRequest(e)">
                <DIcon :name="copied === e.id ? 'check' : 'copy'" :size="12" />{{ copied === e.id ? "Copied" : "Copy SQL" }}
              </button>
              <button v-if="canAddRule(e)" class="d-btn" @click="ruleFor = e"><Icon name="eyeOff" :size="12" />Add Data Rule…</button>
            </div>
            <div v-else-if="hasKeyGroup(e)" class="d-row" style="gap: 8px">
              <button class="d-btn" v-dtip="OPEN_DATA_TIP" @click="openInData(e)"><DIcon name="open-query" :size="12" />Open in Data</button>
            </div>
            <div v-if="e.connection" class="d-row wrap" style="gap: 8px">
              <template v-if="isBlocked(e)">
                <span class="d-caption warn">{{ e.connection }} is blocked for AI assistants</span>
                <button class="d-btn" @click="allowAgain(e.connection)"><Icon name="lockOpen" :size="12" />Allow Again</button>
              </template>
              <template v-else>
                <button class="d-btn" v-dtip="'Assistants ask again; tunnels they opened for this task are closed'" @click="endAccess(e.connection)"><Icon name="stop" :size="12" />End AI Access</button>
                <button class="d-btn d-danger" v-dtip="'Refused without a dialog, even while the tunnel is up – only on this computer'" @click="block(e.connection)"><Icon name="lock" :size="12" />Block for AI Assistants</button>
              </template>
              <button class="d-btn" @click="showConnection(e.connection)"><Icon name="rack" :size="12" />Open Connection</button>
            </div>
            <div class="d-caption kv">
              <template v-for="(value, key) in e.details ?? {}" :key="key">
                <span class="d-muted">{{ DETAIL_LABEL[key] ?? key }}</span><span class="selectable">{{ key === "size" || key === "transferred" ? sizeText(Number(value)) : value }}</span>
              </template>
              <template v-if="e.batch"><span class="d-muted">Batch</span><span>{{ e.batch }}{{ e.part !== undefined ? ` · call ${e.part}` : "" }}</span></template>
              <template v-if="e.waitedMs"><span class="d-muted">Waited</span><span>{{ durationText(e.waitedMs) }} for a free place (limits of parallel calls) – part of the duration</span></template>
              <span class="d-muted">Client</span><span>{{ clientTitle(e) }} (session {{ e.session }})</span>
              <span v-if="e.bytes !== undefined" class="d-muted">Answer</span><span v-if="e.bytes !== undefined">{{ bytesText(e.bytes) }} ({{ e.bytes.toLocaleString() }} bytes – content not recorded)</span>
              <span class="d-muted">Started</span><span>{{ new Date(e.time).toLocaleString() }}</span>
            </div>
          </div>
        </div>
        </template>
        <div v-if="!listRows.length" class="d-center d-muted d-caption" style="padding: 24px">
          {{ isFiltered(act.filter) ? "No calls match this filter." : act.view === "live" ? (recording ? "No calls yet – ask your AI assistant something that needs MoleCP. Every call shows up here as it happens." : "No calls recorded in this session.") : "No calls on this day." }}
        </div>
        <button v-if="act.view !== 'live' && !act.dayComplete && act.rows.length" class="d-link d-caption more" @click="act.more()">Show older calls</button>
      </div>
    </template>

    <ActivityRuleDialog v-if="ruleFor" :entry="ruleFor" @close="ruleFor = null" />
    <DModal v-if="confirmDelete" :width="380" @close="confirmDelete = false">
      <div class="d-col" style="gap: 10px">
        <strong>Delete the MCP activity log?</strong>
        <span class="d-muted">Deletes every day file ({{ sizeText(totalBytes) }}) and the calls shown here. New calls keep showing up live. This cannot be undone.</span>
        <div class="d-row" style="gap: 8px; justify-content: flex-end">
          <button class="d-btn" @click="confirmDelete = false">Cancel</button>
          <button class="d-btn d-primary" @click="doDelete"><Icon name="trash" :size="12" />Delete</button>
        </div>
      </div>
    </DModal>
  </div>
</template>

<style scoped>
.head { flex: none; gap: 12px; padding: 8px 14px; border-bottom: 1px solid var(--d-line); }
.filters { flex: none; gap: 6px; flex-wrap: wrap; padding: 6px 14px; border-bottom: 1px solid var(--d-line); }
.chip { display: inline-flex; align-items: center; gap: 4px; border: 1px solid var(--d-accent); color: var(--d-accent); background: none; border-radius: 10px; padding: 0 8px; font: inherit; font-size: 11px; white-space: nowrap; cursor: pointer; }
.chip:hover { background: var(--d-accent-soft); }
.filters .text { min-width: 150px; }
.filters .count { white-space: nowrap; }
.quick { display: inline-flex; align-items: center; gap: 4px; height: 22px; border: 1px solid var(--d-line); border-radius: 11px; background: var(--d-control); color: var(--d-fg); padding: 0 9px; font: inherit; font-size: 11.5px; white-space: nowrap; cursor: pointer; }
.quick:hover { border-color: var(--d-accent); }
.quick i { font-style: normal; color: var(--d-muted); font-variant-numeric: tabular-nums; }
.quick.problems :deep(svg), .quick.problems i { color: var(--d-error); }
.quick[aria-pressed="true"] { background: var(--d-accent-soft); border-color: var(--d-accent); color: var(--d-accent); font-weight: 600; }
/* a task and its calls */
.task { display: flex; align-items: center; gap: 9px; width: 100%; min-width: 0; border: none; border-bottom: 1px solid var(--d-line); background: var(--d-side); color: inherit; font: inherit; text-align: left; padding: 6px 8px; cursor: pointer; }
.task:hover { background: var(--d-hover); }
.task .who { flex: 1 1 200px; }
.task .on { flex: 1 1 220px; min-width: 0; display: flex; gap: 5px; overflow: hidden; }
.pill { display: inline-flex; align-items: center; gap: 4px; min-width: 0; max-width: 150px; border: 1px solid var(--d-line); border-radius: 5px; background: var(--d-control); padding: 1px 6px; font-size: 11px; white-space: nowrap; }
.strip { flex: none; display: flex; gap: 2px; width: 108px; }
.strip i { flex: 1; max-width: 7px; height: 11px; border-radius: 2px; background: var(--d-accent); opacity: 0.5; }
.strip i.warn { background: var(--d-orange); opacity: 1; }
.strip i.bad { background: var(--d-error); opacity: 1; }
.strip i.run { background: var(--d-line); opacity: 1; }
.task .calls { flex: none; min-width: 60px; text-align: right; }
.entry.intask { padding-left: 20px; }
.why { display: flex; gap: 9px; align-items: flex-start; padding: 8px 10px; border-radius: 7px; background: var(--d-side); line-height: 1.45; }
.why > :deep(svg:first-child) { margin-top: 2px; color: var(--d-orange); }
.why .d-btn { align-self: center; flex: none; }
.wrap { flex-wrap: wrap; }
.warn { color: var(--d-orange); }
/* rows of the flow node under the mouse */
.entry.hl { outline: 1.5px solid var(--d-accent); outline-offset: -1px; border-radius: 4px; background: var(--d-accent-soft); }
/* "Live" light: green and pulsing while recording */
.live-dot { gap: 6px; font-weight: 600; font-size: 12px; flex: none; color: var(--d-muted); }
.live-dot .dot { width: 8px; height: 8px; border-radius: 50%; background: currentColor; }
.live-dot.on { color: var(--d-ok, #34c759); }
@media (prefers-reduced-motion: no-preference) {
  .live-dot.on .dot { animation: live-pulse 1.6s ease-in-out infinite; }
}
@keyframes live-pulse { 50% { opacity: 0.35; } }
.off { gap: 8px; padding: 30px; max-width: 560px; margin: 0 auto; text-align: center; line-height: 1.45; }
.list { overflow-y: auto; padding: 0 14px 10px; }
.entry { border-bottom: 1px solid var(--d-line); }
.line { gap: 10px; padding: 5px 0; cursor: pointer; }
.line:hover { background: var(--d-row-hover, rgba(127, 127, 127, 0.06)); }
.time { flex: none; width: 62px; font-variant-numeric: tabular-nums; }
.client { flex: none; width: 92px; }
.tool { flex: none; width: 140px; gap: 5px; font-size: 12px; min-width: 0; white-space: nowrap; }
.target { flex: none; width: 130px; color: var(--d-muted); }
.request { flex: 1; min-width: 0; font-size: 12px; }
/* open / copy without opening the row – fixed width keeps the columns aligned */
.acts { flex: none; width: 70px; gap: 0; justify-content: flex-end; }
.acts .d-icon-btn { height: 18px; padding: 1px 3px; }
.mono { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 11px; }
.status { flex: none; width: 76px; gap: 5px; font-size: 11px; white-space: nowrap; }
.status.ok { color: var(--d-ok); }
.status.warn { color: var(--d-orange); }
.status.bad { color: var(--d-error); }
.stop-cell { justify-content: flex-end; }
.stop-cell .stop { height: 18px; padding: 1px 3px; color: var(--d-error); }
.dur { flex: none; width: 52px; text-align: right; }
.bytes { flex: none; width: 58px; text-align: right; }
/* parallel calls (ADR 0068): the batch row, its parts with a time line */
.entry.batch { background: var(--d-accent-soft); }
.entry.batch .tool { font-weight: 600; }
.entry.part .line { padding-left: 24px; }
.entry.part .time { width: 38px; }
.fold { border: none; background: none; padding: 0 2px; color: var(--d-muted); font: inherit; cursor: pointer; }
.bar { position: relative; flex: 1; min-width: 0; height: 10px; }
.bar .seg { position: absolute; top: 1px; height: 8px; border-radius: 4px; min-width: 3px; }
.bar .seg.ok { background: var(--d-ok); }
.bar .seg.warn { background: var(--d-orange); }
.bar .seg.bad { background: var(--d-error); }
.bar .seg.wait { background: var(--d-line); }
.bar .seg.run { background: repeating-linear-gradient(90deg, var(--d-accent) 0 6px, var(--d-accent-soft) 6px 12px); }
.axis { padding: 4px 0 0 24px; gap: 10px; }
.axis .time { width: 38px; flex: none; }
.axis .bar { height: 14px; }
.axis .tick { position: absolute; top: 0; transform: translateX(-50%); font-size: 10px; white-space: nowrap; }
.axis .tick:first-child { transform: none; }
.prog { flex: none; width: 90px; height: 6px; border-radius: 3px; background: var(--d-line); overflow: hidden; }
.prog > span { display: block; height: 100%; background: var(--d-accent); }
.detail { padding: 2px 0 10px 72px; display: flex; flex-direction: column; gap: 6px; }
.detail pre.error { color: var(--d-error); border-left: 2px solid var(--d-error); }
.detail pre { margin: 0; padding: 8px 10px; border-radius: 6px; background: var(--d-side); font-size: 11px; white-space: pre-wrap; word-break: break-word; max-height: 260px; overflow: auto; }
.kv { display: grid; grid-template-columns: max-content 1fr; gap: 2px 12px; }
.more { display: block; margin: 10px auto; }
.selectable { user-select: text; }
/* narrow window: client and target are in the detail and the flow view */
@media (max-width: 760px) {
  .client, .target, .strip, .task .on { display: none; }
  .detail { padding-left: 0; }
}
</style>
