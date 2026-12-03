<script setup lang="ts">
// Local port of one forward (label, port, error, copy menu for DB tools, optional reset to the yaml default).
import { computed, ref, watch } from "vue";
import { api, type ForwardView } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import CopyMenu from "./CopyMenu.vue";

const props = defineProps<{ server: string; forward: ForwardView; disabled?: boolean; showReset?: boolean; hideLabel?: boolean }>();
const o = useOverview();
const text = ref(props.forward.portText);
const focused = ref(false);
watch(() => props.forward.portText, (v) => {
  if (!focused.value) text.value = v;
});

const error = computed(() => {
  const t = text.value.trim();
  if (!t) return null; // empty = this forward is off
  return /^\d+$/.test(t) && +t >= 1 && +t <= 65535 ? null : "Invalid port (1–65535)";
});
const isDefault = computed(() => text.value.trim() === (props.forward.defaultPort?.toString() ?? ""));
const def = computed(() => props.forward.defaultPort?.toString() ?? "–");

function input() {
  if (!error.value) void o.run(() => api.setPort(props.server, props.forward.index, text.value.trim()));
}
</script>

<template>
  <span class="row fwd">
    <span v-if="!hideLabel" class="muted small">{{ forward.label }}</span>
    <input
      v-model="text"
      class="port"
      :class="{ invalid: !!error }"
      placeholder="–"
      :disabled="disabled"
      v-tip="`localhost:${text || '–'} → ${forward.target}\nLeave empty to skip this forward. Default: ${def}`"
      @focus="focused = true"
      @blur="focused = false"
      @input="input"
    />
    <span v-if="error" class="red" v-tip="error"><Icon name="warning" /></span>
    <CopyMenu v-if="!showReset && forward.engine" :items="forward.copyItems" />
    <!-- a web forward's "Open" sits where a database forward has its copy menu: next to the port it opens, so the
         columns after it (☆, log, files, terminal) line up in every row (2026-12-03: Open + files shifted the row) -->
    <slot v-else-if="!showReset && $slots.default" />
    <!-- keeps the ports of database and other forwards in one column -->
    <span v-else-if="!showReset" class="icon-btn invisible" />
    <button
      v-if="showReset"
      class="icon-btn"
      :class="{ invisible: isDefault }"
      :disabled="isDefault || disabled"
      v-tip="`Default from the connection: ${def}`"
      @click="o.run(() => api.resetPort(server, forward.index))"
    ><Icon name="undo" /></button>
  </span>
</template>

<style scoped>
.fwd { gap: 4px; flex: none; }
.port { width: 58px; text-align: right; font-variant-numeric: tabular-nums; }
</style>
