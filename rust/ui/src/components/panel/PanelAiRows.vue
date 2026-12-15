<script setup lang="ts">
// AI sources of a connection in the menu bar panel (ADR 0066): one line per log / file source with a switch, like a
// module tunnel; two or more of a kind fold into one line with one switch (mixed while some are open). Unfolded lines
// are remembered.
import { computed } from "vue";
import { api, type AiSourceView, type ServerView } from "../../lib/api";
import { aiDot, aiIcon, aiKindLabel, aiKinds, aiSourceLabel, aiStateText, aiSummary, useAiFold, type AiKindRows } from "../../lib/aiRows";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import Switch from "../ui/Switch.vue";

const props = defineProps<{ server: ServerView }>();
const o = useOverview();
const fold = useAiFold("panelAiOpen");
const kinds = computed(() => aiKinds(props.server));

function toggleOne(a: AiSourceView, on: boolean) {
  void o.run(() => (on ? api.aiAccess([a.id]) : api.aiEndAccess([a.id])), on ? "AI access failed" : "Action failed");
}
function toggleKind(k: AiKindRows) {
  const all = aiSummary(k.sources).open === k.sources.length;
  if (all) void o.run(() => api.aiEndAccess(k.sources.map((a) => a.id)));
  else {
    const ids = k.sources.filter((a) => a.state === "off").map((a) => a.id);
    if (ids.length) void o.run(() => api.aiAccess(ids), "AI access failed");
  }
}
const tip = (a: AiSourceView) => `${aiSourceLabel(a)}${a.target ? ` → ${a.target}` : ""}\n${aiStateText(a)}`;
</script>

<template>
  <template v-for="k in kinds" :key="k.key">
    <template v-if="k.sources.length > 1">
      <div class="prow pmod">
        <span class="dot small-dot" :class="aiSummary(k.sources).dot" />
        <Icon :name="aiIcon(k.kind)" :size="11" class="muted" />
        <button class="fold mname row" :aria-expanded="fold.isOpen(k.key)" @click="fold.toggle(k.key)">
          <span class="muted">{{ aiKindLabel(k.kind) }}</span>
          <Icon name="chevronRight" :size="9" class="muted chev" :class="{ open: fold.isOpen(k.key) }" />
        </button>
        <span class="spacer" />
        <span class="muted count" v-tip="'Open for AI assistants'">AI {{ aiSummary(k.sources).open }}/{{ k.sources.length }}</span>
        <span class="sw">
          <Switch
            small
            :model-value="aiSummary(k.sources).open === k.sources.length"
            :mixed="aiSummary(k.sources).open > 0 || aiSummary(k.sources).busy"
            :disabled="!!o.blocker && aiSummary(k.sources).open === 0"
            v-tip="`AI access – all ${k.kind === 'logs' ? 'logs' : 'file sources'}`"
            @update:model-value="toggleKind(k)"
          />
        </span>
      </div>
    </template>
    <template v-if="k.sources.length === 1 || fold.isOpen(k.key)">
      <div v-for="a in k.sources" :key="a.id" class="prow pmod" :class="{ nested: k.sources.length > 1 }">
        <span class="dot small-dot" :class="aiDot(a)" />
        <Icon :name="aiIcon(k.kind)" :size="11" class="muted" />
        <span class="muted ellipsis mname" v-tip="tip(a)">{{ aiSourceLabel(a) }}</span>
        <span class="spacer" />
        <span class="ai-pill" :class="a.state">AI</span>
        <span class="sw">
          <Switch
            small
            :model-value="a.state !== 'off'"
            :disabled="a.state === 'busy' || (a.state === 'off' && !!o.blocker)"
            v-tip="`AI access – ${aiSourceLabel(a)}`"
            @update:model-value="toggleOne(a, $event)"
          />
        </span>
      </div>
    </template>
  </template>
</template>

<style scoped>
.prow { display: flex; align-items: center; gap: 6px; min-width: 0; }
.pmod { height: 20px; padding-left: 14px; }
.pmod.nested { padding-left: 28px; }
.small-dot { width: 8px; height: 8px; }
.mname { font-size: 11.5px; }
.count { font-size: 11px; font-variant-numeric: tabular-nums; }
.fold { gap: 4px; border: none; background: none; padding: 0; cursor: pointer; }
.chev { transition: transform 0.12s; }
.chev.open { transform: rotate(90deg); }
.sw { width: 30px; display: flex; justify-content: flex-end; flex: none; }
.ai-pill { height: 14px; font-size: 9.5px; padding: 0 5px; }
</style>
