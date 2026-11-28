<script setup lang="ts">
// Settings window (#/settings[/<tab>]): General / SSH / Keychain (Secrets on Linux) / SFTP / Databases / MCP /
// Requirements.
// Settings apply immediately – "Close" only closes the window (no Return shortcut: it would close while typing).
import { computed, watch } from "vue";
import type { SettingsTab } from "../lib/api";
import { closeCurrentWindow } from "../lib/backend";
import { storeTab } from "../lib/platform";
import { useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import DatabasesPane from "../components/settings/DatabasesPane.vue";
import GeneralPane from "../components/settings/GeneralPane.vue";
import McpPane from "../components/settings/McpPane.vue";
import RequirementsPane from "../components/settings/RequirementsPane.vue";
import SecretsPane from "../components/settings/SecretsPane.vue";
import SftpPane from "../components/settings/SftpPane.vue";
import SshPane from "../components/settings/SshPane.vue";
import Icon, { type IconName } from "../components/ui/Icon.vue";

const props = defineProps<{ tab: SettingsTab | null }>();
const st = useSettings();
st.start();
useOverview().start(); // lock countdown in the Keychain tab

const tabs = computed<{ id: SettingsTab; title: string; icon: IconName }[]>(() => [
  { id: "general", title: "General", icon: "gear" },
  { id: "ssh", title: "SSH", icon: "key" },
  { id: "secrets", title: storeTab(), icon: "lock" },
  { id: "sftp", title: "SFTP", icon: "drive" },
  { id: "databases", title: "Databases", icon: "database" },
  { id: "mcp", title: "MCP", icon: "sparkles" },
  { id: "requirements", title: "Requirements", icon: st.status?.requirementsMissing ? "warning" : "checklist" },
]);
const current = computed<SettingsTab>(() => st.ui("settingsTab") ?? "general");
function select(t: SettingsTab) {
  st.setUi("settingsTab", t);
}
// The route's tab applies once, when the settings are loaded (later reloads must not reset the user's choice).
let routeTabApplied = false;
watch(
  () => st.settings !== null,
  (loaded) => {
    if (!loaded || routeTabApplied) return;
    routeTabApplied = true;
    if (props.tab) select(props.tab);
  },
  { immediate: true },
);
watch(() => props.tab, (t) => {
  if (t && st.settings) select(t);
});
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
    <div class="page scroll">
      <div v-if="st.error" class="red selectable">{{ st.error }}</div>
      <GeneralPane v-if="current === 'general'" />
      <SshPane v-else-if="current === 'ssh'" @tab="select" />
      <SecretsPane v-else-if="current === 'secrets'" />
      <SftpPane v-else-if="current === 'sftp'" />
      <DatabasesPane v-else-if="current === 'databases'" />
      <McpPane v-else-if="current === 'mcp'" />
      <RequirementsPane v-else />
    </div>
    <div class="divider" />
    <footer class="row">
      <span class="muted row"><Icon name="checkCircle" />Changes are saved automatically.</span>
      <span class="spacer" />
      <button class="btn" @click="closeCurrentWindow()">Close</button>
    </footer>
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
footer { padding: 10px 20px; flex: none; }
</style>
