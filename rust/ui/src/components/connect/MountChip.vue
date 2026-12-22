<script setup lang="ts">
// The mount module of a connection as a chip: click = mount / unmount (Cancel while it waits for the key or a
// remount); ▾ or right click = its menu (`mountItems`).
import { computed } from "vue";
import type { ServerView } from "../../lib/api";
import { useConnectActions } from "../../lib/connectActions";
import { mountAction, mountEndpoint, mountItems } from "../../lib/connectMenus";
import { showContextMenu } from "../../lib/contextMenu";
import { dragFavorite } from "../../lib/favoriteDrag";
import { favModules, inAnyGroup } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton from "../ui/MenuButton.vue";
import ChipState from "./ChipState.vue";

const props = defineProps<{ server: ServerView }>();
const emit = defineEmits<{ favorites: [] }>();
const o = useOverview();
const act = useConnectActions();
const look = computed(() => ({ unmounted: "", busy: "busy", mounted: "on", failed: "err" } as const)[props.server.mount.state]);
const fav = computed(() => inAnyGroup(o.data?.favorites ?? [], `${props.server.id}:mount`));
const action = computed(() => mountAction(o, props.server));
const tip = computed(() => {
  const where = `SFTP ${mountEndpoint(props.server)} → ${props.server.sftp?.mountPath ?? "invalid mount point"}`;
  if (action.value.disabled) return `${where}\n${props.server.mount.state === "busy" ? "" : (action.value.tip ?? "")}`.trim();
  return `${where}\nClick: ${action.value.label.toLowerCase()}`;
});
const items = computed(() => mountItems(o, props.server, act, () => emit("favorites")));
</script>

<template>
  <span class="mchip" :class="look" @pointerdown="dragFavorite($event, favModules(server).find((m) => m.entry === `${server.id}:mount`))" @contextmenu="showContextMenu($event, items)">
    <button type="button" :disabled="action.disabled" v-tip="tip" @click.stop="o.run(action.run)">
      <Icon name="drive" :size="12" />mount<Icon v-if="fav" name="star" :size="9" filled class="favmark" />
      <ChipState :look="look" />
    </button>
    <MenuButton :items="items" align="left" button-class="car" aria-label="Mount menu" tip="Finder, upload, user and mount point, favorites, log">
      <Icon name="chevronRight" :size="9" />
    </MenuButton>
  </span>
</template>
