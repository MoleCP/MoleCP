<script setup lang="ts">
// One line per favorites group: name, "n/m connected", Connect all / Disconnect all (tunnels + mounts).
import { computed } from "vue";
import { api, type FavoriteGroup } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton from "../ui/MenuButton.vue";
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
const menu = computed(() => [
  { label: "Rename…", action: () => emit("rename", props.group) },
  { label: "Delete Group", danger: true, action: () => void o.run(() => api.favoriteDelete(props.group.id)) },
]);
</script>

<template>
  <div class="fav" v-tip="tip">
    <Icon name="star" filled class="star" />
    <span>{{ group.name }}</span>
    <span v-if="p.total === 0" class="muted small">empty – add connections with the ☆ in their row</span>
    <template v-else>
      <span class="small digits" :class="p.connected === p.total ? 'green' : 'muted'">{{ p.connected }}/{{ p.total }} connected</span>
      <Spinner v-if="o.groupBusy(group)" />
    </template>
    <span class="spacer" />
    <MenuButton :items="menu" button-class="icon-btn grey"><Icon name="ellipsis" /></MenuButton>
    <button
      v-if="!complete"
      class="btn"
      :disabled="p.total === 0 || !!o.blocker"
      v-tip="'Starts the tunnels and mounts the SFTP servers of this group'"
      @click="o.run(() => api.connectGroup(group.id))"
    >Connect all</button>
    <button v-if="partly" class="btn" v-tip="'Stops the tunnels and unmounts the SFTP servers of this group'" @click="o.run(() => api.disconnectGroup(group.id))">
      Disconnect all
    </button>
  </div>
</template>

<style scoped>
.fav { display: flex; align-items: center; gap: 8px; padding: 5px 0; }
.star { color: var(--yellow); }
.digits { font-variant-numeric: tabular-nums; }
</style>
