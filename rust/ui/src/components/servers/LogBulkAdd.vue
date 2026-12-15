<script setup lang="ts">
// "Add Logs from Server…" (user 2026-12-15): one read of the server's log files (the same read as "Detect Logs…",
// on click – ADR 0055), then several files at once, each becoming a log module with the preset that fits it. The
// result is kept while the editor is open, so a further module or "Detect Logs…" does not log in again.
import { computed, onMounted, reactive, ref } from "vue";
import { api, type ConnectionDraft, type LogDetected, type LogPresetView } from "../../lib/api";
import { applyLogPreset, detections, folderOf, suggestName, validModuleName } from "../../lib/logSetup";
import { emptyModule, useConnections } from "../../stores/connections";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import Segmented from "../ui/Segmented.vue";

const props = defineProps<{ draft: ConnectionDraft }>();
const emit = defineEmits<{ close: []; added: [count: number] }>();
const cs = useConnections();
const connection = computed(() => props.draft.originalName ?? "");

const presets = ref<LogPresetView[]>([]);
onMounted(async () => {
  presets.value = await api.logPresets().catch(() => []);
  const cached = detections.get(connection.value);
  if (cached) fill(cached.files);
});

const step = ref<"ask" | "reading" | "list">("ask");
const error = ref<string | null>(null);
const readAt = ref<number | null>(null);
async function read() {
  step.value = "reading";
  error.value = null;
  try {
    const files = await api.logDetect(connection.value);
    detections.set(connection.value, { at: Date.now(), files });
    fill(files);
  } catch (e) {
    error.value = String(e);
    step.value = "ask";
  }
}

interface Row {
  file: LogDetected;
  /** A log module of this connection reads it already */
  existing: string | null;
  checked: boolean;
  name: string;
  ai: "auto" | "named" | "off";
}
const rows = ref<Row[]>([]);
const maskIps = ref(false);
function fill(files: LogDetected[]) {
  const used = new Set(props.draft.modules.map((m) => m.name).filter(Boolean));
  rows.value = files.map((file) => {
    const existing = props.draft.modules.find((m) => m.type === "logs" && m.path.trim() === file.path)?.name ?? null;
    const name = existing ? "" : suggestName(file.path, used);
    if (name) used.add(name);
    // a file a preset fits is the likely choice; plain text and unreadable files stay unticked
    return reactive<Row>({ file, existing, checked: !existing && !file.error && !!file.preset, name, ai: "named" });
  });
  readAt.value = detections.get(connection.value)?.at ?? Date.now();
  step.value = "list";
}

/** Rows by folder, in the order the server listed them (newest first) */
const groups = computed(() => {
  const map = new Map<string, Row[]>();
  for (const r of rows.value) map.set(folderOf(r.file.path), [...(map.get(folderOf(r.file.path)) ?? []), r]);
  return [...map.entries()];
});
const chosen = computed(() => rows.value.filter((r) => r.checked));
const taken = computed(() => new Set(props.draft.modules.map((m) => m.name)));
/** Why a chosen row's name cannot be used (null = fine) */
function nameProblem(r: Row): string | null {
  const name = r.name.trim();
  if (!name) return "Enter a name";
  if (!validModuleName(name)) return "Letters, digits, . _ - only (not starting with -)";
  if (taken.value.has(name)) return "Another module of this connection has this name";
  if (chosen.value.filter((x) => x.name.trim() === name).length > 1) return "Two chosen files have this name";
  return null;
}
const blocked = computed(() => !chosen.value.length || chosen.value.some((r) => nameProblem(r)));
const allChecked = computed(() => {
  const open = rows.value.filter((r) => !r.existing && !r.file.error);
  return open.length > 0 && open.every((r) => r.checked);
});
function checkAll(on: boolean) {
  for (const r of rows.value) if (!r.existing && !r.file.error) r.checked = on;
}

const databases = computed(() => props.draft.modules.filter((x) => x.type === "database").map((x) => x.name).filter(Boolean));
function add() {
  if (blocked.value) return;
  for (const r of chosen.value) {
    const m = emptyModule("logs", props.draft);
    m.name = r.name.trim();
    m.path = r.file.path;
    m.ai = r.ai;
    m.logs.format = "text";
    const preset = r.file.preset ? presets.value.find((p) => p.id === r.file.preset) : undefined;
    if (preset) applyLogPreset(m, preset, databases.value);
    m.path = r.file.path;
    m.logs.rotated = true;
    m.logs.maskIps = maskIps.value;
    props.draft.modules.push(m);
  }
  cs.touch();
  emit("added", chosen.value.length);
  emit("close");
}

const sizeText = (n: number | null) => (n === null ? "" : n < 1048576 ? `${Math.max(1, Math.round(n / 1024))} KB` : `${(n / 1048576).toFixed(1)} MB`);
const timeText = (ms: number | null) => (ms === null ? "" : new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }));
const AI_OPTIONS: { value: Row["ai"]; label: string }[] = [
  { value: "auto", label: "auto" },
  { value: "named", label: "named" },
  { value: "off", label: "off" },
];
</script>

<template>
  <Modal :title="`Add Logs from ${connection}`" :width="step === 'list' ? 880 : 480" escape @close="emit('close')">
    <div v-if="step !== 'list'" class="col" style="gap: 10px">
      <span class="small">Reads, with this connection's login: the list of files in <span class="mono">/var/log</span> (two levels),
        whether the usual log places are readable, and the first and last lines of up to 24 files – to suggest a preset for
        each. The lines are shown only here; nothing is stored. You then choose the files that become log modules.</span>
      <span v-if="error" class="small orange">{{ error }}</span>
    </div>
    <template v-else>
      <span class="small muted">Read with {{ connection }}’s login at {{ timeText(readAt) }} – the session stays open while you set up
        logs, so “Preview” needs no new login.</span>
      <table class="files">
        <thead>
          <tr>
            <th class="cb"><input type="checkbox" :checked="allChecked" aria-label="Choose all" @change="checkAll(!allChecked)" /></th>
            <th>File</th>
            <th>Size</th>
            <th>Detected</th>
            <th>Module name</th>
            <th>AI access</th>
          </tr>
        </thead>
        <tbody v-for="[folder, list] in groups" :key="folder">
          <tr class="group"><td colspan="6">{{ folder }}</td></tr>
          <tr v-for="r in list" :key="r.file.path" :class="{ on: r.checked, off: !!r.existing || !!r.file.error }">
            <td class="cb"><input v-model="r.checked" type="checkbox" :disabled="!!r.existing || !!r.file.error" :aria-label="`Add ${r.file.path}`" /></td>
            <td class="mono path ellipsis" v-tip="r.file.path">
              {{ r.file.path }}<span v-if="r.file.rotated" class="muted small"> + {{ r.file.rotated }} rotated</span>
            </td>
            <td class="small nowrap">{{ sizeText(r.file.size) }}</td>
            <td class="small ellipsis">
              <span v-if="r.file.error" class="orange" v-tip="r.file.error">not readable</span>
              <span v-else-if="r.file.label" v-tip="r.file.label">{{ r.file.label }}</span>
              <span v-else class="muted">no preset fits – plain text</span>
            </td>
            <td v-if="r.existing" colspan="2" class="small muted">already a module ({{ r.existing }})</td>
            <template v-else>
              <td>
                <input v-model="r.name" class="name" :class="{ bad: r.checked && nameProblem(r) }" :disabled="!r.checked" v-tip="r.checked ? nameProblem(r) : null" />
              </td>
              <td><Segmented v-model="r.ai" :options="AI_OPTIONS" :disabled="!r.checked" /></td>
            </template>
          </tr>
        </tbody>
      </table>
      <div v-if="!rows.length" class="small muted" style="padding: 10px 0">No log files found – add a log module and enter its path yourself.</div>
      <span class="small muted">Rotated copies (<span class="mono">.1</span>, <span class="mono">.2.gz</span> …) are read with their file. Format, pattern and
        time field come from the preset – change them in each module afterwards; “Preview” shows how the lines are read.</span>
    </template>
    <template #footer>
      <template v-if="step === 'list'">
        <label class="row small grow"><input v-model="maskIps" type="checkbox" />mask IP addresses for AI assistants</label>
        <button class="btn" @click="read"><Icon name="refresh" :size="12" />Read Again</button>
        <button class="btn" @click="emit('close')">Cancel</button>
        <button class="btn primary" :disabled="blocked" @click="add">
          <Icon name="plus" :size="12" />Add {{ chosen.length }} Log Module{{ chosen.length === 1 ? "" : "s" }}
        </button>
      </template>
      <template v-else>
        <button class="btn" @click="emit('close')">Cancel</button>
        <button class="btn primary" :disabled="step === 'reading'" @click="read"><Icon name="search" :size="12" />{{ step === "reading" ? "Reading…" : "Read" }}</button>
      </template>
    </template>
  </Modal>
</template>

<style scoped>
.files { width: 100%; border-collapse: collapse; margin: 8px 0; table-layout: fixed; }
.files th { text-align: left; font-weight: 500; color: var(--muted); font-size: 11px; padding: 4px 6px; border-bottom: 1px solid var(--line); }
.files th:nth-child(2) { width: 34%; }
.files th:nth-child(3) { width: 64px; }
.files th:nth-child(4) { width: 22%; }
.files th:nth-child(5) { width: 130px; }
.files th:nth-child(6) { width: 150px; }
.files td { padding: 3px 6px; border-bottom: 1px solid var(--line); vertical-align: middle; }
.files .cb { width: 26px; }
.files tr.group td { background: var(--sidebar); font-size: 11px; font-weight: 600; color: var(--muted); padding-top: 6px; }
.files tr.on td { background: var(--accent-soft, rgba(10, 102, 217, 0.06)); }
.files tr.off td { color: var(--muted); }
.name { width: 100%; }
.name.bad { border-color: var(--orange, #e8890c); }
.nowrap { white-space: nowrap; }
.path { font-size: 11px; }
</style>
