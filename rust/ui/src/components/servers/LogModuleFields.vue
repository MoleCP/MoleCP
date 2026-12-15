<script setup lang="ts">
// The fields of a log module (ADR 0062): a preset fills the generic settings (format, pattern, csv columns, time field)
// – connections.yaml stores those, never the preset, so any product works without an app change. "Preview" (on click,
// ADR 0055) logs in with the saved connection and shows how the newest lines are read; the lines stay in this window.
import { computed, onMounted, ref } from "vue";
import { api, type ConnectionDraft, type LogDetected, type LogPresetView, type LogPreview, type ModuleDraft } from "../../lib/api";
import { applyLogPreset, detections } from "../../lib/logSetup";
import { useConnections } from "../../stores/connections";
import FormRow from "../ui/FormRow.vue";
import Icon from "../ui/Icon.vue";
import Segmented from "../ui/Segmented.vue";

const props = defineProps<{ draft: ConnectionDraft; module: ModuleDraft }>();
const cs = useConnections();
const m = computed(() => props.module);
const l = computed(() => props.module.logs);

const presets = ref<LogPresetView[]>([]);
onMounted(async () => {
  presets.value = await api.logPresets().catch(() => []);
});
const presetId = ref("");
function applyPreset(id: string) {
  presetId.value = "";
  const p = presets.value.find((x) => x.id === id);
  if (!p) return;
  applyLogPreset(m.value, p, databases.value);
  note.value = p.note;
  preview.value = null;
  cs.touch();
}
const note = ref("");
const isTable = computed(() => l.value.format === "table");
/** Database modules of this connection – a log table is read through one of them. */
const databases = computed(() => props.draft.modules.filter((x) => x.type === "database").map((x) => x.name).filter(Boolean));

const FORMATS = [
  { value: "json", label: "JSON lines" },
  { value: "logfmt", label: "logfmt" },
  { value: "csv", label: "csv" },
  { value: "pattern", label: "pattern" },
  { value: "text", label: "plain text" },
  { value: "table", label: "database table" },
] as const;
const patternTip =
  "The line with {field} placeholders: {field} = up to the next text, {field:quoted} = a quoted value, {field:%d/%b/%Y:%H:%M:%S %z} = a time in that layout (%Y %m %d %e %b %H %M %S %f %z %s).";

const previewing = ref(false);
const preview = ref<LogPreview | null>(null);
const previewError = ref<string | null>(null);
const saved = computed(() => props.draft.originalName ?? "");
async function runPreview() {
  previewing.value = true;
  previewError.value = null;
  preview.value = null;
  try {
    preview.value = await api.logPreview(saved.value, m.value);
  } catch (e) {
    previewError.value = String(e);
  } finally {
    previewing.value = false;
  }
}
// "Detect Logs…" (ADR 0055): only after the user read what is read – then a list to pick from, nothing stored. The
// list of this editor session is kept (lib/logSetup) – a further module shows it without reading the server again.
const detectStep = ref<"off" | "ask" | "reading" | "done">("off");
const detected = ref<LogDetected[]>([]);
function openDetect() {
  const cached = detections.get(saved.value);
  if (cached) {
    detected.value = cached.files;
    detectStep.value = "done";
  } else {
    detectStep.value = "ask";
  }
}
const detectError = ref<string | null>(null);
async function detect() {
  detectStep.value = "reading";
  detectError.value = null;
  try {
    detected.value = await api.logDetect(saved.value);
    detections.set(saved.value, { at: Date.now(), files: detected.value });
    detectStep.value = "done";
  } catch (e) {
    detectError.value = String(e);
    detectStep.value = "ask";
  }
}
function useDetected(d: LogDetected) {
  m.value.path = d.path;
  if (d.preset) applyPreset(d.preset);
  m.value.path = d.path;
  detectStep.value = "off";
  cs.touch();
}
const sizeText = (n: number | null) => (n === null ? "" : n < 1048576 ? `${(n / 1024).toFixed(0)} KB` : `${(n / 1048576).toFixed(1)} MB`);

const fieldText = (v: unknown) => (v === null ? "–" : typeof v === "object" ? JSON.stringify(v) : String(v));
const MODE_TEXT = {
  full: "jq on the server – full mode",
  reduced: "no jq on the server – reduced mode (prefiltered there, evaluated here)",
  minimal: "SFTP only – minimal mode (newest part of the file)",
} as const;
const aiHelp =
  "Automatic: AI assistants may evaluate this log whenever it fits your question.\nOnly when named: only when you name this connection.\nOff: assistants never see it. You are asked before the first access.";
</script>

<template>
  <FormRow label="Name"><input v-model="module.name" placeholder="e.g. access" class="short" /></FormRow>
  <FormRow label="Preset">
    <select :value="presetId" v-tip="'Fills format, pattern, columns and time field – you can change them afterwards'" @change="applyPreset(($event.target as HTMLSelectElement).value)">
      <option value="" disabled>Choose a preset…</option>
      <option v-for="p in presets" :key="p.id" :value="p.id">{{ p.label }}</option>
    </select>
    <button class="btn" :disabled="!saved" v-tip="saved ? 'Find log files on the server and the preset that fits them' : 'Save the connection first – detection logs in with it'" @click="openDetect"><Icon name="search" :size="12" />Detect Logs…</button>
  </FormRow>
  <span v-if="note" class="muted small hint">{{ note }}</span>
  <div v-if="detectStep !== 'off'" class="detect">
    <template v-if="detectStep === 'ask' || detectStep === 'reading'">
      <span class="small">Detect Logs reads, with this connection's login: the list of files in <span class="mono">/var/log</span> (two
        levels), whether the usual log places are readable, and the first and last lines of up to 24 files – to suggest a
        preset. The lines are shown only here; nothing is stored.</span>
      <span v-if="detectError" class="small orange">{{ detectError }}</span>
      <div class="row" style="gap: 6px; justify-content: flex-end">
        <button class="btn" @click="detectStep = 'off'">Cancel</button>
        <button class="btn" :disabled="detectStep === 'reading'" @click="detect"><Icon name="search" :size="12" />{{ detectStep === "reading" ? "Reading…" : "Read" }}</button>
      </div>
    </template>
    <template v-else>
      <div v-if="!detected.length" class="small muted">No log files found – enter the path yourself.</div>
      <div v-for="d in detected" :key="d.path" class="row drow">
        <span class="mono ellipsis" v-tip="d.path">{{ d.path }}</span>
        <span class="small muted">{{ sizeText(d.size) }}</span>
        <span v-if="d.error" class="small orange ellipsis" v-tip="d.error">not readable</span>
        <span v-else class="small muted ellipsis">{{ d.label ?? "no preset fits – plain text" }}</span>
        <button class="btn" :disabled="!!d.error" @click="useDetected(d)">Use</button>
      </div>
      <div class="row" style="justify-content: flex-end; gap: 6px">
        <button class="btn" v-tip="'Read the server’s log files again'" @click="detect"><Icon name="refresh" :size="12" />Read Again</button>
        <button class="btn" @click="detectStep = 'off'">Close</button>
      </div>
    </template>
  </div>
  <FormRow label="Format">
    <select v-model="module.logs.format" class="short" @change="preview = null; cs.touch()">
      <option v-for="f in FORMATS" :key="f.value" :value="f.value">{{ f.label }}</option>
    </select>
  </FormRow>
  <template v-if="!isTable">
    <FormRow label="File">
      <input v-model="module.path" placeholder="/var/log/nginx/access.log" v-tip="'Absolute path on the server – read with this connection’s login (no sudo; e.g. group adm on Debian / Ubuntu). * and ? in the file name read several logs as one: /var/log/nginx/*.access.log'" />
      <label class="row small" v-tip="'Also access.log.1, access.log.2.gz … – older entries are found by time'"><input v-model="module.logs.rotated" type="checkbox" @change="cs.touch()" />rotated files</label>
    </FormRow>
    <FormRow v-if="module.logs.format === 'pattern'" label="Pattern">
      <textarea v-model="module.logs.pattern" rows="2" class="mono pattern" placeholder="{remote_addr} - {user} [{time:%d/%b/%Y:%H:%M:%S %z}] &quot;{request}&quot; {status}" v-tip="patternTip" @input="cs.touch()" />
    </FormRow>
    <template v-if="module.logs.format === 'csv'">
      <FormRow label="Columns"><input v-model="module.logs.columns" placeholder="empty = the file's first line" @input="cs.touch()" /></FormRow>
      <FormRow label="Separator">
        <select v-model="module.logs.delimiter" class="short" @change="cs.touch()">
          <option value="">comma</option>
          <option value="semicolon">semicolon</option>
          <option value="tab">tab</option>
          <option value="pipe">pipe</option>
        </select>
      </FormRow>
    </template>
  </template>
  <template v-else>
    <FormRow label="Database">
      <select v-model="module.logs.database" class="short" @change="cs.touch()">
        <option v-if="!databases.length" value="" disabled>add a database module first</option>
        <option v-for="d in databases" :key="d" :value="d">{{ d }}</option>
      </select>
      <input v-model="module.logs.table" placeholder="mysql.slow_log" class="short" @input="cs.touch()" />
    </FormRow>
  </template>
  <FormRow label="Time field"><input v-model="module.logs.timeField" placeholder="optional – found automatically (time, timestamp, @timestamp, …)" @input="cs.touch()" /></FormRow>
  <FormRow label="AI access">
    <Segmented
      v-model="module.ai"
      :options="[{ value: 'auto', label: 'automatic' }, { value: 'named', label: 'only when named' }, { value: 'off', label: 'off' }]"
      @update:model-value="cs.touch()"
    />
    <span class="info" v-tip="aiHelp"><Icon name="info" :size="13" /></span>
    <label class="row small" v-tip="'AI assistants see 192.0.2.x instead of the full address – counting still uses the full address on the server'"><input v-model="module.logs.maskIps" type="checkbox" @change="cs.touch()" />mask IP addresses</label>
  </FormRow>
  <FormRow label="Limits">
    <input v-model="module.logs.maxTransfer" placeholder="MB" class="port" v-tip="'Transfer per evaluation in MB – empty = AI Assistants → Access'" @input="cs.touch()" />
    <input v-model="module.logs.maxTime" placeholder="seconds" class="port" v-tip="'Run time per evaluation in seconds – empty = AI Assistants → Access'" @input="cs.touch()" />
    <input v-model="module.logs.maxRows" placeholder="rows" class="port" v-tip="'Rows per answer – empty = AI Assistants → Access'" @input="cs.touch()" />
  </FormRow>
  <div v-if="!isTable" class="previewbox">
    <div class="row" style="gap: 8px">
      <button class="btn" :disabled="previewing || !saved || !module.path.trim()" v-tip="saved ? 'Logs in with this connection and reads the newest lines of the file – shown here only' : 'Save the connection first – the preview logs in with it'" @click="runPreview">
        <Icon name="eye" :size="12" />{{ previewing ? "Reading…" : "Preview" }}
      </button>
      <span v-if="preview" class="small muted">{{ MODE_TEXT[preview.mode] }} · {{ preview.parsedPercent }} % of the lines read<template v-if="preview.timeField"> · time field {{ preview.timeField }}</template></span>
      <span v-else-if="previewError" class="small orange ellipsis" v-tip="previewError">{{ previewError }}</span>
    </div>
    <div v-if="preview" class="lines">
      <div v-for="(p, i) in preview.lines" :key="i" class="pline" :class="{ unread: !p.fields }">
        <span class="mono raw">{{ p.line }}</span>
        <span v-if="p.fields" class="chips">
          <span v-for="(v, k) in p.fields" :key="k" class="chip"><b>{{ k }}</b> {{ fieldText(v) }}</span>
        </span>
        <span v-else class="small orange">not read by this format</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.short { max-width: 200px; flex: 0 0 200px !important; }
.port { flex: 0 0 90px !important; min-width: 0 !important; }
.hint { display: block; margin: 2px 0 6px; }
.info { color: var(--faint); cursor: help; flex: none; }
.mono { font-family: ui-monospace, monospace; font-size: 11px; }
.pattern { flex: 1 1 auto; width: 100%; min-width: 0; }
.previewbox { margin: 6px 0; }
.detect { display: flex; flex-direction: column; gap: 6px; margin: 4px 0 8px; padding: 8px 10px; border: 0.5px solid var(--line-strong); border-radius: 6px; }
.drow { display: grid; grid-template-columns: minmax(0, 1fr) 70px minmax(0, 1fr) auto; gap: 8px; align-items: center; }
.drow .small { text-align: left; }
.lines { margin-top: 6px; max-height: 260px; overflow: auto; border: 0.5px solid var(--line-strong); border-radius: 6px; }
.pline { display: flex; flex-direction: column; gap: 3px; padding: 5px 8px; border-bottom: 0.5px solid var(--line-strong); user-select: text; }
.pline.unread .raw { opacity: 0.7; }
.raw { white-space: pre-wrap; word-break: break-all; }
.chips { display: flex; flex-wrap: wrap; gap: 4px; }
.chip { font-size: 11px; padding: 0 5px; border-radius: 4px; background: var(--hover, rgba(127, 127, 127, 0.12)); max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.chip b { font-weight: 600; margin-right: 3px; }
</style>
