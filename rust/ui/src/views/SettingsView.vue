<script setup lang="ts">
// Settings window (#/settings[/<tab>[/<section>]]): General / SSH / Keychain (Secrets on Linux) / SFTP / Databases /
// Connections / MCP / Requirements. Connections and MCP are configuration and moved here from the main window
// (ADR 0045); they fill the window (list + form, MCP sections) instead of the padded settings page.
// Settings apply immediately – "Close" only closes the window (no Return shortcut: it would close while typing). The
// Connections editor saves explicitly: closing with unsaved changes asks first.
import { computed, defineAsyncComponent, onBeforeUnmount, onMounted, ref, watch } from "vue";
import type { SettingsSection, SettingsTab } from "../lib/api";
import { closeCurrentWindow, destroyCurrentWindow, guardWindowClose } from "../lib/backend";
import type { HostKeyPinTarget } from "../lib/route";
import { showConnection } from "../stores/navigation";
import { storeTab } from "../lib/platform";
import { useConnections } from "../stores/connections";
import { useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import DatabasesPane from "../components/settings/DatabasesPane.vue";
import GeneralPane from "../components/settings/GeneralPane.vue";
import RequirementsPane from "../components/settings/RequirementsPane.vue";
import SecretsPane from "../components/settings/SecretsPane.vue";
import SftpPane from "../components/settings/SftpPane.vue";
import SshPane from "../components/settings/SshPane.vue";
import Icon, { type IconName } from "../components/ui/Icon.vue";
import Modal from "../components/ui/Modal.vue";
import ServersTab from "./ServersTab.vue";
// MCP carries the data views (CodeMirror in the tool forms) – loaded on first use
const McpSettings = defineAsyncComponent(() => import("./mcp/McpSettings.vue"));

const props = defineProps<{ tab: SettingsTab | null; section?: SettingsSection | null; pin?: HostKeyPinTarget | null }>();
const st = useSettings();
st.start();
useOverview().start(); // lock countdown in the Keychain tab
const cs = useConnections();

const TABS: SettingsTab[] = ["general", "ssh", "secrets", "sftp", "databases", "connections", "mcp", "requirements"];
/** Mounts and Databases only once a connection has such a module (user, 2026-12-01) – or while that tab is open. */
const tabs = computed<{ id: SettingsTab; title: string; icon: IconName }[]>(() => [
  { id: "general", title: "General", icon: "gear" },
  { id: "ssh", title: "SSH", icon: "key" },
  { id: "secrets", title: storeTab(), icon: "lock" },
  ...(st.status?.hasMounts || current.value === "sftp" ? [{ id: "sftp" as const, title: "Mounts", icon: "drive" as const }] : []),
  ...(st.status?.hasMysqlServers || st.status?.hasPostgresServers || st.status?.hasClickhouseServers || st.status?.hasMongodbServers || st.status?.hasRedisServers || st.status?.hasLocalSqlite || st.settings?.databaseLogins.length || current.value === "databases"
    ? [{ id: "databases" as const, title: "Databases", icon: "database" as const }]
    : []),
  { id: "connections", title: "Connections", icon: "rack" },
  { id: "mcp", title: "MCP", icon: "sparkles" },
  { id: "requirements", title: "Requirements", icon: st.status?.requirementsMissing ? "warning" : "checklist" },
]);
const current = computed<SettingsTab>(() => {
  const t = st.ui("settingsTab");
  return t && TABS.includes(t) ? t : "general";
});
/** Connections and MCP fill the window; the other tabs are the padded, scrolling settings page. */
const full = computed(() => current.value === "connections" || current.value === "mcp");
function select(t: SettingsTab) {
  st.setUi("settingsTab", t);
}
function applySection(tab: SettingsTab | null, section: SettingsSection | null | undefined) {
  if (!section) return;
  if (tab === "connections" && (section === "servers" || section === "export")) st.setUi("serversSection", section);
  if (tab === "mcp" && (section === "general" || section === "remote" || section === "apis" || section === "files")) st.setUi("mcpSection", section);
}
// The route's tab applies once, when the settings are loaded (later reloads must not reset the user's choice).
let routeTabApplied = false;
watch(
  () => st.settings !== null,
  (loaded) => {
    if (!loaded || routeTabApplied) return;
    routeTabApplied = true;
    if (props.tab) select(props.tab);
    applySection(props.tab, props.section);
  },
  { immediate: true },
);
// A refused host key / known_hosts conflict: the connection with its host key field marked (ADR 0050)
watch(
  () => props.pin,
  (pin) => {
    if (!pin) return;
    cs.markHostKey(pin.connection, pin.field);
    showConnection(pin.connection);
  },
  { immediate: true },
);
watch(() => [props.tab, props.section] as const, ([t, s]) => {
  if (!t || !st.settings) return;
  select(t);
  applySection(t, s);
});

// Unsaved connections: the window asks before it closes (red button, Close, ⌘W)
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
  <div class="settings">
    <header class="tabbar">
      <button v-for="t in tabs" :key="t.id" class="tabbtn" :class="{ active: current === t.id }" @click="select(t.id)">
        <Icon :name="t.icon" :size="18" :class="{ orange: t.icon === 'warning' }" />
        <span>{{ t.title }}</span>
      </button>
    </header>
    <div class="divider" />
    <div v-if="full" class="full">
      <div v-if="st.error" class="red selectable error">{{ st.error }}</div>
      <ServersTab v-if="current === 'connections'" />
      <McpSettings v-else />
    </div>
    <div v-else class="page scroll">
      <div v-if="st.error" class="red selectable">{{ st.error }}</div>
      <GeneralPane v-if="current === 'general'" />
      <SshPane v-else-if="current === 'ssh'" @tab="select" />
      <SecretsPane v-else-if="current === 'secrets'" />
      <SftpPane v-else-if="current === 'sftp'" />
      <DatabasesPane v-else-if="current === 'databases'" />
      <RequirementsPane v-else />
    </div>
    <div class="divider" />
    <footer class="row">
      <span v-if="current === 'connections'" class="muted row">
        <Icon :name="cs.dirty ? 'pencil' : 'checkCircle'" />{{ cs.dirty ? "Unsaved changes – Save writes them." : "Connections are saved with Save." }}
      </span>
      <span v-else class="muted row"><Icon name="checkCircle" />Changes are saved automatically.</span>
      <span class="spacer" />
      <button class="btn" @click="closeCurrentWindow()">Close</button>
    </footer>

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
.settings { display: flex; flex-direction: column; height: 100vh; background: var(--bg); }
.tabbar { display: flex; justify-content: center; gap: 2px; padding: 6px 8px 5px; flex: none; }
.tabbtn {
  display: flex; flex-direction: column; align-items: center; gap: 1px; min-width: 64px; padding: 4px 6px 3px; border: none;
  background: none; border-radius: 6px; color: var(--muted); font-size: 11px;
}
.tabbtn:hover { background: var(--row-hover); }
.tabbtn.active { color: var(--accent); background: var(--row-hover); }
.page { flex: 1; padding: 20px 24px; display: flex; flex-direction: column; gap: 14px; }
.full { flex: 1; min-height: 0; display: flex; flex-direction: column; }
.full > :last-child { flex: 1; min-height: 0; }
.error { padding: 6px 12px; }
footer { padding: 10px 20px; flex: none; }
</style>
