<script setup lang="ts">
// A favorites group as a tile: name, how much of it is up (bar and "n/m"), Connect all / Connect rest and End.
import { computed } from "vue";
import { api, type FavoriteGroup } from "../../lib/api";
import { showContextMenu } from "../../lib/contextMenu";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import Spinner from "../ui/Spinner.vue";

const props = defineProps<{ group: FavoriteGroup }>();
const emit = defineEmits<{ rename: [group: FavoriteGroup] }>();
const o = useOverview();
const members = computed(() => o.membersOf(props.group));
const p = computed(() => o.progress(members.value));
const complete = computed(() => o.groupActive(props.group));
const partly = computed(() => o.groupPartlyActive(props.group));
const tip = computed(() => {
  let text = members.value.map((s) => s.id).join("\n");
  if (members.value.some((s) => s.sftp) && o.mountBlocker) text += `\n\nSFTP mounts are not counted: ${o.mountBlocker}`;
  return text;
});
const menu = computed<MenuItem[]>(() => [
  { label: "Rename…", icon: "pencil", action: () => emit("rename", props.group) },
  { label: "Delete Group", icon: "trash", danger: true, action: () => void o.run(() => api.favoriteDelete(props.group.id)) },
]);
</script>

<template>
  <div class="tile" @contextmenu="showContextMenu($event, menu)">
    <div class="top">
      <slot name="handle" />
      <Icon name="star" filled class="star" :size="13" />
      <span class="name ellipsis" v-tip="tip || undefined">{{ group.name }}</span>
      <Spinner v-if="o.groupBusy(group)" />
      <span v-if="p.total" class="small digits" :class="p.connected === p.total ? 'green' : 'muted'">{{ p.connected }}/{{ p.total }}</span>
      <MenuButton :items="menu" button-class="icon-btn grey" aria-label="Favorites group"><Icon name="ellipsis" /></MenuButton>
    </div>
    <span v-if="!p.total" class="muted small">Empty – add connections with the ☆ in their row</span>
    <template v-else>
      <span class="bar" role="progressbar" :aria-valuenow="p.connected" aria-valuemin="0" :aria-valuemax="p.total" :aria-label="`${p.connected} of ${p.total} connected`">
        <span :style="{ width: `${(100 * p.connected) / p.total}%` }" />
      </span>
      <div class="acts">
        <button v-if="!complete" class="btn" :disabled="!!o.blocker" v-tip="o.blocker ?? 'Starts the tunnels and mounts the SFTP servers of this group'" @click="o.run(() => api.connectGroup(group.id))">
          <Icon name="boltHorizontal" :size="12" />{{ partly ? "Connect rest" : "Connect all" }}
        </button>
        <button v-if="partly" class="btn" v-tip="'Stops the tunnels and unmounts the SFTP servers of this group'" @click="o.run(() => api.disconnectGroup(group.id))">
          <Icon name="stop" :size="12" filled />End
        </button>
      </div>
    </template>
  </div>
</template>

<style scoped>
.tile { display: flex; flex-direction: column; gap: 6px; padding: 7px 9px 9px; border: 0.5px solid var(--line); border-radius: 7px; background: color-mix(in srgb, var(--fg) 2%, var(--pane)); min-width: 0; height: 100%; }
.top { display: flex; align-items: center; gap: 6px; min-width: 0; }
.name { flex: 1; min-width: 0; font-weight: 600; }
.star { color: var(--yellow); }
.digits { font-variant-numeric: tabular-nums; }
.bar { height: 4px; border-radius: 2px; background: var(--line-strong); overflow: hidden; }
.bar span { display: block; height: 100%; background: var(--green); transition: width 0.2s; }
.acts { display: flex; gap: 6px; }
</style>
