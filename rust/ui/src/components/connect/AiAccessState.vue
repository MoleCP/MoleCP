<script setup lang="ts">
// Which AI assistant has access to a connection right now, and "Blocked for AI" (ADR 0076). `end`: with the button
// "End AI Access" – a compact row has it in its "…" menu.
import { computed } from "vue";
import { api, type ServerView } from "../../lib/api";
import { blockedText, grantText } from "../../lib/askMode";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";

const props = defineProps<{ server: ServerView; end?: boolean }>();
const o = useOverview();
const grants = computed(() => o.grantsOf(props.server.id));
const blocked = computed(() => o.blockedSince(props.server.id));
</script>

<template>
  <span v-for="g in grants" :key="g.client" class="ai-state on" v-tip="`${g.titles.join('\n')}\n${g.closes ? 'What it opened is closed when its access ends' : 'Its access ends, the connection stays'}`">
    <Icon name="sparkles" :size="11" /><span class="ellipsis">{{ grantText(g) }}</span>
  </span>
  <button v-if="end && grants.length" class="btn" v-tip="'Assistants ask again; tunnels they opened for this task are closed'" @click="o.run(() => api.aiEndConnection(server.id))">
    <Icon name="stop" :size="11" filled />End AI Access
  </button>
  <span v-if="blocked !== null" class="ai-state" v-tip="`AI assistants are refused without a dialog – ${blockedText(blocked)}\nRight click: Allow for AI Assistants`">
    <Icon name="lock" :size="11" />Blocked for AI
  </span>
</template>

<style scoped>
.ai-state { display: inline-flex; align-items: center; gap: 4px; min-width: 0; max-width: 100%; height: 20px; padding: 0 8px; border: 0.5px solid var(--button-line); border-radius: 10px; font-size: 11.5px; color: var(--muted); }
.ai-state.on { color: var(--accent); border-color: var(--accent); }
</style>
