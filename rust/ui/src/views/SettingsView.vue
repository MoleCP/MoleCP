<script setup lang="ts">
// Settings window (#/settings[/<tab>]): app behavior only since ADR 0061 – General · Logins & Keychain (Linux: Logins &
// Secrets) · Network & Mounts · Tools, always these four. Connections, the MCP configuration and Requirements are pages
// of the main window. The panes of the former tabs (SSH, Keychain, Mounts, Databases) are shown in parts (`part`).
// Settings apply immediately – "Close" only closes the window (no Return shortcut: it would close while typing).
import { computed, watch } from "vue";
import { api, type SettingsTab } from "../lib/api";
import { closeCurrentWindow } from "../lib/backend";
import { settingsTabs } from "../lib/commands";
import { settingsTabOf } from "../lib/route";
import { storeTab } from "../lib/platform";
import { useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import DatabasesPane from "../components/settings/DatabasesPane.vue";
import GeneralPane from "../components/settings/GeneralPane.vue";
import SecretsPane from "../components/settings/SecretsPane.vue";
import SettingsRow from "../components/settings/SettingsRow.vue";
import SftpPane from "../components/settings/SftpPane.vue";
import SshPane from "../components/settings/SshPane.vue";
import Icon from "../components/ui/Icon.vue";

const props = defineProps<{ tab: SettingsTab | null }>();
const st = useSettings();
st.start();
useOverview().start(); // lock countdown in the Logins & Keychain tab

const tabs = computed(() => settingsTabs(storeTab()));
const current = computed<SettingsTab>(() => settingsTabOf(st.ui("settingsTab")) ?? "general");
const hasMounts = computed(() => st.status?.hasMounts ?? false);
const hasClients = computed(() => {
  const s = st.status;
  return !!s && (s.hasMysqlServers || s.hasPostgresServers || s.hasClickhouseServers || s.hasMongodbServers || s.hasRedisServers || s.hasLocalSqlite);
});
function select(t: SettingsTab) {
  st.setUi("settingsTab", t);
}
// The route's tab applies once the settings are loaded, and again when another window asks for a tab.
watch(
  () => [st.settings !== null, props.tab] as const,
  ([loaded, tab]) => {
    if (loaded && tab) select(tab);
  },
  { immediate: true },
);
</script>

<template>
  <div class="settings">
    <header class="tabbar">
      <button v-for="t in tabs" :key="t.id" class="tabbtn" :class="{ active: current === t.id }" @click="select(t.id)">
        <Icon :name="t.icon" :size="18" />
        <span>{{ t.title }}</span>
      </button>
    </header>
    <div class="divider" />
    <div class="page scroll">
      <div v-if="st.error" class="red selectable">{{ st.error }}</div>
      <GeneralPane v-if="current === 'general'" />
      <template v-else-if="current === 'logins'">
        <SshPane part="logins" />
        <SecretsPane />
        <DatabasesPane part="logins" />
      </template>
      <template v-else-if="current === 'network'">
        <SshPane part="network" />
        <SftpPane v-if="hasMounts" part="mounts" />
      </template>
      <template v-else>
        <SftpPane v-if="hasMounts" part="tools" />
        <DatabasesPane v-if="hasClients" part="tools" />
        <SettingsRow label="Requirements">
          <div class="row">
            <span :class="st.status?.requirementsMissing ? 'orange row' : 'muted'">
              <Icon v-if="st.status?.requirementsMissing" name="warning" />
              {{ st.status?.requirementsMissing ? "A tool your connections need is missing." : "Everything your connections need is there." }}
            </span>
            <button class="link" @click="api.openMainWindow('requirements')">Show Requirements…</button>
          </div>
          <span class="muted">Install commands for every tool – in the main window under Setup → Requirements.</span>
        </SettingsRow>
      </template>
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
  display: flex; flex-direction: column; align-items: center; gap: 1px; min-width: 72px; padding: 4px 8px 3px; border: none;
  background: none; border-radius: 6px; color: var(--muted); font-size: 11px;
}
.tabbtn:hover { background: var(--row-hover); }
.tabbtn.active { color: var(--accent); background: var(--row-hover); }
.page { flex: 1; padding: 20px 24px; display: flex; flex-direction: column; gap: 14px; }
footer { padding: 10px 20px; flex: none; }
</style>
