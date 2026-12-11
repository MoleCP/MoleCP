<script setup lang="ts">
// Main window (ADR 0061): a sidebar with three groups – Work (Connect ⌘1, Data ⌘2, Monitor ⌘3 while Monitor is on),
// AI Assistants (Activity ⌘4, Glossary, Data Catalog, Sources, Access – all but Access only while MCP access is on),
// Setup (Connections ⌘5, SSH Export, Requirements) – and the page. ⌘K opens the command palette, ⌘, the Settings
// window (app behavior only). The page is `ui.mainTab` (key name from the tab bar of ADR 0045). Shortcuts are fixed per
// page, so they never move when a page hides. ⌘ is Ctrl on Linux and Windows (`primaryMod`).
import { computed, defineAsyncComponent, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, type MainPage, type SourcesSection } from "../lib/api";
import { dataApi, onDataEvent } from "../lib/api-data";
import { destroyCurrentWindow, guardWindowClose } from "../lib/backend";
import { consumeMainQuery, mainPageOf, type HostKeyPinTarget } from "../lib/route";
import { primaryMod } from "../lib/platform";
import { useConnections } from "../stores/connections";
import { useDataShared } from "../stores/dataShared";
import { goTo, showConnection } from "../stores/navigation";
import { useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import CommandPalette from "../components/nav/CommandPalette.vue";
import Sidebar from "../components/nav/Sidebar.vue";
import Toasts from "../components/Toasts.vue";
import Icon from "../components/ui/Icon.vue";
import Modal from "../components/ui/Modal.vue";
import PageHeader from "../components/ui/PageHeader.vue";
import ConnectTab from "./ConnectTab.vue";
// Pages with CodeMirror or big views load on first use, not with the window.
const DataTab = defineAsyncComponent(() => import("./data/DataTab.vue"));
const ActivityTab = defineAsyncComponent(() => import("./mcp/ActivityTab.vue"));
const MonitorTab = defineAsyncComponent(() => import("./MonitorTab.vue"));
const AiContentPage = defineAsyncComponent(() => import("./mcp/AiContentPage.vue"));
const SourcesPage = defineAsyncComponent(() => import("./mcp/SourcesPage.vue"));
const McpPane = defineAsyncComponent(() => import("../components/settings/McpPane.vue"));
const ConnectionsEditor = defineAsyncComponent(() => import("./ConnectionsEditor.vue"));
const ExportSection = defineAsyncComponent(() => import("./ExportSection.vue"));
const RequirementsPane = defineAsyncComponent(() => import("../components/settings/RequirementsPane.vue"));

const props = defineProps<{ tab: MainPage | null; section?: SourcesSection | null; pin?: HostKeyPinTarget | null }>();
const o = useOverview();
const st = useSettings();
const cs = useConnections();
o.start();
st.start();

const mcpOn = computed(() => st.settings?.mcpEnabled ?? o.data?.mcpEnabled ?? false);
const monitorOn = computed(() => st.settings?.monitorEnabled ?? false);
const AI_PAGES: MainPage[] = ["activity", "glossary", "catalog", "sources"];
/** Fixed shortcut per page (⌘1 … ⌘5). */
const KEYS: Partial<Record<string, MainPage>> = { "1": "connect", "2": "data", "3": "monitor", "4": "activity", "5": "connections" };

function available(page: MainPage): boolean {
  if (page === "monitor") return monitorOn.value;
  if (AI_PAGES.includes(page)) return mcpOn.value;
  return true;
}
const current = computed<MainPage>(() => {
  // also the former tabs "servers" / "mcp" of builds before 2026-11-30 (mainPageOf maps them)
  const page = mainPageOf(st.ui("mainTab"));
  return page && available(page) ? page : "connect";
});
function select(page: MainPage) {
  if (available(page)) goTo(page);
}
/** The Data page stays mounted once opened: its query tabs, scroll positions and server survive other pages. */
const dataVisited = ref(false);
watch(current, (p) => p === "data" && (dataVisited.value = true), { immediate: true });

// Sidebar: icons only by the toggle, or automatically while the window is narrow (the Data page needs the room).
const width = ref(window.innerWidth);
const onResize = () => (width.value = window.innerWidth);
const narrow = computed(() => width.value < 900);
const collapsed = computed(() => narrow.value || st.ui("sidebarCollapsed") === true);
function toggleSidebar() {
  st.setUi("sidebarCollapsed", !st.ui("sidebarCollapsed"));
}

const palette = ref(false);

// MCP activity → "Open in Query" / "Open in Data" (also from the activity window): the Data page shows the request –
// its browser takes it once it runs (the page may not be loaded yet)
const dataShared = useDataShared();
const stopOpenQuery = onDataEvent("data-open-query", (payload) => {
  dataShared.openRequest = payload;
  select("data");
});
const stopOpenTable = onDataEvent("data-open-table", (payload) => {
  dataShared.openTableRequest = payload;
  select("data");
});
onBeforeUnmount(() => {
  stopOpenQuery();
  stopOpenTable();
});
// Closing destroys the main window: a request made while it did not exist waits in the backend for this start
onMounted(() => {
  void dataApi
    .mainPending()
    .then((p) => {
      if (p.openQuery) dataShared.openRequest = p.openQuery;
      if (p.openTable) dataShared.openTableRequest = p.openTable;
      if (p.openQuery || p.openTable) select("data");
    })
    .catch(() => undefined);
});

// Opened with #/?tab=… (panel buttons, links from other windows, a host key pin – ADR 0050). The route's page applies
// once the settings are loaded, then leaves the URL (consumeMainQuery) – a reload must not reset the user's choice.
function applyRoute() {
  if (props.pin) {
    cs.markHostKey(props.pin.connection, props.pin.field);
    showConnection(props.pin.connection);
  } else if (props.tab) {
    goTo(props.tab, props.section ?? undefined);
  }
  consumeMainQuery();
}
let routeApplied = false;
watch(
  () => st.settings !== null,
  (loaded) => {
    if (!loaded || routeApplied) return;
    routeApplied = true;
    applyRoute();
  },
  { immediate: true },
);
watch(
  () => [props.tab, props.section, props.pin?.nonce] as const,
  ([t]) => {
    if ((t || props.pin) && st.settings) applyRoute();
  },
);

function key(e: KeyboardEvent) {
  if (!primaryMod(e) || e.altKey || e.shiftKey || e.defaultPrevented) return;
  if (e.key === ",") {
    e.preventDefault();
    void api.openSettings();
    return;
  }
  if (e.key.toLowerCase() === "k") {
    e.preventDefault();
    palette.value = !palette.value;
    return;
  }
  const page = KEYS[e.key];
  if (page && available(page)) {
    e.preventDefault();
    select(page);
  }
}
onMounted(() => {
  window.addEventListener("keydown", key);
  window.addEventListener("resize", onResize);
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", key);
  window.removeEventListener("resize", onResize);
});

// Unsaved connections: the window asks before it closes (red button, ⌘W) – switching pages keeps the draft
const confirmClose = ref(false);
let unguard: (() => void) | null = null;
onMounted(async () => {
  unguard = await guardWindowClose(
    () => cs.dirty,
    () => {
      select("connections");
      confirmClose.value = true;
    },
  );
});
onBeforeUnmount(() => unguard?.());
async function saveAndClose() {
  confirmClose.value = false;
  await cs.save();
  if (!cs.dirty) void destroyCurrentWindow();
}
</script>

<template>
  <div class="main">
    <Sidebar :current="current" :collapsed="collapsed" :auto="narrow" @select="select" @palette="palette = true" @toggle="toggleSidebar" />
    <main class="content">
      <ConnectTab v-if="current === 'connect'" @open-servers="select('connections')" />
      <DataTab v-if="dataVisited" v-show="current === 'data'" />
      <MonitorTab v-if="current === 'monitor'" />
      <ActivityTab v-else-if="current === 'activity'" />
      <AiContentPage v-else-if="current === 'glossary' || current === 'catalog'" :section="current" />
      <SourcesPage v-else-if="current === 'sources'" />
      <div v-else-if="current === 'access'" class="page-col">
        <PageHeader title="Access" description="What AI assistants (Claude, Codex, Copilot, …) may do through MoleCP, and where they are set up." />
        <div class="page scroll"><McpPane /></div>
      </div>
      <div v-else-if="current === 'connections'" class="page-col">
        <PageHeader title="Connections" description="Your team's connections and your own – each with the modules you use (terminal, files, databases, MCP …)." />
        <ConnectionsEditor />
      </div>
      <div v-else-if="current === 'export'" class="page-col">
        <PageHeader
          title="SSH Export"
          description="Optional: writes the connections ticked here to your own ssh config, so “ssh <name>” works in your terminal, IDE or database tool. The app itself does not need it."
        />
        <ExportSection />
      </div>
      <div v-else-if="current === 'requirements'" class="page-col">
        <PageHeader title="Requirements" description="Tools from outside the app your connections need – each with the command to install it." />
        <div class="page scroll"><RequirementsPane /></div>
      </div>
    </main>
    <CommandPalette v-if="palette" @close="palette = false" @go="select" />
    <Toasts />

    <Modal v-if="confirmClose" title="Save your changes to the connections?" :width="400">
      <p class="muted" style="margin: 0; line-height: 1.45">Closing the window drops the changes you have not saved.</p>
      <template #footer>
        <button class="btn" @click="confirmClose = false">Cancel</button>
        <button class="btn" @click="(confirmClose = false), destroyCurrentWindow()"><Icon name="trash" />Discard</button>
        <button class="btn primary" :disabled="cs.problemList.length > 0 || cs.busy" @click="saveAndClose"><Icon name="check" />Save</button>
      </template>
    </Modal>
  </div>
</template>

<style scoped>
.main { display: flex; height: 100vh; background: var(--bg); }
.content { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
.content > * { flex: 1; min-height: 0; }
.page-col { display: flex; flex-direction: column; min-height: 0; }
.page-col > :last-child { flex: 1; min-height: 0; }
.page { padding: 20px 24px; display: flex; flex-direction: column; gap: 14px; }
</style>
