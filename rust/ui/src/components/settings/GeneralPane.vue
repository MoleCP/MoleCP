<script setup lang="ts">
import { computed, ref } from "vue";
import { api, type Appearance, type PanelSettings } from "../../lib/api";
import { reloadAppUpdate, useAppUpdate } from "../../lib/appUpdate";
// The original artwork (with name) – the app icon is a simplified, bigger variant (icons/app-icon.svg).
import logoUrl from "../../assets/logo.svg";
import { appInfo, isMac, isWindows } from "../../lib/platform";
import { applyAppearance } from "../../lib/theme";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import Segmented from "../ui/Segmented.vue";
import HotkeyField from "./HotkeyField.vue";
import ResetDialog from "./ResetDialog.vue";
import SettingsRow from "./SettingsRow.vue";
import TerminalCommand from "./TerminalCommand.vue";

const st = useSettings();
const s = computed(() => st.settings);
const status = computed(() => st.status);
const diagnostics = ref<string | null>(null);
const terminalItems = computed<MenuItem[]>(() => [
  ...(status.value?.terminalApps ?? []).map((t) => ({
    label: t.name,
    checked: t.path === s.value?.terminalApp,
    action: () => void st.patch({ terminalApp: t.path }),
  })),
  { divider: true },
  { label: "Choose App…", action: () => void st.choosePath("terminalApp") },
]);
const APPEARANCES: { value: Appearance; label: string }[] = [
  { value: "system", label: "System" },
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
];
function setAppearance(value: Appearance) {
  applyAppearance(value); // this window at once – the others follow the app's "appearance" event
  void st.patch({ appearance: value });
}
const PANEL_DEFAULTS: PanelSettings = { recent: 3, copyButton: true, lockKey: true, aiRunning: true, networkBanner: true, statusIcon: true, hotkey: "" };
const panel = computed<PanelSettings>(() => ({ ...PANEL_DEFAULTS, ...s.value?.panel }));
/** The whole object goes to Rust – a patch replaces `panel` as a unit. */
function setPanel(change: Partial<PanelSettings>) {
  void st.patch({ panel: { ...panel.value, ...change } });
}
const update = useAppUpdate();
const updateError = ref<string | null>(null);
/** "MoleCP is up to date (checked …)" / "Checking…" / the last error – grey, the action is the button next to it */
const updateStatus = computed(() => {
  const u = update.value;
  if (!u) return "";
  if (u.checking) return "Checking…";
  if (u.error) return u.error;
  if (u.available) return u.checkedAt ? `Checked ${u.checkedAt}` : "";
  return u.checkedAt ? `MoleCP ${u.current} is up to date (checked ${u.checkedAt})` : "Not checked yet";
});
async function toggleMonitor() {
  const on = !s.value?.monitorEnabled;
  await st.patch({ monitorEnabled: on });
  if (on) void api.openMainWindow("monitor");
}
async function toggleUpdateCheck() {
  await st.patch({ updateCheck: !s.value?.updateCheck });
  reloadAppUpdate();
}
async function openUpdate(target: "download" | "release") {
  updateError.value = null;
  try {
    await api.openUpdate(target);
  } catch (e) {
    updateError.value = String(e);
  }
}
async function openWhatsNew() {
  updateError.value = null;
  try {
    await api.openUpdateWindow();
  } catch (e) {
    updateError.value = String(e);
  }
}
/** Switching the query history off removes what is stored – asked once, right there (ADR 0079) */
const historyOff = ref(false);
const HISTORY_DAYS = [1, 7, 30, 90, 365];
const historyDays = computed(() => {
  const days = s.value?.queryHistoryDays ?? 30;
  return HISTORY_DAYS.includes(days) ? HISTORY_DAYS : [...HISTORY_DAYS, days].sort((a, b) => a - b);
});
function toggleHistory(event: Event) {
  if (!s.value?.queryHistory) return void st.patch({ queryHistory: true });
  (event.target as HTMLInputElement).checked = true;
  historyOff.value = true;
}
function switchHistoryOff() {
  historyOff.value = false;
  void st.patch({ queryHistory: false });
}
const projectError = ref<string | null>(null);
/** Reset dialog (ADR 0039): null = closed */
const reset = ref<"cache" | "all" | null>(null);
async function openProjectPage() {
  projectError.value = null;
  try {
    await api.openProjectPage();
  } catch (e) {
    projectError.value = String(e);
  }
}
async function copyDiagnostics() {
  diagnostics.value = "Collecting…";
  try {
    diagnostics.value = await api.copyDiagnostics();
  } catch (e) {
    diagnostics.value = String(e);
  }
}
</script>

<template>
  <template v-if="s">
    <SettingsRow label="Start">
      <div class="row">
        <label class="check"><input type="checkbox" :checked="s.launchAtLogin" @change="st.patch({ launchAtLogin: !s.launchAtLogin })" /> Open at login</label>
        <label
          class="check"
          :class="{ disabled: !s.menuBarEnabled }"
          v-tip="'With the tray icon the app starts in the menu bar only – tick to open the window at launch, too'"
        >
          <input type="checkbox" :checked="s.showWindowAtLaunch" :disabled="!s.menuBarEnabled" @change="st.patch({ showWindowAtLaunch: !s.showWindowAtLaunch })" />
          Show window at launch
        </label>
      </div>
      <div v-if="status?.loginItemStatus" class="row">
        <span class="orange row"><Icon name="warning" />{{ status.loginItemStatus }}</span>
        <button v-if="isMac()" class="link" @click="api.openLoginItems()">Open Login Items…</button>
      </div>
    </SettingsRow>
    <SettingsRow label="Appearance">
      <div class="row">
        <Segmented :model-value="s.appearance ?? 'system'" :options="APPEARANCES" @update:model-value="setAppearance" />
        <span class="muted">System follows the {{ isMac() ? "macOS" : "desktop" }} setting</span>
      </div>
    </SettingsRow>
    <SettingsRow :label="isMac() ? 'Menu bar' : 'Tray'">
      <label class="check">
        <input type="checkbox" :checked="s.menuBarEnabled" @change="st.patch({ menuBarEnabled: !s.menuBarEnabled })" />
        Show icon in the {{ isMac() ? "menu bar" : "tray" }} – the app keeps running when the window is closed
      </label>
    </SettingsRow>
    <SettingsRow label="Menu bar panel">
      <div class="row">
        <span>Recent connections</span>
        <select :value="panel.recent" aria-label="Recent connections" @change="setPanel({ recent: Number(($event.target as HTMLSelectElement).value) })">
          <option v-for="n in [0, 1, 2, 3, 4, 5]" :key="n" :value="n">{{ n === 0 ? "Off" : n }}</option>
        </select>
        <span class="muted">rows above the favorites – the last tunnels and mounts that are not up</span>
      </div>
      <label class="check" v-tip="'A copy button appears when the mouse is over a connected row'">
        <input type="checkbox" :checked="panel.copyButton" @change="setPanel({ copyButton: !panel.copyButton })" />
        Copy button for 127.0.0.1:port
      </label>
      <label class="check" v-tip="'The timeout lock of the saved values (Lock / Unlock…) and whether a security key is plugged in'">
        <input type="checkbox" :checked="panel.lockKey" @change="setPanel({ lockKey: !panel.lockKey })" />
        Lock and security key status
      </label>
      <label class="check">
        <input type="checkbox" :checked="panel.aiRunning" @change="setPanel({ aiRunning: !panel.aiRunning })" />
        Running AI assistant calls with Stop
      </label>
      <label class="check">
        <input type="checkbox" :checked="panel.networkBanner" @change="setPanel({ networkBanner: !panel.networkBanner })" />
        Progress while connections come back after a network change
      </label>
      <label class="check" v-tip="'The icon shows the number of failing Monitor checks, and a lock while a dropped tunnel waits for the unlock – a click on it then unlocks and reconnects'">
        <input type="checkbox" :checked="panel.statusIcon" @change="setPanel({ statusIcon: !panel.statusIcon })" />
        Monitor outages and a waiting unlock in the {{ isMac() ? "menu bar" : "tray" }} icon
      </label>
      <div class="row">
        <span>Shortcut</span>
        <HotkeyField />
      </div>
      <span class="muted">Opens and closes the panel from any app{{ !isMac() && !isWindows() ? " (X11 only – most Wayland desktops do not pass global shortcuts to apps)" : "" }}.</span>
    </SettingsRow>
    <SettingsRow label="Terminal app">
      <div class="row">
        <Icon name="terminal" />
        <span>{{ status?.terminalAppName ?? "–" }}</span>
        <MenuButton :items="terminalItems" button-class="btn" align="left">Change</MenuButton>
        <span class="muted">used by the terminal button in Connect</span>
      </div>
    </SettingsRow>
    <SettingsRow label="Connections">
      <div class="row">
        <span class="muted ellipsis selectable path">{{ status?.serversPath ?? "–" }}</span>
        <button class="link" @click="api.openMainWindow('connections')">Edit, import and export…</button>
      </div>
    </SettingsRow>
    <SettingsRow label="Version">
      <span class="muted selectable">{{ appInfo.version }}{{ appInfo.buildTime ? ` (${appInfo.buildTime})` : "" }}</span>
      <button class="link icon-link" v-tip="'Source code, releases and issues – opens github.com/MoleCP/MoleCP in your browser'" @click="openProjectPage">
        <Icon name="openExternal" />GitHub
      </button>
      <span v-if="projectError" class="red">{{ projectError }}</span>
      <img class="logo" :src="logoUrl" alt="MoleCP logo" draggable="false" />
    </SettingsRow>
    <SettingsRow v-if="update?.offInBuild" label="Updates">
      <span class="muted">This build does not check for new versions. You get updates from whoever gave you MoleCP.</span>
    </SettingsRow>
    <SettingsRow v-else label="Updates">
      <label class="check" v-tip="'Asks github.com for published releases at launch and once a day – nothing is downloaded or installed by itself. Beta builds and pre-releases are not offered.'">
        <input type="checkbox" :checked="s.updateCheck" @change="toggleUpdateCheck" />
        Check for new versions
      </label>
      <label class="check sub" :class="{ disabled: !s.updateCheck }" v-tip="'Once per version, shortly after MoleCP starts: a small window with the changes and Download Update. It does not take the keyboard – you can keep typing.'">
        <input type="checkbox" :checked="s.updatePopup" :disabled="!s.updateCheck" @change="st.patch({ updatePopup: !s.updatePopup })" />
        Show new versions in a popup at app start
      </label>
      <template v-if="update?.available">
        <div class="row">
          <Icon name="download" />
          <strong>Version {{ update.available.version }} is available</strong>
          <button v-if="update.available.fileName" class="link icon-link" v-tip="update.available.fileName" @click="openUpdate('download')">
            <Icon name="download" />Download for {{ update.available.platform }}
          </button>
          <button class="link icon-link" v-tip="'The changes of every newer version'" @click="openWhatsNew">
            <Icon name="info" />What's new
          </button>
          <button class="link icon-link" v-tip="'The release page on GitHub – changes and every file'" @click="openUpdate('release')">
            <Icon name="openExternal" />Release Notes
          </button>
        </div>
        <span v-if="update.available.installHint" class="muted">{{ update.available.installHint }}</span>
        <TerminalCommand v-if="update.available.quarantineCommand" :command="update.available.quarantineCommand" @error="updateError = $event" />
        <span v-else class="muted">This release has no file for this computer – the release page lists every file.</span>
      </template>
      <div class="row">
        <span class="muted" :class="{ orange: !!update?.error && !update?.checking }">{{ updateStatus }}</span>
        <button class="link" :disabled="update?.checking" @click="api.updateCheckNow()">Check Now</button>
        <span v-if="updateError" class="red">{{ updateError }}</span>
      </div>
    </SettingsRow>
    <SettingsRow label="Monitor">
      <label class="check" v-tip="'Adds the Monitor page: checks of status and HTML pages on a schedule, directly or through a tunnel, with notifications'">
        <input type="checkbox" :checked="s.monitorEnabled" @change="toggleMonitor" />
        Watch web pages (Monitor page)
      </label>
      <span class="muted">Off: no tab, no requests. Checks through a tunnel run only while it is connected – Monitor never opens one.</span>
    </SettingsRow>
    <SettingsRow label="Query history">
      <div class="row">
        <label class="check"><input type="checkbox" :checked="s.queryHistory" @change="toggleHistory" /> Remember queries you run in Data for</label>
        <select :value="s.queryHistoryDays" :disabled="!s.queryHistory" aria-label="Days the query history is kept" @change="st.patch({ queryHistoryDays: Number(($event.target as HTMLSelectElement).value) })">
          <option v-for="d in historyDays" :key="d" :value="d">{{ d === 1 ? "1 day" : `${d} days` }}</option>
        </select>
      </div>
      <div v-if="historyOff && s.queryHistory" class="row">
        <span class="orange row"><Icon name="warning" />Removes every remembered query.</span>
        <button class="btn" @click="switchHistoryOff">Switch Off and Remove</button>
        <button class="btn" @click="historyOff = false">Cancel</button>
      </div>
      <span class="muted">Only on this computer – never in exports, diagnostics or answers for AI assistants. Queries can contain personal data; results are not kept.</span>
    </SettingsRow>
    <SettingsRow label="Support">
      <div class="row">
        <button class="btn" :disabled="diagnostics === 'Collecting…'" @click="copyDiagnostics">Copy Diagnostics</button>
        <span v-if="diagnostics" class="muted">{{ diagnostics }}</span>
      </div>
      <span class="muted">Versions, setup, connection states and recent logs for a support request – contains host and user
        names, never passwords, passphrases or PINs.</span>
    </SettingsRow>
    <SettingsRow label="Setup">
      <div class="row">
        <button class="btn" v-tip="'Opens the setup wizard – it shows your current settings, nothing is reset'" @click="api.openSetup()"><Icon name="sparkles" />Run Setup Again…</button>
      </div>
      <span class="muted">Walks through login, connections, security, app and AI assistants step by step.</span>
    </SettingsRow>
    <SettingsRow label="Reset">
      <div class="row">
        <button class="btn" v-tip="'Data catalogs, file catalogs and AI summaries, logs, leftovers – rebuilt by themselves'" @click="reset = 'cache'">Clear Cache…</button>
        <button class="btn danger" v-tip="'Removes all MoleCP data, settings and saved secrets on this computer, then quits'" @click="reset = 'all'">Clear Cache & Config…</button>
      </div>
      <span class="muted">Clear Cache keeps your connections and settings. Clear Cache &amp; Config removes everything MoleCP wrote –
        afterwards the app can be uninstalled without leftovers. Both show the list first.</span>
    </SettingsRow>
    <ResetDialog v-if="reset" :level="reset" @close="reset = null" />
  </template>
</template>

<style scoped>
.path { max-width: 380px; }
.sub { padding-left: 20px; }
.icon-link { display: inline-flex; align-items: center; gap: 4px; }
.logo {
  width: 88px; height: 88px; border-radius: 20px; position: relative; z-index: 1;
  transform-origin: left top; transition: transform 0.2s ease, box-shadow 0.2s ease;
}
.logo:hover { transform: scale(2.6); box-shadow: 0 8px 28px rgba(0, 0, 0, 0.45); }
</style>
