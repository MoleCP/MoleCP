<script setup lang="ts">
// One module tunnel of a Connect row as a chip (ADR 0033: one tunnel per module): click = connect / disconnect only
// this module; ▾ or right click = its menu – open, copy address / client command / JDBC URL, local port, favorites,
// the module's ssh log. A SQLite file (ADR 0052) has no tunnel: a dotted chip without menu.
import { computed } from "vue";
import { api, type ForwardView, type ServerView } from "../../lib/api";
import { showContextMenu } from "../../lib/contextMenu";
import { forwardIcon, hasTunnel, inAnyGroup } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";

const props = defineProps<{ server: ServerView; forward: ForwardView }>();
const emit = defineEmits<{ log: [key: string]; port: [index: number]; favorites: [] }>();
const o = useOverview();
const f = computed(() => props.forward);
const t = computed(() => f.value.tunnel);
const active = computed(() => t.value.state === "connecting" || t.value.state === "connected");
const portOff = computed(() => !f.value.portText);
const look = computed(() =>
  portOff.value && !active.value ? "off" : ({ disconnected: "", connecting: "busy", connected: "on", failed: "err" })[t.value.state],
);
const fav = computed(() => inAnyGroup(props.server, o.data?.favorites ?? [], f.value.key));
const address = computed(() => `127.0.0.1:${f.value.portText}`);
const tip = computed(() => {
  if (portOff.value && !active.value) return `${f.value.label} is turned off on this computer – set a local port (▾ → Local Port…)`;
  const where = `${f.value.label}: localhost:${f.value.portText} → ${f.value.target}`;
  return `${where}\n${active.value ? "Click: disconnect only this module" : "Click: connect only this module"}`;
});

function toggle() {
  if (portOff.value && !active.value) emit("port", f.value.index);
  else if (active.value) void o.run(() => api.disconnect(f.value.key));
  else void o.run(() => api.connect(f.value.key));
}
const items = computed<MenuItem[]>(() => {
  const list: MenuItem[] = [{ header: `${f.value.label} → ${f.value.target}` }];
  list.push(
    active.value
      ? { label: "Disconnect", icon: "stop", action: () => void o.run(() => api.disconnect(f.value.key)) }
      : { label: "Connect", icon: "transfer", disabled: portOff.value || !!o.blocker, action: () => void o.run(() => api.connect(f.value.key)) },
  );
  if (f.value.open) {
    list.push({
      label: "Open in Browser",
      icon: "openExternal",
      meta: f.value.open,
      disabled: t.value.state !== "connected",
      action: () => void o.run(() => api.forwardOpen(props.server.id, f.value.index)),
    });
  }
  list.push({ divider: true });
  if (!portOff.value) list.push({ label: "Copy Address", icon: "copy", meta: address.value, action: () => void api.copyText(address.value) });
  for (const c of f.value.copyItems) list.push({ label: `Copy ${c.title}`, icon: "copy", tip: c.value, action: () => void api.copyText(c.value) });
  list.push({
    label: "Local Port…",
    icon: "pencil",
    meta: f.value.portText || "off",
    disabled: active.value,
    tip: active.value ? "Disconnect first" : "Only on this computer",
    action: () => emit("port", f.value.index),
  });
  list.push({ divider: true });
  list.push({ label: "Favorites…", icon: "star", checked: fav.value, action: () => emit("favorites") });
  list.push({ label: "Show Log", icon: "log", disabled: !f.value.hasLog, action: () => emit("log", f.value.key) });
  return list;
});
</script>

<template>
  <span
    v-if="!hasTunnel(forward)"
    class="mchip local"
    v-tip="`${forward.label}: a SQLite file (${forward.target}) – no tunnel needed, open it in the Data tab`"
  ><span class="lbl"><Icon name="database" :size="12" />{{ forward.label }}<span class="port">local</span></span></span>
  <template v-else>
    <span class="mchip" :class="look" @contextmenu="showContextMenu($event, items)">
      <button type="button" :disabled="!!o.blocker && !active" v-tip="tip" @click.stop="toggle">
        <Icon :name="forwardIcon(forward)" :size="12" />{{ forward.label }}<span class="port">{{ portOff ? "off" : `:${forward.portText}` }}</span>
        <Icon v-if="fav" name="star" :size="9" filled class="favmark" />
      </button>
      <MenuButton :items="items" align="left" button-class="car" aria-label="Module menu" tip="Open, copy, local port, favorites, log">
        <Icon name="chevronRight" :size="9" />
      </MenuButton>
    </span>
    <button
      v-if="forward.open && t.state === 'connected'"
      class="link small open"
      v-tip="`Open ${forward.label}: ${forward.open}`"
      @click.stop="o.run(() => api.forwardOpen(server.id, forward.index))"
    ><Icon name="openExternal" :size="11" />Open</button>
  </template>
</template>

<style scoped>
.open { display: inline-flex; align-items: center; gap: 3px; height: 20px; }
</style>
