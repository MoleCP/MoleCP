<script setup lang="ts">
// Main window: toolbar tabs like Settings – Connect ⌘1, Data ⌘2, Monitor ⌘3 (only while Monitor is on – ADR 0058),
// Activity next (only while MCP is enabled – ADR 0040;
// live without log files, its icon shows running calls and new ones). Connections and the MCP configuration are
// Settings tabs (ADR 0045). The gear (⌘,) opens Settings from every tab.
import { computed, defineAsyncComponent, onBeforeUnmount, onMounted, watch } from "vue";
import { api, type DataSection, type MainTab } from "../lib/api";
import { dataApi, onDataEvent } from "../lib/api-data";
import { consumeMainQuery } from "../lib/route";
import { useDataShared } from "../stores/dataShared";
import { primaryMod, shortcut } from "../lib/platform";
import { useMcpActivity } from "../stores/mcpActivity";
import { useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import ConnectTab from "./ConnectTab.vue";
// Data and Activity tabs carry CodeMirror – loaded on first use, not with the main window.
const DataTab = defineAsyncComponent(() => import("./data/DataTab.vue"));
const ActivityTab = defineAsyncComponent(() => import("./mcp/ActivityTab.vue"));
const MonitorTab = defineAsyncComponent(() => import("./MonitorTab.vue"));
import Toasts from "../components/Toasts.vue";
import Icon, { type IconName } from "../components/ui/Icon.vue";

const props = defineProps<{ tab: MainTab | null; section?: DataSection | null }>();
/** Data tab section from #/?tab=data&section=… ("Show…" / "Edit…" in Settings → MCP) */
function applySection() {
  if (props.tab === "data" && props.section) st.setUi("dataSection", props.section);
}
const o = useOverview();
const st = useSettings();
o.start();
st.start();

const mcpEnabled = computed(() => st.settings?.mcpEnabled ?? o.data?.mcpEnabled ?? false);
const monitorOn = computed(() => st.settings?.monitorEnabled ?? false);
const tabs = computed(() => {
  const list: { id: MainTab; title: string; icon: IconName; key: string }[] = [
    { id: "connect", title: "Connect", icon: "boltHorizontal", key: "1" },
    { id: "data", title: "Data", icon: "stack3d", key: "2" },
  ];
  if (monitorOn.value) list.push({ id: "monitor", title: "Monitor", icon: "heartbeat", key: String(list.length + 1) });
  if (activityOn.value) list.push({ id: "activity", title: "Activity", icon: "pulse", key: String(list.length + 1) });
  return list;
});
/** Live activity needs MCP access only – log files are optional (ADR 0040 addendum 2026-11-30). */
const activityOn = mcpEnabled;

const current = computed<MainTab>(() => {
  const t = st.ui("mainTab");
  if (t === "data") return "data";
  if (t === "monitor" && monitorOn.value) return "monitor";
  if (t === "activity" && activityOn.value) return "activity";
  return "connect"; // also the former tabs "servers" / "mcp" of builds before 2026-11-30
});

// The activity badge follows the live event while the tab exists (the store is shared with the tab's view).
const act = useMcpActivity();
let following = false;
watch(
  activityOn,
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
// looking at the tab marks its calls as seen – also the ones arriving while it is open
watch(
  () => [current.value, act.live.length] as const,
  ([tab]) => {
    if (tab === "activity") act.markSeen();
  },
);
const badge = computed(() => {
  if (act.running.length) return { kind: "running", text: "", tip: `${act.running.length} running` };
  const n = act.unseen.length;
  if (!n) return null;
  const problems = act.unseenProblems;
  return {
    kind: problems ? "problem" : "new",
    text: n > 99 ? "99+" : String(n),
    tip: `${n} new call(s)${problems ? `, ${problems} not OK` : ""}`,
  };
});
function tabTip(t: { id: MainTab; title: string; key: string }): string {
  const base = `${t.title} (${shortcut(t.key)})`;
  return t.id === "activity" && badge.value ? `${base} – ${badge.value.tip}` : base;
}
function select(tab: MainTab) {
  st.setUi("mainTab", tab);
}
// MCP activity → "Open in Query" (also from the activity window): the Data tab shows the new temporary tab – its
// browser takes the request once it runs (the tab may not be loaded yet)
const dataShared = useDataShared();
function showData() {
  if (!st.settings) return;
  st.setUi("dataSection", "databases");
  select("data");
}
const stopOpenQuery = onDataEvent("data-open-query", (payload) => {
  dataShared.openRequest = payload;
  showData();
});
onBeforeUnmount(stopOpenQuery);
// MCP activity → "Open in Data" (Redis key group – Redis has no Query pane, ADR 0054 addendum 2026-12-02)
const stopOpenTable = onDataEvent("data-open-table", (payload) => {
  dataShared.openTableRequest = payload;
  showData();
});
onBeforeUnmount(stopOpenTable);
// Closing destroys the main window: a request made while it did not exist waits in the backend for this start
onMounted(() => {
  void dataApi
    .mainPending()
    .then((p) => {
      if (p.openQuery) dataShared.openRequest = p.openQuery;
      if (p.openTable) dataShared.openTableRequest = p.openTable;
      if (p.openQuery || p.openTable) showData();
    })
    .catch(() => undefined);
});
// Opened with #/?tab=… (panel buttons, "Show…" in Settings)
// The route's tab applies once, when the settings are loaded, and then leaves the URL (consumeMainQuery) – a page
// reload must not reset the user's choice to the tab of an earlier request.
let routeTabApplied = false;
watch(
  () => st.settings !== null,
  (loaded) => {
    if (!loaded || routeTabApplied) return;
    routeTabApplied = true;
    if (props.tab) select(props.tab);
    applySection();
    consumeMainQuery();
  },
  { immediate: true },
);
watch(() => [props.tab, props.section] as const, ([t]) => {
  if (!t || !st.settings) return;
  select(t);
  applySection();
  consumeMainQuery();
});

function key(e: KeyboardEvent) {
  if (!primaryMod(e) || e.altKey || e.shiftKey) return;
  if (e.key === ",") {
    e.preventDefault();
    void api.openSettings();
    return;
  }
  const t = tabs.value.find((x) => x.key === e.key);
  if (t) {
    e.preventDefault();
    select(t.id);
  }
}
onMounted(() => window.addEventListener("keydown", key));
onBeforeUnmount(() => window.removeEventListener("keydown", key));
</script>

<template>
  <div class="main">
    <header class="tabbar">
      <button
        v-for="t in tabs"
        :key="t.id"
        class="tabbtn"
        :class="{ active: current === t.id }"
        v-tip="tabTip(t)"
        @click="select(t.id)"
      >
        <span class="tabicon">
          <Icon :name="t.icon" :size="18" />
          <span v-if="t.id === 'activity' && badge" class="badge" :class="badge.kind">{{ badge.text }}</span>
        </span>
        <span>{{ t.title }}</span>
      </button>
      <button class="icon-btn grey settings-btn" v-tip="`Settings (${shortcut(',')})`" @click="api.openSettings()"><Icon name="gear" :size="16" /></button>
    </header>
    <div class="divider" />
    <main class="content">
      <ConnectTab v-if="current === 'connect'" @open-servers="api.openSettings('connections', 'servers')" />
      <DataTab v-else-if="current === 'data'" />
      <MonitorTab v-else-if="current === 'monitor'" />
      <ActivityTab v-else-if="current === 'activity'" />
    </main>
    <Toasts />
  </div>
</template>

<style scoped>
.main { display: flex; flex-direction: column; height: 100vh; }
.tabbar { display: flex; justify-content: center; gap: 2px; padding: 6px 8px 5px; flex: none; position: relative; }
.settings-btn { position: absolute; right: 10px; top: 50%; transform: translateY(-50%); }
.tabbtn {
  display: flex; flex-direction: column; align-items: center; gap: 1px; width: 70px; padding: 4px 0 3px; border: none;
  background: none; border-radius: 6px; color: var(--muted); font-size: 11px;
}
.tabbtn:hover { background: var(--row-hover); }
.tabbtn.active { color: var(--accent); background: var(--row-hover); }
.content { flex: 1; min-height: 0; display: flex; flex-direction: column; }
.tabicon { position: relative; display: inline-flex; }
/* Activity: a pulsing dot while a call runs, a count of new calls (red when one was not OK) */
.badge {
  position: absolute; top: -4px; left: 12px; min-width: 14px; height: 14px; padding: 0 3px; box-sizing: border-box;
  border-radius: 7px; background: var(--accent); color: #fff; font-size: 9px; line-height: 14px; text-align: center;
  font-weight: 600; pointer-events: none;
}
.badge.problem { background: var(--red, #d93025); }
.badge.running { min-width: 8px; width: 8px; height: 8px; top: -2px; left: 14px; padding: 0; background: var(--orange, #e8890c); }
@media (prefers-reduced-motion: no-preference) {
  .badge.running { animation: tab-pulse 1s ease-in-out infinite; }
}
@keyframes tab-pulse { 50% { transform: scale(1.5); opacity: 0.55; } }
.content > * { flex: 1; min-height: 0; }
</style>
