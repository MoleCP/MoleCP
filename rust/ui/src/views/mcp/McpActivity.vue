<script setup lang="ts">
// Activity tab / window (ADR 0040): what AI assistants do through MoleCP – live whenever MCP access is on (memory
// only; log files are optional – AI Assistants → Access, addendum 2026-11-30), the data flow view (McpFlow) and the list: time, client, tool, target, request, status, duration; a row opens to
// the full request, the error text of a failed call and what the app executed (database, approval, file size +
// SHA-256); the answer's size in bytes is a column. SQL of a database call opens as a temporary tab in the Data tab's
// Query pane ("Open in Query" – data_query_open); row buttons open / copy the request without opening the row. Requests and outcome only –
// answers are never recorded. Older days come from the day files (paged) while log files exist.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, type McpLogEntry } from "../../lib/api";
import { groupBatches } from "../../lib/mcpBatches";
import { copyText, dataApi, errorText } from "../../lib/api-data";
import { vDtip } from "../../components/data/tooltip";
import { bytesText, clientTitle, isRunning, targetKeyTitle, targetTitle, useMcpActivity } from "../../stores/mcpActivity";
import { useSettings } from "../../stores/settings";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import { goTo } from "../../stores/navigation";
import DIcon from "../../components/data/DIcon.vue";
import DModal from "../../components/data/DModal.vue";
import Icon from "../../components/ui/Icon.vue";
import type { IconName } from "../../components/ui/Icon.vue";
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
interface ListRow {
  e: McpLogEntry;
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
const listRows = computed<ListRow[]>(() => {
  const rows = act.rows;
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
});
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
function clearFilter() {
  act.filter = { clients: [], targets: [], text: "" };
}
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
      <div class="d-row filters">
        <input v-model="act.filter.text" class="d-input d-grow" placeholder="Filter (tool, server, SQL, path…)" />
        <button v-for="c in act.filter.clients" :key="`c-${c}`" class="chip" v-dtip="'Remove this filter'" @click="act.unpick('client', c)">
          <Icon name="window" :size="11" />{{ c }}<Icon name="x" :size="10" />
        </button>
        <button v-for="t in act.filter.targets" :key="`t-${t}`" class="chip" v-dtip="'Remove this filter'" @click="act.unpick('target', t)">
          {{ targetKeyTitle(t) }}<Icon name="x" :size="10" />
        </button>
        <button v-if="act.filter.clients.length || act.filter.targets.length || act.filter.text" class="d-link d-caption" @click="clearFilter">Clear filter</button>
        <span class="d-caption d-muted">{{ act.rows.length }} call(s)</span>
      </div>
      <div class="d-grow list">
        <div
          v-for="{ e, part, group } in listRows"
          :key="e.id"
          class="entry"
          :class="{ open: act.expanded === e.id, hl: act.hovered(e), part, batch: !part && !!group }"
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
            <span class="d-caption client d-ellipsis" :title="`${clientTitle(e)} · session ${e.session}`">{{ clientTitle(e) }}</span>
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
            </span>
            <span v-if="!part && group && groupRunning(group)" class="status d-row"><span class="d-spinner" />{{ doneOf(group) }}/{{ callsOf(group) }} done</span>
            <span v-else-if="isRunning(e)" class="status d-row"><span class="d-spinner" />{{ stopping.has(e.id) ? "stopping…" : "running" }}</span>
            <span v-else class="status" :class="statusClass(e)" v-dtip="e.error ?? null">{{ STATUS_TEXT[e.status] ?? e.status }}</span>
            <span class="d-caption d-muted d-num bytes" v-dtip="e.bytes !== undefined ? 'Size of the answer (its content is not recorded)' : null">{{ e.bytes !== undefined ? bytesText(e.bytes) : "" }}</span>
            <span v-if="stoppable(e)" class="dur d-row stop-cell">
              <button v-if="!stopping.has(e.id)" class="d-icon-btn stop" v-dtip="'Stop this call – the assistant gets “Cancelled by the user”'" aria-label="Stop" @click.stop="stop(e)">
                <Icon name="stop" :size="11" filled />
              </button>
            </span>
            <span v-else class="d-caption d-muted d-num dur">{{ durationText(e.ms) }}</span>
          </div>
          <div v-if="act.expanded === e.id" class="detail">
            <pre v-if="e.error" class="selectable error">{{ e.error }}</pre>
            <pre v-if="e.request" class="selectable">{{ e.request }}</pre>
            <div v-if="hasSql(e)" class="d-row" style="gap: 8px">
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
            </div>
            <div v-else-if="hasKeyGroup(e)" class="d-row" style="gap: 8px">
              <button class="d-btn" v-dtip="OPEN_DATA_TIP" @click="openInData(e)"><DIcon name="open-query" :size="12" />Open in Data</button>
            </div>
            <div v-if="e.status === 'excluded' && e.kind === 'database'" class="d-row" style="gap: 8px">
              <span>Refused by a data rule – the assistant was only told that it is not available.</span>
              <button class="d-btn" @click="openCatalog(e)"><DIcon name="table" :size="12" />Show in Data Catalog</button>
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
        <div v-if="!listRows.length" class="d-center d-muted d-caption" style="padding: 24px">
          {{ act.view === "live" ? (recording ? "No calls yet – ask your AI assistant something that needs MoleCP. Every call shows up here as it happens." : "No calls recorded in this session.") : "No calls on this day." }}
        </div>
        <button v-if="act.view !== 'live' && !act.dayComplete && act.rows.length" class="d-link d-caption more" @click="act.more()">Show older calls</button>
      </div>
    </template>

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
.filters { flex: none; gap: 8px; padding: 6px 14px; border-bottom: 1px solid var(--d-line); }
.chip { display: inline-flex; align-items: center; gap: 4px; border: 1px solid var(--d-accent); color: var(--d-accent); background: none; border-radius: 10px; padding: 0 8px; font: inherit; font-size: 11px; white-space: nowrap; cursor: pointer; }
.chip:hover { background: var(--d-accent-soft); }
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
.acts { flex: none; width: 48px; gap: 0; justify-content: flex-end; }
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
  .client, .target { display: none; }
  .detail { padding-left: 0; }
}
</style>
