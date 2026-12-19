<script setup lang="ts">
// Menu bar panel (window style, ADR 0012): flat, one click per favorite, live state.
// Search: Return switches the first result, Escape clears. Sizes to its content (panel_set_height).
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, type MainPage } from "../lib/api";
import { groupServers, matchesSearch } from "../lib/format";
import { useAppUpdate } from "../lib/appUpdate";
import { appInfo, isMac } from "../lib/platform";
import { useMcpActivity } from "../stores/mcpActivity";
import { STATE_LOOK } from "../lib/monitorLevels";
import { groupChecks, showsCollapsed, summarize } from "../lib/monitorFolders";
import type { MonitorFolderView } from "../lib/api";
import { useMonitor } from "../stores/monitor";
import { teamView, useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import PanelGroup from "../components/panel/PanelGroup.vue";
import PanelFavoriteRow from "../components/panel/PanelFavoriteRow.vue";
import PanelServerRow from "../components/panel/PanelServerRow.vue";
import TouchBanner from "../components/TouchBanner.vue";
import Icon, { type IconName } from "../components/ui/Icon.vue";

const o = useOverview();
o.start();
const st = useSettings();
st.start();
const search = ref("");
const searchField = ref<HTMLInputElement | null>(null);
/** Groups pinned open – remembered across app runs (ADR 0066). */
const pinned = computed(() => new Set(st.ui("panelPinned") ?? []));
function setPinned(next: Set<string>) {
  st.setUi("panelPinned", [...next]);
}
const hovered = ref<string | null>(null);
const diagnostics = ref<string | null>(null);
const content = ref<HTMLElement | null>(null);

const d = computed(() => o.data);
const counts = computed(() => d.value?.counts ?? { activeTunnels: 0, mounted: 0, terminalsReady: 0, readyMasters: 0, aiOpen: 0 });
const summary = computed(() => {
  const c = counts.value;
  const parts = [`${c.activeTunnels} tunnel${c.activeTunnels === 1 ? "" : "s"}`];
  if (c.mounted) parts.push(`${c.mounted} mounted`);
  if (c.readyMasters) parts.push(`${c.readyMasters} terminal`);
  if (c.aiOpen) parts.push(`${c.aiOpen} open for AI`);
  return parts.join(" · ");
});
const active = computed(() => o.servers.filter(o.isActive));
// Team filter: only offered when the loaded connections carry more than one team tag; "" = all teams. It narrows the
// Connections section – favorites, active connections and the search (Return connects the first hit) stay complete.
const teams = computed(() => [...new Set(o.servers.flatMap((s) => s.teams))].sort((a, b) => a.localeCompare(b)));
const team = computed(() => {
  const chosen = st.ui("panelTeam") ?? "";
  return teams.value.length > 1 && teams.value.includes(chosen) ? chosen : "";
});
function chooseTeam(value: string) {
  st.setUi("panelTeam", value);
}
const serverGroups = computed(() =>
  groupServers(
    d.value?.groups ?? [],
    o.servers
      .filter((s) => (s.inConnect || o.isActive(s)) && (!team.value || s.teams.includes(team.value)))
      .map((s) => teamView(s, team.value)),
  ),
);
const results = computed(() => (search.value.trim() ? o.servers.filter((s) => matchesSearch(s, search.value)) : []));

function hover(name: string, inside: boolean) {
  if (inside) hovered.value = name;
  else if (hovered.value === name) hovered.value = null;
}
function togglePin(name: string) {
  const next = new Set(pinned.value);
  if (next.has(name)) next.delete(name);
  else next.add(name);
  setPinned(next);
}
// Clicking the "Connections" title pins every group (open and staying open); a second click, once all are pinned,
// folds them again (user 2026-12-03).
const allPinned = computed(() => serverGroups.value.length > 0 && serverGroups.value.every((g) => pinned.value.has(g.name)));
function togglePinAll() {
  setPinned(allPinned.value ? new Set() : new Set(serverGroups.value.map((g) => g.name)));
}
function submit() {
  if (results.value.length) void o.run(() => api.activateFirstSearchResult(search.value));
}
function openTab(tab: MainPage) {
  if (tab === "activity") void api.openActivityWindow();
  else void api.openMainWindow(tab);
}
async function copyDiagnostics() {
  diagnostics.value = "Collecting…";
  try {
    diagnostics.value = await api.copyDiagnostics();
  } catch (e) {
    diagnostics.value = String(e);
  }
  window.setTimeout(() => (diagnostics.value = null), 4000);
}
// Same icons as the main window's tabs; Activity only while MCP is on (like its tab). Activity opens its own window
// (user 2026-11-29), the others the main window on that page. Connections and the AI pages are pages of the main
// window's sidebar (ADR 0061) – reached through Connect, or the attention block below.
// Monitor (ADR 0058): its button carries the worst state's color – the panel stays one glance
const mon = useMonitor();
const monitorColor = computed(() => (mon.summary.worst ? STATE_LOOK[mon.summary.worst].color : null));
const openButtons = computed(() => {
  const list: { tab: MainPage; title: string; icon: IconName; tip: string }[] = [
    { tab: "connect", title: "Connect", icon: "boltHorizontal", tip: "Open the window – Connect" },
    { tab: "data", title: "Data", icon: "stack3d", tip: "Open the window – Data" },
  ];
  if (st.settings?.monitorEnabled) {
    mon.start();
    const sum = mon.summary;
    const worst = sum.worst ? STATE_LOOK[sum.worst].title.toLowerCase() : null;
    list.push({ tab: "monitor", title: "Monitor", icon: "heartbeat", tip: `Open the window – Monitor: ${sum.ok}/${sum.total} OK${worst ? `, worst: ${worst}` : ""}` });
  }
  if (d.value?.activityEnabled) {
    const n = act.running.length;
    list.push({ tab: "activity", title: "Activity", icon: "pulse", tip: `Open the MCP activity window${n ? ` – ${n} running` : ""}` });
  }
  return list;
});
// Attention (ADR 0061): only what needs a click – failing Monitor checks and missing requirements; hidden when nothing.
const attention = computed(() => {
  const list: { key: string; text: string; tip: string; color: string; page: MainPage }[] = [];
  if (st.settings?.monitorEnabled) {
    for (const c of mon.checks.filter((c) => c.active && (c.state === "failure" || c.state === "blocker")).slice(0, 3)) {
      list.push({ key: `monitor:${c.id}`, text: `Monitor: ${c.name}`, tip: c.summary || STATE_LOOK[c.state].title, color: STATE_LOOK[c.state].color, page: "monitor" });
    }
  }
  if (st.status?.requirementsMissing) {
    list.push({ key: "requirements", text: "A needed tool is missing", tip: "Opens Requirements – install commands for every tool", color: "var(--orange)", page: "requirements" });
  }
  return list;
});

// Monitor folders (ADR 0058 addendum 2026-12-19): each folder as its settings say – every check, a drop-down that shows
// only its "always show" checks until clicked (open until the app quits), one line, or nothing. Hidden while no folder
// is shown; the checks without a folder stay out (Attention lists the failing ones).
const panelOpen = ref(new Set<string>());
const monitorFolders = computed(() => {
  if (!st.settings?.monitorEnabled) return [];
  return groupChecks(mon.view)
    .filter((g): g is typeof g & { folder: MonitorFolderView } => !!g.folder && g.folder.panel !== "hidden")
    .map((g) => {
      const f = g.folder;
      const open = f.panel === "expanded" || panelOpen.value.has(f.id);
      const checks = f.panel === "line" ? [] : open ? g.checks : g.checks.filter((c) => showsCollapsed(c, f));
      return { folder: f, open, checks, summary: summarize(g.checks), dropdown: f.panel === "dropdown" };
    });
});
function togglePanelFolder(f: MonitorFolderView) {
  const next = new Set(panelOpen.value);
  if (next.has(f.id)) next.delete(f.id);
  else next.add(f.id);
  panelOpen.value = next;
}

// Running calls show as a pulsing dot on the Activity button. The "new calls" count stays in the main window's tab:
// which calls were seen is tracked per window, the panel would count calls the user already looked at there.
const act = useMcpActivity();
let following = false;
watch(
  () => d.value?.activityEnabled ?? false,
  (on) => {
    if (on && !following) act.attach();
    if (!on && following) act.detach();
    following = on;
  },
  { immediate: true },
);
onBeforeUnmount(() => {
  if (following) act.detach();
});

// the panel shows failures (red dots): once it is open they start their time to fade (molecp_engine::failures)
watch(() => o.failures.red, () => o.seeFailures(), { immediate: true });
const onVisible = () => o.seeFailures();
document.addEventListener("visibilitychange", onVisible);
onBeforeUnmount(() => document.removeEventListener("visibilitychange", onVisible));

// The native panel window takes the size of the content (scrolling only beyond 460 px of list). Measured from the
// parts' natural heights: the filler between list and footer takes whatever the window has more (Linux compositors
// do not always shrink the window – the footer stays at the bottom then, 2026-11-28), so the panel's own height
// would only report the window size back.
// Groups unfold on hover: the list counts the biggest group that unfolds on hover (not pinned) as if it were open, so
// moving the mouse over the groups never resizes the window – the extra space sits in the filler while none is open.
const LIST_MAX = 460;
function listHeight(list: HTMLElement): number {
  let reserve = 0;
  let open = 0;
  for (const rows of Array.from(list.querySelectorAll<HTMLElement>("[data-hover-reserve]"))) {
    reserve = Math.max(reserve, rows.scrollHeight);
    if (!rows.classList.contains("folded")) open += rows.scrollHeight;
  }
  return Math.min(list.scrollHeight - open + reserve, LIST_MAX);
}
let lastHeight = 0;
function contentHeight(): number {
  const panel = document.querySelector(".panel");
  if (!panel) return 0;
  let h = 0;
  for (const child of Array.from(panel.children)) {
    if (!(child instanceof HTMLElement) || child.classList.contains("fill")) continue;
    const style = getComputedStyle(child); // margins of the search and team fields count too
    h += parseFloat(style.marginTop) + parseFloat(style.marginBottom);
    h += child.classList.contains("list") ? listHeight(child) : child.offsetHeight;
  }
  return h;
}
async function reportHeight() {
  await nextTick();
  const h = Math.ceil(contentHeight());
  if (h && Math.abs(h - lastHeight) > 1) {
    lastHeight = h;
    void api.panelSetHeight(h).catch(() => undefined);
  }
}
watch([() => o.data, search, pinned, hovered, team, () => attention.value.length, () => st.ui("panelAiOpen"), () => monitorFolders.value.map((g) => `${g.folder.id}:${g.checks.length}`).join()], () => void reportHeight(), { deep: false });
onMounted(() => {
  searchField.value?.focus();
  window.addEventListener("focus", () => searchField.value?.focus());
});
const update = useAppUpdate();
</script>

<template>
  <div class="panel" :class="{ framed: !isMac() }">
    <header class="row">
      <div class="col grow head">
        <span class="nowrap clip">
          <strong>MoleCP</strong>
          <span v-if="appInfo.version" class="muted small version" v-tip="`Version ${appInfo.version}${appInfo.buildTime ? ` (${appInfo.buildTime})` : ''}`">{{ appInfo.version }}</span>
        </span>
        <span class="muted small clip" v-tip="summary">{{ summary }}</span>
        <button
          v-if="update?.available"
          class="link small update clip"
          v-tip="update.available.fileName ? `Download MoleCP ${update.available.version} for ${update.available.platform}` : `MoleCP ${update.available.version} – opens the release page`"
          @click="api.openUpdate(update.available.fileName ? 'download' : 'release').catch(() => undefined)"
        ><Icon name="download" :size="11" />Update {{ update.available.version }}</button>
      </div>
      <span v-if="o.blocker" class="orange" v-tip="o.blocker"><Icon name="warning" /></span>
      <button v-for="b in openButtons" :key="b.tab" class="open" v-tip="b.tip" @click="openTab(b.tab)">
        <span class="openicon">
          <Icon :name="b.icon" :size="15" :style="b.tab === 'monitor' && monitorColor ? { color: monitorColor } : undefined" />
          <span v-if="b.tab === 'activity' && act.running.length" class="running" />
        </span>
        <span>{{ b.title }}</span>
      </button>
    </header>
    <label class="search row">
      <Icon name="search" class="muted" />
      <input
        ref="searchField"
        v-model="search"
        type="text"
        placeholder="Search connections – Return connects the first"
        @keydown.enter.prevent="submit"
        @keydown.esc.prevent="search = ''"
      />
      <button v-if="search" class="icon-btn grey" @click="search = ''"><Icon name="xCircle" /></button>
    </label>
    <label v-if="teams.length > 1" class="team row" v-tip="'Show the connections of one team – favorites, active connections and the search stay complete'">
      <Icon name="people" class="muted" />
      <select :value="team" aria-label="Team" @change="chooseTeam(($event.target as HTMLSelectElement).value)">
        <option value="">All teams</option>
        <option v-for="t in teams" :key="t" :value="t">{{ t }}</option>
      </select>
    </label>
    <TouchBanner />
    <div class="divider" />

    <div ref="content" class="list scroll">
      <template v-if="search.trim()">
        <div v-if="!results.length" class="muted pad">No server matches “{{ search }}”.</div>
        <template v-else>
          <div class="title section-title">{{ results.length === 1 ? "1 connection" : `${results.length} connections` }}</div>
          <div class="indent"><PanelServerRow v-for="s in results.slice(0, 15)" :key="s.id" :server="s" /></div>
          <div v-if="results.length > 15" class="muted small indent">… and {{ results.length - 15 }} more – type more of the name</div>
        </template>
      </template>
      <template v-else>
        <template v-if="attention.length">
          <div class="title section-title">Attention</div>
          <button v-for="a in attention" :key="a.key" class="attention row" v-tip="a.tip" @click="api.openMainWindow(a.page)">
            <Icon name="warning" :style="{ color: a.color }" />
            <span class="ellipsis">{{ a.text }}</span>
            <span class="spacer" />
            <Icon name="chevronRight" :size="10" class="muted" />
          </button>
        </template>
        <template v-if="monitorFolders.length">
          <div class="title section-title">Monitor</div>
          <template v-for="g in monitorFolders" :key="g.folder.id">
            <button
              class="attention row mfolder"
              :aria-expanded="g.dropdown ? g.open : undefined"
              v-tip="g.dropdown ? (g.open ? 'Collapse – only the “always show” checks stay' : 'Show every check of the folder') : 'Opens Monitor'"
              @click="g.dropdown ? togglePanelFolder(g.folder) : api.openMainWindow('monitor')"
            >
              <Icon v-if="g.dropdown" name="chevronRight" :size="10" class="muted mchev" :class="{ turned: g.open }" />
              <span v-else class="mchev-gap" />
              <Icon name="folder" :size="13" :style="{ color: g.folder.color && g.summary.worst && g.summary.worst !== 'ok' ? STATE_LOOK[g.summary.worst].color : 'var(--muted)' }" />
              <span class="ellipsis fname">{{ g.folder.name }}</span>
              <span class="spacer" />
              <span class="mcounts row">
                <span v-for="k in g.summary.counts.filter((x) => x.state !== 'paused' && x.state !== 'pending')" :key="k.state" class="row" :style="{ color: k.state === 'ok' ? 'var(--muted)' : STATE_LOOK[k.state].color }" v-tip="STATE_LOOK[k.state].title">
                  <Icon :name="STATE_LOOK[k.state].icon" :size="10" />{{ k.count }}
                </span>
              </span>
            </button>
            <button v-for="c in g.checks" :key="c.id" class="attention row mcheck" v-tip="`${c.summary} – opens Monitor`" @click="api.openMainWindow('monitor')">
              <Icon :name="STATE_LOOK[c.state].icon" :size="11" :style="{ color: STATE_LOOK[c.state].color }" />
              <span class="ellipsis">{{ c.name }}</span>
              <span class="spacer" />
              <span class="small ellipsis msum" :style="{ color: ['ok', 'paused', 'pending', 'waiting', 'broken', 'locked'].includes(c.state) ? 'var(--muted)' : STATE_LOOK[c.state].color }">{{ c.summary }}</span>
            </button>
          </template>
        </template>
        <template v-if="d?.favorites.length">
          <div class="title section-title">Favorites</div>
          <PanelFavoriteRow v-for="g in d.favorites" :key="g.id" :group="g" />
        </template>
        <template v-if="active.length">
          <div class="title section-title">Active</div>
          <div class="indent"><PanelServerRow v-for="s in active" :key="s.id" :server="s" /></div>
        </template>
        <div v-if="d && !d.hasServers" class="muted pad">No connections yet – import them in the app.</div>
        <div v-else-if="team && !serverGroups.length" class="muted pad">No connection of team “{{ team }}” is ticked for Connect.</div>
        <template v-else-if="serverGroups.length">
          <button
            class="title section-title pin-all"
            :aria-pressed="allPinned"
            v-tip="allPinned ? 'Fold all groups' : 'Open all groups and keep them open'"
            @click="togglePinAll"
          >
            <span>Connections{{ team ? ` · ${team}` : "" }}</span>
            <Icon :name="allPinned ? 'pin' : 'chevronRight'" :size="10" :class="{ rot: !allPinned }" />
          </button>
          <PanelGroup
            v-for="dep in serverGroups"
            :key="dep.name"
            :name="dep.name"
            :servers="dep.items"
            :pinned="pinned.has(dep.name)"
            :hovered="hovered === dep.name"
            @toggle-pin="togglePin(dep.name)"
            @hover="hover(dep.name, $event)"
          />
        </template>
      </template>
    </div>

    <div class="fill" />
    <div class="divider" />
    <footer class="col">
      <div class="row">
        <button class="btn small" :disabled="counts.activeTunnels === 0" @click="o.run(api.disconnectAll)">Disconnect all</button>
        <button class="btn small" :disabled="counts.mounted === 0" @click="o.run(api.unmountAll)">Unmount all</button>
        <button class="btn small" :disabled="counts.terminalsReady === 0" @click="o.run(api.closeAllTerminals)">Close terminals</button>
        <button
          v-if="counts.aiOpen > 0"
          class="btn small"
          v-tip="'AI assistants can no longer read any log or file source'"
          @click="o.run(api.aiEndAll)"
        >End AI access</button>
      </div>
      <div class="row links">
        <button class="link icon-link" @click="api.openSettings()"><Icon name="gear" />Settings</button>
        <button
          class="link icon-link"
          v-tip="diagnostics ?? 'Copies versions, setup, connection states and recent logs for a support request (no passwords)'"
          @click="copyDiagnostics"
        >
          <Icon :name="diagnostics?.startsWith('Copied') ? 'check' : 'lifebuoy'" />
          {{ diagnostics ? (diagnostics.startsWith("Copied") ? "Copied" : "Collecting…") : "Diagnostics" }}
        </button>
        <span class="spacer" />
        <button class="link icon-link" @click="api.quit()"><Icon name="power" />Quit</button>
      </div>
    </footer>
  </div>
</template>

<style scoped>
.panel { width: 100%; max-width: 420px; height: 100vh; display: flex; flex-direction: column; background: var(--pane); }
/* Linux: the undecorated panel window has no system shadow – an inset frame sets it off the desktop (Linux test
   2026-11-25: the panel blended into the dark window behind it). Inset, so the measured height stays the same. */
.panel.framed { box-shadow: inset 0 0 0 1px var(--line-strong), inset 0 2px 0 0 var(--accent); }
header { padding: 10px 12px 6px 14px; gap: 2px; }
/* as wide as the label (min. 34 px): with Activity five buttons share the header with the summary */
.open { display: flex; flex-direction: column; align-items: center; gap: 1px; min-width: 34px; padding: 0 4px; height: 34px; justify-content: center; border: none; background: none; color: var(--accent); font-size: 9px; border-radius: 5px; }
.open:hover { background: var(--row-hover); }
.openicon { position: relative; display: inline-flex; }
/* Activity: a pulsing dot while an MCP call runs (same as the main window's tab) */
.running { position: absolute; top: -2px; left: 11px; width: 7px; height: 7px; border-radius: 50%; background: var(--orange, #e8890c); pointer-events: none; }
@media (prefers-reduced-motion: no-preference) {
  .running { animation: open-pulse 1s ease-in-out infinite; }
}
@keyframes open-pulse { 50% { transform: scale(1.5); opacity: 0.55; } }
.search { margin: 0 12px 8px; padding: 0 8px; height: 26px; border-radius: 6px; background: var(--row-hover); gap: 6px; }
.search input { flex: 1; border: none; background: none; box-shadow: none; padding: 0; }
.list { flex: 0 1 auto; max-height: 460px; padding: 6px 0; }
/* takes the space the window has beyond the content – the footer stays at the bottom */
.fill { flex: 1 1 0; min-height: 0; }
.team { margin: 0 12px 8px; gap: 6px; }
.team select { flex: 1; }
.title { padding: 8px 14px 2px; font-size: 10px; }
/* the Connections title is a button: pins / folds all groups */
.pin-all { display: flex; align-items: center; gap: 4px; width: 100%; border: none; background: none; text-align: left; cursor: default; }
.pin-all:hover { color: var(--fg); }
.pin-all .rot { transform: rotate(90deg); }
.indent { padding: 0 14px; }
.pad { padding: 14px; }
.attention { width: 100%; height: 24px; padding: 0 14px; border: none; background: none; color: var(--fg); font-size: 12.5px; text-align: left; }
.attention:hover { background: var(--row-hover); }
.mfolder { gap: 5px; }
.mfolder .fname { font-weight: 500; }
.mchev { flex: none; transition: transform 0.12s; }
.mchev.turned { transform: rotate(90deg); }
.mchev-gap { flex: none; width: 10px; }
.mcounts { gap: 6px; font-size: 11px; flex: none; }
.mcounts .row { gap: 2px; }
.mcheck { gap: 6px; padding-left: 34px; font-size: 12px; height: 22px; }
.msum { max-width: 45%; font-size: 11px; }
footer { gap: 6px; padding: 8px 10px; flex: none; }
.links { gap: 4px 12px; flex-wrap: wrap; }
.icon-link { display: inline-flex; align-items: center; gap: 4px; }
.nowrap { white-space: nowrap; }
.version { margin-left: 5px; }
/* the header text shrinks next to the page buttons instead of running under them; the update link has its own line */
.head { min-width: 0; align-items: flex-start; }
.clip { max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.update { display: inline-flex; align-items: center; gap: 3px; padding: 0; }
</style>
