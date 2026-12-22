<script setup lang="ts">
// The ☆ of a connection: every entry a favorites group can hold, each toggled on its own (`lib/favorites.ts`), with a
// group choice when there are several. `show()` opens it from another menu's "Favorites…".
import { computed, ref } from "vue";
import { api, type ServerView } from "../../lib/api";
import { useConnectActions } from "../../lib/connectActions";
import { coveringEntry, favoriteEntries, rowFavorite, toggleFavorite } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";

const props = defineProps<{ server: ServerView }>();
const o = useOverview();
const act = useConnectActions();
const groups = computed(() => o.data?.favorites ?? []);
const entries = computed(() => favoriteEntries(props.server));
const star = computed(() => rowFavorite(props.server, groups.value));
const pickedGroup = ref<string | null>(null);
const group = computed(() => groups.value.find((g) => g.id === pickedGroup.value) ?? groups.value[0]);
const menu = ref<InstanceType<typeof MenuButton> | null>(null);
const items = computed<MenuItem[]>(() => {
  const list: MenuItem[] = [];
  const s = props.server;
  const g = group.value;
  if (g) {
    list.push({ header: groups.value.length > 1 ? `Favorites “${g.name}”` : "Favorites" });
    for (const e of entries.value) {
      list.push({
        label: e.label,
        icon: e.icon,
        meta: e.meta,
        checked: coveringEntry(s, g, e.entry) !== undefined,
        keepOpen: true,
        action: () => void o.run(() => toggleFavorite(s, g, e.entry, api.favoriteToggle)),
      });
    }
    if (groups.value.length > 1) {
      list.push({ divider: true }, { header: "Group" });
      for (const x of groups.value) {
        const n = x.serverIDs.filter((e) => entries.value.some((y) => coveringEntry(s, x, y.entry) === e)).length;
        list.push({ label: x.name, icon: "star", checked: x.id === g.id, meta: n ? `${n} here` : undefined, keepOpen: true, action: () => (pickedGroup.value = x.id) });
      }
    }
    list.push({ divider: true });
  }
  list.push({ label: "New Favorites Group…", icon: "plus", action: () => act.newGroup(s.id) });
  return list;
});
const tip = computed(() =>
  star.value === "whole" ? "Favorites – the whole connection" : star.value === "some" ? "Favorites – some of its modules" : "Add to favorites – the whole connection or single modules",
);
defineExpose({ show: () => menu.value?.show() });
</script>

<template>
  <MenuButton
    v-if="entries.length"
    ref="menu"
    :items="items"
    align="left"
    :button-class="`icon-btn star ${star}`"
    :tip="tip"
    aria-label="Favorites"
  ><Icon name="star" :filled="star === 'whole'" /></MenuButton>
</template>

<style scoped>
:deep(.star) { color: var(--faint); }
:deep(.star.whole), :deep(.star.some) { color: var(--yellow); }
</style>
