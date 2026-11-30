<script setup lang="ts">
// Settings → MCP → File Sources (ADR 0037): folders AI assistants may read after your approval – Files / Mount modules with
// "AI assistants" turned on (SFTP, SCP) and Local folder modules (connections without SSH). Per source: access state
// (green while accessed), stored metadata (entries, checksums, summaries), the module's options, Access / End Access,
// Refresh (forced), Index with checksums, clear the stored metadata or only the summaries. Sources and their options
// are edited in Settings → Connections; the general settings (metadata age, summaries) are in Settings → MCP.
// File content never reaches this view – only paths, sizes, times, checksums and summaries.
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { api, type FileEntryView, type FileSourceView, type FileSourcesView } from "../../lib/api";
import { onDataEvent } from "../../lib/api-data";
import { openMenuBelow } from "../../components/data/menu";
import { dateText } from "../../components/data/dataFormat";
import { vDtip } from "../../components/data/tooltip";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import { showConnection } from "../../stores/navigation";
import DIcon from "../../components/data/DIcon.vue";
import DModal from "../../components/data/DModal.vue";
import Icon from "../../components/ui/Icon.vue";

const mcp = useMcpCatalog();
const view = ref<FileSourcesView | null>(null);
const selectedId = ref<string | null>(null);
const working = ref<string | null>(null);
const message = ref<string | null>(null);
const entries = ref<FileEntryView[]>([]);
const entryFilter = ref("");
const onlySummaries = ref(false);
const confirmClear = ref<{ id: string; what: "all" | "summaries" } | null>(null);
let stop: (() => void) | null = null;

const sources = computed(() => view.value?.sources ?? []);
const selected = computed(() => sources.value.find((s) => s.id === selectedId.value) ?? null);

async function load() {
  try {
    view.value = await api.fileSources();
    if (!selected.value) selectedId.value = sources.value[0]?.id ?? null;
    await loadEntries();
  } catch (e) {
    mcp.error = String(e);
  }
}

async function loadEntries() {
  const id = selectedId.value;
  if (!id) {
    entries.value = [];
    return;
  }
  try {
    entries.value = await api.fileSourceEntries(id, entryFilter.value, onlySummaries.value);
  } catch (e) {
    mcp.error = String(e);
  }
}

onMounted(() => {
  void load();
  stop = onDataEvent("files-changed", () => void load());
});
onBeforeUnmount(() => stop?.());

function select(id: string) {
  selectedId.value = id;
  entryFilter.value = "";
  message.value = null;
  void loadEntries();
}

async function run(id: string, label: string, work: () => Promise<string | FileSourcesView>) {
  working.value = `${id}:${label}`;
  message.value = null;
  try {
    const result = await work();
    if (typeof result === "string") message.value = result;
    else view.value = result;
    await load();
  } catch (e) {
    mcp.error = String(e);
  } finally {
    working.value = null;
  }
}
const isWorking = (s: FileSourceView) => working.value?.startsWith(`${s.id}:`) === true || s.busy !== null;

/** Connection name: remote sources carry it, local ones are `local:<connection>/<module>`. */
const connectionOf = (s: FileSourceView) => s.connection || (s.id.slice("local:".length).split("/")[0] ?? "");
function kindLabel(s: FileSourceView): string {
  return s.kind === "local" ? "Local" : s.kind === "scp" ? "SCP" : "SFTP";
}
function stateText(s: FileSourceView): string {
  if (s.busy) return s.busy;
  if (!s.updated) return "no metadata yet";
  return `${s.entries} entries · ${dateText(s.updated)}`;
}
function optionsText(s: FileSourceView): string {
  const parts = [s.ai === "named" ? "only when named" : "offered", s.hidden ? "hidden files included" : "hidden files left out"];
  if (s.summaryPolicy) parts.push(`summaries: ${s.summaryPolicy === "session" ? "ask each session" : s.summaryPolicy} (module)`);
  if (s.maxAgeHours) parts.push(`metadata age ${s.maxAgeHours} h (module)`);
  if (s.maxFileSizeMb) parts.push(`files up to ${s.maxFileSizeMb} MB (module)`);
  return parts.join(" · ");
}
function more(event: MouseEvent, s: FileSourceView) {
  openMenuBelow(event.currentTarget as HTMLElement, [
    {
      label: "Index with Checksums",
      tip: "Downloads the files without a current checksum (up to 64 MB each) and stores their SHA-256",
      action: () => void run(s.id, "index", () => api.fileSourceRefresh(s.id, true)),
    },
    { label: "Clear Summaries…", tip: "Removes the AI summaries, keeps metadata and checksums", action: s.summaries ? () => (confirmClear.value = { id: s.id, what: "summaries" }) : undefined },
    { label: "Clear Stored Metadata…", tip: "Removes paths, checksums and summaries of this source", action: s.updated || s.entries ? () => (confirmClear.value = { id: s.id, what: "all" }) : undefined },
    { label: "Show Connection", tip: "Edit the module (AI access, hidden files, summaries, metadata age) in Settings → Connections", action: () => showConnection(connectionOf(s)) },
  ]);
}
async function doClear() {
  const c = confirmClear.value;
  confirmClear.value = null;
  if (!c) return;
  await run(c.id, "clear", () => (c.what === "all" ? api.fileSourceClear(c.id) : api.fileSourceClearSummaries(c.id)));
}
const sizeText = (n: number | null) => (n === null ? "" : n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`);
</script>

<template>
  <div class="d-row d-grow" style="align-items: stretch; min-height: 0">
    <!-- flex: none on every row: with many sources the rows shrank and the next block was drawn over them (2026-11-27) -->
    <div class="d-col" style="width: 290px; flex: none; background: var(--d-side); overflow-y: auto; padding: 6px">
      <div v-for="s in sources" :key="s.id" class="g-list-row row" :class="{ 'g-on': s.id === selectedId }" @click="select(s.id)">
        <span v-dtip="s.accessed ? 'Accessed – AI assistants can read it now' : 'Not accessed'" :style="{ color: s.accessed ? 'var(--d-ok)' : 'var(--d-faint)' }"><DIcon name="dot" :size="8" fill /></span>
        <div class="d-col d-grow" style="min-width: 0">
          <span class="d-ellipsis">{{ s.title }}</span>
          <span class="d-caption g-sub d-ellipsis">{{ stateText(s) }}</span>
        </div>
        <span v-if="s.ai === 'named'" v-dtip="'Only used when you name it'" class="g-sub"><DIcon name="hand" :size="13" /></span>
        <span class="d-caption g-sub kind">{{ kindLabel(s) }}</span>
      </div>
      <div v-if="view && !sources.length" class="d-muted d-caption empty">
        No file sources yet. In Settings → Connections, turn on <b>AI assistants</b> in a <b>Files</b> or <b>Mount</b> module, or add a
        <b>Local folder</b> connection (e.g. a Dropbox folder).
      </div>
      <span class="d-grow" />
      <span class="d-caption d-muted foot">General settings (metadata age, AI summaries) are in Settings → MCP; a module can override them.</span>
    </div>

    <div v-if="selected" class="d-col d-grow" style="min-width: 0">
      <div class="d-col head">
        <div class="d-row" style="gap: 10px">
          <Icon :name="selected.kind === 'local' ? 'folderLocal' : 'server'" :size="16" />
          <strong class="d-ellipsis">{{ selected.title }}</strong>
          <span v-if="selected.accessed" v-dtip="selected.since ? `Accessed since ${dateText(selected.since)}` : 'Accessed'" class="d-caption" style="color: var(--d-ok); flex: none">● Accessed</span>
          <span v-else class="d-caption d-muted" style="flex: none">Not accessed</span>
          <span class="d-grow" />
          <button v-if="!selected.accessed" class="d-btn" :disabled="isWorking(selected)" v-dtip="selected.kind === 'local' ? 'Allow reading this folder now (refreshes outdated metadata)' : 'Logs in like the file browser (possibly with your security key) and refreshes outdated metadata'" @click="run(selected.id, 'access', () => api.fileSourceAccess(selected!.id))">
            <span v-if="working === `${selected.id}:access`" class="d-spinner" /><Icon v-else name="lockOpen" :size="13" />Access
          </button>
          <button v-else class="d-btn" :disabled="isWorking(selected)" v-dtip="'AI assistants can no longer read it (a login used by the file browser or terminal stays open)'" @click="run(selected.id, 'end', () => api.fileSourceEndAccess(selected!.id))">
            <Icon name="lock" :size="13" />End Access
          </button>
          <button class="d-btn" :disabled="isWorking(selected)" v-dtip="'Read the metadata again now, even if it is still current (accesses the source)'" @click="run(selected.id, 'refresh', () => api.fileSourceRefresh(selected!.id, false))">
            <span v-if="working === `${selected.id}:refresh` || selected.busy" class="d-spinner" /><Icon v-else name="refresh" :size="13" />Refresh
          </button>
          <button class="d-icon-btn" v-dtip="'More'" @click="more($event, selected)"><Icon name="ellipsis" :size="15" /></button>
        </div>
        <span class="d-caption d-muted">
          {{ selected.kind === "local" ? selected.start : `${selected.connection} · ${selected.start || "login folder"}` }} ·
          {{ optionsText(selected) }} ·
          <button class="d-link" v-dtip="'Edit the module in Settings → Connections'" @click="showConnection(connectionOf(selected))">Connection…</button>
        </span>
        <span class="d-caption d-muted">
          {{ selected.files }} files · {{ selected.hashed }} with checksum · {{ selected.summaries }} summaries
          <template v-if="selected.updated"> · metadata from {{ dateText(selected.updated) }}</template>
        </span>
        <span v-if="selected.limit" class="d-caption" style="color: var(--d-orange)">The last refresh stopped early: {{ selected.limit }}</span>
        <span v-if="message" class="d-caption d-muted selectable">{{ message }}</span>
        <div class="d-row" style="gap: 8px; margin-top: 4px">
          <input v-model="entryFilter" class="d-input d-grow" placeholder="Filter paths" @input="loadEntries" />
          <label class="d-caption d-row" style="gap: 4px"><input v-model="onlySummaries" type="checkbox" @change="loadEntries" />Only with summary</label>
        </div>
      </div>
      <div class="d-grow entries">
        <div v-for="e in entries" :key="e.path" class="entry">
          <div class="d-row" style="gap: 8px">
            <Icon :name="e.kind === 'dir' ? 'folder' : 'log'" :size="13" class="d-muted" />
            <span class="d-ellipsis d-grow selectable">{{ e.path }}</span>
            <span class="d-caption d-muted d-num">{{ sizeText(e.size) }}</span>
            <span v-if="e.modified" class="d-caption d-muted">{{ dateText(e.modified) }}</span>
            <span v-if="e.sha256" v-dtip="`SHA-256 ${e.sha256}`" class="d-caption d-muted"><Icon name="check" :size="11" /></span>
          </div>
          <div v-if="e.summary" class="summary" :class="{ stale: e.summaryState === 'stale' }">
            <span class="d-caption d-muted">AI summary{{ e.summaryBy ? ` by ${e.summaryBy}` : "" }}{{ e.summaryWritten ? `, ${dateText(e.summaryWritten)}` : "" }}{{ e.summaryState === "stale" ? " – of an older version" : "" }}</span>
            <span class="selectable">{{ e.summary }}</span>
          </div>
        </div>
        <div v-if="!entries.length" class="d-center d-muted d-caption" style="padding: 20px">
          {{ selected.updated ? "No matching entries" : "No metadata yet – Access or Refresh reads it." }}
        </div>
      </div>
    </div>
    <div v-else class="d-center d-muted d-grow">Choose a file source</div>

    <DModal v-if="confirmClear" :width="400" @close="confirmClear = null">
      <div class="d-col" style="gap: 10px">
        <strong>{{ confirmClear.what === "all" ? "Clear the stored metadata?" : "Clear the summaries?" }}</strong>
        <span class="d-muted">
          {{ confirmClear.what === "all" ? "Deletes the paths, checksums and AI summaries of this source. Access or Refresh reads the metadata again." : "Deletes the AI summaries of this source; metadata and checksums are kept." }}
          This cannot be undone.
        </span>
        <div class="d-row" style="gap: 8px; justify-content: flex-end">
          <button class="d-btn" @click="confirmClear = null">Cancel</button>
          <button class="d-btn d-primary" @click="doClear"><Icon name="trash" :size="12" />Clear</button>
        </div>
      </div>
    </DModal>
  </div>
</template>

<style scoped>
.row { flex: none; }
.kind { border: 1px solid var(--d-line); border-radius: 4px; padding: 0 4px; }
.empty { flex: none; padding: 12px; line-height: 1.4; }
.foot { flex: none; padding: 10px 8px 4px; line-height: 1.35; border-top: 1px solid var(--d-line); }
/* flex: none – with many entries the list took the height and the head shrank: the filter field and the status line
   were drawn over the first rows (Linux, 2026-11-28) */
.head { flex: none; gap: 4px; padding: 10px 14px; border-bottom: 1px solid var(--d-line); }
.head > * { flex: none; }
.entries { overflow-y: auto; padding: 4px 14px; }
.entry { padding: 5px 0; border-bottom: 1px solid var(--d-line); }
.summary { display: flex; flex-direction: column; gap: 2px; margin: 4px 0 2px 21px; padding: 6px 8px; border-radius: 6px; background: var(--d-row-hover, rgba(127, 127, 127, 0.08)); }
.summary.stale { opacity: 0.65; }
.selectable { user-select: text; }
</style>
