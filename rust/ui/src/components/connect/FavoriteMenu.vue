<script setup lang="ts">
// ☆ of one row (ADR 0033: favorites point to a connection or a part of it). `part`: what this row stands for –
// "tunnel" (forward row of a connection that also mounts), "mount" (its SFTP row) or "whole" (the connection has only
// one of them). The other part's entry is kept: ticking both parts makes it the whole connection again. `module`: a
// module tunnel row `<server>+<module>` – covered by the whole connection or `:tunnel` too.
import { computed } from "vue";
import { api, type FavoriteGroup, type ServerView } from "../../lib/api";
import { memberEntry, useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";

const props = withDefaults(defineProps<{ server: ServerView; part?: "whole" | "tunnel" | "mount"; module?: string }>(), {
  part: "whole",
  module: undefined,
});
const emit = defineEmits<{ newGroup: [entry: string] }>();
const o = useOverview();
const id = computed(() => props.server.id);
const own = computed(() => props.module ?? (props.part === "whole" ? id.value : `${id.value}:${props.part}`));
const other = computed(() => (props.part === "tunnel" ? `${id.value}:mount` : `${id.value}:tunnel`));

function entries(g: FavoriteGroup): string[] {
  return g.serverIDs.filter((e) => memberEntry(e).id === id.value);
}
/** This row is in the group: the whole connection or exactly this part. */
function inGroup(g: FavoriteGroup): boolean {
  const list = entries(g);
  if (props.module) return list.includes(props.module) || list.includes(id.value) || list.includes(`${id.value}:tunnel`);
  return props.part === "whole" ? list.length > 0 : list.includes(id.value) || list.includes(own.value);
}
/** Takes one module out of a group that holds the whole connection or all its tunnels: the other modules (and the
 *  mount, when the whole connection was in it) stay. */
async function removeModule(g: FavoriteGroup, key: string) {
  const list = entries(g);
  const rest = props.server.forwards.map((f) => f.key).filter((k) => k !== key);
  const keepMount = list.includes(id.value) && props.server.modules.mount && props.server.sftp !== null;
  await o.run(async () => {
    for (const k of rest) await api.favoriteToggle(g.id, k);
    if (keepMount && !list.includes(`${id.value}:mount`)) await api.favoriteToggle(g.id, `${id.value}:mount`);
    if (!rest.length) await api.favoriteToggle(g.id, list.includes(id.value) ? id.value : `${id.value}:tunnel`);
  });
}
/** One toggle per click; the backend keeps entries of one connection free of overlaps. */
function toggle(g: FavoriteGroup) {
  const list = entries(g);
  if (props.module) {
    if (list.includes(props.module) || !(list.includes(id.value) || list.includes(`${id.value}:tunnel`))) {
      void o.run(() => api.favoriteToggle(g.id, props.module!));
    } else {
      void removeModule(g, props.module);
    }
    return;
  }
  let entry = own.value;
  if (props.part !== "whole") {
    if (list.includes(id.value)) entry = other.value; // whole → keep only the other part
    else if (!list.includes(own.value) && list.includes(other.value)) entry = id.value; // both parts → whole
  } else if (list.length && !list.includes(id.value)) {
    entry = list[0] ?? id.value; // a part of it is in the group → remove it
  }
  void o.run(() => api.favoriteToggle(g.id, entry));
}
const fav = computed(() => (o.data?.favorites ?? []).some(inGroup));
const items = computed<MenuItem[]>(() => {
  const list: MenuItem[] = (o.data?.favorites ?? []).map((g) => ({
    label: g.name,
    icon: "star",
    checked: inGroup(g),
    action: () => toggle(g),
  }));
  if (list.length) list.push({ divider: true });
  list.push({ label: "New Favorites Group…", icon: "plus", action: () => emit("newGroup", own.value) });
  return list;
});
const tip = computed(() =>
  props.module
    ? "Favorites – this module"
    : props.part === "tunnel"
      ? "Favorites – the tunnel"
      : props.part === "mount"
        ? "Favorites – the mount"
        : "Favorites",
);
</script>

<template>
  <MenuButton :items="items" :tip="tip" :button-class="fav ? 'icon-btn fav' : 'icon-btn grey'">
    <Icon name="star" :filled="fav" />
  </MenuButton>
</template>

<style scoped>
:deep(.fav) { color: var(--yellow); }
</style>
