<script setup lang="ts">
// known_hosts entry that bypasses the pinned key (ADR 0023), with "Remove from known_hosts".
import { api, type KnownHostConflict } from "../lib/api";
import { useOverview } from "../stores/overview";
import Icon from "./ui/Icon.vue";

defineProps<{ conflicts: KnownHostConflict[]; compact?: boolean }>();
const o = useOverview();
</script>

<template>
  <div v-for="c in conflicts" :key="c.name" class="conflict" :class="{ compact }">
    <span class="orange row" :class="{ ellipsis: compact }">
      <Icon name="warning" />
      <span v-if="compact" class="ellipsis">known_hosts has a different host key for {{ c.name }} – the pinned key is not checked</span>
      <span v-else class="selectable">~/.ssh/known_hosts already has a different key for {{ c.name }} ({{ c.known.join(", ") }}).
        ssh uses it without asking, so the pinned key is not checked.</span>
    </span>
    <button
      class="link small"
      v-tip="`Removes ${c.name} from ~/.ssh/known_hosts (backup: known_hosts.old). The next connection asks again and the pinned key decides – a different key is refused.`"
      @click="o.run(() => api.removeKnownHost(c))"
    >Remove from known_hosts</button>
    <button
      v-if="compact"
      class="link small"
      v-tip="'Opens the connection in Settings with its pinned host key marked'"
      @click="o.run(() => api.openHostKeyPin({ server: c.server, sftp: c.sftp }))"
    >Show Pinned Key…</button>
  </div>
</template>

<style scoped>
.conflict { display: flex; flex-direction: column; gap: 1px; align-items: flex-start; }
.conflict.compact { flex-direction: row; flex-wrap: wrap; column-gap: 10px; }
.conflict.compact { font-size: 11px; width: 100%; min-width: 0; overflow: hidden; }
.conflict.compact > .row { max-width: 100%; flex-wrap: nowrap; }
</style>
