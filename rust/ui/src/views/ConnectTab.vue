<script setup lang="ts">
// Connect tab: favorites, groups, tunnels, terminals, SFTP rows. The toolbar has one line: filter, List / Map, a chip per
// kind that is up (a filter like the panel's header chips – lib/activeKinds.ts), the "End…" menu for the bulk actions
// and the page's explanation behind "?" (formerly a footer line).
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, type FavoriteGroup, type LogChannel, type ServerView } from "../lib/api";
import { listenFileDrop } from "../lib/backend";
import { groupServers, matchesFilter, plural } from "../lib/format";
import { activeChips, hasKind, KIND_TITLE, NO_COUNTS, type ActiveKind } from "../lib/activeKinds";
import { useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import ConnectionMap from "../components/connect/ConnectionMap.vue";
import ConnectRow from "../components/connect/ConnectRow.vue";
import FavoriteGroupRow from "../components/connect/FavoriteGroupRow.vue";
import ForwardPortField from "../components/connect/ForwardPortField.vue";
import GroupNameModal from "../components/connect/GroupNameModal.vue";
import MountSettingsModal from "../components/connect/MountSettingsModal.vue";
import LockIndicator from "../components/LockIndicator.vue";
import LogViewer from "../components/LogViewer.vue";
import TouchBanner from "../components/TouchBanner.vue";
import Empty from "../components/ui/Empty.vue";
import Icon from "../components/ui/Icon.vue";
import Modal from "../components/ui/Modal.vue";
import MenuButton, { type MenuItem } from "../components/ui/MenuButton.vue";
import { fileManager } from "../lib/platform";
import { phraseQuery } from "../lib/search";
import { moved, useDragSort } from "../lib/dragSort";

const emit = defineEmits<{ openServers: [] }>();
/** Only files/mount – no tunnel, no terminal: shown as one SFTP row. */
const o = useOverview();
const st = useSettings();
/** List or connection map (plan 2026-12-connection-map.md) – remembered in `ui.connectView`. */
const view = computed({
  get: () => st.ui("connectView") ?? "list",
  set: (v: "list" | "map") => st.setUi("connectView", v),
});
const filter = ref("");
/** A chip's kind: only the connections with that kind up (a second click on the chip shows all again). */
const kindFilter = ref<ActiveKind | null>(null);
const log = ref<{ server: string; channel: LogChannel } | null>(null);
const groupPrompt = ref<{ mode: "new"; server?: string } | { mode: "rename"; group: FavoriteGroup } | null>(null);
const dropServer = ref<string | null>(null);
/** Local port of one module (chip menu → Local Port…) and your mount settings (mount chip → User and Mount Point…). */
const portEdit = ref<{ server: string; index: number } | null>(null);
const mountEdit = ref<string | null>(null);
const serverById = (id: string) => o.servers.find((s) => s.id === id);
const portForward = computed(() => {
  const p = portEdit.value;
  const s = p ? serverById(p.server) : undefined;
  const f = s?.forwards.find((x) => x.index === p?.index);
  return s && f ? { server: s, forward: f, active: f.tunnel.state === "connecting" || f.tunnel.state === "connected" } : null;
});
const mountServer = computed(() => (mountEdit.value ? serverById(mountEdit.value) : undefined));

// View options of the list (eye button, saved in `ui`): buttons and host names on hover by default (user, 2026-12-19)
const showButtons = computed(() => st.ui("connectButtons") === "always");
const showHosts = computed(() => st.ui("connectHosts") === "always");
const hideUnavailable = computed(() => st.ui("connectUnavailable") === "hidden");
const viewItems = computed<MenuItem[]>(() => [
  { header: "Show" },
  {
    label: "Buttons Always",
    checked: showButtons.value,
    keepOpen: true,
    tip: "Off: terminal, file browser, Finder and upload show when the pointer is on the row",
    action: () => st.setUi("connectButtons", showButtons.value ? "hover" : "always"),
  },
  {
    label: "Host Names Always",
    checked: showHosts.value,
    keepOpen: true,
    tip: "Off: next to the name when the pointer is on the row – the filter finds them either way",
    action: () => st.setUi("connectHosts", showHosts.value ? "hover" : "always"),
  },
  {
    label: "Unavailable Buttons",
    checked: !hideUnavailable.value,
    keepOpen: true,
    tip: "Faint, dashed buttons where a connection has no such module",
    action: () => st.setUi("connectUnavailable", hideUnavailable.value ? "shown" : "hidden"),
  },
]);

const tunnelActive = (s: ServerView) => s.tunnel.state === "connecting" || s.tunnel.state === "connected";
const serverGroups = computed(() => {
  const d = o.data;
  if (!d) return [];
  const kind = kindFilter.value;
  const list = o.servers.filter(
    (s) => (s.inConnect || tunnelActive(s)) && matchesFilter(s, filter.value) && (!kind || hasKind(kind, s, o)),
  );
  return groupServers(d.groups, list);
});
const groups = computed(() => {
  // favorite groups are no connections of one kind – a chip filter shows only the connections
  if (kindFilter.value) return [];
  const all = o.data?.favorites ?? [];
  const query = phraseQuery(filter.value);
  if (query.empty) return all;
  return all.filter((g) => query.matches(g.name) || o.membersOf(g).some((s) => matchesFilter(s, filter.value)));
});
// Favorites groups sort by drag and drop (handle left of the row) – only the full, unfiltered list
const favSort = useDragSort((from, to) => {
  const ids = moved(o.data?.favorites ?? [], from, to).map((g) => g.id);
  void o.run(() => api.favoriteOrder(ids), "Could not sort the favorites");
});
const canSortFavorites = computed(() => groups.value.length > 1 && groups.value.length === (o.data?.favorites.length ?? 0));
// failures on screen start their time to fade (molecp_engine::failures) – also when the window comes back
watch(() => o.failures.red, () => o.seeFailures(), { immediate: true });
const onVisible = () => o.seeFailures();
document.addEventListener("visibilitychange", onVisible);
onBeforeUnmount(() => document.removeEventListener("visibilitychange", onVisible));
const counts = computed(() => o.data?.counts ?? NO_COUNTS);
const chips = computed(() => activeChips(counts.value));
// the kind went down (e.g. the last tunnel disconnected): show everything again
watch(chips, (list) => {
  if (kindFilter.value && !list.some((c) => c.kind === kindFilter.value)) kindFilter.value = null;
});
function chooseKind(kind: ActiveKind) {
  kindFilter.value = kindFilter.value === kind ? null : kind;
  if (kindFilter.value) view.value = "list";
}
const n = (count: number) => (count ? ` (${count})` : "");
/** "End…": the bulk actions, each with its count – a kind with nothing up stays disabled. */
const endItems = computed<MenuItem[]>(() => {
  const c = counts.value;
  const items: MenuItem[] = [
    { label: `Disconnect all tunnels${n(c.activeTunnels)}`, icon: "stop", disabled: !c.activeTunnels, action: () => void o.run(api.disconnectAll) },
    { label: `Unmount all${n(c.mounted)}`, icon: "eject", disabled: !c.mounted, action: () => void o.run(api.unmountAll) },
    {
      label: `Close terminal connections${n(c.terminalsReady)}`,
      icon: "terminal",
      disabled: !c.terminalsReady,
      tip: "Closes the logged-in terminal connections and ends the terminal sessions running on them",
      action: () => void o.run(api.closeAllTerminals),
    },
    {
      label: `End AI access${n(c.aiOpen)}`,
      icon: "sparkles",
      disabled: !c.aiOpen,
      tip: "AI assistants can no longer read any log or file source until access is given again",
      action: () => void o.run(api.aiEndAll),
    },
    { divider: true },
    { label: "End everything", icon: "xOctagon", danger: true, disabled: !anyUp.value, action: endEverything },
  ];
  return items;
});
const anyUp = computed(() => {
  const c = counts.value;
  return c.activeTunnels + c.mounted + c.terminalsReady + c.aiOpen > 0;
});
/** One after another, like the single items – mounts after the tunnels, terminals last. */
function endEverything() {
  const c = counts.value;
  void o.run(async () => {
    if (c.aiOpen) await api.aiEndAll();
    if (c.activeTunnels) await api.disconnectAll();
    if (c.mounted) await api.unmountAll();
    if (c.terminalsReady) await api.closeAllTerminals();
  });
}
const help = computed(() => {
  const ticked = o.data ? o.data.servers.filter((s) => s.inConnect).length : 0;
  return (
    "Shows the connections ticked under “Connect” in Connections. Tunnels use the current settings and are closed when " +
    `the app quits; SFTP mounts stay mounted.${ticked ? ` ${plural(ticked, "connection")} ticked.` : ""}`
  );
});
/** Groups the user folded – remembered across app runs (ADR 0066); a filter shows every hit unfolded. */
const foldedGroups = computed(() => new Set(st.ui("connectGroupsFolded") ?? []));
const isFolded = (name: string) => foldedGroups.value.has(name) && !filter.value.trim() && !kindFilter.value;
function toggleFold(name: string) {
  const next = new Set(foldedGroups.value);
  if (next.has(name)) next.delete(name);
  else next.add(name);
  st.setUi("connectGroupsFolded", [...next]);
}

function serverGroupState(servers: ServerView[]) {
  const connectable = servers.filter((s) => s.hasTunnel);
  return { connectable, allActive: connectable.length > 0 && connectable.every(tunnelActive) };
}
function toggleServerGroup(servers: ServerView[]) {
  const { connectable, allActive } = serverGroupState(servers);
  if (allActive) void o.run(async () => Promise.all(connectable.map((s) => api.disconnect(s.id))));
  else void o.run(() => api.connectMany(connectable.map((s) => s.id)));
}

async function groupOk(name: string) {
  const p = groupPrompt.value;
  groupPrompt.value = null;
  if (!p) return;
  if (p.mode === "rename") await o.run(() => api.favoriteRename(p.group.id, name));
  else await o.run(() => api.favoriteCreate(name, p.server));
}

// Files dropped from the OS file manager on an SFTP row → upload to its remote path.
let unlisten: (() => void) | null = null;
function serverAt(x: number, y: number): string | null {
  const el = document.elementFromPoint(x, y)?.closest("[data-drop-server]");
  return el?.getAttribute("data-drop-server") ?? null;
}
onMounted(async () => {
  unlisten = await listenFileDrop((e) => {
    if (e.type === "leave") dropServer.value = null;
    else if (e.type === "over" || e.type === "enter") dropServer.value = serverAt(e.x, e.y);
    else if (e.type === "drop") {
      const id = serverAt(e.x, e.y);
      dropServer.value = null;
      if (id && e.paths.length && !o.blocker) void o.run(() => api.uploadPaths(id, e.paths));
    }
  });
});
onBeforeUnmount(() => unlisten?.());
</script>

<template>
  <div class="tab">
    <div class="toolbar row">
      <label class="search row">
        <Icon name="search" class="muted" />
        <input v-model="filter" type="search" placeholder="Filter connections" />
      </label>
      <div class="viewsw" role="group" aria-label="View">
        <button type="button" :class="{ active: view === 'list' }" :aria-pressed="view === 'list'" v-tip="'List'" @click="view = 'list'">
          <Icon name="list" :size="12" />List
        </button>
        <button
          type="button"
          :class="{ active: view === 'map' }"
          :aria-pressed="view === 'map'"
          v-tip="'Map: which way every login takes and what depends on what'"
          @click="view = 'map'"
        ><Icon name="map" :size="12" />Map</button>
      </div>
      <button class="icon-btn grey" :aria-label="help" v-tip="help"><Icon name="info" /></button>
      <MenuButton
        v-if="view === 'list'"
        :items="viewItems"
        align="left"
        :button-class="showButtons || showHosts ? 'icon-btn' : 'icon-btn grey'"
        tip="Show buttons and host names always or on hover (saved)"
        aria-label="View options"
      ><Icon name="eye" /></MenuButton>
      <span class="spacer" />
      <span class="chips row" role="group" aria-label="Active">
        <button
          v-for="c in chips"
          :key="c.kind"
          class="chip"
          :class="{ on: kindFilter === c.kind }"
          :aria-pressed="kindFilter === c.kind"
          v-tip="`${c.tip} – ${kindFilter === c.kind ? 'show all connections' : 'show only these'}`"
          @click="chooseKind(c.kind)"
        ><Icon :name="c.icon" :size="11" />{{ c.count }}</button>
        <span v-if="!chips.length" class="muted small">Nothing active</span>
      </span>
      <MenuButton
        :items="endItems"
        :disabled="!anyUp"
        button-class="btn"
        tip="End tunnels, mounts, terminal connections or AI access"
      ><Icon name="stop" :size="11" filled />End…</MenuButton>
      <button
        v-if="o.failures.red + o.failures.notes > 0"
        class="icon-btn grey"
        aria-label="Clear errors"
        v-tip="'Clear errors – removes the error messages of all connections, their logs stay'"
        @click="o.run(() => api.failuresDismiss())"
      ><Icon name="x" /></button>
      <LockIndicator />
    </div>
    <div v-if="kindFilter" class="kind-bar row small">
      <span class="muted">Only connections with {{ KIND_TITLE[kindFilter].toLowerCase() }}</span>
      <button class="link small" @click="kindFilter = null">Show all</button>
    </div>
    <TouchBanner />
    <div v-if="o.blocker" class="blocker row">
      <span class="red row grow"><Icon name="xOctagon" /><span class="selectable">{{ o.blocker }}</span></span>
      <button class="link" @click="api.openSettings('logins')">Open Settings</button>
    </div>
    <div class="divider" />

    <Empty v-if="!o.data" title="Loading…" />
    <Empty v-else-if="o.data.loadError" icon="warning" title="Could not load the connections" :description="o.data.loadError" />
    <Empty v-else-if="!o.data.hasServers" icon="server" title="No connections yet" description="Import your team's connections file or create connections in Connections.">
      <button class="btn" @click="emit('openServers')"><Icon name="rack" />Open Connections…</button>
    </Empty>
    <template v-else-if="view === 'list' && !serverGroups.length && !groups.length">
      <Empty v-if="kindFilter && !filter.trim()" icon="search" title="Nothing of this kind is up any more">
        <button class="btn" @click="kindFilter = null">Show All</button>
      </Empty>
      <Empty v-else-if="!filter.trim()" icon="server" title="No connections selected" description="In Connections, tick “Connect” next to the connections you use.">
        <button class="btn" @click="emit('openServers')">Choose Connections…</button>
      </Empty>
      <Empty v-else icon="search" :title="`No results for “${filter}”`" description="Check the spelling or try a new search." />
    </template>
    <ConnectionMap v-else-if="view === 'map'" :filter="filter" @log="(server, channel) => (log = { server, channel })" />
    <div
      v-else
      class="list scroll connect-list"
      :class="{ 'buttons-hover': !showButtons, 'hosts-always': showHosts, 'hide-na': hideUnavailable }"
      data-connect-list
    >
      <div class="cgrid colhead" aria-hidden="true">
        <span /><span /><span class="l">Connection</span><span class="l">Modules</span>
        <span class="cell" v-tip="'Terminal'"><Icon name="terminal" :size="12" /></span>
        <span class="cell" v-tip="'File browser'"><Icon name="transfer" :size="12" /></span>
        <span class="cell" v-tip="`Open the mount in ${fileManager()}`"><Icon name="folder" :size="12" /></span>
        <span class="cell" v-tip="'Upload'"><Icon name="upload" :size="12" /></span>
        <span /><span />
      </div>
      <section v-if="groups.length" data-sort-list>
        <div class="head"><span class="section-title">Favorites</span></div>
        <div
          v-for="(g, i) in groups"
          :key="g.id"
          class="item fav-item"
          data-sort-row
          :class="{ 'sort-moving': favSort.state.value?.from === i, 'sort-before': favSort.lineBefore(i), 'sort-after': favSort.lineAfter(i) }"
        >
          <button
            v-if="canSortFavorites"
            class="sort-handle"
            :class="{ active: favSort.state.value?.from === i }"
            v-tip="'Drag to sort (↑ / ↓)'"
            aria-label="Move favorites group"
            @pointerdown="favSort.start($event, i)"
            @keydown="favSort.key($event, i, groups.length)"
          ><Icon name="grip" :size="12" /></button>
          <FavoriteGroupRow class="fav-row" :group="g" @rename="groupPrompt = { mode: 'rename', group: $event }" />
        </div>
      </section>
      <section v-for="dep in serverGroups" :key="dep.name">
        <div class="head row">
          <button
            class="fold-head grow row"
            :aria-expanded="!isFolded(dep.name)"
            v-tip="isFolded(dep.name) ? 'Show the group' : 'Fold the group'"
            @click="toggleFold(dep.name)"
          >
            <Icon name="chevronRight" :size="10" class="muted chev" :class="{ open: !isFolded(dep.name) }" />
            <span class="section-title">{{ dep.name }}</span>
            <span v-if="isFolded(dep.name)" class="muted small">{{ dep.items.length }}</span>
          </button>
          <button
            v-if="serverGroupState(dep.items).connectable.length"
            class="link small"
            :disabled="!serverGroupState(dep.items).allActive && !!o.blocker"
            @click="toggleServerGroup(dep.items)"
          >{{ serverGroupState(dep.items).allActive ? "Disconnect all" : "Connect all" }}</button>
        </div>
        <div v-for="s in isFolded(dep.name) ? [] : dep.items" :key="s.id" class="item">
          <ConnectRow
            :server="s"
            :drop-target="dropServer === s.id"
            @log="(server, channel) => (log = { server, channel })"
            @new-group="groupPrompt = { mode: 'new', server: $event }"
            @port="(server, index) => (portEdit = { server, index })"
            @mount-settings="mountEdit = $event"
          />
        </div>
      </section>
    </div>

    <LogViewer v-if="log" :server="log.server" :channel="log.channel" @close="log = null" />
    <Modal v-if="portForward" :title="`Local port of ${portForward.forward.label}`" :width="420" escape @close="portEdit = null">
      <p class="muted small modal-intro">
        localhost:port → {{ portForward.forward.target }} – only on this computer. Empty = this module stays off.
        {{ portForward.active ? "Disconnect it first to change the port." : "" }}
      </p>
      <ForwardPortField :server="portForward.server.id" :forward="portForward.forward" :disabled="portForward.active" show-reset hide-label />
      <template #footer><button class="btn" @click="portEdit = null">Done</button></template>
    </Modal>
    <MountSettingsModal v-if="mountServer" :server="mountServer" @close="mountEdit = null" />
    <GroupNameModal
      v-if="groupPrompt"
      :title="groupPrompt.mode === 'rename' ? 'Rename favorites group' : 'New favorites group'"
      :initial="groupPrompt.mode === 'rename' ? groupPrompt.group.name : ''"
      @ok="groupOk"
      @cancel="groupPrompt = null"
    />
  </div>
</template>

<style scoped>
.tab { display: flex; flex-direction: column; height: 100%; min-height: 0; }
.toolbar { padding: 9px 12px; flex-wrap: wrap; row-gap: 6px; }
.search { gap: 6px; padding: 0 8px; height: 26px; width: 220px; border-radius: 7px; background: var(--field); border: 0.5px solid var(--line); }
.search input { border: none; background: none; box-shadow: none; padding: 0; height: 24px; flex: 1; }
.blocker { padding: 0 14px 10px; }
.list { flex: 1; padding: 0 16px 12px; background: var(--pane); }
.head { padding: 14px 0 4px; border-bottom: 0.5px solid var(--line); }
.item { border-bottom: 0.5px solid var(--line); }
.colhead { position: sticky; top: 0; z-index: 1; height: 24px; background: var(--pane); border-bottom: 0.5px solid var(--line); color: var(--faint);
  font-size: 10.5px; }
.colhead .l { text-transform: uppercase; font-weight: 600; letter-spacing: 0.02em; }
.modal-intro { margin: 0 0 10px; }
/* view options of the list (eye button) – the rows' buttons, host names and unavailable buttons */
.connect-list.buttons-hover :deep(.crow .fx:not(.keep)) { opacity: 0; transition: opacity 0.1s; }
.connect-list.buttons-hover :deep(.crow:hover .fx), .connect-list.buttons-hover :deep(.crow:focus-within .fx),
.connect-list.buttons-hover :deep(.crow .fx:has([aria-expanded="true"])) { opacity: 1; }
.connect-list.hosts-always :deep(.crow .host) { opacity: 1; }
.connect-list.hide-na :deep(.na-btn) { visibility: hidden; }
.fav-item { display: flex; align-items: center; }
.fav-item .sort-handle { margin-left: -2px; }
.fav-row { flex: 1; min-width: 0; }
.chips { gap: 4px; flex: none; }
.chip { display: inline-flex; align-items: center; gap: 3px; height: 20px; padding: 0 7px; border: none; border-radius: 5px;
  background: var(--row-hover); color: var(--fg); font-size: 11.5px; font-variant-numeric: tabular-nums; cursor: pointer; }
.chip:hover { background: var(--line-strong); }
.chip.on { background: var(--accent); color: #fff; }
.kind-bar { gap: 8px; padding: 0 14px 8px; }
.fold-head { gap: 5px; border: none; background: none; padding: 0; color: var(--fg); text-align: left; cursor: pointer; }
.chev { transition: transform 0.12s; }
.chev.open { transform: rotate(90deg); }
.viewsw { display: inline-flex; background: rgba(128, 128, 128, 0.2); border-radius: 6px; padding: 1px; flex: none; }
.viewsw button { display: inline-flex; align-items: center; gap: 4px; border: none; background: none; height: 22px; padding: 0 9px;
  border-radius: 5px; color: var(--fg); }
.viewsw button.active { background: var(--button); box-shadow: 0 0.5px 2px rgba(0, 0, 0, 0.2); }
:root[data-theme="dark"] .viewsw button.active { background: #636366; }
</style>
