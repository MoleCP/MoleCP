<script setup lang="ts">
// Data tab → a log → Live (ADR 0062 addendum): the app reads what is appended to the current file every few seconds
// (over the Data tab's session; conditions and text of the pane filter, no time window) and this view asks for the
// new rows about once a second while it is visible. Newest at the bottom; scrolling up stops following, Pause holds
// the shown rows while reading goes on. A hidden window stops asking – after a minute the app stops reading.
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import { api, type LogLivePoll, type LogLiveRow, type LogRunArgs } from "../../lib/api";
import { vDtip } from "./tooltip";
import DIcon from "./DIcon.vue";

const props = defineProps<{ id: string; connected: boolean; args: () => LogRunArgs; fields: string[] }>();
const emit = defineEmits<{ filter: [field: string, value: unknown] }>();

/** Rows the view keeps (the app keeps 5000 too). */
const KEEP = 5000;
const rows = ref<LogLiveRow[]>([]);
const pending = ref<LogLiveRow[]>([]);
const info = ref<LogLivePoll | null>(null);
const error = ref<string | null>(null);
const busy = ref(false);
const paused = ref(false);
const follow = ref(true);
const interval = ref(2);
const gaps = ref(0);
let after = 0;
let timer: number | undefined;
const wrap = ref<HTMLElement | null>(null);

const running = computed(() => info.value?.running === true);

function keep(list: LogLiveRow[]) {
  return list.length > KEEP ? list.slice(list.length - KEEP) : list;
}

async function apply(p: LogLivePoll | null) {
  if (!p) {
    info.value = info.value ? { ...info.value, running: false, note: info.value.note ?? "Stopped" } : null;
    stopTimer();
    return;
  }
  info.value = p;
  if (p.gap) gaps.value++;
  if (p.rows.length) {
    after = p.rows[p.rows.length - 1]?.seq ?? after;
    if (paused.value) pending.value = keep([...pending.value, ...p.rows]);
    else rows.value = keep([...rows.value, ...p.rows]);
  }
  after = Math.max(after, p.last);
  if (!p.running) stopTimer();
  if (follow.value && !paused.value && p.rows.length) {
    await nextTick();
    if (wrap.value) wrap.value.scrollTop = wrap.value.scrollHeight;
  }
}

async function tick() {
  if (document.visibilityState === "hidden") return;
  try {
    await apply(await api.logLivePoll(props.id, after));
  } catch (e) {
    error.value = String(e);
    stopTimer();
  }
}
function stopTimer() {
  if (timer !== undefined) window.clearInterval(timer);
  timer = undefined;
}

async function start() {
  busy.value = true;
  error.value = null;
  stopTimer();
  rows.value = [];
  pending.value = [];
  gaps.value = 0;
  paused.value = false;
  follow.value = true;
  after = 0;
  try {
    await apply(await api.logLiveStart(props.id, { ...props.args(), interval: interval.value }));
    timer = window.setInterval(() => void tick(), 1000);
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}
async function stop() {
  stopTimer();
  await api.logLiveStop(props.id).catch(() => undefined);
  await tick();
  if (info.value) info.value = { ...info.value, running: false };
}
function togglePause() {
  paused.value = !paused.value;
  if (!paused.value && pending.value.length) {
    rows.value = keep([...rows.value, ...pending.value]);
    pending.value = [];
    void nextTick(() => {
      if (follow.value && wrap.value) wrap.value.scrollTop = wrap.value.scrollHeight;
    });
  }
}
function scrolled() {
  const w = wrap.value;
  if (w) follow.value = w.scrollHeight - w.scrollTop - w.clientHeight < 24;
}

watch(
  () => props.id,
  () => {
    stopTimer();
    rows.value = [];
    info.value = null;
  },
);
watch(
  () => props.connected,
  (c) => {
    if (!c) stopTimer();
  },
);
onBeforeUnmount(() => {
  stopTimer();
  void api.logLiveStop(props.id).catch(() => undefined);
});
defineExpose({ start });

const columns = computed(() => {
  const seen = new Set<string>();
  for (const r of rows.value) for (const k of Object.keys(r.r)) seen.add(k);
  const ordered = props.fields.filter((f) => seen.has(f));
  return [...ordered, ...[...seen].filter((k) => !ordered.includes(k))];
});

/** Red for errors and 5xx, orange for warnings and 4xx – from the usual field names, nothing else. */
function tone(r: LogLiveRow): string {
  const level = String(r.r["level"] ?? r.r["severity"] ?? r.r["loglevel"] ?? "").toLowerCase();
  const status = Number(r.r["status"] ?? r.r["status_code"] ?? NaN);
  if (/^(err|error|fatal|crit|critical|alert|emerg|panic)$/.test(level) || status >= 500) return "bad";
  if (/^(warn|warning)$/.test(level) || (status >= 400 && status < 500)) return "warn";
  return "";
}
const cell = (v: unknown) => (v === undefined ? "" : v === null ? "–" : typeof v === "object" ? JSON.stringify(v) : String(v));
const time = (ms: number | null) => (ms === null ? "" : new Date(ms).toISOString().replace("T", " ").replace(/\.\d+Z$/, "Z"));
const kb = (n: number) => (n < 1024 * 1024 ? `${(n / 1024).toFixed(0)} KB` : `${(n / 1024 / 1024).toFixed(1)} MB`);
const MODE = { full: "", reduced: "", minimal: "over SFTP" } as const;
const status = computed(() => {
  const p = info.value;
  if (!p) return "";
  const parts = [`every ${p.interval} s`, `${p.lines.toLocaleString()} new lines read`, `${p.matched.toLocaleString()} matched`, `${kb(p.transferred)} transferred`];
  if (p.unparsed) parts.push(`${p.unparsed.toLocaleString()} not read by the format`);
  if (MODE[p.mode]) parts.push(MODE[p.mode]);
  return parts.join(" · ");
});
</script>

<template>
  <div class="d-row live-bar">
    <select v-model.number="interval" class="d-input" :disabled="running" v-dtip="'How often the app reads what was appended'">
      <option :value="1">every second</option>
      <option :value="2">every 2 s</option>
      <option :value="5">every 5 s</option>
      <option :value="10">every 10 s</option>
    </select>
    <button v-if="!running" class="d-btn d-primary" :disabled="busy || !connected" v-dtip="connected ? 'Follow the end of the file with the conditions above' : 'Connect first'" @click="start">
      <span v-if="busy" class="d-spinner" /><DIcon v-else name="play" :size="11" />Start
    </button>
    <button v-else class="d-btn" @click="stop"><DIcon name="x" :size="11" />Stop</button>
    <button class="d-btn" :disabled="!running && !pending.length" @click="togglePause">
      {{ paused ? `Resume${pending.length ? ` (${pending.length.toLocaleString()} new)` : ""}` : "Pause" }}
    </button>
    <button class="d-link" :disabled="!rows.length" @click="rows = []">Clear</button>
    <span class="d-spacer" />
    <button v-if="!follow && rows.length" class="d-link" @click="follow = true; wrap && (wrap.scrollTop = wrap.scrollHeight)">Jump to newest</button>
  </div>

  <div v-if="error" class="d-error-text selectable" style="padding: 8px 12px; white-space: pre-wrap">{{ error }}</div>
  <div v-if="!rows.length && !error" class="d-empty">
    <DIcon name="lines" :size="34" />
    <h3>{{ running ? "Waiting for new lines…" : connected ? "Start to follow the log" : "Not connected" }}</h3>
    <p>Live shows the lines appended to the current file as they come – filtered by the conditions and text above. Rotation is followed; the window keeps the newest {{ KEEP.toLocaleString() }} rows.</p>
  </div>

  <div v-show="rows.length" ref="wrap" class="d-grow table-wrap" @scroll="scrolled">
    <table class="grid">
      <thead>
        <tr>
          <th>time</th>
          <th v-for="c in columns" :key="c">{{ c }}</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="r in rows" :key="r.seq" :class="tone(r)">
          <td class="d-num nowrap">{{ time(r.t) }}</td>
          <td v-for="c in columns" :key="c" :class="{ 'd-num': typeof r.r[c] === 'number' }" v-dtip="'Click: filter on this value (Start again to apply)'" @click="emit('filter', c, r.r[c])">{{ cell(r.r[c]) }}</td>
        </tr>
      </tbody>
    </table>
  </div>

  <div v-if="info" class="d-bar status">
    <span :style="{ color: running ? 'var(--d-ok)' : 'var(--d-muted)' }">{{ running ? (paused ? "● live – paused" : "● live") : "stopped" }}</span>
    <span v-if="info.file" class="d-mono d-muted nowrap" v-dtip="`Followed: ${info.file}`">{{ info.file.split("/").pop() }}</span>
    <span class="d-ellipsis d-muted">{{ status }}</span>
    <span v-if="info.note" class="limit">{{ info.note }}</span>
    <span v-if="info.error" class="d-error-text">{{ info.error }}</span>
    <span v-if="info.rotations" class="d-muted">file rotated {{ info.rotations }}×</span>
    <span v-if="info.skipped" class="limit" v-dtip="'More was written between two reads than one read takes – the newest part was kept'">{{ kb(info.skipped) }} skipped</span>
    <span v-if="gaps" class="limit">rows came faster than shown – some were left out</span>
  </div>
</template>

<style scoped>
.live-bar { flex: none; gap: 6px; padding: 6px 10px; border-bottom: 1px solid var(--d-line); }
.table-wrap { overflow: auto; min-height: 0; }
.grid { border-collapse: collapse; font-size: 12px; width: max-content; min-width: 100%; }
.grid th { position: sticky; top: 0; background: var(--d-bg); text-align: left; font-weight: 600; padding: 4px 8px; border-bottom: 1px solid var(--d-line); white-space: nowrap; }
.grid td { padding: 3px 8px; border-bottom: 1px solid var(--d-line); max-width: 480px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; user-select: text; cursor: pointer; }
.grid tr:hover td { background: var(--d-row-hover, rgba(127, 127, 127, 0.08)); }
.grid tr.bad td { color: var(--d-error, #e5534b); }
.grid tr.warn td { color: var(--d-orange); }
.nowrap { white-space: nowrap; }
.status { flex: none; gap: 10px; padding: 4px 10px; font-size: 11.5px; border-top: 1px solid var(--d-line); }
.limit { color: var(--d-orange); white-space: nowrap; }
.selectable { user-select: text; }
</style>
