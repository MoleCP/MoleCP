<script setup lang="ts">
// ☆ of one row (ADR 0033). Every ☆ stands for exactly one entry and is toggled on its own (user, 2026-11-29): a
// forward / module row is its module tunnel `<server>+<module>`, an SFTP row is `<server>:mount`. Ticking every ☆
// of a connection never merges them into the whole connection. Older entries for the whole connection (`<server>`)
// or all its tunnels (`<server>:tunnel`) still count for the ☆ they cover; un-ticking one of those ☆ replaces the old
// entry with the other ☆ it covered.
import { computed } from "vue";
import { api, type FavoriteGroup, type ServerView } from "../../lib/api";
import { memberEntry, useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";

const props = defineProps<{ server: ServerView; entry: string }>();
const emit = defineEmits<{ newGroup: [entry: string] }>();
const o = useOverview();
const id = computed(() => props.server.id);
const isMount = computed(() => props.entry === `${id.value}:mount`);

/** Every ☆ of the connection: its module tunnels and the mount. */
const stars = computed(() => [
  ...props.server.forwards.map((f) => f.key),
  ...(props.server.sftp ? [`${id.value}:mount`] : []),
]);
/** The ☆ an entry of this connection covers. */
function covered(entry: string): string[] {
  if (entry === id.value) return stars.value;
  if (entry === `${id.value}:tunnel`) return props.server.forwards.map((f) => f.key);
  return [entry];
}
/** The entry of the group that ticks this ☆ (itself or an older, broader one). */
function coveringEntry(g: FavoriteGroup): string | undefined {
  return g.serverIDs.find((e) => memberEntry(e).id === id.value && covered(e).includes(props.entry));
}
function toggle(g: FavoriteGroup) {
  const by = coveringEntry(g);
  if (by === undefined || by === props.entry) {
    void o.run(() => api.favoriteToggle(g.id, props.entry));
    return;
  }
  // an older entry covers several ☆: keep the others as entries of their own (adding the first one replaces it)
  const rest = covered(by).filter((s) => s !== props.entry);
  void o.run(async () => {
    if (!rest.length) await api.favoriteToggle(g.id, by);
    for (const s of rest) await api.favoriteToggle(g.id, s);
  });
}
const fav = computed(() => (o.data?.favorites ?? []).some((g) => coveringEntry(g) !== undefined));
const items = computed<MenuItem[]>(() => {
  const list: MenuItem[] = (o.data?.favorites ?? []).map((g) => ({
    label: g.name,
    icon: "star",
    checked: coveringEntry(g) !== undefined,
    action: () => toggle(g),
  }));
  if (list.length) list.push({ divider: true });
  list.push({ label: "New Favorites Group…", icon: "plus", action: () => emit("newGroup", props.entry) });
  return list;
});
const tip = computed(() => (isMount.value ? "Favorites – the mount" : "Favorites – this module"));
</script>

<template>
  <MenuButton :items="items" :tip="tip" :button-class="fav ? 'icon-btn fav' : 'icon-btn grey'">
    <Icon name="star" :filled="fav" />
  </MenuButton>
</template>

<style scoped>
:deep(.fav) { color: var(--yellow); }
</style>
