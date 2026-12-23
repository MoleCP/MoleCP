<script setup lang="ts">
// One connection in Connect (ADR 0061 addendum, 0072): ☆ · status · name (host on hover; a click on the row shows / hides the details) ·
// module chips (each tunnel, the mount, AI access of logs / files) · terminal · file browser · Finder · upload · one
// main action · "…"; below it its messages over the full width. Every row shares the grid of `.cgrid`, so a kind of
// button never moves. A connection without a module leaves that column empty (or shows the "unavailable" look,
// `.na-btn` – eye button); Finder waits for the mount. Keyboard: `connectionKey`.
import { computed, ref } from "vue";
import { api, type ServerView } from "../../lib/api";
import { aiKinds } from "../../lib/aiRows";
import { useConnectActions } from "../../lib/connectActions";
import { connectionItems, connectionKey, mainAction } from "../../lib/connectMenus";
import { dotOf } from "../../lib/connectState";
import { showContextMenu } from "../../lib/contextMenu";
import { isFreeAreaClick } from "../../lib/rowClick";
import { fileManager } from "../../lib/platform";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import MenuButton from "../ui/MenuButton.vue";
import AiAccessState from "./AiAccessState.vue";
import AiChip from "./AiChip.vue";
import ConnectMessages from "./ConnectMessages.vue";
import FavoriteStar from "./FavoriteStar.vue";
import FilesCell from "./FilesCell.vue";
import ForwardChip from "./ForwardChip.vue";
import MountChip from "./MountChip.vue";
import TerminalButton from "./TerminalButton.vue";

const props = defineProps<{ server: ServerView; dropTarget?: boolean; selected?: boolean }>();
const o = useOverview();
const act = useConnectActions();
const mounted = computed(() => props.server.mount.state === "mounted");
const kinds = computed(() => aiKinds(props.server));
const main = computed(() => mainAction(o, props.server));
const host = computed(() => props.server.host + (props.server.proxy ? ` (via ${props.server.proxy})` : ""));
const star = ref<InstanceType<typeof FavoriteStar> | null>(null);
const favorites = () => star.value?.show();
const items = computed(() => connectionItems(o, props.server, act, favorites));
const menu = ref<InstanceType<typeof MenuButton> | null>(null);
</script>

<template>
  <div
    class="crow"
    :class="{ target: dropTarget, selected }"
    tabindex="0"
    :data-connect-row="server.id"
    :data-drop-server="server.sftp ? server.id : undefined"
    :aria-label="server.displayName"
    @keydown="connectionKey($event, o, server, act, () => menu?.show())"
    @click="isFreeAreaClick($event) && act.toggleDetails(server.id)"
    @contextmenu="showContextMenu($event, items)"
  >
    <div class="cgrid line">
      <span class="cell"><FavoriteStar ref="star" :server="server" /></span>
      <span class="cell"><span class="dot" :class="dotOf(server)" /></span>
      <span class="name">
        <Icon v-if="server.jumpHost" name="branch" :size="12" class="muted" v-tip="'Jump host – other connections log in through it'" />
        <button class="nm ellipsis" :aria-expanded="!!selected" v-tip="selected ? 'Hide the details' : 'Show the details'" @click="act.toggleDetails(server.id)">{{ server.displayName }}</button>
        <Icon v-if="server.personal" name="person" :size="11" class="muted" v-tip="'Personal connection'" />
        <span class="host muted small ellipsis selectable">{{ host }}</span>
      </span>
      <div class="chips">
        <ForwardChip v-for="f in server.forwards" :key="f.key" :server="server" :forward="f" @favorites="favorites" />
        <MountChip v-if="server.sftp" :server="server" @favorites="favorites" />
        <AiChip v-for="k in kinds" :key="k.key" :server="server" :kind="k.kind" :sources="k.sources" @favorites="favorites" />
        <AiAccessState :server="server" />
      </div>
      <span class="cell fx" :class="{ keep: server.session.terminalReady }">
        <TerminalButton v-if="server.modules.terminal" :server="server" />
        <span v-else class="na-btn" aria-label="No terminal module" v-tip="'No terminal module – this connection is for files or tunnels'"><Icon name="terminal" /></span>
      </span>
      <span class="cell fx" :class="{ keep: server.browser.ssh === 'ready' || server.browser.sftp === 'ready' }"><FilesCell :server="server" /></span>
      <span class="cell fx" :class="{ keep: mounted }">
        <button
          v-if="server.sftp"
          class="icon-btn"
          :disabled="!mounted"
          :aria-label="`Show in ${fileManager()}`"
          v-tip="mounted ? `Show ${server.sftp.mountPath ?? 'the mount'} in ${fileManager()}` : `Show in ${fileManager()} – after the mount`"
          @click="o.run(() => api.openMountFolder(server.id))"
        ><Icon name="folder" /></button>
        <span v-else class="na-btn" aria-label="No mount module" v-tip="'No mount module'"><Icon name="folder" /></span>
      </span>
      <span class="cell fx">
        <button
          v-if="server.sftp"
          class="icon-btn"
          :disabled="!!o.blocker"
          aria-label="Upload"
          v-tip="o.blocker ?? `Upload files or folders to ${server.sftp.path} (or drop them on this row)`"
          @click="o.run(() => api.uploadChoose(server.id))"
        ><Icon name="upload" /></button>
        <span v-else class="na-btn" aria-label="No mount module" v-tip="'No mount module – uploads go to its SFTP endpoint'"><Icon name="upload" /></span>
      </span>
      <span class="cell">
        <button v-if="main" class="btn main" :disabled="main.disabled" v-tip="main.tip" @click="o.run(main.run)">
          <Icon :name="main.icon" :size="12" :filled="main.icon === 'stop'" />{{ main.label }}
        </button>
      </span>
      <span class="cell">
        <MenuButton ref="menu" :items="items" button-class="icon-btn grey" tip="More actions (right click)" aria-label="More actions">
          <Icon name="ellipsis" />
        </MenuButton>
      </span>
    </div>
    <div class="msgs"><ConnectMessages :server="server" /></div>
  </div>
</template>

<style scoped>
.crow { padding: 4px 0; cursor: pointer; border-radius: 4px; outline: none; }
.line { min-height: 28px; }
.crow:hover, .crow:focus-within { background: var(--row-hover); }
.crow.selected { background: var(--accent-soft); }
.crow:focus-visible { box-shadow: inset 0 0 0 1.5px var(--accent); }
.crow.target { background: var(--accent-soft); }
.name { display: flex; align-items: center; gap: 4px; min-width: 0; white-space: nowrap; overflow: hidden; }
.nm { flex: none; max-width: 100%; border: none; background: none; padding: 2px 0; text-align: left; cursor: pointer; }
.nm:hover { color: var(--accent); }
.host { min-width: 0; margin-left: 4px; font-size: 11px; opacity: 0; transition: opacity 0.12s; }
.crow:hover .host, .crow:focus-within .host { opacity: 1; }
.chips { display: flex; flex-wrap: wrap; align-items: center; gap: 4px; min-width: 0; }
.main { width: 104px; }
.msgs { display: flex; flex-direction: column; gap: 3px; padding: 3px 0 2px 44px; }
.msgs:not(:has(*)) { display: none; }
</style>
