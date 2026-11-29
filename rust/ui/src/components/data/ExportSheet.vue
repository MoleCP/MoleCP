<script setup lang="ts">
// Export sheet (ExportModel / ExportSheet port): format + options (remembered by the engine), rows (selected /
// shown / all – "all" runs the statement again without the limit, in the engine), visible or all columns, preview,
// Copy to Clipboard / Save…. The engine renders the text and writes the file (Save panel) – the only way row data
// reaches the disk, and only by the user's explicit Save.
import { computed, onMounted, ref, watch } from "vue";
import { dataApi, errorText, type ExportOptions, type ExportRequest } from "../../lib/api-data";
import type { ExportSheetRequest } from "../../stores/dataBrowser";
import { useDataShared } from "../../stores/dataShared";
import { vDtip } from "./tooltip";
import DModal from "./DModal.vue";

const props = defineProps<{ request: ExportSheetRequest }>();
const emit = defineEmits<{ close: [] }>();
const shared = useDataShared();

const options = ref<ExportOptions | null>(null);
const rows = ref<ExportRequest["rows"]>(props.request.selected && props.request.selected.length > 1 ? "selected" : "shown");
const visibleOnly = ref(true);
const preview = ref("");
const busy = ref(false);
const message = ref<string | null>(null);
const failed = ref(false);

const hiddenCount = computed(() => props.request.result.columns.length - props.request.visible.length);
const columns = computed(() => (visibleOnly.value ? props.request.visible : props.request.result.columns.map((_c, i) => i)));

function exportRequest(): ExportRequest | null {
  if (!options.value) return null;
  return {
    resultId: props.request.resultId,
    name: props.request.name,
    rows: rows.value,
    rowIndexes: props.request.selected ?? [],
    rowOrder: props.request.rowOrder ?? null,
    sort: props.request.sort ?? null,
    columns: columns.value,
    options: options.value,
  };
}

let previewRequest = 0;
async function refreshPreview() {
  const request = exportRequest();
  if (!request) return;
  const mine = ++previewRequest;
  try {
    const text = await dataApi.exportPreview(request);
    if (mine === previewRequest) preview.value = text;
  } catch (e) {
    if (mine === previewRequest) preview.value = errorText(e);
  }
}

onMounted(async () => {
  const loaded = await dataApi.exportOptions().catch(() => null);
  options.value = { ...(loaded ?? { format: "csv", delimiter: ",", header: true, quoteAll: false, nullText: "", bom: false, crlf: false, rowsPerInsert: 100, tableName: "export" }), tableName: props.request.name };
});

watch(
  options,
  (value) => {
    if (!value) return;
    void dataApi.setExportOptions(value).catch(() => undefined);
    void refreshPreview();
  },
  { deep: true },
);
watch([rows, visibleOnly], () => void refreshPreview());

function excelPreset() {
  if (!options.value) return;
  options.value = { ...options.value, format: "csv", delimiter: ";", header: true, quoteAll: false, bom: true, crlf: true };
}

async function run(target: "file" | "clipboard") {
  const request = exportRequest();
  if (!request) return;
  busy.value = true;
  failed.value = false;
  message.value = rows.value === "all" ? "Reading all rows…" : null;
  try {
    const outcome = await dataApi.export(request, target);
    if (outcome.done) {
      const capped = outcome.capped ? ` – stopped at ${shared.settings.exportMaxRows.toLocaleString("en-US")} rows` : "";
      const count = outcome.rows.toLocaleString("en-US");
      message.value = target === "clipboard" ? `${count} rows copied to the clipboard${capped}` : `${count} rows saved${outcome.path ? ` to ${outcome.path}` : ""}${capped}`;
      if (target === "file") setTimeout(() => emit("close"), 900);
    } else if (outcome.cancelled) {
      message.value = null;
    } else {
      failed.value = true;
      message.value = outcome.error;
    }
  } catch (e) {
    failed.value = true;
    message.value = errorText(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <DModal :width="600" @close="emit('close')">
    <h2>Export “{{ request.name }}”</h2>
    <div v-if="options" class="d-export-grid">
      <span class="d-muted">Format</span>
      <select v-model="options.format" class="d-select" style="width: 200px">
        <option value="csv">CSV / TSV</option>
        <option value="json">JSON</option>
        <option value="sql">SQL INSERT</option>
        <option value="markdown">Markdown table</option>
      </select>

      <span class="d-muted">Rows</span>
      <div class="d-col" style="gap: 4px">
        <label v-if="request.selected && request.selected.length" class="d-check"><input v-model="rows" type="radio" value="selected" /> Selected rows ({{ request.selected.length }})</label>
        <label class="d-check"><input v-model="rows" type="radio" value="shown" /> Shown rows ({{ request.result.rows.length.toLocaleString("en-US") }})</label>
        <label v-if="request.canFetchAll" class="d-check"><input v-model="rows" type="radio" value="all" /> All rows (fetched again without the limit)</label>
      </div>

      <template v-if="hiddenCount > 0">
        <span class="d-muted">Columns</span>
        <label class="d-check"><input v-model="visibleOnly" type="checkbox" /> Only visible columns ({{ hiddenCount }} hidden)</label>
      </template>

      <template v-if="options.format === 'csv'">
        <span class="d-muted">Separator</span>
        <div class="d-row">
          <select v-model="options.delimiter" class="d-select" style="width: 150px">
            <option value=",">Comma ,</option>
            <option value=";">Semicolon ;</option>
            <option :value="'\t'">Tab (TSV)</option>
            <option value="|">Pipe |</option>
          </select>
          <span class="d-spacer" />
          <button v-dtip="'Semicolon, UTF-8 BOM, Windows line endings – opens correctly in Excel with German regional settings'" class="d-btn" @click="excelPreset">Excel preset</button>
        </div>
        <span class="d-muted">Options</span>
        <div class="d-col" style="gap: 6px">
          <div class="d-row" style="gap: 14px">
            <label class="d-check"><input v-model="options.header" type="checkbox" /> Header row</label>
            <label class="d-check"><input v-model="options.quoteAll" type="checkbox" /> Quote all fields</label>
          </div>
          <div class="d-row" style="gap: 14px">
            <label class="d-check"><input v-model="options.bom" type="checkbox" /> UTF-8 BOM (Excel)</label>
            <label class="d-check"><input v-model="options.crlf" type="checkbox" /> Windows line endings</label>
          </div>
          <label class="d-row">NULL as <select v-model="options.nullText" class="d-select"><option value="">empty</option><option value="NULL">NULL</option><option value="\N">\N</option></select></label>
        </div>
      </template>
      <template v-else-if="options.format === 'json'">
        <span />
        <span class="d-muted d-caption">Array of objects; numbers and JSON columns keep their type, NULL → null.</span>
      </template>
      <template v-else-if="options.format === 'sql'">
        <span class="d-muted">Table</span>
        <div class="d-row">
          <input v-model="options.tableName" class="d-input" style="width: 220px" placeholder="table" />
          <span class="d-muted">Rows per INSERT</span>
          <input v-model.number="options.rowsPerInsert" class="d-input d-num" type="number" min="1" style="width: 70px" />
        </div>
      </template>
      <template v-else>
        <span class="d-muted">Options</span>
        <label class="d-row">NULL as <select v-model="options.nullText" class="d-select"><option value="">empty</option><option value="NULL">NULL</option><option value="\N">\N</option></select></label>
      </template>
    </div>
    <div class="d-muted d-caption" style="margin: 12px 0 4px">Preview</div>
    <pre class="d-export-preview">{{ preview }}</pre>
    <div class="d-actions">
      <span v-if="busy" class="d-spinner" />
      <span v-if="message" class="d-caption d-ellipsis" :class="failed ? 'd-error-text' : 'd-muted'" style="flex: 1; text-align: left">{{ message }}</span>
      <span v-else class="d-spacer" />
      <button class="d-btn" @click="emit('close')">Cancel</button>
      <button class="d-btn" :disabled="busy || !options" @click="run('clipboard')">Copy to Clipboard</button>
      <button class="d-btn d-primary" :disabled="busy || !options" @click="run('file')">Save…</button>
    </div>
  </DModal>
</template>

<style>
.d-export-preview {
  margin: 0;
  height: 150px;
  overflow: auto;
  font-family: var(--d-mono);
  font-size: 11px;
  background: var(--d-control);
  border: 1px solid var(--d-line);
  border-radius: 5px;
  padding: 6px;
  user-select: text;
}
</style>
