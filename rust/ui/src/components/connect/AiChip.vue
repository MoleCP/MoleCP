<script setup lang="ts">
// AI access of a connection's logs or file sources (ADR 0066) as one chip in its Connect row: the name of the one
// source, or "Logs 1/3"; click = a menu with a switch per source (stays open) and Access All / End All. The same access
// as AI Assistants → Sources: logs in now, no approval dialog when an assistant reads it later.
import { computed } from "vue";
import { api, type AiSourceView, type ServerView } from "../../lib/api";
import { aiKindLabel, aiSourceLabel, aiStateText, aiSummary } from "../../lib/aiRows";
import { inAnyGroup } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";

const props = defineProps<{ server: ServerView; kind: AiSourceView["kind"]; sources: AiSourceView[] }>();
const emit = defineEmits<{ favorites: [] }>();
const o = useOverview();
const sum = computed(() => aiSummary(props.sources));
const look = computed(() => (sum.value.busy ? "busy" : sum.value.open === sum.value.total ? "on" : sum.value.open ? "some" : ""));
const one = computed(() => (props.sources.length === 1 ? props.sources[0] : undefined));
const label = computed(() => (one.value ? aiSourceLabel(one.value) : `${aiKindLabel(props.kind)} ${sum.value.open}/${sum.value.total}`));
const fav = computed(() => props.sources.some((a) => inAnyGroup(props.server, o.data?.favorites ?? [], a.entry)));
const what = computed(() => (props.kind === "logs" ? "logs" : "file sources"));
const tip = computed(() =>
  one.value ? `AI access: ${aiStateText(one.value)} – click for the switch` : `AI access: ${sum.value.open} of ${sum.value.total} ${what.value} open – click for the switches`,
);

const access = (ids: string[]) => void o.run(() => api.aiAccess(ids), "AI access failed");
const end = (ids: string[]) => void o.run(() => api.aiEndAccess(ids));
const items = computed<MenuItem[]>(() => {
  const list: MenuItem[] = [{ header: `AI access · ${what.value}` }];
  for (const a of props.sources) {
    list.push({
      label: aiSourceLabel(a),
      meta: a.target || (a.kind === "files" ? "login folder" : ""),
      checked: a.state === "on",
      disabled: a.state === "busy" || (a.state === "off" && !!o.blocker),
      tip: aiStateText(a),
      keepOpen: true,
      action: () => (a.state === "on" ? end([a.id]) : access([a.id])),
    });
  }
  list.push({ divider: true });
  if (sum.value.open === sum.value.total) {
    list.push({ label: "End All", icon: "stop", action: () => end(props.sources.map((a) => a.id)) });
  } else {
    const closed = props.sources.filter((a) => a.state === "off").map((a) => a.id);
    list.push({ label: props.sources.length > 1 ? "Access All" : "Access", icon: "sparkles", disabled: !closed.length || !!o.blocker, action: () => access(closed) });
  }
  list.push({ label: "Favorites…", icon: "star", checked: fav.value, action: () => emit("favorites") });
  return list;
});
</script>

<template>
  <MenuButton :items="items" align="left" :button-class="`mchip ai ${look}`" :tip="tip" :aria-label="tip">
    <Icon name="sparkles" :size="12" />{{ label }}<Icon v-if="fav" name="star" :size="9" filled class="favmark" />
  </MenuButton>
</template>

<style scoped>
:deep(.mchip.ai) { align-items: center; gap: 4px; padding: 0 8px; background: none; cursor: pointer; font: inherit; font-size: 11.5px; }
:deep(.mchip.ai:hover) { background: var(--row-hover); }
</style>
