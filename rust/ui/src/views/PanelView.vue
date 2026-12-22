<script setup lang="ts">
// Menu bar panel (window style, ADR 0012): flat, one click per favorite, live state.
// Search: Return switches the first (or the ↑/↓ chosen) result, ⌘/Ctrl+Return opens its terminal, ⌥/Alt+Return its
// data, Escape clears. The cursor is in the field whenever the panel opens; typing and ↑/↓ also work after a click
// elsewhere in the panel. Sizes to its content (panel_set_height). Optional parts (ADR 0071): Settings → General → Menu
// bar panel.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, type MainPage, type PanelSettings, type ServerView } from "../lib/api";
import { dataApi } from "../lib/api-data";
import { groupServers, matchesSearch } from "../lib/format";
import { useAppUpdate } from "../lib/appUpdate";
import { listenPanelFocused } from "../lib/backend";
import { appInfo, isMac } from "../lib/platform";
import { useMcpActivity } from "../stores/mcpActivity";
import { STATE_LOOK } from "../lib/monitorLevels";
import { groupChecks, isProblem, showsCollapsed, summarize } from "../lib/monitorFolders";
import { reorderShown, SECTION_TITLE, sectionOrder, type PanelSection } from "../lib/panelSections";
import { useDragSort } from "../lib/dragSort";
import { recentRows } from "../lib/recent";
import type { MonitorFolderView, SourcesSection } from "../lib/api";
import { useMonitor } from "../stores/monitor";
import { teamView, useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import PanelGroup from "../components/panel/PanelGroup.vue";
import PanelFavoriteRow from "../components/panel/PanelFavoriteRow.vue";
import PanelServerRow from "../components/panel/PanelServerRow.vue";
import PanelRecentRow from "../components/panel/PanelRecentRow.vue";
import PanelNetworkBanner from "../components/panel/PanelNetworkBanner.vue";
import LockIndicator from "../components/LockIndicator.vue";
import TouchBanner from "../components/TouchBanner.vue";
import Icon, { type IconName } from "../components/ui/Icon.vue";
import { activeChips, hasKind, KIND_TITLE, type ActiveKind } from "../lib/activeKinds";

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
const PANEL_DEFAULTS: PanelSettings = { recent: 3, copyButton: true, lockKey: true, aiRunning: true, networkBanner: true, hotkey: "" };
const ps = computed<PanelSettings>(() => ({ ...PANEL_DEFAULTS, ...st.settings?.panel }));
const counts = computed(() => d.value?.counts ?? { activeTunnels: 0, mounted: 0, terminalsReady: 0, readyMasters: 0, aiOpen: 0 });

// Header chips (ADR 0071, lib/activeKinds.ts – the same in Connect's toolbar): one per kind that is up – a click shows
// only those under "Active", a second click all.
const activeFilter = ref<ActiveKind | null>(null);
const chips = computed(() => activeChips(counts.value));
watch(chips, (list) => {
  if (activeFilter.value && !list.some((c) => c.kind === activeFilter.value)) activeFilter.value = null;
});
function chooseKind(kind: ActiveKind) {
  activeFilter.value = activeFilter.value === kind ? null : kind;
}
const active = computed(() => {
  const kind = activeFilter.value;
  return o.servers.filter(kind ? (s) => hasKind(kind, s, o) : o.isActive);
});

// Recent (ADR 0071): module tunnels / mounts that were up before and are not now – newest first.
const now = ref(Date.now());
const recent = computed(() => recentRows(o, ps.value.recent));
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
/** The search hit Return acts on (↑/↓ – ADR 0071); the first one after every change of the text. */
const selected = ref(0);
watch(search, () => (selected.value = 0));
const SHOWN_RESULTS = 15;
function move(step: number) {
  const n = Math.min(results.value.length, SHOWN_RESULTS);
  if (!n) return;
  selected.value = (selected.value + step + n) % n;
  void nextTick(() => document.querySelector(".hit.sel")?.scrollIntoView({ block: "nearest" }));
}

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
/** Return: switch the hit; ⌘/Ctrl+Return: its terminal; ⌥/Alt+Return: its data (the first database's own Data window). */
function submit(e: KeyboardEvent) {
  const hit = results.value[selected.value];
  if (!hit) return;
  if (e.metaKey || e.ctrlKey) {
    if (hit.modules.terminal && !o.blocker) void o.run(() => api.openTerminal(hit.id));
    else o.pushToast(hit.id, o.blocker ?? "This connection has no terminal module.");
    return;
  }
  if (e.altKey) {
    const source = hit.forwards.find((f) => f.source)?.source ?? null;
    void o.run(() => (source ? dataApi.openWindow({ serverId: source }) : api.openMainWindow("data")));
    return;
  }
  if (selected.value === 0) void o.run(() => api.activateFirstSearchResult(search.value));
  else void o.run(() => toggleServer(hit));
}
/** The same as the backend's toggle of the first hit (`toggle_server`): tunnels, else the mount. */
function toggleServer(s: ServerView): Promise<void> {
  if (s.hasTunnel) return o.tunnelActive(s) ? api.disconnect(s.id) : api.connect(s.id);
  if (s.sftp) {
    if (s.mount.state === "mounted") return api.unmount(s.id);
    if (s.mount.state !== "busy") return api.mount(s.id);
  }
  return Promise.resolve();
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
  const list: { key: string; text: string; tip: string; color: string; page: MainPage; section?: SourcesSection; retry?: boolean }[] = [];
  if (st.settings?.monitorEnabled) {
    for (const c of mon.checks.filter((c) => c.active && (c.state === "failure" || c.state === "blocker")).slice(0, 3)) {
      list.push({ key: `monitor:${c.id}`, text: `Monitor: ${c.name}`, tip: c.summary || STATE_LOOK[c.state].title, color: STATE_LOOK[c.state].color, page: "monitor" });
    }
  }
  // ADR 0071: several failed rows – one click tries them all again (a single one has Retry in its row)
  if (failedRows.value.length > 1) {
    list.push({ key: "failed", text: `${failedRows.value.length} connections failed`, tip: failedRows.value.map((s) => s.id).join("\n"), color: "var(--red)", page: "connect", retry: true });
  }
  const reviews = st.status?.reviews;
  if (reviews && reviews.remote + reviews.apis > 0) {
    const parts = [];
    if (reviews.remote) parts.push(`${reviews.remote} tool${reviews.remote === 1 ? "" : "s"}`);
    if (reviews.apis) parts.push(`${reviews.apis} API operation${reviews.apis === 1 ? "" : "s"}`);
    list.push({ key: "reviews", text: `${parts.join(" and ")} to review`, tip: `${reviews.sources.join("\n")}\nOpens AI Assistants → Sources`, color: "var(--accent)", page: "sources", section: "review" });
  }
  if (st.status?.requirementsMissing) {
    list.push({ key: "requirements", text: "A needed tool is missing", tip: "Opens Requirements – install commands for every tool", color: "var(--orange)", page: "requirements" });
  }
  return list;
});

/** Rows with a failed tunnel or mount (`Retry all` – ADR 0071). */
const failedRows = computed(() =>
  o.servers.filter((s) => s.tunnel.state === "failed" || s.forwards.some((f) => f.tunnel.state === "failed") || s.mount.state === "failed"),
);
function retryAll() {
  void o.run(async () => {
    for (const s of failedRows.value) {
      const forwards = s.forwards.filter((f) => f.tunnel.state === "failed");
      if (forwards.length) for (const f of forwards) await api.connect(f.key);
      else if (s.tunnel.state === "failed") await api.connect(s.id);
      if (s.mount.state === "failed") await api.mount(s.id);
    }
  });
}
function openAttention(a: { page: MainPage; section?: SourcesSection; retry?: boolean }) {
  if (a.retry) retryAll();
  else void api.openMainWindow(a.page, a.section);
}

// Monitor folders (ADR 0058 addendum 2026-12-19): each folder as its settings say – every check, a drop-down that shows
// only its "always show" checks until clicked (open until the app quits), one line, or nothing. Hidden while no folder
// is shown; the checks without a folder stay out (Attention lists the failing ones).
// "Only problems" (ADR 0071 addendum 2026-12-21): only the folders with a problem, each with just those checks – also
// under a folder shown as one line; nothing wrong = one "All OK" line.
const panelOpen = ref(new Set<string>());
const shownMonitorGroups = computed(() =>
  st.settings?.monitorEnabled
    ? groupChecks(mon.view).filter((g): g is typeof g & { folder: MonitorFolderView } => !!g.folder && g.folder.panel !== "hidden")
    : [],
);
const monitorProblems = computed(() => st.ui("panelMonitorProblems") === true);
const monitorFolders = computed(() =>
  shownMonitorGroups.value
    .map((g) => {
      const f = g.folder;
      const summary = summarize(g.checks);
      if (monitorProblems.value) return { folder: f, open: true, checks: g.checks.filter(isProblem), summary, dropdown: false };
      const open = f.panel === "expanded" || panelOpen.value.has(f.id);
      const checks = f.panel === "line" ? [] : open ? g.checks : g.checks.filter((c) => showsCollapsed(c, f));
      return { folder: f, open, checks, summary, dropdown: f.panel === "dropdown" };
    })
    .filter((g) => !monitorProblems.value || g.checks.length),
);
/** All checks of the shown folders – the folded Monitor title and the "All OK" line count them. */
const monitorSummary = computed(() => summarize(shownMonitorGroups.value.flatMap((g) => g.checks)));
/** The one line of "Only problems" while nothing is wrong. */
const monitorOkLine = computed(() => {
  const sum = monitorSummary.value;
  if (!sum.worst) return "Not checked yet";
  return sum.text.startsWith("All OK") ? sum.text : `No problems · ${sum.text}`;
});
function toggleMonitorProblems() {
  st.setUi("panelMonitorProblems", !monitorProblems.value);
}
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
// Sections (ADR 0071 addendum 2026-12-21): folded by a click on the title, sorted by dragging its handle – both kept
// in the settings. Only sections with something to show take part; a hidden one keeps its place (`reorderShown`).
// Connections keeps its title click (pin / fold all groups – user 2026-12-03) and is never folded.
const order = computed(() => sectionOrder(st.ui("panelSectionOrder")));
const foldedSections = computed(() => new Set(st.ui("panelSectionsFolded") ?? []));
const isFolded = (id: PanelSection) => id !== "connections" && foldedSections.value.has(id);
function toggleFold(id: PanelSection) {
  const next = new Set(foldedSections.value);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  st.setUi("panelSectionsFolded", [...next]);
}
function hasSection(id: PanelSection): boolean {
  switch (id) {
    case "attention":
      return attention.value.length > 0;
    case "monitor":
      return shownMonitorGroups.value.length > 0;
    case "ai":
      return aiRunning.value.length > 0;
    case "recent":
      return recent.value.length > 0;
    case "favorites":
      return !!d.value?.favorites.length;
    case "active":
      return active.value.length > 0;
    case "connections":
      return true; // also its notes "No connections yet" / "No connection of team …"
  }
}
const shownSections = computed(() => order.value.filter(hasSection));
function sectionTitle(id: PanelSection): string {
  if (id === "active" && activeFilter.value) return `${SECTION_TITLE.active} · ${KIND_TITLE[activeFilter.value]}`;
  return SECTION_TITLE[id];
}
/** The number a folded title shows (Monitor shows its counts per state instead). */
function sectionCount(id: PanelSection): number | null {
  switch (id) {
    case "attention":
      return attention.value.length;
    case "ai":
      return aiRunning.value.length;
    case "recent":
      return recent.value.length;
    case "favorites":
      return d.value?.favorites.length ?? 0;
    case "active":
      return active.value.length;
    default:
      return null;
  }
}
const sorter = useDragSort((from, to) => st.setUi("panelSectionOrder", reorderShown(order.value, shownSections.value, from, to)));
const sortClass = (i: number) =>
  sorter.state.value ? { "sort-moving": sorter.state.value.from === i, "sort-before": sorter.lineBefore(i), "sort-after": sorter.lineAfter(i) } : {};

// Running calls with Stop (ADR 0071): the elapsed time ticks once a second while one runs; "Recent" ages per minute.
const aiRunning = computed(() => (ps.value.aiRunning && d.value?.activityEnabled ? act.running.slice(0, 4) : []));
let lastMinute = 0;
const ticker = window.setInterval(() => {
  if (document.visibilityState === "hidden") return;
  const t = Date.now();
  if (aiRunning.value.length || t - lastMinute >= 60_000) {
    now.value = t;
    lastMinute = t;
  }
}, 1000);
onBeforeUnmount(() => window.clearInterval(ticker));
function elapsed(start: number): string {
  const sec = Math.max(0, Math.floor((now.value - start) / 1000));
  return `${Math.floor(sec / 60)}:${String(sec % 60).padStart(2, "0")}`;
}
async function stopCall(id: string) {
  if (!(await api.mcpLogCancel(id).catch(() => false))) o.pushToast("Not stopped", "The call has ended or waits for a dialog.");
}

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
watch([() => o.data, search, pinned, hovered, team, activeFilter, () => recent.value.length, () => aiRunning.value.length, ps, () => attention.value.length, () => st.ui("panelAiOpen"), () => monitorFolders.value.map((g) => `${g.folder.id}:${g.checks.length}`).join(), () => shownSections.value.join(), foldedSections, monitorProblems], () => void reportHeight(), { deep: false });

// Keyboard: the search field has the cursor when the panel opens (the page's `focus` event or the app's own
// `panel-focused`, whichever comes first). A text left from the last time is selected – typing replaces it; only once
// per opening, the second event must not select what was typed meanwhile.
let justOpened = true;
function focusSearch() {
  const field = searchField.value;
  if (!field) return;
  field.focus();
  if (justOpened) field.select();
  justOpened = false;
}
function onBlur() {
  justOpened = true;
  pointer = null;
}
/** Keys pressed while the cursor is not in the search field (a click on a row or button took it): ↑/↓ choose, typing
 *  goes on in the field, Return acts unless a control has the focus (that one gets it). */
function onPanelKey(e: KeyboardEvent) {
  const field = searchField.value;
  const target = e.target instanceof HTMLElement ? e.target : null;
  if (e.defaultPrevented || e.isComposing || !field || target === field || target?.closest("select, input, textarea")) return;
  const free = !target?.closest("button, a, [role='switch'], [tabindex]");
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    if (!results.value.length) return;
    e.preventDefault();
    field.focus();
    move(e.key === "ArrowDown" ? 1 : -1);
  } else if (e.key === "Enter" && free) {
    e.preventDefault();
    field.focus();
    submit(e);
  } else if (e.key === "Escape") {
    search.value = "";
    field.focus();
  } else if (e.key.length === 1 && e.key !== " " && !e.metaKey && !e.ctrlKey && !e.altKey) {
    field.focus(); // the character of this key press lands in the field
  }
}
/** Only a real mouse movement chooses a hit: hits that appear or scroll under a resting pointer (it rests right above
 *  the panel after the click on the icon) fire mouse events too and took the choice away from ↑/↓. */
let pointer: { x: number; y: number } | null = null;
function onPointer(e: MouseEvent) {
  const moved = pointer !== null && (pointer.x !== e.screenX || pointer.y !== e.screenY);
  pointer = { x: e.screenX, y: e.screenY };
  const hit = moved && e.target instanceof Element ? e.target.closest<HTMLElement>("[data-hit]") : null;
  if (hit) selected.value = Number(hit.dataset.hit);
}
let stopPanelFocused: (() => void) | null = null;
let unmounted = false;
onMounted(() => {
  focusSearch();
  window.addEventListener("focus", focusSearch);
  window.addEventListener("blur", onBlur);
  window.addEventListener("keydown", onPanelKey);
  window.addEventListener("mousemove", onPointer);
  void listenPanelFocused(focusSearch).then((stop) => {
    if (unmounted) stop();
    else stopPanelFocused = stop;
  });
});
onBeforeUnmount(() => {
  unmounted = true;
  stopPanelFocused?.();
  window.removeEventListener("focus", focusSearch);
  window.removeEventListener("blur", onBlur);
  window.removeEventListener("keydown", onPanelKey);
  window.removeEventListener("mousemove", onPointer);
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
        <span class="chips row">
          <button
            v-for="c in chips"
            :key="c.kind"
            class="chip"
            :class="{ on: activeFilter === c.kind }"
            :aria-pressed="activeFilter === c.kind"
            v-tip="`${c.tip} – ${activeFilter === c.kind ? 'show all active' : 'show only these under Active'}`"
            @click="chooseKind(c.kind)"
          ><Icon :name="c.icon" :size="11" />{{ c.count }}</button>
          <span v-if="!chips.length" class="muted small">Nothing connected</span>
        </span>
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
        @keydown.down.prevent="move(1)"
        @keydown.up.prevent="move(-1)"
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
    <div v-if="ps.lockKey && (d?.lock.enabled || d?.securityKey)" class="status row">
      <LockIndicator />
      <span class="spacer" />
      <span
        v-if="d?.securityKey"
        class="key row small"
        :class="d.securityKey.present ? 'green' : 'muted'"
        v-tip="d.securityKey.present ? 'A security key is plugged in' : 'No security key plugged in – logins with it wait until you plug it in'"
      ><Icon name="key" :size="11" />{{ d.securityKey.present ? "Key plugged in" : "No key" }}</span>
    </div>
    <TouchBanner />
    <PanelNetworkBanner v-if="ps.networkBanner" />
    <div class="divider" />

    <div ref="content" class="list scroll" data-sort-list>
      <template v-if="search.trim()">
        <div v-if="!results.length" class="muted pad">No server matches “{{ search }}”.</div>
        <template v-else>
          <div class="title section-title">{{ results.length === 1 ? "1 connection" : `${results.length} connections` }}</div>
          <div class="indent">
            <div v-for="(s, i) in results.slice(0, SHOWN_RESULTS)" :key="s.id" class="hit" :class="{ sel: i === selected }" :data-hit="i">
              <PanelServerRow :server="s" />
            </div>
          </div>
          <div v-if="results.length > SHOWN_RESULTS" class="muted small indent">… and {{ results.length - SHOWN_RESULTS }} more – type more of the name</div>
          <div class="keys muted indent">
            <span><kbd>↑↓</kbd>choose</span><span><kbd>↵</kbd>connect</span>
            <span><kbd>{{ isMac() ? "⌘" : "Ctrl+" }}↵</kbd>terminal</span><span><kbd>{{ isMac() ? "⌥" : "Alt+" }}↵</kbd>data</span>
            <span><kbd>esc</kbd>clear</span>
          </div>
        </template>
      </template>
      <template v-else>
        <section v-for="(id, i) in shownSections" :key="id" class="sec" data-sort-row :class="sortClass(i)">
          <div v-if="id !== 'connections' || serverGroups.length" class="sec-head row">
            <button
              v-if="shownSections.length > 1"
              class="sort-handle"
              aria-label="Move section"
              v-tip="'Drag to move this section (↑ / ↓) – the order is kept'"
              @pointerdown="sorter.start($event, i)"
              @keydown="sorter.key($event, i, shownSections.length)"
            ><Icon name="grip" :size="10" /></button>
            <button
              v-if="id === 'connections'"
              class="title section-title pin-all"
              :aria-pressed="allPinned"
              v-tip="allPinned ? 'Fold all groups' : 'Open all groups and keep them open'"
              @click="togglePinAll"
            >
              <span>Connections{{ team ? ` · ${team}` : "" }}</span>
              <Icon :name="allPinned ? 'pin' : 'chevronRight'" :size="10" :class="{ rot: !allPinned }" />
            </button>
            <button
              v-else
              class="title section-title fold-title"
              :aria-expanded="!isFolded(id)"
              v-tip="isFolded(id) ? 'Show this section' : 'Fold this section – only its title stays'"
              @click="toggleFold(id)"
            >
              <Icon name="chevronRight" :size="9" class="fchev" :class="{ turned: !isFolded(id) }" />
              <span class="ellipsis">{{ sectionTitle(id) }}</span>
            </button>
            <template v-if="isFolded(id)">
              <span v-if="id === 'monitor'" class="mcounts row head-counts">
                <span v-for="k in monitorSummary.counts.filter((x) => x.state !== 'paused' && x.state !== 'pending')" :key="k.state" class="row" :style="{ color: k.state === 'ok' ? 'var(--muted)' : STATE_LOOK[k.state].color }" v-tip="STATE_LOOK[k.state].title">
                  <Icon :name="STATE_LOOK[k.state].icon" :size="10" />{{ k.count }}
                </span>
              </span>
              <span v-else class="muted small head-counts digits">{{ sectionCount(id) }}</span>
            </template>
            <button
              v-else-if="id === 'monitor'"
              class="mfilter row"
              :class="{ on: monitorProblems }"
              :aria-pressed="monitorProblems"
              aria-label="Only problems"
              v-tip="monitorProblems ? 'Showing only checks with a problem – click to show the folders as set in Monitor' : 'Show only checks with a problem (warning and worse, login missing, broken)'"
              @click="toggleMonitorProblems"
            ><Icon name="warning" :size="10" />Only problems</button>
          </div>
          <template v-if="!isFolded(id)">
            <template v-if="id === 'attention'">
              <button v-for="a in attention" :key="a.key" class="attention row" v-tip="a.tip" @click="openAttention(a)">
                <Icon :name="a.key === 'reviews' ? 'checklist' : 'warning'" :style="{ color: a.color }" />
                <span class="ellipsis">{{ a.text }}</span>
                <span class="spacer" />
                <span v-if="a.retry" class="link small">Retry all</span>
                <Icon v-else name="chevronRight" :size="10" class="muted" />
              </button>
            </template>
            <template v-else-if="id === 'monitor'">
              <button v-if="monitorProblems && !monitorFolders.length" class="attention row mfolder" v-tip="'Opens Monitor'" @click="api.openMainWindow('monitor')">
                <span class="mchev-gap" />
                <Icon name="checkCircle" :size="13" class="green" />
                <span class="ellipsis muted">{{ monitorOkLine }}</span>
              </button>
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
            <template v-else-if="id === 'ai'">
              <div v-for="e in aiRunning" :key="e.id" class="airun row" v-tip="`${e.client || 'AI assistant'}: ${e.tool}${e.request ? `\n${e.request}` : ''}`">
                <span class="dot small-dot violet" />
                <span class="ellipsis tool">{{ e.tool }}</span>
                <span class="muted small ellipsis">{{ e.target ?? "" }}</span>
                <span class="spacer" />
                <span class="muted small digits">{{ elapsed(e.time) }}</span>
                <button class="btn small stop" :aria-label="`Stop ${e.tool}`" v-tip="'Stop this call – the assistant gets “Cancelled by the user”'" @click="stopCall(e.id)">Stop</button>
              </div>
            </template>
            <template v-else-if="id === 'recent'">
              <PanelRecentRow v-for="r in recent" :key="r.key" :use="r.use" :server="r.server" :now="now" />
            </template>
            <template v-else-if="id === 'favorites'">
              <PanelFavoriteRow v-for="g in d?.favorites ?? []" :key="g.id" :group="g" />
            </template>
            <div v-else-if="id === 'active'" class="indent"><PanelServerRow v-for="s in active" :key="s.id" :server="s" /></div>
            <template v-else-if="id === 'connections'">
              <div v-if="d && !d.hasServers" class="muted pad">No connections yet – import them in the app.</div>
              <div v-else-if="team && !serverGroups.length" class="muted pad">No connection of team “{{ team }}” is ticked for Connect.</div>
              <template v-else>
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
          </template>
        </section>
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
.title { padding: 8px 0 2px 14px; font-size: 10px; }
/* the Connections title is a button: pins / folds all groups */
.pin-all { display: flex; align-items: center; gap: 4px; flex: 1; min-width: 0; border: none; background: none; text-align: left; cursor: default; }
/* Sections (ADR 0071 addendum 2026-12-21): the drag handle sits in the left margin and shows on the title's hover only
   (the shared rule shows it on the whole row – a section is a big row) */
.sec-head { position: relative; padding-right: 14px; gap: 6px; }
.sec-head .sort-handle { position: absolute; left: 0; top: 6px; }
.sec:hover .sort-handle:not(:focus-visible) { opacity: 0; }
.sec .sec-head:hover .sort-handle { opacity: 1; }
.fold-title { display: flex; align-items: center; gap: 4px; flex: 1; min-width: 0; border: none; background: none; text-align: left; cursor: default; }
.fold-title:hover { color: var(--fg); }
.fchev { flex: none; transition: transform 0.12s; }
.fchev.turned { transform: rotate(90deg); }
.head-counts { padding-top: 6px; flex: none; }
.mfilter { flex: none; gap: 3px; margin-top: 6px; height: 16px; padding: 0 5px; border: none; border-radius: 4px; background: none; color: var(--muted); font-size: 10px; }
.mfilter:hover { background: var(--row-hover); color: var(--fg); }
.mfilter.on { background: var(--accent); color: #fff; }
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
/* ADR 0071: header chips (one per kind that is up – a filter for Active), lock + key line, search keys */
.chips { gap: 4px; margin-top: 2px; flex-wrap: wrap; }
.chip { display: inline-flex; align-items: center; gap: 3px; height: 18px; padding: 0 6px; border: none; border-radius: 5px; background: var(--row-hover); color: var(--fg); font-size: 11px; font-variant-numeric: tabular-nums; }
.chip:hover { background: var(--line-strong); }
.chip.on { background: var(--accent); color: #fff; }
.status { padding: 0 14px 8px; font-size: 11.5px; gap: 8px; }
.key { gap: 4px; flex: none; }
.key.green { color: var(--green); }
.hit { border-radius: 5px; margin: 0 -6px; padding: 0 6px; }
.hit.sel { background: var(--row-hover); box-shadow: inset 2px 0 0 var(--accent); }
.keys { display: flex; flex-wrap: wrap; gap: 2px 10px; font-size: 10.5px; padding-top: 6px; }
.keys span { display: inline-flex; align-items: center; gap: 3px; }
kbd { font-family: inherit; font-size: 10px; padding: 0 4px; border-radius: 3px; background: var(--row-hover); color: var(--fg); }
.airun { height: 24px; padding: 0 14px; gap: 6px; font-size: 12.5px; }
.airun .tool { flex: 0 1 auto; }
.small-dot { width: 8px; height: 8px; }
.dot.violet { background: var(--accent); }
.digits { font-variant-numeric: tabular-nums; flex: none; }
.stop { flex: none; height: 18px; padding: 0 6px; font-size: 11px; }
</style>
