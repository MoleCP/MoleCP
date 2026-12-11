<script setup lang="ts">
// AI Assistants → Data Catalog → APIs (ADR 0060): the API description AI assistants read through api_list /
// api_describe – source (uploaded file or URL, also an external one), operations by tag with their AI access, and
// the text api_describe returns for one operation. Excluded operations are shown greyed with the reason; AI
// assistants never see them.
import { computed, ref, watch } from "vue";
import { api, type ApiModuleView, type ApiOperationView } from "../../lib/api";
import { wordsQuery } from "../../lib/search";
import { goTo } from "../../stores/navigation";
import { dateText } from "../../components/data/dataFormat";
import { vDtip } from "../../components/data/tooltip";
import DIcon from "../../components/data/DIcon.vue";
import DSplitter from "../../components/data/DSplitter.vue";

const props = defineProps<{ module: ApiModuleView }>();
const emit = defineEmits<{ changed: [view: ApiModuleView] }>();

const filter = ref("");
const selected = ref<string | null>(null);
const text = ref("");
const busy = ref(false);
const error = ref<string | null>(null);
const detailHeight = ref(240);

watch(
  () => props.module.key,
  () => {
    selected.value = null;
    text.value = "";
    error.value = null;
  },
);

const rows = computed(() => {
  const query = wordsQuery(filter.value);
  return props.module.operations.filter((op) => query.matches(op.id, op.method, op.path, op.summary, ...op.tags));
});
/** Operations grouped by their first tag, in description order. */
const groups = computed(() => {
  const out: { tag: string; ops: ApiOperationView[] }[] = [];
  for (const op of rows.value) {
    const tag = op.tags[0] ?? "Untagged";
    const group = out.find((g) => g.tag === tag);
    if (group) group.ops.push(op);
    else out.push({ tag, ops: [op] });
  }
  return out;
});

function accessText(op: ApiOperationView): string {
  if (op.excluded) return "excluded";
  if (op.pending) return "not reviewed";
  return op.offered ?? op.choice;
}
function accessTip(op: ApiOperationView): string {
  if (op.excluded) return `Excluded – AI assistants do not see it and requests to it are refused: ${op.excluded}`;
  if (op.pending) return "Not reviewed yet – AI assistants see it only after the review in AI Assistants → Sources → APIs";
  if (op.offered === "write") return "AI assistants may call it; every call asks you first";
  return "AI assistants may call it (read)";
}

async function select(op: ApiOperationView) {
  selected.value = op.id;
  text.value = "";
  error.value = null;
  try {
    const value = await api.apiOperationText(props.module.key, op.id);
    if (selected.value === op.id) text.value = value;
  } catch (e) {
    error.value = String(e);
  }
}
async function run(action: () => Promise<ApiModuleView | null>) {
  busy.value = true;
  error.value = null;
  try {
    const view = await action();
    if (view) emit("changed", view);
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}
const sourceText = computed(() => {
  const m = props.module;
  if (!m.loaded) return m.specSource ? `Not loaded yet – ${m.specIsFile ? "upload the file" : `load it from ${m.specSource}`}.` : "No description – upload one.";
  const size = m.bytes >= 1024 ? `${Math.round(m.bytes / 1024)} KB` : `${m.bytes} bytes`;
  return `${m.specFormat} · ${m.loadedFrom || "uploaded file"} · loaded ${dateText(m.loaded)} · ${size}`;
});
</script>

<template>
  <div class="d-col d-grow">
    <div class="d-col" style="flex: none; padding: 12px; gap: 4px; border-bottom: 1px solid var(--d-line)">
      <div class="d-row">
        <b style="font-size: 15px">{{ module.specTitle || module.title }}</b>
        <span v-if="module.specVersion" class="d-muted d-caption">{{ module.specVersion }}</span>
        <span class="d-spacer" />
        <button
          v-if="module.specSource && !module.specIsFile"
          v-dtip="`Load the description again from ${module.specSource}`"
          class="d-btn"
          :disabled="busy"
          @click="run(() => api.apiLoad(module.key))"
        >
          <DIcon name="reload" :size="12" />{{ module.loaded ? "Reload" : "Load" }}
        </button>
        <button v-dtip="'Upload an OpenAPI / Swagger file (JSON or YAML)'" class="d-btn" :disabled="busy" @click="run(() => api.apiUpload(module.key))">
          <DIcon name="export" :size="12" />Upload…
        </button>
      </div>
      <span class="d-muted">{{ module.title }} · {{ module.baseUrl }}</span>
      <span class="d-muted">{{ sourceText }}</span>
      <span class="d-muted">
        Searched by <i>find_data</i>; AI assistants call it through <i>api_list</i>, <i>api_describe</i> and <i>api_call</i>.
      </span>
      <div class="d-row">
        <span class="d-muted">Login and AI access:</span>
        <button class="d-link" v-dtip="'AI Assistants → Sources → APIs'" @click="goTo('sources', 'apis')">APIs…</button>
        <span v-if="module.pending" class="d-warn-text d-caption">{{ module.pending }} not reviewed</span>
      </div>
      <span v-if="module.ai === 'named'" class="d-muted d-row" style="gap: 5px">
        <DIcon name="hand" :size="12" /> Not searched: AI assistants use this API only when you name it.
      </span>
      <span v-if="error" class="d-warn-text d-row" style="gap: 5px"><DIcon name="warning" :size="12" /> {{ error }}</span>
    </div>
    <template v-if="module.operations.length">
      <div class="d-row" style="flex: none; padding: 8px">
        <input v-model="filter" class="d-input d-grow" placeholder="Filter operations, e.g. invoices | customers" />
        <span class="d-muted d-caption d-num">{{
          rows.length === module.operations.length ? `${rows.length} operations` : `${rows.length} of ${module.operations.length} operations`
        }}</span>
      </div>
      <div class="d-grow d-struct-table">
        <table>
          <thead>
            <tr><th style="width: 70px">Method</th><th>Path</th><th>Summary</th><th style="width: 100px">AI</th></tr>
          </thead>
          <tbody>
            <template v-for="group in groups" :key="group.tag">
              <tr class="api-tag-row"><td colspan="4">{{ group.tag }}</td></tr>
              <tr
                v-for="op in group.ops"
                :key="op.id"
                :class="{ 'g-row-on': op.id === selected, 'api-excluded': op.excluded }"
                @click="select(op)"
              >
                <td class="api-mono">{{ op.method }}</td>
                <td class="api-mono">{{ op.path }} <span v-if="op.deprecated" class="d-muted d-caption">deprecated</span></td>
                <td class="d-muted">{{ op.summary }}</td>
                <td v-dtip="accessTip(op)" class="d-muted">{{ accessText(op) }}</td>
              </tr>
            </template>
          </tbody>
        </table>
      </div>
      <DSplitter v-model:size="detailHeight" axis="y" after :min="100" :max="600" />
      <div class="d-col" :style="{ height: `${detailHeight}px`, flex: 'none', overflow: 'auto' }">
        <pre v-if="text" class="d-mono" style="margin: 0; padding: 8px; white-space: pre-wrap; user-select: text">{{ text }}</pre>
        <div v-else class="d-empty">Select an operation to see what <i>api_describe</i> tells AI assistants.</div>
      </div>
    </template>
    <div v-else class="d-empty">
      <DIcon name="book" :size="30" />
      <h3>No operations</h3>
      <p>Load or upload the API description (OpenAPI 3 or Swagger 2).</p>
    </div>
  </div>
</template>

<style>
.d-struct-table tbody tr.api-tag-row td {
  font-weight: 600;
  background: var(--d-side);
}
.d-struct-table td.api-mono {
  font-family: var(--d-mono);
  font-size: 12px;
}
.d-struct-table tbody tr.api-excluded td {
  opacity: 0.5;
}
</style>
