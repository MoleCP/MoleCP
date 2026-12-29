<script setup lang="ts">
// Sidebar of the main window (ADR 0061): Work · AI Assistants · Setup, the search field that opens the command
// palette (⌘K) and Settings (⌘,) at its foot. Badges live here instead of on tabs: active connections, Monitor's worst
// state, running / new MCP calls, Sources reviews waiting, unsaved connections, missing requirements. Collapsed = icons only (tooltip +
// aria-label) – by the toggle or a narrow window. No OS code: shortcuts come from `lib/platform` (⌘ on macOS, Ctrl on
// Linux and Windows). Right click on a page: Open in New Window (a page window `#/page/<page>`; Data and Activity open
// their own Data / Activity window).
import { computed, onBeforeUnmount, watch } from "vue";
import { api, type MainPage } from "../../lib/api";
import { dataApi } from "../../lib/api-data";
import { showContextMenu } from "../../lib/contextMenu";
import { keys, shortcut } from "../../lib/platform";
import { STATE_LOOK } from "../../lib/monitorLevels";
import { useConnections } from "../../stores/connections";
import { useGlossaryGaps } from "../../stores/glossaryGaps";
import { useMcpActivity } from "../../stores/mcpActivity";
import { useMonitor } from "../../stores/monitor";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import Icon, { type IconName } from "../ui/Icon.vue";

const props = defineProps<{ current: MainPage; collapsed: boolean; auto: boolean }>();
const emit = defineEmits<{ select: [page: MainPage]; palette: []; toggle: [] }>();

/** Right click on a page: open it in a window of its own (next to the main window). */
function pageMenu(e: MouseEvent, page: MainPage) {
  showContextMenu(e, [
    {
      label: "Open in New Window",
      icon: "window",
      action: () =>
        void o.run(
          () => (page === "data" ? dataApi.openWindow({ serverId: null }) : page === "activity" ? api.openActivityWindow() : api.openPageWindow(page)),
          "Could not open the window",
        ),
    },
  ]);
}

const st = useSettings();
const o = useOverview();
const cs = useConnections();
const mon = useMonitor();

const mcpOn = computed(() => st.settings?.mcpEnabled ?? o.data?.mcpEnabled ?? false);
const monitorOn = computed(() => st.settings?.monitorEnabled ?? false);
watch(monitorOn, (on) => on && mon.start(), { immediate: true });

// Activity: the badge follows the live event while MCP is on (the store is shared with the Activity page)
const act = useMcpActivity();
// words no glossary term explains (ADR 0084)
const gaps = useGlossaryGaps();
const glossaryBadge = computed<Badge | null>(() => {
  const n = gaps.repeated.length;
  return n ? { kind: "text", text: n > 99 ? "99+" : String(n), tip: `${n} word(s) asked, but not explained` } : null;
});
let following = false;
watch(
  mcpOn,
  (on) => {
    if (on) gaps.start();
    if (on && !following) act.attach();
    if (!on && following) act.detach();
    following = on;
  },
  { immediate: true },
);
onBeforeUnmount(() => {
  if (following) act.detach();
});
// looking at the page marks its calls as seen – also the ones arriving while it is open
watch(
  () => [props.current, act.live.length] as const,
  ([page]) => {
    if (page === "activity") act.markSeen();
  },
  { immediate: true },
);

interface Badge {
  /** count = a number, dot = a colored point, text = grey info, warning = the orange icon */
  kind: "count" | "dot" | "text" | "warning" | "running";
  text?: string;
  color?: string;
  tip: string;
  /** A click on the badge itself (the page opens too) */
  action?: () => void;
}
interface Item {
  id: MainPage;
  title: string;
  icon: IconName;
  key?: string;
  badge?: Badge | null;
}

const activityBadge = computed<Badge | null>(() => {
  if (act.running.length) return { kind: "running", tip: `${act.running.length} running` };
  const n = act.unseen.length;
  if (!n) return null;
  const problems = act.unseenProblems;
  return {
    kind: "count",
    // red = the number of calls that were not OK, a click shows exactly those (ADR 0087)
    text: (problems || n) > 99 ? "99+" : String(problems || n),
    color: problems ? "var(--red)" : "var(--accent)",
    tip: problems ? `${problems} of ${n} new call(s) not OK – click the number to show them` : `${n} new call(s)`,
    action: problems ? () => act.showProblems() : undefined,
  };
});
const connectBadge = computed<Badge | null>(() => {
  const c = o.data?.counts;
  if (!c) return null;
  const n = c.activeTunnels + c.mounted;
  return n ? { kind: "text", text: `${n} active`, tip: `${c.activeTunnels} tunnel(s), ${c.mounted} mounted` } : null;
});
const monitorBadge = computed<Badge | null>(() => {
  const s = mon.summary;
  if (!s.worst) return null;
  const look = STATE_LOOK[s.worst];
  const failing = s.total - s.ok;
  return { kind: "count", text: String(failing), color: look.color, tip: `${s.ok}/${s.total} OK – worst: ${look.title.toLowerCase()}` };
});

// Sources: tools / API operations / new database columns not offered until reviewed – orange like other "waiting for you" states
const sourcesBadge = computed<Badge | null>(() => {
  const r = st.status?.reviews;
  const n = r ? r.remote + r.apis + r.data : 0;
  if (!r || !n) return null;
  return { kind: "count", text: n > 99 ? "99+" : String(n), color: "var(--orange)", tip: `${n} waiting for your review: ${r.sources.join(", ")}` };
});

const groups = computed<{ title: string; items: Item[] }[]>(() => {
  const work: Item[] = [
    { id: "connect", title: "Connect", icon: "boltHorizontal", key: "1", badge: connectBadge.value },
    { id: "data", title: "Data", icon: "stack3d", key: "2" },
  ];
  if (monitorOn.value) work.push({ id: "monitor", title: "Monitor", icon: "heartbeat", key: "3", badge: monitorBadge.value });
  // While MCP access is off only "Access" shows – the switch lives there.
  const ai: Item[] = mcpOn.value
    ? [
        { id: "activity", title: "Activity", icon: "pulse", key: "4", badge: activityBadge.value },
        { id: "glossary", title: "Glossary", icon: "book", badge: glossaryBadge.value },
        { id: "catalog", title: "Data Catalog", icon: "table" },
        { id: "sources", title: "Sources", icon: "plug", badge: sourcesBadge.value },
        { id: "access", title: "Access", icon: "shield" },
      ]
    : [{ id: "access", title: "Access", icon: "shield", badge: { kind: "text", text: "Off", tip: "AI assistants have no access – switch it on here" } }];
  const setup: Item[] = [
    {
      id: "connections",
      title: "Connections",
      icon: "rack",
      key: "5",
      badge: cs.dirty ? { kind: "dot", color: "var(--orange)", tip: "Unsaved changes" } : null,
    },
    { id: "export", title: "SSH Export", icon: "fileExport" },
    {
      id: "requirements",
      title: "Requirements",
      icon: "checklist",
      badge: st.status?.requirementsMissing ? { kind: "warning", tip: "A tool your connections need is missing" } : null,
    },
  ];
  return [
    { title: "Work", items: work },
    { title: "AI Assistants", items: ai },
    { title: "Setup", items: setup },
  ];
});

function tip(item: Item): string {
  const base = item.key ? `${item.title} (${shortcut(item.key)})` : item.title;
  return item.badge ? `${base} – ${item.badge.tip}` : base;
}
</script>

<template>
  <nav class="sidebar" :class="{ collapsed }" aria-label="Pages">
    <button class="search" v-tip="collapsed ? `Search and actions (${shortcut('k')})` : null" :aria-label="`Search and actions (${shortcut('k')})`" @click="emit('palette')">
      <Icon name="search" :size="13" />
      <template v-if="!collapsed">
        <span class="grow">Search</span>
        <span class="key">{{ keys("⌘K") }}</span>
      </template>
    </button>
    <div class="list scroll">
      <section v-for="g in groups" :key="g.title" class="group">
        <div v-if="!collapsed" class="heading">{{ g.title }}</div>
        <div v-else class="sep" />
        <button
          v-for="item in g.items"
          :key="item.id"
          class="item"
          :class="{ active: current === item.id }"
          :aria-current="current === item.id ? 'page' : undefined"
          :aria-label="item.title"
          v-tip="collapsed || item.key || item.badge ? tip(item) : null"
          @click="emit('select', item.id)"
          @contextmenu="pageMenu($event, item.id)"
        >
          <span class="icon">
            <Icon :name="item.icon" :size="15" />
            <span v-if="collapsed && item.badge && item.badge.kind !== 'text'" class="mini" :class="item.badge.kind" :style="{ background: item.badge.color }" />
          </span>
          <template v-if="!collapsed">
            <span class="title">{{ item.title }}</span>
            <template v-if="item.badge">
              <span v-if="item.badge.kind === 'count'" class="count" :style="{ background: item.badge.color }" @click="item.badge.action?.()">{{ item.badge.text }}</span>
              <span v-else-if="item.badge.kind === 'dot'" class="dot" :style="{ background: item.badge.color }" />
              <span v-else-if="item.badge.kind === 'running'" class="dot running" />
              <Icon v-else-if="item.badge.kind === 'warning'" name="warning" :size="13" class="orange" />
              <span v-else class="info">{{ item.badge.text }}</span>
            </template>
          </template>
        </button>
      </section>
    </div>
    <div class="foot">
      <button class="item" :aria-label="`Settings (${shortcut(',')})`" v-tip="`Settings (${shortcut(',')})`" @click="api.openSettings()">
        <span class="icon"><Icon name="gear" :size="15" /></span>
        <span v-if="!collapsed" class="title">Settings</span>
      </button>
      <button
        v-if="!auto"
        class="icon-btn grey toggle"
        :aria-label="collapsed ? 'Show the sidebar' : 'Icons only'"
        v-tip="collapsed ? 'Show the sidebar' : 'Icons only'"
        @click="emit('toggle')"
      >
        <Icon name="sidebar" :size="14" />
      </button>
    </div>
  </nav>
</template>

<style scoped>
.sidebar {
  width: 196px; flex: none; display: flex; flex-direction: column; background: var(--sidebar);
  border-right: 0.5px solid var(--line-strong); min-height: 0;
}
.sidebar.collapsed { width: 48px; }
.search {
  display: flex; align-items: center; gap: 6px; margin: 10px 10px 6px; padding: 4px 8px; height: 26px; box-sizing: border-box;
  border: 0.5px solid var(--line-strong); border-radius: 6px; background: var(--field); color: var(--muted); font-size: 12px;
  text-align: left; flex: none;
}
.collapsed .search { margin: 10px 8px 6px; justify-content: center; padding: 0; }
.search:hover { border-color: var(--accent); }
.key { font-size: 11px; color: var(--faint); }
.list { flex: 1; padding: 0 8px 8px; }
.collapsed .list { padding: 0 6px 8px; }
.group { display: flex; flex-direction: column; gap: 1px; }
.heading { font-size: 11px; font-weight: 600; color: var(--muted); padding: 10px 8px 3px; }
.sep { height: 0.5px; background: var(--line-strong); margin: 7px 6px; }
.item {
  display: flex; align-items: center; gap: 8px; width: 100%; height: 26px; padding: 0 8px; border: none; border-radius: 6px;
  background: none; color: var(--fg); font-size: 13px; text-align: left; box-sizing: border-box;
}
.collapsed .item { justify-content: center; padding: 0; }
.item:hover { background: var(--row-hover); }
.item.active { background: var(--accent); color: #fff; }
.item.active .icon, .item.active .info { color: #fff; }
.icon { position: relative; display: inline-flex; color: var(--accent); flex: none; }
.title { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.info { font-size: 11px; color: var(--muted); white-space: nowrap; }
.count {
  min-width: 16px; height: 16px; padding: 0 5px; box-sizing: border-box; border-radius: 8px; color: #fff; font-size: 10px;
  line-height: 16px; text-align: center; font-weight: 600;
}
.item.active .count { box-shadow: 0 0 0 1px #fff; }
.dot { width: 8px; height: 8px; border-radius: 4px; flex: none; }
.dot.running { background: var(--orange); }
.mini { position: absolute; top: -3px; right: -4px; width: 7px; height: 7px; min-width: 0; padding: 0; font-size: 0; border-radius: 4px; background: var(--accent); }
.mini.warning, .mini.running { background: var(--orange); }
@media (prefers-reduced-motion: no-preference) {
  .dot.running, .mini.running { animation: side-pulse 1s ease-in-out infinite; }
}
@keyframes side-pulse { 50% { transform: scale(1.4); opacity: 0.55; } }
.foot { display: flex; align-items: center; gap: 4px; padding: 6px 8px 8px; border-top: 0.5px solid var(--line-strong); flex: none; }
.collapsed .foot { flex-direction: column; padding: 6px 6px 8px; }
.foot .item { flex: 1; }
.toggle { flex: none; }
</style>
