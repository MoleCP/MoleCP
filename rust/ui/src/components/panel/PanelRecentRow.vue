<script setup lang="ts">
// "Recent" row of the panel (ADR 0071): a module tunnel or mount that was up before and is not now – one switch
// brings exactly that part back (not the whole connection).
import { computed } from "vue";
import { api, type RecentUse, type ServerView } from "../../lib/api";
import { agoText } from "../../lib/format";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import Switch from "../ui/Switch.vue";

const props = defineProps<{ use: RecentUse; server: ServerView; now: number }>();
const o = useOverview();
const mount = computed(() => props.use.entry.endsWith(":mount"));
const label = computed(() => (mount.value ? "mount" : (props.server.forwards[0]?.label ?? "")));
const busy = computed(() => (mount.value ? props.server.mount.state === "busy" : props.server.tunnel.state === "connecting"));
const blocked = computed(() => (mount.value ? o.mountBlocker : o.blocker));
const when = computed(() => agoText(props.use.at, props.now));
function toggle(on: boolean) {
  const id = props.server.id;
  if (mount.value) void o.run(() => (on ? api.mount(id) : api.unmount(id)));
  else void o.run(() => (on ? api.connect(props.use.entry) : api.disconnect(props.use.entry)));
}
</script>

<template>
  <div class="rrow" v-tip="`${server.id} · ${label} – last connected ${when}`">
    <span class="dot small-dot" :class="{ orange: busy }" />
    <span class="name ellipsis">{{ server.id }}</span>
    <Icon :name="mount ? 'drive' : 'transfer'" :size="11" class="muted" />
    <span class="muted small ellipsis mod">{{ label }}</span>
    <span class="spacer" />
    <span class="muted small when">{{ when }}</span>
    <span class="sw">
      <Switch small :model-value="busy" :disabled="!busy && !!blocked" v-tip="blocked ?? (mount ? 'Mount' : `Tunnel ${label}`)" @update:model-value="toggle" />
    </span>
  </div>
</template>

<style scoped>
.rrow { display: flex; align-items: center; gap: 6px; height: 24px; padding: 0 14px; min-width: 0; }
.small-dot { width: 8px; height: 8px; }
.name { flex: 0 1 auto; }
.mod { font-size: 11.5px; flex: 0 1 auto; }
.when { flex: none; font-size: 11px; }
.sw { width: 30px; display: flex; justify-content: flex-end; flex: none; }
</style>
