<script setup lang="ts">
// known_hosts entry that bypasses the pinned key (ADR 0023), with "Remove from known_hosts".
import { api, type KnownHostConflict } from "../lib/api";
import { useOverview } from "../stores/overview";
import Icon from "./ui/Icon.vue";

/** compact: message lines of the Connect page (`.cmsg`). */
defineProps<{ conflicts: KnownHostConflict[]; compact?: boolean }>();
const o = useOverview();
const removeTip = (c: KnownHostConflict) =>
  `Removes ${c.name} from ~/.ssh/known_hosts (backup: known_hosts.old). The next connection asks again and the pinned key decides – a different key is refused.`;
</script>

<template>
  <template v-if="compact">
    <div v-for="c in conflicts" :key="c.name" class="cmsg warn">
      <Icon name="warning" :size="13" class="sign" />
      <span class="text selectable">known_hosts has a different host key for {{ c.name }} – the pinned key is not checked</span>
      <span class="acts">
        <button class="link small" v-tip="removeTip(c)" @click="o.run(() => api.removeKnownHost(c))"><Icon name="trash" :size="12" />Remove from known_hosts</button>
        <button
          class="link small"
          v-tip="'Opens the connection in Settings with its pinned host key marked'"
          @click="o.run(() => api.openHostKeyPin({ server: c.server, sftp: c.sftp }))"
        ><Icon name="key" :size="12" />Show Pinned Key…</button>
      </span>
    </div>
  </template>
  <template v-else>
    <div v-for="c in conflicts" :key="c.name" class="conflict">
      <span class="orange row">
        <Icon name="warning" />
        <span class="selectable">~/.ssh/known_hosts already has a different key for {{ c.name }} ({{ c.known.join(", ") }}).
          ssh uses it without asking, so the pinned key is not checked.</span>
      </span>
      <button class="link small" v-tip="removeTip(c)" @click="o.run(() => api.removeKnownHost(c))">Remove from known_hosts</button>
    </div>
  </template>
</template>

<style scoped>
.conflict { display: flex; flex-direction: column; gap: 1px; align-items: flex-start; }
</style>
