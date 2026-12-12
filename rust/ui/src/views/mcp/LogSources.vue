<script setup lang="ts">
// AI Assistants → Sources → Logs (ADR 0062): the log modules of the connections with their access state, the mode the
// server offered (full = jq on the server, reduced = grep + gzip, minimal = SFTP only, SQL = a log table) and the stored
// structure (fields, kinds, files – never values). Access / Refresh Structure / End Access only on the user's click;
// modules are edited in Connections, the general limits are in AI Assistants → Access.
import { computed, onMounted, ref } from "vue";
import { api, type LogSourceView } from "../../lib/api";
import { openMenuBelow } from "../../components/data/menu";
import { dateText } from "../../components/data/dataFormat";
import { vDtip } from "../../components/data/tooltip";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import { showConnection } from "../../stores/navigation";
import DIcon from "../../components/data/DIcon.vue";
import Icon from "../../components/ui/Icon.vue";

const mcp = useMcpCatalog();
const list = ref<LogSourceView[] | null>(null);
const selectedId = ref<string | null>(null);
const working = ref<string | null>(null);

const sources = computed(() => list.value ?? []);
const selected = computed(() => sources.value.find((s) => s.id === selectedId.value) ?? null);

async function load() {
  try {
    list.value = await api.logSources();
    if (!selected.value) selectedId.value = sources.value[0]?.id ?? null;
  } catch (e) {
    mcp.error = String(e);
  }
}
onMounted(() => void load());

async function run(s: LogSourceView, label: string, work: () => Promise<LogSourceView>) {
  working.value = `${s.id}:${label}`;
  try {
    const next = await work();
    if (list.value) list.value = list.value.map((x) => (x.id === next.id ? next : x));
  } catch (e) {
    mcp.error = String(e);
  } finally {
    working.value = null;
  }
}
const isWorking = (s: LogSourceView) => working.value?.startsWith(`${s.id}:`) === true;

const MODES: Record<string, { label: string; tip: string }> = {
  full: { label: "full", tip: "jq on the server: filters and counts run there, only results travel" },
  reduced: { label: "reduced", tip: "No jq on the server: lines are prefiltered there (grep) and evaluated here – install jq for the full mode" },
  minimal: { label: "minimal", tip: "SFTP only: the newest part of the current file is read and evaluated here – no Group by over whole files" },
  sql: { label: "SQL", tip: "A log table: read with read-only SQL through the database module" },
};
function modeOf(s: LogSourceView): string | null {
  if (s.format === "table") return "sql";
  return s.mode ?? (s.catalog?.mode || null);
}
function stateText(s: LogSourceView): string {
  if (s.format === "table") return `table ${s.table}`;
  if (!s.updated) return "no structure yet";
  return `${s.catalog?.fields.length ?? 0} fields · ${dateText(s.updated)}`;
}
function optionsText(s: LogSourceView): string {
  const parts = [s.ai === "named" ? "only when named" : s.ai === "off" ? "not offered to AI assistants" : "offered"];
  if (s.maskIps) parts.push("IP addresses masked for AI assistants");
  parts.push(`limits ${s.maxTransferMb} MB · ${s.maxSeconds} s · ${s.maxRows} rows`);
  return parts.join(" · ");
}
const sizeText = (n: number) => (n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`);
const timeText = (ms: number | null) => (ms === null ? "" : dateText(new Date(ms).toISOString()));

function more(event: MouseEvent, s: LogSourceView) {
  openMenuBelow(event.currentTarget as HTMLElement, [
    {
      label: "Forget Structure",
      tip: "Removes the stored fields and files of this log – read again on the next access",
      action: s.catalog ? () => void run(s, "forget", () => api.logSourceForget(s.id)) : undefined,
    },
    { label: "Show Connection", tip: "Edit the module (format, AI access, masking, limits) in Connections", action: () => showConnection(s.connection) },
  ]);
}
</script>

<template>
  <div class="d-row d-grow" style="align-items: stretch; min-height: 0">
    <div class="d-col" style="width: 290px; flex: none; background: var(--d-side); overflow-y: auto; padding: 6px">
      <div v-for="s in sources" :key="s.id" class="g-list-row row" :class="{ 'g-on': s.id === selectedId }" @click="selectedId = s.id">
        <span v-dtip="s.accessed ? 'Accessed – AI assistants can evaluate it now' : 'Not accessed'" :style="{ color: s.accessed ? 'var(--d-ok)' : 'var(--d-faint)' }"><DIcon name="dot" :size="8" fill /></span>
        <div class="d-col d-grow" style="min-width: 0">
          <span class="d-ellipsis">{{ s.title }}</span>
          <span class="d-caption g-sub d-ellipsis">{{ stateText(s) }}</span>
        </div>
        <span v-if="s.ai === 'named'" v-dtip="'Only used when you name it'" class="g-sub"><DIcon name="hand" :size="13" /></span>
        <span v-if="modeOf(s)" v-dtip="MODES[modeOf(s)!]?.tip ?? ''" class="d-caption g-sub kind" :class="modeOf(s)">{{ MODES[modeOf(s)!]?.label }}</span>
        <span v-else class="d-caption g-sub kind">{{ s.format }}</span>
      </div>
      <div v-if="list && !sources.length" class="d-muted d-caption empty">
        No logs yet. In Connections, add a <b>Logs</b> module to a connection – a file on the server (nginx, JSON, csv, …)
        or a log table of a database.
      </div>
      <span class="d-grow" />
      <span class="d-caption d-muted foot">General limits (transfer, time, rows) are in AI Assistants → Access; a module can override them.</span>
    </div>

    <div v-if="selected" class="d-col d-grow" style="min-width: 0">
      <div class="d-col head">
        <div class="d-row" style="gap: 10px">
          <Icon name="log" :size="16" />
          <strong class="d-ellipsis">{{ selected.title }}</strong>
          <span v-if="selected.accessed" class="d-caption" style="color: var(--d-ok); flex: none">● Accessed</span>
          <span v-else class="d-caption d-muted" style="flex: none">Not accessed</span>
          <span class="d-grow" />
          <template v-if="selected.format !== 'table'">
            <button v-if="!selected.accessed" class="d-btn" :disabled="isWorking(selected)" v-dtip="'Logs in with the connection (possibly with your security key), checks what the server offers and reads a few lines for the structure'" @click="run(selected, 'access', () => api.logSourceRefresh(selected!.id))">
              <span v-if="working === `${selected.id}:access`" class="d-spinner" /><Icon v-else name="lockOpen" :size="13" />Access
            </button>
            <template v-else>
              <button class="d-btn" :disabled="isWorking(selected)" v-dtip="'AI assistants can no longer evaluate it (a login the file browser or a terminal uses stays open)'" @click="run(selected, 'end', () => api.logSourceEndAccess(selected!.id))">
                <Icon name="lock" :size="13" />End Access
              </button>
              <button class="d-btn" :disabled="isWorking(selected)" v-dtip="'Read the file list and a few lines again'" @click="run(selected, 'refresh', () => api.logSourceRefresh(selected!.id))">
                <span v-if="working === `${selected.id}:refresh`" class="d-spinner" /><Icon v-else name="refresh" :size="13" />Refresh Structure
              </button>
            </template>
          </template>
          <button class="d-icon-btn" v-dtip="'More'" @click="more($event, selected)"><Icon name="ellipsis" :size="15" /></button>
        </div>
        <span class="d-caption d-muted">
          {{ selected.connection }} · {{ selected.format === "table" ? `table ${selected.table}` : `${selected.format} · ${selected.path}` }} ·
          {{ optionsText(selected) }} ·
          <button class="d-link" v-dtip="'Edit the module in Connections'" @click="showConnection(selected.connection)">Connection…</button>
        </span>
        <span v-if="modeOf(selected)" class="d-caption d-muted">Mode {{ MODES[modeOf(selected)!]?.label }} – {{ MODES[modeOf(selected)!]?.tip }}</span>
        <span v-if="selected.catalog && selected.catalog.parsedPercent < 80" class="d-caption" style="color: var(--d-orange)">
          Only {{ selected.catalog.parsedPercent }} % of the sampled lines fit the format – check the module's format or pattern.
        </span>
      </div>
      <div v-if="selected.format === 'table'" class="d-center d-muted d-caption" style="padding: 20px">
        A log table is read with read-only SQL through the database module – its columns are in the Data Catalog of the database.
      </div>
      <div v-else-if="selected.catalog" class="d-grow body">
        <div class="d-caption d-muted section">
          Fields · {{ selected.catalog.sampledLines }} sampled lines<template v-if="selected.catalog.timeField"> · time field {{ selected.catalog.timeField }}</template>
        </div>
        <div v-for="f in selected.catalog.fields" :key="f.name" class="d-row line">
          <span class="d-ellipsis d-grow selectable mono">{{ f.name }}</span>
          <span class="d-caption d-muted">{{ f.kind }}</span>
          <span class="d-caption d-muted d-num share">{{ f.percent }} %</span>
        </div>
        <div class="d-caption d-muted section">Files</div>
        <div v-for="f in selected.catalog.files" :key="f.path" class="d-row line">
          <span class="d-ellipsis d-grow selectable mono">{{ f.path }}</span>
          <span v-if="f.compressed" class="d-caption d-muted">gz</span>
          <span v-if="f.first !== null" class="d-caption d-muted">{{ timeText(f.first) }} – {{ timeText(f.last) }}</span>
          <span class="d-caption d-muted d-num">{{ sizeText(f.size) }}</span>
        </div>
      </div>
      <div v-else class="d-center d-muted d-caption" style="padding: 20px">No structure yet – Access reads the file list and a few lines.</div>
    </div>
    <div v-else class="d-center d-muted d-grow">Choose a log</div>
  </div>
</template>

<style scoped>
.row { flex: none; }
.kind { border: 1px solid var(--d-line); border-radius: 4px; padding: 0 4px; }
.kind.full { color: var(--d-ok); border-color: currentColor; }
.kind.reduced { color: var(--d-orange); border-color: currentColor; }
.empty { flex: none; padding: 12px; line-height: 1.4; }
.foot { flex: none; padding: 10px 8px 4px; line-height: 1.35; border-top: 1px solid var(--d-line); }
.head { flex: none; gap: 4px; padding: 10px 14px; border-bottom: 1px solid var(--d-line); }
.head > * { flex: none; }
.body { overflow-y: auto; padding: 4px 14px 12px; }
.section { padding: 10px 0 4px; }
.line { gap: 10px; padding: 3px 0; border-bottom: 1px solid var(--d-line); }
.share { width: 44px; text-align: right; }
.mono { font-family: var(--d-mono, ui-monospace, monospace); font-size: 12px; }
.selectable { user-select: text; }
</style>
