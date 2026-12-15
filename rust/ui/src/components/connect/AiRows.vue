<script setup lang="ts">
// The AI sources of a connection in Connect (ADR 0066): one row per source; two or more logs / file sources fold into
// one row ("Logs" / "Files") with "Access All" / "End All" and a ☆ for all of them. Unfolded rows are remembered.
import { computed } from "vue";
import { api, type ServerView } from "../../lib/api";
import { aiIcon, aiKindLabel, aiKinds, aiSummary, useAiFold, type AiKindRows } from "../../lib/aiRows";
import { aiKindEntry, useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import AiSourceRow from "./AiSourceRow.vue";
import FavoriteMenu from "./FavoriteMenu.vue";

const props = defineProps<{ server: ServerView }>();
const emit = defineEmits<{ newGroup: [entry: string] }>();
const o = useOverview();
const fold = useAiFold("connectAiOpen");
const kinds = computed(() => aiKinds(props.server));

function accessAll(k: AiKindRows) {
  const ids = k.sources.filter((a) => a.state === "off").map((a) => a.id);
  if (ids.length) void o.run(() => api.aiAccess(ids), "AI access failed");
}
function endAll(k: AiKindRows) {
  const ids = k.sources.filter((a) => a.state === "on").map((a) => a.id);
  if (ids.length) void o.run(() => api.aiEndAccess(ids));
}
const pill = (k: AiKindRows) => {
  const s = aiSummary(k.sources);
  return s.busy ? "busy" : s.dot === "green" ? "on" : s.dot === "ring" ? "some" : "off";
};
</script>

<template>
  <template v-for="k in kinds" :key="k.key">
    <AiSourceRow v-if="k.sources.length === 1 && k.sources[0]" :server="server" :source="k.sources[0]" @new-group="emit('newGroup', $event)" />
    <template v-else>
      <div class="mod">
        <span class="dot" :class="aiSummary(k.sources).dot" />
        <Icon :name="aiIcon(k.kind)" :size="14" class="muted" />
        <button
          class="fold grow row"
          :aria-expanded="fold.isOpen(k.key)"
          v-tip="fold.isOpen(k.key) ? 'Fold' : `Show the ${k.sources.length} ${k.kind === 'logs' ? 'logs' : 'file sources'}`"
          @click="fold.toggle(k.key)"
        >
          <span>{{ aiKindLabel(k.kind) }}</span>
          <span class="muted small">{{ k.sources.length }}</span>
          <Icon name="chevronRight" :size="10" class="muted chev" :class="{ open: fold.isOpen(k.key) }" />
        </button>
        <span class="aifld">
          <span class="ai-pill" :class="pill(k)" v-tip="`${aiSummary(k.sources).open} of ${k.sources.length} open for AI assistants`">
            AI {{ aiSummary(k.sources).open }}/{{ k.sources.length }}
          </span>
        </span>
        <FavoriteMenu :server="server" :entry="aiKindEntry(server.id, k.kind)" @new-group="emit('newGroup', $event)" />
        <span class="icon-btn invisible" />
        <span class="icon-btn invisible" />
        <span class="icon-btn invisible" />
        <div class="action">
          <button
            v-if="aiSummary(k.sources).open === k.sources.length"
            class="btn"
            v-tip="'AI assistants can no longer read any of them'"
            @click="endAll(k)"
          >End All</button>
          <button
            v-else
            class="btn"
            :disabled="!!o.blocker || !k.sources.some((a) => a.state === 'off')"
            v-tip="'Let AI assistants read all of them – logs in one after another'"
            @click="accessAll(k)"
          >Access All</button>
        </div>
      </div>
      <template v-if="fold.isOpen(k.key)">
        <AiSourceRow v-for="a in k.sources" :key="a.id" nested :server="server" :source="a" @new-group="emit('newGroup', $event)" />
      </template>
    </template>
  </template>
</template>

<style scoped>
.mod { display: flex; align-items: center; gap: 8px; padding: 2px 0 4px 20px; min-width: 0; }
.fold { gap: 5px; border: none; background: none; padding: 0; color: var(--fg); text-align: left; min-width: 0; cursor: pointer; }
.chev { transition: transform 0.12s; }
.chev.open { transform: rotate(90deg); }
.aifld { width: 84px; display: flex; justify-content: flex-end; flex: none; }
.action { width: 92px; display: flex; justify-content: center; flex: none; }
</style>
