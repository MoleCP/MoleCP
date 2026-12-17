<script setup lang="ts">
// Data tab → a log (ADR 0062): time window, conditions and text run on the server where it offers jq (else they are
// prefiltered there and checked here); "Rows" shows the newest matching lines, "Group by" counts over the whole window
// – the complete evaluation ("which IP sees a 404 most often?"). Sorting applies to the loaded rows. The status line
// names what was scanned and transferred and every limit that cut the result. The Data tab has a session of its own:
// reading a log here never counts as access for AI assistants. "Live" follows the end of the current file (LogLive).
import { computed, nextTick, ref, watch } from "vue";
import { api, type LogCondition, type LogRunArgs, type LogRunView } from "../../lib/api";
import { useBrowser } from "./browserKey";
import { vDtip } from "./tooltip";
import DIcon from "./DIcon.vue";
import LogLive from "./LogLive.vue";

const props = defineProps<{ id: string }>();
const browser = useBrowser();

// the log's state lives in the browser store: the sidebar shows its fields and files (ADR 0062)
const state = computed(() => browser.logState);
const busy = ref<string | null>(null);
const error = ref<string | null>(null);
const result = ref<LogRunView | null>(null);
const resultKind = ref<"search" | "aggregate">("search");

const view = ref<"search" | "aggregate" | "live">("search");
const liveView = ref<InstanceType<typeof LogLive> | null>(null);
/** The live view's arguments: the conditions and text (no window, no limit). */
const liveArgs = (): LogRunArgs => {
  const a = args("search");
  delete a.from;
  delete a.to;
  delete a.limit;
  return a;
};
/** Return in the text or a value field: Run, or restart the live view with the new conditions. */
function submit() {
  if (view.value === "live") void liveView.value?.start();
  else void run();
}
const window_ = ref("24h");
const from = ref("");
const to = ref("");
const text = ref("");
interface CondRow { field: string; op: LogCondition["op"]; value: string }
const conditions = ref<CondRow[]>([]);
const groupBy = ref<string[]>([""]);
const bucket = ref<"" | "minute" | "hour" | "day">("");
const metric = ref<NonNullable<LogRunArgs["metric"]>>("count");
const metricField = ref("");
const top = ref(20);
const limit = ref(500);

watch(
  () => props.id,
  () => {
    error.value = null;
    result.value = null;
  },
);

const fields = computed(() => state.value?.source.catalog?.fields.map((f) => f.name) ?? []);
const timeField = computed(() => state.value?.source.catalog?.timeField ?? null);

const connect = () => void browser.logConnect();
const disconnect = () => void browser.logDisconnect();

/** A typed value: numbers stay numbers, `true` / `false` booleans, lists for `in`. */
function typed(v: string, op: LogCondition["op"]): unknown {
  const one = (t: string): unknown => {
    const s = t.trim();
    if (s !== "" && /^-?\d+(\.\d+)?$/.test(s) && !/^-?0\d/.test(s)) return Number(s);
    if (s === "true" || s === "false") return s === "true";
    if (s === "null") return null;
    return s;
  };
  return op === "in" ? v.split(",").map(one) : one(v);
}

function args(kind: "search" | "aggregate"): LogRunArgs {
  const a: LogRunArgs = {
    conditions: conditions.value.filter((c) => c.field).map((c) => ({ field: c.field, op: c.op, value: typed(c.value, c.op) })),
  };
  if (window_.value === "custom") {
    if (from.value.trim()) a.from = from.value.trim();
    if (to.value.trim()) a.to = to.value.trim();
  } else if (window_.value) {
    a.from = window_.value;
  }
  if (text.value.trim()) a.text = text.value.trim();
  if (kind === "search") a.limit = limit.value;
  else {
    a.group_by = groupBy.value.filter(Boolean);
    if (bucket.value) a.bucket = bucket.value;
    a.metric = metric.value;
    if (metric.value !== "count") a.metric_field = metricField.value;
    a.top = top.value;
  }
  return a;
}

async function run() {
  const kind = view.value === "live" ? "search" : view.value;
  busy.value = "run";
  error.value = null;
  try {
    result.value = await api.logDataRun(props.id, kind, args(kind));
    resultKind.value = kind;
    sortKey.value = null;
    shown.value = PAGE;
    if (!state.value?.connected) void browser.loadLogState();
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = null;
  }
}

// sorting of the loaded rows / groups (never a new request)
const sortKey = ref<string | null>(null);
const sortDesc = ref(false);
function sortBy(key: string) {
  if (sortKey.value === key) sortDesc.value = !sortDesc.value;
  else {
    sortKey.value = key;
    sortDesc.value = key === "#n" || key === "#v";
  }
}
function compare(a: unknown, b: unknown): number {
  if (a === b) return 0;
  if (a === undefined || a === null) return 1;
  if (b === undefined || b === null) return -1;
  if (typeof a === "number" && typeof b === "number") return a - b;
  return String(a).localeCompare(String(b), undefined, { numeric: true });
}
const PAGE = 1000;
const shown = ref(PAGE);
const rows = computed(() => {
  const list = [...(result.value?.outcome.rows ?? [])];
  const key = sortKey.value;
  if (key) list.sort((x, y) => (sortDesc.value ? -1 : 1) * compare(key === "#t" ? x.t : x.r[key], key === "#t" ? y.t : y.r[key]));
  return list;
});
const groups = computed(() => {
  const list = [...(result.value?.outcome.groups ?? [])];
  const key = sortKey.value;
  if (key) {
    list.sort((x, y) => {
      const pick = (g: (typeof list)[number]) => (key === "#n" ? g.n : key === "#v" ? g.v : g.k[Number(key)]);
      return (sortDesc.value ? -1 : 1) * compare(pick(x), pick(y));
    });
  }
  return list;
});
const groupNames = computed(() => {
  const names = groupBy.value.filter(Boolean);
  return bucket.value ? [`${bucket.value}`, ...names] : names;
});
const arrow = (key: string) => (sortKey.value === key ? (sortDesc.value ? " ▾" : " ▴") : "");

const cell = (v: unknown) => (v === undefined ? "" : v === null ? "–" : typeof v === "object" ? JSON.stringify(v) : String(v));
const time = (ms: number | null) => (ms === null ? "" : new Date(ms).toISOString().replace("T", " ").replace(/\.\d+Z$/, "Z").replace(/\.000Z$/, "Z"));
const kb = (n: number) => (n < 1024 * 1024 ? `${(n / 1024).toFixed(0)} KB` : `${(n / 1024 / 1024).toFixed(1)} MB`);
const MODE = { full: "jq on the server", reduced: "prefiltered on the server, evaluated here", minimal: "SFTP – newest part of the file", "": "" } as const;
const status = computed(() => {
  const r = result.value;
  if (!r) return "";
  const o = r.outcome;
  const parts = [`${o.scanned.toLocaleString()} lines scanned`, `${o.matched.toLocaleString()} matched`];
  if (o.unparsed) parts.push(`${o.unparsed.toLocaleString()} not read by the format`);
  parts.push(`${r.files.length} file${r.files.length === 1 ? "" : "s"}`, `${kb(r.transferred)} transferred`, MODE[r.mode]);
  return parts.join(" · ");
});
const complete = computed(() => {
  const r = result.value;
  return !!r && !r.partial && !r.limitsReached.length && !r.outcome.capped;
});
const OPS: { value: LogCondition["op"]; label: string }[] = [
  { value: "=", label: "=" },
  { value: "!=", label: "≠" },
  { value: "contains", label: "contains" },
  { value: "not contains", label: "not contains" },
  { value: "prefix", label: "starts with" },
  { value: "<", label: "<" },
  { value: "<=", label: "≤" },
  { value: ">", label: ">" },
  { value: ">=", label: "≥" },
  { value: "in", label: "in (a, b)" },
  { value: "cidr", label: "in network" },
];
function addCondition(field = "", value = "") {
  conditions.value.push({ field, op: "=", value });
}
/** Click on a value: a condition "field = value" (the quick filter of the grid). */
function filterOn(field: string, v: unknown) {
  addCondition(field, v === null || v === undefined ? "null" : typeof v === "object" ? JSON.stringify(v) : String(v));
}

// Rows: the fields chosen in the sidebar (double-click) in their order, else every field of the result
const chosen = computed(() => browser.logColumns[props.id] ?? []);
const columns = computed(() => (chosen.value.length ? chosen.value : (result.value?.columns ?? [])));

const paneEl = ref<HTMLElement | null>(null);
/** A condition on `field` with the caret in its value (sidebar filter icon / menu). */
function conditionOn(field: string, op: LogCondition["op"]) {
  const empty = conditions.value.find((c) => c.field === field && c.op === op && !c.value.trim());
  if (!empty) conditions.value.push({ field, op, value: "" });
  const index = empty ? conditions.value.indexOf(empty) : conditions.value.length - 1;
  void nextTick(() => paneEl.value?.querySelectorAll<HTMLInputElement>(".cond-value")[index]?.focus());
}
/** Group by form for a sidebar action; `runNow` runs it (Top Values, per hour – one click for the common question). */
function aggregate(group: string[], hour: boolean, kind: NonNullable<LogRunArgs["metric"]>, field = "", runNow = true) {
  view.value = "aggregate";
  groupBy.value = group.length ? group : [""];
  bucket.value = hour ? "hour" : "";
  metric.value = kind;
  metricField.value = field;
  if (!hour) top.value = 10;
  if (runNow) void run();
}
watch(
  () => browser.logAction,
  (action) => {
    if (!action) return;
    browser.logAction = null;
    switch (action.kind) {
      case "condition":
      case "cidr":
        conditionOn(action.field, action.kind === "cidr" ? "cidr" : "=");
        break;
      case "top":
        aggregate([action.field], false, "count");
        break;
      case "topPerHour":
        aggregate([action.field], true, "count");
        break;
      case "perHour":
        aggregate([], true, "count");
        break;
      case "avgPerHour":
        aggregate([], true, "avg", action.field);
        break;
      case "group": {
        view.value = "aggregate";
        const names = groupBy.value.filter(Boolean);
        if (!names.includes(action.field) && names.length < 4) groupBy.value = [...names, action.field];
        break;
      }
    }
  },
);
</script>

<template>
  <div ref="paneEl" class="d-col d-grow log-pane">
    <div class="d-bar" style="gap: 10px; padding: 6px 10px; background: var(--d-bg)">
      <DIcon name="lines" class="d-muted" />
      <b class="d-ellipsis" style="user-select: text">{{ state?.source.title ?? id }}</b>
      <span class="d-muted d-caption d-ellipsis" style="user-select: text">{{ state?.source.path }}</span>
      <span class="d-spacer" />
      <template v-if="state?.connected">
        <span class="d-caption" style="color: var(--d-ok)">● {{ state.mode === "full" ? "jq on the server" : state.mode === "reduced" ? "no jq – reduced" : "SFTP only" }}</span>
        <button v-dtip="'Ends this log’s session in the Data tab'" class="d-link" @click="disconnect">Disconnect</button>
      </template>
      <button v-else class="d-btn" :disabled="busy !== null || browser.logBusy !== null" v-dtip="'Logs in with the connection (possibly with your security key), checks what the server offers and reads the fields'" @click="connect">
        <span v-if="browser.logBusy" class="d-spinner" />Connect
      </button>
      <span class="d-segmented">
        <button :class="{ 'd-active': view === 'search' }" style="min-width: 76px" @click="view = 'search'">Rows</button>
        <button :class="{ 'd-active': view === 'aggregate' }" style="min-width: 76px" @click="view = 'aggregate'">Group by</button>
        <button :class="{ 'd-active': view === 'live' }" style="min-width: 76px" v-dtip="'Follow the end of the file as lines are written'" @click="view = 'live'">Live</button>
      </span>
    </div>

    <div class="d-col controls">
      <div class="d-row" style="gap: 6px; flex-wrap: wrap">
        <select v-if="view !== 'live'" v-model="window_" class="d-input" v-dtip="timeField ? `Time window over the field ${timeField}` : 'Time window (the time of each line)'">
          <option value="15m">last 15 minutes</option>
          <option value="1h">last hour</option>
          <option value="24h">last 24 hours</option>
          <option value="7d">last 7 days</option>
          <option value="30d">last 30 days</option>
          <option value="">whole files</option>
          <option value="custom">from … to …</option>
        </select>
        <template v-if="window_ === 'custom' && view !== 'live'">
          <input v-model="from" class="d-input" placeholder="2026-12-12 08:00 or 2h" style="width: 170px" />
          <input v-model="to" class="d-input" placeholder="to (empty = now)" style="width: 140px" />
        </template>
        <input v-model="text" class="d-input d-grow" placeholder="Text in the line (exact, case sensitive)" style="min-width: 160px" @keydown.enter="submit" />
        <template v-if="view === 'search'">
          <span class="d-caption d-muted">newest</span>
          <input v-model.number="limit" type="number" min="1" max="50000" class="d-input" style="width: 80px" v-dtip="'Rows: the newest matching lines (at most the Data tab row limit in AI Assistants → Access)'" />
        </template>
        <button v-if="view !== 'live'" class="d-btn d-primary" :disabled="busy !== null" @click="run"><span v-if="busy === 'run'" class="d-spinner" /><DIcon v-else name="play" :size="11" />Run</button>
      </div>
      <div v-for="(c, i) in conditions" :key="i" class="d-row" style="gap: 6px">
        <input v-model="c.field" class="d-input" list="log-fields" placeholder="field" style="width: 200px" />
        <select v-model="c.op" class="d-input" style="width: 120px">
          <option v-for="o in OPS" :key="o.value" :value="o.value">{{ o.label }}</option>
        </select>
        <input v-model="c.value" class="d-input d-grow cond-value" :placeholder="c.op === 'in' ? 'a, b, c' : c.op === 'cidr' ? '192.0.2.0/24' : 'value'" @keydown.enter="submit" />
        <button class="d-icon-btn" v-dtip="'Remove'" @click="conditions.splice(i, 1)"><DIcon name="x" :size="11" /></button>
      </div>
      <div v-if="view === 'aggregate'" class="d-row" style="gap: 6px; flex-wrap: wrap">
        <span class="d-caption d-muted">Group by</span>
        <input v-for="(_, i) in groupBy" :key="i" v-model="groupBy[i]" class="d-input" list="log-fields" placeholder="field" style="width: 170px" />
        <button v-if="groupBy.length < 4" class="d-link" @click="groupBy.push('')">+ field</button>
        <select v-model="bucket" class="d-input" v-dtip="'Also per time bucket'">
          <option value="">no time buckets</option>
          <option value="minute">per minute</option>
          <option value="hour">per hour</option>
          <option value="day">per day</option>
        </select>
        <select v-model="metric" class="d-input">
          <option value="count">count</option>
          <option value="sum">sum of</option>
          <option value="avg">average of</option>
          <option value="min">minimum of</option>
          <option value="max">maximum of</option>
        </select>
        <input v-if="metric !== 'count'" v-model="metricField" class="d-input" list="log-fields" placeholder="number field" style="width: 150px" />
        <span class="d-caption d-muted">top</span>
        <input v-model.number="top" type="number" min="1" max="1000" class="d-input" style="width: 70px" />
      </div>
      <div class="d-row"><button class="d-link" @click="addCondition()">+ Condition</button></div>
      <datalist id="log-fields"><option v-for="f in fields" :key="f" :value="f" /></datalist>
    </div>

    <LogLive v-if="view === 'live'" ref="liveView" :id="id" :connected="state?.connected === true" :args="liveArgs" :fields="fields" @filter="filterOn" />
    <template v-else>
    <div v-if="error || browser.logError" class="d-error-text selectable" style="padding: 8px 12px; white-space: pre-wrap">{{ error ?? browser.logError }}</div>
    <div v-if="!result && !error && !browser.logError" class="d-empty">
      <DIcon name="lines" :size="34" />
      <h3>{{ state?.connected ? "Choose a window and Run" : "Not connected" }}</h3>
      <p>Rows shows the newest matching lines. Group by counts over the whole window – e.g. group by the client address with the condition status = 404. Click a value to filter on it. In the sidebar, a field's icons add a condition or show its top values; double-click a field to show it as a column of Rows.</p>
    </div>

    <div v-if="result && resultKind === 'search' && chosen.length" class="d-row d-caption chosen">
      <span class="d-muted">Columns:</span>
      <span v-for="c in chosen" :key="c" class="chip">{{ c }}<button v-dtip="'Hide this column'" class="d-icon-btn" :aria-label="`Hide ${c}`" @click="browser.toggleLogColumn(c)"><DIcon name="x" :size="9" /></button></span>
      <button class="d-link" @click="browser.setLogColumns([])">Show All</button>
    </div>
    <div v-if="result" class="d-grow table-wrap">
      <table v-if="resultKind === 'search'" class="grid">
        <thead>
          <tr>
            <th @click="sortBy('#t')">time{{ arrow("#t") }}</th>
            <th v-for="c in columns" :key="c" @click="sortBy(c)">{{ c }}{{ arrow(c) }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="(r, i) in rows.slice(0, shown)" :key="i">
            <td class="d-num nowrap">{{ time(r.t) }}</td>
            <td v-for="c in columns" :key="c" :class="{ 'd-num': typeof r.r[c] === 'number' }" v-dtip="'Click: filter on this value'" @click="filterOn(c, r.r[c])">{{ cell(r.r[c]) }}</td>
          </tr>
        </tbody>
      </table>
      <table v-else class="grid groups">
        <thead>
          <tr>
            <th v-for="(g, i) in groupNames" :key="g + i" @click="sortBy(String(i))">{{ g }}{{ arrow(String(i)) }}</th>
            <th @click="sortBy('#n')">lines{{ arrow("#n") }}</th>
            <th v-if="metric !== 'count'" @click="sortBy('#v')">{{ metric }} {{ metricField }}{{ arrow("#v") }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="(g, i) in groups" :key="i">
            <td v-for="(k, j) in g.k" :key="j" @click="!bucket || j > 0 ? filterOn(groupBy.filter(Boolean)[bucket ? j - 1 : j] ?? '', k) : undefined">{{ cell(k) }}</td>
            <td class="d-num">{{ g.n.toLocaleString() }}</td>
            <td v-if="metric !== 'count'" class="d-num">{{ g.v === null ? "–" : g.v.toLocaleString() }}</td>
          </tr>
          <tr v-if="result.outcome.other">
            <td :colspan="groupNames.length" class="d-muted">all other values</td>
            <td class="d-num d-muted">{{ result.outcome.other.toLocaleString() }}</td>
          </tr>
        </tbody>
      </table>
      <div v-if="resultKind === 'search' && rows.length > shown" class="d-row" style="padding: 8px 12px; gap: 8px">
        <span class="d-caption d-muted">Showing {{ shown.toLocaleString() }} of {{ rows.length.toLocaleString() }} rows</span>
        <button class="d-link" @click="shown += PAGE">Show more</button>
      </div>
    </div>

    <div v-if="result" class="d-bar status">
      <span :style="{ color: complete ? 'var(--d-ok)' : 'var(--d-orange)' }">{{ complete ? "complete" : "partial" }}</span>
      <span class="d-ellipsis d-muted" v-dtip="result.files.join('\n')">{{ status }}</span>
      <span v-for="l in result.limitsReached" :key="l" class="limit">{{ l }}</span>
      <span v-if="result.partial" class="limit">only the newest part of the current file was read (SFTP only)</span>
      <span v-if="result.outcome.capped" class="limit">too many different values – later ones are counted in “all other values”</span>
    </div>
    </template>
  </div>
</template>

<style scoped>
.log-pane { min-height: 0; }
.controls { flex: none; gap: 6px; padding: 8px 10px; border-bottom: 1px solid var(--d-line); }
.table-wrap { overflow: auto; min-height: 0; }
.grid { border-collapse: collapse; font-size: 12px; width: max-content; min-width: 100%; }
.grid th { position: sticky; top: 0; background: var(--d-bg); text-align: left; font-weight: 600; padding: 4px 8px; border-bottom: 1px solid var(--d-line); cursor: pointer; white-space: nowrap; }
.grid td { padding: 3px 8px; border-bottom: 1px solid var(--d-line); max-width: 480px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; user-select: text; cursor: pointer; }
.grid tr:hover td { background: var(--d-row-hover, rgba(127, 127, 127, 0.08)); }
.grid.groups { min-width: 0; }
.nowrap { white-space: nowrap; }
.status { flex: none; gap: 10px; padding: 4px 10px; font-size: 11.5px; border-top: 1px solid var(--d-line); }
.limit { color: var(--d-orange); white-space: nowrap; }
.selectable { user-select: text; }
.chosen { flex: none; gap: 6px; padding: 4px 10px; border-bottom: 1px solid var(--d-line); flex-wrap: wrap; }
.chip { display: inline-flex; align-items: center; gap: 2px; padding: 0 2px 0 7px; border-radius: 9px; background: var(--d-accent-soft, rgba(10, 102, 217, 0.12)); color: var(--d-accent); font-family: var(--d-mono, ui-monospace, monospace); }
.chip .d-icon-btn { height: 16px; min-width: 16px; padding: 0; }
</style>
