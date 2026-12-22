<script setup lang="ts">
// Favorite group: one switch connects/disconnects everything (tunnels + mounts), with "n/m". While it connects
// (`expanded` – ADR 0071 addendum 2026-12-22) also a progress bar, one line per member and Cancel.
import { computed } from "vue";
import { api, type FavoriteGroup } from "../../lib/api";
import { doneCount, memberTip } from "../../lib/favoriteProgress";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import Spinner from "../ui/Spinner.vue";
import Switch from "../ui/Switch.vue";

const props = defineProps<{ group: FavoriteGroup; expanded?: boolean }>();
const emit = defineEmits<{ started: [] }>();
const o = useOverview();
const all = computed(() => o.rowsOf(props.group));
const partly = computed(() => o.groupPartlyActive(props.group));
const busy = computed(() => o.groupBusy(props.group));
const rows = computed(() => (props.expanded ? all.value : []));
const shown = computed(() => ({ connected: doneCount(all.value), total: all.value.length }));
function toggle(on: boolean) {
  if (on) emit("started");
  void o.run(() => (on ? api.connectGroup(props.group.id) : api.disconnectGroup(props.group.id)));
}
</script>

<template>
  <div class="frow" v-tip="memberTip(all, o.mountBlocker)">
    <Icon name="star" filled class="star" />
    <span class="ellipsis">{{ group.name }}</span>
    <span class="spacer" />
    <button v-if="expanded && busy" class="link small" v-tip="'Stops the logins still to come – what is connected stays'" @click="o.run(() => api.cancelGroup(group.id))">Cancel</button>
    <Spinner v-else-if="busy" :size="10" />
    <span class="small digits" :class="shown.total > 0 && shown.connected === shown.total ? 'green' : 'muted'">{{ shown.connected }}/{{ shown.total }}</span>
    <span class="sw">
      <Switch small :model-value="partly" :disabled="shown.total === 0 || (!!o.blocker && !partly)" @update:model-value="toggle" />
    </span>
  </div>
  <div v-if="rows.length" class="members">
    <div class="bar" role="progressbar" :aria-valuenow="shown.connected" aria-valuemin="0" :aria-valuemax="shown.total" :aria-label="group.name">
      <span :style="{ width: `${(shown.connected / shown.total) * 100}%` }" />
    </div>
    <div v-for="r in rows" :key="r.key" class="member" :class="r.state" v-tip="r.text">
      <Icon v-if="r.touch" name="hand" :size="11" class="mark" />
      <Icon v-else-if="r.state === 'done'" name="checkCircle" :size="11" class="mark" />
      <Icon v-else-if="r.state === 'failed'" name="warning" :size="11" class="mark" />
      <Spinner v-else-if="r.state === 'busy'" :size="9" />
      <span v-else class="mark wait" />
      <span class="ellipsis name">{{ r.label }}</span>
      <span class="spacer" />
      <span class="small ellipsis text">{{ r.touch ? "waiting for touch" : r.text }}</span>
    </div>
  </div>
</template>

<style scoped>
.frow { display: flex; align-items: center; gap: 8px; height: 26px; padding: 0 14px; }
.star { color: var(--yellow); }
.digits { font-variant-numeric: tabular-nums; }
.sw { width: 30px; display: flex; justify-content: flex-end; }
.members { padding: 0 14px 6px 34px; }
.bar { height: 3px; margin: 1px 0 4px; border-radius: 2px; background: var(--line-strong); overflow: hidden; }
.bar span { display: block; height: 100%; background: var(--accent); transition: width 0.2s; }
.member { display: flex; align-items: center; gap: 6px; height: 20px; font-size: 12px; }
.member .mark { flex: none; width: 11px; }
.member .name { flex: 0 1 auto; }
.member .text { flex: 0 1 auto; max-width: 55%; color: var(--muted); }
.member.done .mark { color: var(--green); }
.member.failed .mark, .member.failed .text { color: var(--red); }
.member.busy .mark, .member.busy .text { color: var(--accent); }
.member.queued .name, .member.idle .name { color: var(--muted); }
.wait { height: 11px; border-radius: 50%; box-shadow: inset 0 0 0 1.5px var(--line-strong); }
</style>
