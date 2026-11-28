<script setup lang="ts">
// Value viewer (double-click / "Show Value…"): Original, JSON / XML formatted and hex dump – formatted by the engine
// (ValueFormatter keeps key order and string contents exactly), line wrap, character/byte/line counts, Copy.
// A floating panel that can be moved; values are shown only, never stored.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { copyText, dataApi, type ValueFormat } from "../../lib/api-data";
import type { ValueViewRequest } from "../../stores/dataBrowser";
import { vDtip } from "./tooltip";
import { jsonHtml } from "./dataFormat";
import DIcon from "./DIcon.vue";

const props = defineProps<{ request: ValueViewRequest }>();
const emit = defineEmits<{ close: [] }>();

const formats = ref<ValueFormat[]>(["text"]);
const format = ref<ValueFormat>("text");
const text = ref("");
const wrap = ref(true);
const position = ref({ x: Math.max(20, window.innerWidth / 2 - 340), y: Math.max(20, window.innerHeight / 2 - 260) });
const titles: Record<ValueFormat, string> = { text: "Original", json: "JSON (formatted)", xml: "XML (formatted)", hex: "Hex" };

const info = computed(() => {
  const value = props.request.value;
  if (value === null) return "NULL";
  const chars = [...value].length;
  const bytes = new TextEncoder().encode(value).length;
  const lines = value.split("\n").length;
  let out = `${chars.toLocaleString("en-US")} characters`;
  if (bytes !== chars) out += ` · ${bytes.toLocaleString("en-US")} bytes`;
  if (lines > 1) out += ` · ${lines.toLocaleString("en-US")} lines`;
  return out;
});
const jsonColored = computed(() => (format.value === "json" && text.value.length < 2_000_000 ? jsonHtml(text.value) : null));

async function render(wanted?: ValueFormat) {
  const value = props.request.value;
  if (value === null) return;
  try {
    const answer = await dataApi.formatValue(value, wanted);
    formats.value = answer.formats;
    format.value = answer.format;
    text.value = answer.text;
  } catch {
    text.value = value;
  }
}
watch(() => props.request, () => void render(), { immediate: true });

function drag(event: PointerEvent) {
  const start = { x: event.clientX - position.value.x, y: event.clientY - position.value.y };
  const el = event.currentTarget as HTMLElement;
  el.setPointerCapture(event.pointerId);
  const move = (e: PointerEvent) => (position.value = { x: Math.max(0, e.clientX - start.x), y: Math.max(0, e.clientY - start.y) });
  const up = () => {
    el.removeEventListener("pointermove", move);
    el.removeEventListener("pointerup", up);
  };
  el.addEventListener("pointermove", move);
  el.addEventListener("pointerup", up);
}
function key(event: KeyboardEvent) {
  if (event.key === "Escape") emit("close");
}
onMounted(() => window.addEventListener("keydown", key));
onBeforeUnmount(() => window.removeEventListener("keydown", key));
</script>

<template>
  <Teleport to="body">
    <div class="d-float d-viewer" :style="{ left: `${position.x}px`, top: `${position.y}px` }">
      <div class="d-viewer-title" @pointerdown="drag">
        <button class="d-icon-btn" title="Close (Esc)" @pointerdown.stop @click="emit('close')"><DIcon name="x" :size="12" /></button>
        <b class="d-ellipsis">{{ request.column }}</b>
        <span class="d-muted d-caption d-ellipsis">{{ request.context }} · row {{ request.row + 1 }}</span>
      </div>
      <div class="d-bar">
        <span v-if="request.value !== null" class="d-segmented">
          <button v-for="f in formats" :key="f" :class="{ 'd-active': f === format }" @click="render(f)">{{ titles[f] }}</button>
        </span>
        <label v-if="request.value !== null" class="d-check d-caption"><input v-model="wrap" type="checkbox" :disabled="format === 'hex'" /> Wrap lines</label>
        <span class="d-spacer" />
        <span class="d-muted d-caption">{{ info }}</span>
        <button v-dtip="'Copy the shown text (formatted, if chosen)'" class="d-btn" :disabled="request.value === null" @click="copyText(text)"><DIcon name="copy" :size="11" /> Copy</button>
      </div>
      <div v-if="request.value === null" class="d-empty"><span class="k-null">NULL</span></div>
      <pre v-else-if="jsonColored !== null" class="d-viewer-text" :class="{ 'd-wrap': wrap }" v-html="jsonColored" />
      <pre v-else class="d-viewer-text" :class="{ 'd-wrap': wrap && format !== 'hex' }">{{ text }}</pre>
      <div v-if="request.kind === 'binary'" class="d-muted d-caption" style="padding: 5px 10px; border-top: 1px solid var(--d-line)">
        Binary column – the Data grid reads it as hex: 16 bytes are shown as UUID, others as 0x…. In own queries use HEX({{ request.column }}) (MySQL 8:
        BIN_TO_UUID({{ request.column }})).
      </div>
    </div>
  </Teleport>
</template>

<style>
.d-viewer {
  position: fixed;
  z-index: 7000;
  width: 680px;
  height: 480px;
  min-width: 360px;
  min-height: 220px;
  max-width: calc(100vw - 20px);
  max-height: calc(100vh - 20px);
  resize: both;
  overflow: hidden;
  display: flex;
  flex-direction: column;
  background: var(--d-bg);
  border-radius: 10px;
  box-shadow: var(--d-shadow);
}
.d-viewer-title {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 10px;
  background: var(--d-bar);
  border-bottom: 1px solid var(--d-line);
  cursor: grab;
  user-select: none;
}
.d-viewer-text {
  flex: 1;
  margin: 0;
  overflow: auto;
  padding: 6px 8px;
  font-family: var(--d-mono);
  font-size: 12.5px;
  white-space: pre;
  user-select: text;
}
.d-viewer-text.d-wrap {
  white-space: pre-wrap;
  word-break: break-word;
}
</style>
