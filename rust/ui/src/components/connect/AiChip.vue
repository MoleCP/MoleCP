<script setup lang="ts">
// AI access of a connection's logs or file sources (ADR 0066) as one chip in its Connect row: the name of the one
// source, or "Logs 1/3"; click = a menu with a switch per source (stays open) and Access All / End All. The same access
// as AI Assistants → Sources: logs in now, no approval dialog when an assistant reads it later.
import { computed } from "vue";
import type { AiSourceView, ServerView } from "../../lib/api";
import { aiKindLabel, aiSourceLabel, aiStateText, aiSummary } from "../../lib/aiRows";
import { aiItems } from "../../lib/connectMenus";
import { dragFavorite } from "../../lib/favoriteDrag";
import { aiKindEntry, inAnyGroup } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton from "../ui/MenuButton.vue";
import ChipState from "./ChipState.vue";

const props = defineProps<{ server: ServerView; kind: AiSourceView["kind"]; sources: AiSourceView[] }>();
const emit = defineEmits<{ favorites: [] }>();
const o = useOverview();
const sum = computed(() => aiSummary(props.sources));
const look = computed(() => (sum.value.busy ? "busy" : sum.value.open === sum.value.total ? "on" : sum.value.open ? "some" : ""));
const one = computed(() => (props.sources.length === 1 ? props.sources[0] : undefined));
const label = computed(() => (one.value ? aiSourceLabel(one.value) : `${aiKindLabel(props.kind)} ${sum.value.open}/${sum.value.total}`));
const fav = computed(() => props.sources.some((a) => inAnyGroup(o.data?.favorites ?? [], a.entry)));
const what = computed(() => (props.kind === "logs" ? "logs" : "file sources"));
const tip = computed(() =>
  one.value ? `AI access: ${aiStateText(one.value)} – click for the switch` : `AI access: ${sum.value.open} of ${sum.value.total} ${what.value} open – click for the switches`,
);

const dragItem = computed(() => {
  const entry = one.value?.entry ?? aiKindEntry(props.server.id, props.kind);
  return { entry, server: props.server.id, label: one.value ? label.value : `AI ${aiKindLabel(props.kind)}`, icon: "sparkles" as const, window: null, always: false };
});
const items = computed(() => aiItems(o, props.server, props.kind, props.sources, () => emit("favorites")));
</script>

<template>
  <MenuButton @pointerdown="dragFavorite($event, dragItem)" :items="items" align="left" :button-class="`mchip ai ${look}`" :tip="tip" :aria-label="tip">
    <Icon name="sparkles" :size="12" />{{ label }}<Icon v-if="fav" name="star" :size="9" filled class="favmark" />
    <ChipState :look="look" />
  </MenuButton>
</template>

<style scoped>
:deep(.mchip.ai) { align-items: center; gap: 4px; padding: 0 8px; background: none; cursor: pointer; font: inherit; font-size: 11.5px; }
:deep(.mchip.ai:hover) { background: var(--row-hover); }
</style>
