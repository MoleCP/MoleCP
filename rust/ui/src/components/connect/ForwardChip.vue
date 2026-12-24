<script setup lang="ts">
// One module tunnel of a connection as a chip (ADR 0033: one tunnel per module): click = connect / disconnect only
// this module; ▾ or right click = its menu (`forwardItems`). The state is a color and a sign (✓, spinner, !). While a
// database is connected, "Data" opens it. A SQLite file (ADR 0052) has no tunnel: a dotted chip without menu.
import { computed } from "vue";
import { api, type ForwardView, type ServerView } from "../../lib/api";
import { useConnectActions } from "../../lib/connectActions";
import { LOGIN_ACTION, LOGIN_ISSUE, canOpenData, forwardItems, openData } from "../../lib/connectMenus";
import { showContextMenu } from "../../lib/contextMenu";
import { dragFavorite } from "../../lib/favoriteDrag";
import { favModules, forwardIcon, hasTunnel, inAnyGroup } from "../../lib/favorites";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton from "../ui/MenuButton.vue";
import ChipState from "./ChipState.vue";

const props = defineProps<{ server: ServerView; forward: ForwardView }>();
const emit = defineEmits<{ favorites: [] }>();
const o = useOverview();
const act = useConnectActions();
const f = computed(() => props.forward);
const t = computed(() => f.value.tunnel);
const active = computed(() => t.value.state === "connecting" || t.value.state === "connected");
const portOff = computed(() => !f.value.portText);
const look = computed(() =>
  portOff.value && !active.value ? "off" : ({ disconnected: "", connecting: "busy", connected: "on", failed: "err" } as const)[t.value.state],
);
const fav = computed(() => inAnyGroup(o.data?.favorites ?? [], f.value.key));
const tip = computed(() => {
  if (portOff.value && !active.value) return `${f.value.label} is turned off on this computer – set a local port (▾ → Local Port…)`;
  const where = `${f.value.label}: localhost:${f.value.portText} → ${f.value.target}`;
  return `${where}\n${active.value ? "Click: disconnect only this module" : "Click: connect only this module"}`;
});

function toggle() {
  if (portOff.value && !active.value) act.port(props.server.id, f.value.index);
  else if (active.value) void o.run(() => api.disconnect(f.value.key));
  else void o.run(() => api.connect(f.value.key));
}
const items = computed(() => forwardItems(o, props.server, f.value, act, () => emit("favorites")));
</script>

<template>
  <span
    v-if="!hasTunnel(forward)"
    class="mchip local"
    v-tip="`${forward.label}: a SQLite file (${forward.target}) – no tunnel needed, open it in the Data tab`"
  ><span class="lbl"><Icon name="database" :size="12" />{{ forward.label }}<span class="port">local</span></span></span>
  <template v-else>
    <span class="mchip" :class="look" @pointerdown="dragFavorite($event, favModules(server).find((m) => m.entry === forward.key))" @contextmenu="showContextMenu($event, items)">
      <button type="button" :disabled="!!o.blocker && !active" v-tip="tip" @click.stop="toggle">
        <Icon :name="forwardIcon(forward)" :size="12" />{{ forward.label }}<span class="port">{{ portOff ? "off" : `:${forward.portText}` }}</span>
        <Icon v-if="fav" name="star" :size="9" filled class="favmark" />
        <ChipState :look="look" />
      </button>
      <button v-if="canOpenData(forward)" type="button" class="go" v-tip="`Open ${forward.label} in Data`" @click.stop="o.run(() => openData(forward))">
        <Icon name="stack3d" :size="11" />Data
      </button>
      <button
        v-if="forward.loginIssue"
        type="button"
        class="denied"
        v-tip="`The database refused access – ${LOGIN_ACTION[forward.loginIssue]}`"
        @click.stop="act.login(server.id, forward.index)"
      ><Icon name="key" :size="11" />{{ LOGIN_ISSUE[forward.loginIssue] }}</button>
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
.mchip .denied { color: var(--orange); font-weight: 600; background: color-mix(in srgb, var(--orange) 14%, transparent); }
.open { display: inline-flex; align-items: center; gap: 3px; height: 20px; }
</style>
