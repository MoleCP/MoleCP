<script setup lang="ts">
// A connection of "Running now" (ADR 0072): name with its quick buttons, then one line per module that is up or on its
// way. Connections that show only here lose nothing: modules that are not up stay as chips, the ☆ and the "…" menu
// are the row's.
import { computed, ref } from "vue";
import type { ServerView } from "../../lib/api";
import { aiKinds } from "../../lib/aiRows";
import { useConnectActions } from "../../lib/connectActions";
import { connectionItems, connectionKey, mainAction } from "../../lib/connectMenus";
import { dotOf, runItems, tunnelUp } from "../../lib/connectState";
import { showContextMenu } from "../../lib/contextMenu";
import { isFreeAreaClick } from "../../lib/rowClick";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton from "../ui/MenuButton.vue";
import AiAccessState from "./AiAccessState.vue";
import AiChip from "./AiChip.vue";
import ConnectMessages from "./ConnectMessages.vue";
import FavoriteStar from "./FavoriteStar.vue";
import FilesCell from "./FilesCell.vue";
import ForwardChip from "./ForwardChip.vue";
import ModuleLine from "./ModuleLine.vue";
import MountChip from "./MountChip.vue";
import TerminalButton from "./TerminalButton.vue";

const props = defineProps<{ server: ServerView; dropTarget?: boolean; selected?: boolean }>();
const o = useOverview();
const act = useConnectActions();
const items = computed(() => runItems(props.server));
const restForwards = computed(() => props.server.forwards.filter((f) => !tunnelUp(f.tunnel)));
const restMount = computed(() => !!props.server.sftp && !items.value.some((i) => i.kind === "mount"));
const restAi = computed(() => aiKinds(props.server).filter((k) => k.sources.every((a) => a.state === "off")));
const hasRest = computed(() => restForwards.value.length > 0 || restMount.value || restAi.value.length > 0);
/** Only where it does more than the single line's button. */
const main = computed(() => {
  const tunnels = items.value.filter((i) => i.kind === "tunnel").length;
  return tunnels > 1 ? mainAction(o, props.server) : null;
});
const host = computed(() => props.server.host + (props.server.proxy ? ` (via ${props.server.proxy})` : ""));
const star = ref<InstanceType<typeof FavoriteStar> | null>(null);
const favorites = () => star.value?.show();
const menuItems = computed(() => connectionItems(o, props.server, act, favorites));
const menu = ref<InstanceType<typeof MenuButton> | null>(null);
</script>

<template>
  <div
    class="run"
    :class="{ target: dropTarget, selected }"
    tabindex="0"
    :data-connect-row="server.id"
    :data-drop-server="server.sftp ? server.id : undefined"
    :aria-label="`${server.displayName}, running`"
    @keydown="connectionKey($event, o, server, act, () => menu?.show())"
    @click="isFreeAreaClick($event) && act.toggleDetails(server.id)"
    @contextmenu="showContextMenu($event, menuItems)"
  >
    <div class="top">
      <span class="starcell"><FavoriteStar ref="star" :server="server" /></span>
      <span class="dot" :class="dotOf(server)" />
      <button class="nm ellipsis" :aria-expanded="!!selected" v-tip="selected ? 'Hide the details' : 'Show the details'" @click="act.toggleDetails(server.id)">{{ server.displayName }}</button>
      <span class="host muted small ellipsis selectable">{{ host }}</span>
      <span class="spacer" />
      <TerminalButton v-if="server.modules.terminal" :server="server" />
      <FilesCell v-if="server.modules.files || server.sftp" :server="server" />
      <button v-if="main" class="btn" :disabled="main.disabled" @click="o.run(main.run)"><Icon :name="main.icon" :size="12" filled />Disconnect all</button>
      <MenuButton ref="menu" :items="menuItems" button-class="icon-btn grey" tip="More actions (right click)" aria-label="More actions"><Icon name="ellipsis" /></MenuButton>
    </div>
    <div class="body">
      <ModuleLine v-for="i in items" :key="i.key" :server="server" :item="i" @favorites="favorites" />
      <div v-if="hasRest" class="rest">
        <span class="muted small">Not running</span>
        <ForwardChip v-for="f in restForwards" :key="f.key" :server="server" :forward="f" @favorites="favorites" />
        <MountChip v-if="restMount" :server="server" @favorites="favorites" />
        <AiChip v-for="k in restAi" :key="k.key" :server="server" :kind="k.kind" :sources="k.sources" @favorites="favorites" />
      </div>
      <div v-if="o.grantsOf(server.id).length || o.blockedSince(server.id) !== null" class="rest"><AiAccessState :server="server" end /></div>
      <ConnectMessages :server="server" hide-progress />
    </div>
  </div>
</template>

<style scoped>
.run { padding: 6px 6px 7px; cursor: pointer; border-radius: 7px; border: 0.5px solid var(--line); background: color-mix(in srgb, var(--fg) 2%, var(--pane)); outline: none; }
.run.selected { border-color: var(--accent); }
.run:focus-visible { box-shadow: inset 0 0 0 1.5px var(--accent); }
.run.target { background: var(--accent-soft); }
.top { display: flex; align-items: center; gap: 6px; min-height: 26px; }
.starcell { display: flex; justify-content: center; width: 22px; }
.nm { flex: none; max-width: 45%; border: none; background: none; padding: 2px 0; font-weight: 600; text-align: left; cursor: pointer; }
.nm:hover { color: var(--accent); }
.host { min-width: 0; font-size: 11px; }
.body { display: flex; flex-direction: column; gap: 3px; padding-left: 38px; }
.rest { display: flex; align-items: center; flex-wrap: wrap; gap: 4px; padding-top: 2px; }
</style>
