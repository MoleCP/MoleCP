<script setup lang="ts">
// Connect tab (ADR 0072, 0074): favorites as tiles, "Running now" with the next step of every module that is up, recent
// modules, then the connections by group. Toolbar: filter, List / Map, view options, details, "End…"; below it the
// filter chips with counts (lib/connectState.ts, kinds from lib/activeKinds.ts). The details pane is an extra beside
// the list – the rows keep their width (lib/connectDetails.ts).
import { computed, onBeforeUnmount, onMounted, provide, ref, watch } from "vue";
import { api, type LogChannel, type ServerView } from "../lib/api";
import { listenFileDrop } from "../lib/backend";
import { groupServers, matchesFilter, plural } from "../lib/format";
import { activeChips, NO_COUNTS } from "../lib/activeKinds";
import { connectActionsKey } from "../lib/connectActions";
import { closeDetails, closeEditor, detailsOpen, detailsServer, editedFavorite, LIST_MIN, openDetails, PANE_WIDTH } from "../lib/connectDetails";
import { hasProblem, isRunning, matchesConnectFilter, type ConnectFilter, type FilterChip } from "../lib/connectState";
import { recentRows } from "../lib/recent";
import { LOCK_DISCONNECT_TIP } from "../lib/commands";
import { useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import ConnectDetails from "../components/connect/ConnectDetails.vue";
import ConnectionMap from "../components/connect/ConnectionMap.vue";
import ConnectRow from "../components/connect/ConnectRow.vue";
import FavoriteEditor from "../components/connect/FavoriteEditor.vue";
import FavoriteEditRow from "../components/connect/FavoriteEditRow.vue";
import FavoriteGhost from "../components/connect/FavoriteGhost.vue";
import FavoriteStrip from "../components/connect/FavoriteStrip.vue";
import ForwardPortField from "../components/connect/ForwardPortField.vue";
import DatabaseLoginModal from "../components/servers/DatabaseLoginModal.vue";
import MountSettingsModal from "../components/connect/MountSettingsModal.vue";
import RecentChip from "../components/connect/RecentChip.vue";
import RunningConnection from "../components/connect/RunningConnection.vue";
import LockIndicator from "../components/LockIndicator.vue";
import LogViewer from "../components/LogViewer.vue";
import TouchBanner from "../components/TouchBanner.vue";
import Empty from "../components/ui/Empty.vue";
import Icon from "../components/ui/Icon.vue";
import Modal from "../components/ui/Modal.vue";
import MenuButton, { type MenuItem } from "../components/ui/MenuButton.vue";
import { fileManager } from "../lib/platform";
import { phraseQuery } from "../lib/search";

const emit = defineEmits<{ openServers: [] }>();
const o = useOverview();
const st = useSettings();
/** List or connection map (plan 2026-12-connection-map.md) – remembered in `ui.connectView`. */
const view = computed({
  get: () => st.ui("connectView") ?? "list",
  set: (v: "list" | "map") => st.setUi("connectView", v),
});
const filter = ref("");
/** The chosen filter chip (a second click shows all again). */
const chipFilter = ref<ConnectFilter | null>(null);
const log = ref<{ server: string; channel: LogChannel } | null>(null);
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
/** Login window of a database module (chip "Login missing", chip menu – ADR 0077). */
const loginEdit = ref<{ server: string; index: number } | null>(null);
const loginForward = computed(() => {
  const e = loginEdit.value;
  const f = e ? serverById(e.server)?.forwards.find((x) => x.index === e.index) : undefined;
  if (!f?.source || !st.settings) return null;
  const id = st.settings.databaseLoginAssignments[f.source];
  return { source: f.source, engine: f.engine, login: st.settings.databaseLogins.find((l) => l.id === id) ?? null };
});
const mountServer = computed(() => (mountEdit.value ? serverById(mountEdit.value) : undefined));

provide(connectActionsKey, {
  log: (server, channel) => (log.value = { server, channel }),
  port: (server, index) => (portEdit.value = { server, index }),
  login: (server, index) => (loginEdit.value = { server, index }),
  mountSettings: (server) => (mountEdit.value = server),
  details: (server) => openDetails(server),
  toggleDetails: (server) => (selected.value === server ? closeDetails() : openDetails(server)),
});

// View options of the list (eye button, saved in `ui`): buttons always (user, 2026-12-22), host names on hover
const showButtons = computed(() => st.ui("connectButtons") !== "hover");
const showHosts = computed(() => st.ui("connectHosts") === "always");
const hideUnavailable = computed(() => st.ui("connectUnavailable") !== "shown");
const showRunning = computed(() => st.ui("connectRunning") !== "hidden");
const runningInGroups = computed(() => st.ui("connectRunningInGroups") === true);
const showRecent = computed(() => st.ui("connectRecent") !== "hidden");
const toggleRunningInGroups = () => st.setUi("connectRunningInGroups", !runningInGroups.value);
const viewItems = computed<MenuItem[]>(() => [
  { header: "Sections" },
  {
    label: "Running Now",
    checked: showRunning.value,
    keepOpen: true,
    tip: "What is connected or on its way, on top, with address and next step",
    action: () => st.setUi("connectRunning", showRunning.value ? "hidden" : "shown"),
  },
  {
    label: "Show Running in Groups Too",
    checked: showRunning.value && runningInGroups.value,
    disabled: !showRunning.value,
    keepOpen: true,
    tip: "Off: a running connection shows only under Running now",
    action: toggleRunningInGroups,
  },
  { label: "Recent", checked: showRecent.value, keepOpen: true, action: () => st.setUi("connectRecent", showRecent.value ? "hidden" : "shown") },
  { divider: true },
  { header: "Rows" },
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
/** Ticked for Connect, or something of it is up. */
const base = computed(() => o.servers.filter((s) => s.inConnect || tunnelActive(s) || isRunning(s)));
const shown = computed(() => base.value.filter((s) => matchesFilter(s, filter.value) && matchesConnectFilter(chipFilter.value, s, o)));
/** The favorite being edited (ADR 0074): the list shows what can be added, nothing connects. */
const edited = computed(() => o.data?.favorites.find((g) => g.id === editedFavorite.value) ?? null);
// deleted elsewhere (another window), or the map was opened: nothing to edit any more
watch([edited, view], ([g, v]) => {
  if (editedFavorite.value && o.data && (!g || v === "map")) closeEditor();
});
const running = computed(() => (showRunning.value && !edited.value ? shown.value.filter(isRunning) : []));
const inRunningOnly = (s: ServerView) => !edited.value && showRunning.value && !runningInGroups.value && isRunning(s);
/** `items`: every connection of the group (counts, "Connect all"), `rows`: those listed here. */
const serverGroups = computed(() =>
  groupServers(o.data?.groups ?? [], shown.value).map((g) => {
    const rows = g.items.filter((s) => !inRunningOnly(s));
    return { ...g, rows, above: g.items.length - rows.length, active: g.items.filter(isRunning).length, problems: g.items.filter(hasProblem).length };
  }),
);
/** Groups with a row to show: one whose connections all stand under "Running now" would be an empty title. */
const listedGroups = computed(() => serverGroups.value.filter((g) => g.rows.length));
const groups = computed(() => {
  // favorites are no connections – a chip filter shows only the connections; while one is edited all stay to choose
  if (chipFilter.value && chipFilter.value !== "favorites" && !edited.value) return [];
  const all = o.data?.favorites ?? [];
  const query = phraseQuery(filter.value);
  if (query.empty || edited.value) return all;
  return all.filter((g) => query.matches(g.name) || o.membersOf(g).some((s) => matchesFilter(s, filter.value)));
});
const recent = computed(() => (showRecent.value && !edited.value && !filter.value.trim() && !chipFilter.value ? recentRows(o, 5) : []));

// Details pane: beside the list while both fit, else over it – the rows are never squeezed for it
const body = ref<HTMLElement | null>(null);
const bodyWidth = ref(0);
// the editor needs the chips beside it reachable: the list gives way (its rows wrap)
const docked = computed(() => !!edited.value || bodyWidth.value >= LIST_MIN + PANE_WIDTH);
const watchSize = new ResizeObserver(([e]) => (bodyWidth.value = e?.contentRect.width ?? 0));
watch(body, (el, old) => {
  if (old) watchSize.unobserve(old);
  if (el) watchSize.observe(el);
});
onBeforeUnmount(() => watchSize.disconnect());
const details = computed(() => (detailsServer.value ? (serverById(detailsServer.value) ?? null) : null));
const selected = computed(() => (detailsOpen.value && !edited.value ? detailsServer.value : null));
/** While the pane is open it follows the row that has the keyboard focus – a mouse press focuses the row too, its click
 *  decides on its own (`toggleDetails`). */
function followFocus(e: FocusEvent) {
  if (!detailsOpen.value || !(e.target instanceof Element) || !e.target.matches(":focus-visible")) return;
  const id = e.target.closest("[data-connect-row]")?.getAttribute("data-connect-row");
  if (id) detailsServer.value = id;
}
// failures on screen start their time to fade (molecp_engine::failures) – also when the window comes back
watch(() => o.failures.red, () => o.seeFailures(), { immediate: true });
const onVisible = () => o.seeFailures();
document.addEventListener("visibilitychange", onVisible);
onBeforeUnmount(() => document.removeEventListener("visibilitychange", onVisible));
const counts = computed(() => o.data?.counts ?? NO_COUNTS);
const chips = computed<FilterChip[]>(() => {
  const count = (f: ConnectFilter) => base.value.filter((s) => matchesConnectFilter(f, s, o)).length;
  const list: FilterChip[] = [
    { filter: "active", label: "Active", icon: "pulse", count: count("active"), tip: "Something is up or on its way" },
    { filter: "problems", label: "Problems", icon: "warning", count: count("problems"), tip: "A failure or a host key that is not checked" },
    { filter: "favorites", label: "Favorites", icon: "star", count: count("favorites"), tip: "In a favorites group" },
  ];
  return [{ filter: null, label: "All", icon: "list", count: base.value.length, tip: "All connections" }, ...list.filter((c) => c.count || c.filter === chipFilter.value)];
});
const KIND_LABEL = { tunnel: "Tunnels", mount: "Mounts", terminal: "Terminals", ai: "AI access" } as const;
const kindChips = computed<FilterChip[]>(() => activeChips(counts.value).map((c) => ({ filter: c.kind, label: KIND_LABEL[c.kind], icon: c.icon, count: c.count, tip: c.tip })));
// what the chip counted is gone (e.g. the last tunnel disconnected): show everything again
watch([chips, kindChips], ([a, b]) => {
  if (chipFilter.value && ![...a, ...b].some((c) => c.filter === chipFilter.value && c.count)) chipFilter.value = null;
});
function chooseChip(f: ConnectFilter | null) {
  chipFilter.value = chipFilter.value === f ? null : f;
  if (chipFilter.value) view.value = "list";
}
const n = (count: number) => (count ? ` (${count})` : "");
/** "End…": the bulk actions, each with its count – a kind with nothing up stays disabled. */
const endItems = computed<MenuItem[]>(() => {
  const c = counts.value;
  const items: MenuItem[] = [
    { label: "Lock and disconnect", icon: "lock", tip: LOCK_DISCONNECT_TIP, action: () => void o.run(api.lockAndDisconnect) },
    { divider: true },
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
      label: `End AI access${n(aiAccess.value)}`,
      icon: "sparkles",
      disabled: !aiAccess.value,
      tip: "AI assistants ask again; log and file sources are closed for them until access is given again",
      action: () => void o.run(api.aiEndAll),
    },
    { divider: true },
    { label: "End everything", icon: "xOctagon", danger: true, disabled: !anyUp.value, action: endEverything },
  ];
  return items;
});
const aiAccess = computed(() => counts.value.aiOpen || (o.data?.aiGrants.length ?? 0));
const anyUp = computed(() => {
  const c = counts.value;
  return c.activeTunnels + c.mounted + c.terminalsReady + aiAccess.value > 0;
});
/** One after another, like the single items – mounts after the tunnels, terminals last. */
function endEverything() {
  const c = counts.value;
  void o.run(async () => {
    if (aiAccess.value) await api.aiEndAll();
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
const isFolded = (name: string) => foldedGroups.value.has(name) && !filter.value.trim() && !chipFilter.value;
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
      <button class="icon-btn grey" :aria-label="help" v-tip="help"><Icon name="lifebuoy" /></button>
      <MenuButton
        v-if="view === 'list'"
        :items="viewItems"
        align="left"
        button-class="icon-btn grey"
        tip="Sections, buttons and host names of the list (saved)"
        aria-label="View options"
      ><Icon name="eye" /></MenuButton>
      <span class="spacer" />
      <button
        v-if="view === 'list' && o.data?.hasServers"
        class="btn"
        :aria-pressed="detailsOpen && !edited"
        :class="{ pressed: detailsOpen && !edited }"
        v-tip="'Details of a connection beside the list'"
        @click="detailsOpen && !edited ? closeDetails() : openDetails()"
      ><Icon name="info" :size="12" />Details</button>
      <MenuButton
        :items="endItems"
        button-class="btn"
        tip="End tunnels, mounts, terminal connections or AI access – or lock and end everything"
      ><Icon name="stop" :size="11" filled />End…</MenuButton>
      <LockIndicator />
    </div>
    <div v-if="o.data?.hasServers" class="filters" role="group" aria-label="Show">
      <template v-for="(list, part) in [chips, kindChips]" :key="part">
        <span v-if="part && list.length" class="sep" />
        <button
          v-for="c in list"
          :key="c.label"
          class="chip"
          :class="{ on: chipFilter === c.filter, problem: c.filter === 'problems' }"
          :aria-pressed="chipFilter === c.filter"
          v-tip="c.tip"
          @click="chooseChip(c.filter)"
        ><Icon :name="c.icon" :size="11" />{{ c.label }}<span class="count">{{ c.count }}</span></button>
      </template>
      <button
        v-if="o.failures.red + o.failures.notes > 0"
        class="link small clear"
        v-tip="'Removes the error messages of all connections, their logs stay'"
        @click="o.run(() => api.failuresDismiss())"
      ><Icon name="x" :size="11" />Clear errors</button>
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
      <Empty v-if="chipFilter && !filter.trim()" icon="search" title="Nothing to show any more">
        <button class="btn" @click="chipFilter = null">Show All</button>
      </Empty>
      <Empty v-else-if="!filter.trim()" icon="server" title="No connections selected" description="In Connections, tick “Connect” next to the connections you use.">
        <button class="btn" @click="emit('openServers')">Choose Connections…</button>
      </Empty>
      <Empty v-else icon="search" :title="`No results for “${filter}”`" description="Check the spelling or try a new search." />
    </template>
    <ConnectionMap v-else-if="view === 'map'" :filter="filter" @log="(server, channel) => (log = { server, channel })" />
    <div v-else ref="body" class="body">
    <div
      class="list scroll connect-list"
      :class="{ 'buttons-hover': !showButtons, 'hosts-always': showHosts, 'hide-na': hideUnavailable }"
      data-connect-list
      @focusin="followFocus"
    >
      <FavoriteStrip v-if="groups.length || (!filter.trim() && !chipFilter)" :groups="groups" />
      <section v-if="running.length">
        <div class="head row plain">
          <span class="section-title">Running now</span><span class="muted small grow">{{ plural(running.length, "connection") }}</span>
          <button v-if="anyUp" class="link small" v-tip="'Tunnels, mounts, terminal connections and AI access of all connections'" @click="endEverything">End everything</button>
        </div>
        <div class="running">
          <RunningConnection v-for="s in running" :key="s.id" :server="s" :drop-target="dropServer === s.id" :selected="selected === s.id" />
        </div>
      </section>
      <section v-if="recent.length" class="recent">
        <span class="muted small">Recent</span>
        <RecentChip v-for="r in recent" :key="r.key" :row="r" />
      </section>
      <div v-if="listedGroups.length && !edited" class="cgrid colhead" aria-hidden="true">
        <span /><span /><span class="l">Connection</span><span class="l">Modules</span>
        <span class="cell" v-tip="'Terminal'">Shell</span>
        <span class="cell" v-tip="'File browser'">Files</span>
        <span class="cell" v-tip="`Open the mount in ${fileManager()}`">Open</span>
        <span class="cell" v-tip="'Upload'">Up</span>
        <span /><span />
      </div>
      <section v-for="dep in listedGroups" :key="dep.name">
        <div class="head row">
          <button
            class="fold-head grow row"
            :aria-expanded="!isFolded(dep.name)"
            v-tip="isFolded(dep.name) ? 'Show the group' : 'Fold the group'"
            @click="toggleFold(dep.name)"
          >
            <Icon name="chevronRight" :size="10" class="muted chev" :class="{ open: !isFolded(dep.name) }" />
            <span class="section-title">{{ dep.name }}</span>
            <span class="muted small">{{ dep.active ? `${dep.active} of ${dep.items.length} active` : dep.items.length }}</span>
            <span v-if="dep.problems" class="red small">{{ plural(dep.problems, "problem") }}</span>
          </button>
          <button v-if="dep.above" class="link small" v-tip="'Show running connections in their group too (also in the eye menu)'" @click="toggleRunningInGroups">
            {{ dep.above }} running above – show here too
          </button>
          <button
            v-if="!edited && serverGroupState(dep.items).connectable.length"
            class="link small"
            :disabled="!serverGroupState(dep.items).allActive && !!o.blocker"
            @click="toggleServerGroup(dep.items)"
          >{{ serverGroupState(dep.items).allActive ? "Disconnect all" : "Connect all" }}</button>
        </div>
        <div v-for="s in isFolded(dep.name) ? [] : dep.rows" :key="s.id" class="item">
          <FavoriteEditRow v-if="edited" :server="s" :group="edited" />
          <ConnectRow v-else :server="s" :drop-target="dropServer === s.id" :selected="selected === s.id" />
        </div>
      </section>
    </div>
    <FavoriteEditor v-if="edited" class="pane" :class="{ over: !docked }" :style="{ width: `${PANE_WIDTH}px` }" :group="edited" />
    <ConnectDetails v-else-if="detailsOpen" class="pane" :class="{ over: !docked }" :style="{ width: `${PANE_WIDTH}px` }" :server="details" @close="closeDetails" />
    </div>

    <LogViewer v-if="log" :server="log.server" :channel="log.channel" @close="log = null" />
    <DatabaseLoginModal
      v-if="loginForward"
      :login="loginForward.login"
      :server="loginForward.source"
      :engine="loginForward.engine"
      choose
      @close="loginEdit = null"
    />
    <Modal v-if="portForward" :title="`Local port of ${portForward.forward.label}`" :width="420" escape @close="portEdit = null">
      <p class="muted small modal-intro">
        localhost:port → {{ portForward.forward.target }} – only on this computer. Empty = this module stays off.
        {{ portForward.active ? "Disconnect it first to change the port." : "" }}
      </p>
      <ForwardPortField :server="portForward.server.id" :forward="portForward.forward" :disabled="portForward.active" show-reset hide-label />
      <template #footer><button class="btn" @click="portEdit = null">Done</button></template>
    </Modal>
    <MountSettingsModal v-if="mountServer" :server="mountServer" @close="mountEdit = null" />
    <FavoriteGhost />
  </div>
</template>

<style scoped>
.tab { display: flex; flex-direction: column; height: 100%; min-height: 0; }
.toolbar { padding: 9px 12px; flex-wrap: wrap; row-gap: 6px; }
.search { gap: 6px; padding: 0 8px; height: 26px; width: 220px; border-radius: 7px; background: var(--field); border: 0.5px solid var(--line); }
.search input { border: none; background: none; box-shadow: none; padding: 0; height: 24px; flex: 1; }
.blocker { padding: 0 14px 10px; }
.body { position: relative; flex: 1; min-height: 0; display: flex; }
.list { flex: 1; min-width: 0; padding: 0 16px 12px; background: var(--pane); }
.pane { flex: none; }
.pane.over { position: absolute; inset: 0 0 0 auto; z-index: 3; box-shadow: -6px 0 18px rgba(0, 0, 0, 0.18); }
.pressed { color: var(--accent); }
.head { gap: 14px; }
.head.plain { gap: 8px; border-bottom: none; }
.running { display: flex; flex-direction: column; gap: 6px; }
.recent { display: flex; align-items: center; flex-wrap: wrap; gap: 5px; padding-top: 12px; }
.head { padding: 14px 0 4px; border-bottom: 0.5px solid var(--line); }
.item { border-bottom: 0.5px solid var(--line); }
.colhead { position: sticky; top: 0; z-index: 1; height: 24px; margin-top: 10px; background: var(--pane); border-bottom: 0.5px solid var(--line); color: var(--faint);
  font-size: 10.5px; }
.colhead .l { text-transform: uppercase; font-weight: 600; letter-spacing: 0.02em; }
.modal-intro { margin: 0 0 10px; }
/* view options of the list (eye button) – the rows' buttons, host names and unavailable buttons */
.connect-list.buttons-hover :deep(.crow .fx:not(.keep)) { opacity: 0; transition: opacity 0.1s; }
.connect-list.buttons-hover :deep(.crow:hover .fx), .connect-list.buttons-hover :deep(.crow:focus-within .fx),
.connect-list.buttons-hover :deep(.crow .fx:has([aria-expanded="true"])) { opacity: 1; }
.connect-list.hosts-always :deep(.crow .host) { opacity: 1; }
.connect-list.hide-na :deep(.na-btn) { visibility: hidden; }
.filters { display: flex; align-items: center; flex-wrap: wrap; gap: 5px; padding: 0 12px 9px; }
.filters .sep { width: 1px; height: 14px; margin: 0 3px; background: var(--line-strong); }
.filters .clear { display: inline-flex; align-items: center; gap: 4px; margin-left: auto; }
.count { opacity: 0.7; }
.chip.problem:not(.on) { color: var(--red); }
.chip { display: inline-flex; align-items: center; gap: 3px; height: 20px; padding: 0 7px; border: none; border-radius: 5px;
  background: var(--row-hover); color: var(--fg); font-size: 11.5px; font-variant-numeric: tabular-nums; cursor: pointer; }
.chip:hover { background: var(--line-strong); }
.chip.on { background: var(--accent); color: #fff; }
.fold-head { gap: 5px; border: none; background: none; padding: 0; color: var(--fg); text-align: left; cursor: pointer; }
.chev { transition: transform 0.12s; }
.chev.open { transform: rotate(90deg); }
.viewsw { display: inline-flex; background: rgba(128, 128, 128, 0.2); border-radius: 6px; padding: 1px; flex: none; }
.viewsw button { display: inline-flex; align-items: center; gap: 4px; border: none; background: none; height: 22px; padding: 0 9px;
  border-radius: 5px; color: var(--fg); }
.viewsw button.active { background: var(--button); box-shadow: 0 0.5px 2px rgba(0, 0, 0, 0.2); }
:root[data-theme="dark"] .viewsw button.active { background: #636366; }
</style>
