<script setup lang="ts">
// "Network changed – reconnecting" while tunnels and mounts come back after a network change (ADR 0071). Stop ends the
// run: what is still coming up stops, what is back stays.
import { computed } from "vue";
import { api } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";

const o = useOverview();
const run = computed(() => o.data?.networkRun ?? null);
const detail = computed(() => {
  const r = run.value;
  if (!r) return "";
  const parts = [`${r.done} of ${r.total} back`];
  if (r.failed) parts.push(`${r.failed} failed`);
  if (r.current) parts.push(`now: ${r.current}`);
  return parts.join(" · ");
});
</script>

<template>
  <div v-if="run" class="netrun" role="status">
    <Icon name="refresh" :size="16" class="accent" />
    <div class="col grow">
      <strong>Network changed – reconnecting</strong>
      <span class="muted small ellipsis">{{ detail }}</span>
    </div>
    <button class="link small" v-tip="'Stop reconnecting – what is back stays connected'" @click="o.run(api.networkRunStop)">Stop</button>
  </div>
</template>

<style scoped>
.netrun { display: flex; align-items: center; gap: 10px; padding: 8px 14px; background: var(--accent-soft); flex: none; }
.netrun .col { min-width: 0; }
.accent { color: var(--accent); flex: none; }
</style>
