<script setup lang="ts">
// A failure (red) or the grey note of a faded one ("Last attempt failed at 14:32: …") under a Connect row, with ✕:
// dismisses every failure of the connection – tunnels, mount, terminal login (`molecp_engine::failures`). The log
// stays.
import { api } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";

defineProps<{ server: string; text: string; faded?: boolean; lines?: 1 | 2 }>();
const o = useOverview();
</script>

<template>
  <span class="fail small" :class="faded ? 'muted' : 'red'">
    <span class="selectable text" :class="lines === 1 ? 'one' : 'two'">{{ text }}</span>
    <button
      class="icon-btn grey x"
      aria-label="Dismiss"
      v-tip="'Dismiss – the log stays'"
      @click="o.run(() => api.failuresDismiss(server))"
    ><Icon name="x" :size="10" /></button>
  </span>
</template>

<style scoped>
.fail { display: flex; align-items: flex-start; gap: 2px; min-width: 0; }
.text { min-width: 0; }
.two { display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
.one { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.x { width: 16px; height: 16px; flex: none; opacity: 0.6; }
.x:hover { opacity: 1; }
</style>
