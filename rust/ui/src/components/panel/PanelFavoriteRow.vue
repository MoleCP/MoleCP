<script setup lang="ts">
// Favorite group: one switch connects/disconnects everything (tunnels + mounts), with "n/m".
import { computed } from "vue";
import { api, type FavoriteGroup } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import Spinner from "../ui/Spinner.vue";
import Switch from "../ui/Switch.vue";

const props = defineProps<{ group: FavoriteGroup }>();
const o = useOverview();
const p = computed(() => o.progress(o.membersOf(props.group)));
const partly = computed(() => o.groupPartlyActive(props.group));
function toggle(on: boolean) {
  void o.run(() => (on ? api.connectGroup(props.group.id) : api.disconnectGroup(props.group.id)));
}
</script>

<template>
  <div class="frow" v-tip="o.membersOf(group).map((s) => s.id).join('\n')">
    <Icon name="star" filled class="star" />
    <span class="ellipsis">{{ group.name }}</span>
    <span class="spacer" />
    <Spinner v-if="o.groupBusy(group)" :size="10" />
    <span class="small digits" :class="p.total > 0 && p.connected === p.total ? 'green' : 'muted'">{{ p.connected }}/{{ p.total }}</span>
    <span class="sw">
      <Switch small :model-value="partly" :disabled="p.total === 0 || (!!o.blocker && !partly)" @update:model-value="toggle" />
    </span>
  </div>
</template>

<style scoped>
.frow { display: flex; align-items: center; gap: 8px; height: 26px; padding: 0 14px; }
.star { color: var(--yellow); }
.digits { font-variant-numeric: tabular-nums; }
.sw { width: 30px; display: flex; justify-content: flex-end; }
</style>
