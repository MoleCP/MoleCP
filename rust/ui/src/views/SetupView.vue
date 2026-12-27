<script setup lang="ts">
// Setup wizard (plan 2026-12-setup-wizards, mockup .ai/plan/mockups/setup-wizards.html): its own window at the very
// first start and from Settings → General → "Run Setup Again". Every step writes through the usual settings commands
// at once (settings apply immediately) – "Skip" keeps what is there. Nothing of the user's computer is read without a
// click (ADR 0055): keys only via "Show Keys in ~/.ssh", the ssh config only via its import.
import { computed, onMounted, ref } from "vue";
import { api, type Appearance, type McpClientRow, type Requirement, type SecretsStatus } from "../lib/api";
import { closeCurrentWindow } from "../lib/backend";
import { storeName } from "../lib/platform";
import { useConnections } from "../stores/connections";
import { useSettings } from "../stores/settings";
import ImportDialog from "../components/servers/ImportDialog.vue";
import IdentitiesEditor from "../components/settings/IdentitiesEditor.vue";
import UnlockModePane from "../components/settings/UnlockModePane.vue";
import NewConnectionWizard from "../components/servers/NewConnectionWizard.vue";
import SshConfigImport from "../components/servers/SshConfigImport.vue";
import AskModeRadios from "../components/mcp/AskModeRadios.vue";
import ProviderNotice from "../components/mcp/ProviderNotice.vue";
import Icon, { type IconName } from "../components/ui/Icon.vue";
import Segmented from "../components/ui/Segmented.vue";
import Switch from "../components/ui/Switch.vue";
import TriCheckbox from "../components/ui/TriCheckbox.vue";

const st = useSettings();
const cs = useConnections();
st.start();
const s = computed(() => st.settings);

const STEPS: { id: string; title: string; icon: IconName; optional?: boolean }[] = [
  { id: "welcome", title: "Welcome", icon: "sparkles" },
  { id: "requirements", title: "Requirements", icon: "checklist" },
  { id: "identity", title: "SSH identity", icon: "key" },
  { id: "connections", title: "Connections", icon: "server" },
  { id: "security", title: "Security", icon: "shield" },
  { id: "app", title: "App", icon: "window" },
  { id: "ai", title: "AI assistants", icon: "sparkles", optional: true },
  { id: "monitor", title: "Monitor", icon: "heartbeat", optional: true },
  { id: "done", title: "Done", icon: "check" },
];
const step = ref(0);
const current = computed(() => STEPS[step.value]?.id ?? "welcome");
function go(i: number) {
  step.value = Math.max(0, Math.min(STEPS.length - 1, i));
  if (current.value === "requirements" || current.value === "ai") void loadRequirements();
  if (current.value === "security" || current.value === "done") void loadSecrets();
}

// Unlock mode (ADR 0059): shown and changed through the same commands as Settings → Logins & Keychain. Next waits while a
// password mode is picked but not set yet.
const secrets = ref<SecretsStatus | null>(null);
const unlockEditing = ref(false);
async function loadSecrets() {
  secrets.value = await api.secretsStatus().catch(() => null);
}
const MODE_TEXT = {
  keychain: () => `${storeName()} only`,
  keychainOrPassword: () => `${storeName()} or unlock password`,
  password: () => "unlock password only",
} as const;

onMounted(async () => {
  await cs.reset().catch(() => undefined);
});

// Requirements (only what is needed now – tools for modules are checked when a module needs them)
const requirements = ref<Requirement[]>([]);
async function loadRequirements() {
  requirements.value = await api.requirements().catch(() => []);
}
/** Tools only – the AI clients have their own step. */
const tools = computed(() => requirements.value.filter((r) => !clientIds.value.has(r.id)));

// SSH identities: the full editor of Settings → Logins & Keychain (name, key or password, several identities, default)
const identitySummary = computed(() => {
  const list = st.status?.identities ?? [];
  const def = list.find((i) => i.isDefault);
  if (!list.length) return "No identity – ssh uses your login name and its default keys";
  const login = def ? `${def.user || "your login name"} · ${def.auth === "password" ? "password" : def.key || "ssh's default keys"}` : "no default";
  return `${list.length} identit${list.length === 1 ? "y" : "ies"} · default: ${login}`;
});

// Connections
const showImport = ref(false);
const showSshImport = ref(false);
const showWizard = ref(false);
const importPreset = ref<{ fileName: string; blocks: string[] } | undefined>(undefined);
function reviewSshConfig(fileName: string, blocks: string[]) {
  showSshImport.value = false;
  importPreset.value = { fileName, blocks };
  showImport.value = true;
}
function closeImport() {
  showImport.value = false;
  importPreset.value = undefined;
}
/** Saved connections by group, with their Connect selection. */
const groups = computed(() => {
  const map = new Map<string, string[]>();
  for (const d of cs.drafts) {
    const name = d.aliasList[0]?.trim();
    if (!name) continue;
    const g = d.group || "Other";
    map.set(g, [...(map.get(g) ?? []), name]);
  }
  return [...map.entries()].map(([group, names]) => ({ group, names }));
});
const shown = (name: string) => s.value?.connectServers.includes(name) ?? false;
const inConnect = (names: string[]) => names.every(shown);
async function toggleGroup(names: string[]) {
  await setConnect(names, !inConnect(names));
}
/** Every saved connection – "All" ticks or clears them in one go (like "Connect all" in Connections). */
const allNames = computed(() => groups.value.flatMap((g) => g.names));
async function setConnect(names: string[], on: boolean) {
  await api.setConnect(names, on).catch(() => undefined);
  await st.load();
}

// App
function appearance(v: Appearance) {
  void st.patch({ appearance: v });
}

// AI assistants
const clients = computed<McpClientRow[]>(() => st.status?.mcp.clients ?? []);
const clientIds = computed(() => new Set(clients.value.map((c) => c.id)));
const showAllClients = ref(false);
const shownClients = computed(() => [...clients.value.filter((c) => c.installed), ...(showAllClients.value ? clients.value.filter((c) => !c.installed) : [])]);
const hiddenClients = computed(() => clients.value.filter((c) => !c.installed).length);
async function setupClient(c: McpClientRow) {
  await api.mcpSetup(c.id).catch(() => undefined);
  await st.load();
}

async function finish() {
  await api.openMainWindow("connect").catch(() => undefined);
  await closeCurrentWindow();
}
const LOCK_CHOICES = [5, 15, 60];
const DAY_CHOICES = [1, 3, 7, 14, 30];
</script>

<template>
  <div class="setup">
    <nav class="side">
      <div v-for="(x, i) in STEPS" :key="x.id" class="s" :class="{ active: i === step, done: i < step }" @click="go(i)">
        <span class="n"><Icon v-if="i < step" name="check" :size="10" /><template v-else>{{ i + 1 }}</template></span>
        {{ x.title }}<span v-if="x.optional" class="opt">optional</span>
      </div>
    </nav>

    <main v-if="s" class="main">
      <div class="content">
        <!-- Welcome -->
        <template v-if="current === 'welcome'">
          <div class="hero">
            <img src="../assets/logo.svg" alt="" class="logo" />
            <h2>Welcome to MoleCP</h2>
            <span class="muted">Your SSH connections in one place – tunnels, files, terminals and databases.<br />A few short steps – every one can be changed later in Settings.</span>
          </div>
          <div class="feat">
            <div class="box row top"><Icon name="boltHorizontal" :size="16" class="accent" /><div class="col"><b>Port forwards</b><span class="muted small">One click per tunnel, reconnects after a network change</span></div></div>
            <div class="box row top"><Icon name="folder" :size="16" class="accent" /><div class="col"><b>Files & mounts</b><span class="muted small">File browser over SFTP, sshfs mounts</span></div></div>
            <div class="box row top"><Icon name="database" :size="16" class="accent" /><div class="col"><b>Read-only data</b><span class="muted small">MySQL, PostgreSQL, ClickHouse, SQLite, MongoDB, Redis, Elasticsearch</span></div></div>
            <div class="box row top"><Icon name="sparkles" :size="16" class="accent" /><div class="col"><b>AI assistants</b><span class="muted small">MCP server – you approve every tunnel</span></div></div>
          </div>
          <div class="callout row top"><Icon name="shield" class="accent" /><div class="col"><span>MoleCP looks at nothing on your computer or your servers on its own.</span><span class="muted small">Your keys and your ssh config are only read when you click for it.</span></div></div>
        </template>

        <!-- Requirements -->
        <template v-else-if="current === 'requirements'">
          <h2>What MoleCP needs</h2>
          <p class="lead">Checked on this computer. Tools for mounts and databases are listed again when a connection needs them.</p>
          <div class="box">
            <div v-for="r in tools" :key="r.id" class="r">
              <Icon :name="r.installed ? 'checkCircle' : 'warning'" :size="16" :class="r.installed ? 'green' : 'orange'" />
              <div class="col grow"><b>{{ r.name }}</b><span class="muted small">{{ r.detail ?? r.feature }}</span><span v-if="r.note" class="muted small">{{ r.note }}</span></div>
              <button v-if="!r.installed && r.command" class="btn small" v-tip="r.command" @click="api.requirementAction(r.id)"><Icon name="copy" :size="12" />Copy install command</button>
            </div>
            <div v-if="!tools.length" class="r muted">Checking…</div>
          </div>
          <div class="row"><button class="link small" @click="loadRequirements">Check again</button><span class="muted small">MoleCP never installs anything itself – it copies the command.</span></div>
        </template>

        <!-- SSH identity -->
        <template v-else-if="current === 'identity'">
          <h2>How do you log in?</h2>
          <p class="lead">Your SSH identities: a user name with a key or a password. The <b>default</b> identity is used by
            every connection that brings no login of its own.</p>
          <IdentitiesEditor />
          <div class="callout row top">
            <Icon name="info" class="accent" />
            <div class="col">
              <span>Several logins? Add one identity each – e.g. your personal user and a shared admin user, or a password login.</span>
              <span class="muted small">Which identity a connection uses: Connections → the connection → Personal settings. Nothing here
                needs a key file: without one, ssh tries your usual keys itself.</span>
            </div>
          </div>
          <div class="box">
            <div class="r top">
              <Switch :model-value="s.keyRemovalWatch" @update:model-value="st.patch({ keyRemovalWatch: $event })" />
              <div class="col grow"><span class="row">Watch the security key <Icon name="info" class="info" v-tip="'Ends tunnels, mounts and terminal logins and locks saved values when the last security key (YubiKey) is removed. Only matters for security keys (*-sk).'" /></span><span class="muted small">Pull the key and MoleCP closes your connections – like taking the key out of a door.</span></div>
            </div>
          </div>
        </template>

        <!-- Connections -->
        <template v-else-if="current === 'connections'">
          <h2>Your connections</h2>
          <p class="lead">Import what your team shared, take over servers you already use, or start empty.</p>
          <div class="tiles">
            <button class="tile" @click="showImport = true"><Icon name="download" :size="22" /><b>Import a file</b><span class="muted small">connections_team.yaml from a colleague</span></button>
            <button class="tile" @click="showSshImport = true"><Icon name="terminal" :size="22" /><b>Import from ~/.ssh/config</b><span class="muted small">Servers you already reach with ssh – read on your click</span></button>
            <button class="tile" @click="showWizard = true"><Icon name="plus" :size="22" /><b>Create one</b><span class="muted small">Opens the connection wizard</span></button>
            <button class="tile" @click="go(step + 1)"><Icon name="chevronRight" :size="22" /><b>Later</b><span class="muted small">Start with an empty Connect tab</span></button>
          </div>
          <div v-if="groups.length" class="box">
            <div class="r"><span class="section-title grow row">Show in Connect <Icon name="info" class="info" v-tip="'Ticked groups appear as rows in the Connect tab and the menu bar. The others stay available in Connections.'" /></span><span class="muted small">{{ cs.drafts.length }} connection{{ cs.drafts.length === 1 ? "" : "s" }}</span></div>
            <div class="r">
              <TriCheckbox class="all" :states="allNames.map(shown)" label="All" v-tip="'Show all connections in the Connect tab and the menu bar – or none'" @change="setConnect(allNames, $event)" />
              <span class="grow"></span><span class="muted small">{{ allNames.filter(shown).length }} of {{ allNames.length }} in Connect</span>
            </div>
            <label v-for="g in groups" :key="g.group" class="r">
              <input type="checkbox" :checked="inConnect(g.names)" @change="toggleGroup(g.names)" />
              <span class="grow">{{ g.group }}</span><span class="muted small ellipsis">{{ g.names.join(", ") }}</span>
            </label>
          </div>
        </template>

        <!-- Security -->
        <template v-else-if="current === 'security'">
          <h2>Passwords, PINs and passphrases</h2>
          <p class="lead">How MoleCP handles what you type when a server or your key asks for it.</p>
          <div class="box">
            <div class="r top">
              <Icon name="lock" />
              <div class="col grow"><span class="row">Safe storage <Icon name="info" class="info" v-tip="'Saved values are encrypted in the file secrets.bin. Its key is kept in the Keychain (Linux: your desktop\'s password store), so the file alone is useless to anyone who copies it.'" /></span><span class="muted small">When you tick “Remember” in a login dialog, the value is saved encrypted on this device. One-time codes (2FA) are never saved.</span></div>
            </div>
            <div class="r top">
              <Switch :model-value="s.askpassAutoFill" @update:model-value="st.patch({ askpassAutoFill: $event })" />
              <div class="col grow"><span class="row">Fill in saved values automatically <Icon name="info" class="info" v-tip="'A saved PIN is tried at most once – if the key or server rejects it, it is removed and you are asked again. Passwords go only to the login that asked for them.'" /></span><span class="muted small">MoleCP answers the login for you. Off: you are asked every time, even when a value is saved.</span></div>
            </div>
            <div class="r top">
              <Switch :model-value="s.secretLockEnabled" @update:model-value="st.patch({ secretLockEnabled: $event })" />
              <div class="col grow">
                <span class="row">Lock when I'm away <Icon name="info" class="info" v-tip="'Like a screen lock for your saved values: they stay saved, only the unlocked copy in memory is dropped. Connections that are up stay up.'" /></span>
                <span class="muted small row">After
                  <select :value="s.secretLockMinutes" :disabled="!s.secretLockEnabled" @change="st.patch({ secretLockMinutes: Number(($event.target as HTMLSelectElement).value) })">
                    <option v-for="m in LOCK_CHOICES.includes(s.secretLockMinutes) ? LOCK_CHOICES : [...LOCK_CHOICES, s.secretLockMinutes].sort((a, b) => a - b)" :key="m" :value="m">{{ m === 60 ? "1 hour" : `${m} minutes` }}</option>
                  </select>
                  without use MoleCP forgets the unlocked values; you unlock with Touch ID or your password.</span>
              </div>
            </div>
          </div>
          <div v-if="secrets" class="box">
            <div class="r top">
              <Icon name="key" />
              <div class="col grow">
                <span class="row">Unlock saved values with <Icon name="info" class="info" v-tip="'An optional unlock password opens the encrypted file too – your password manager can fill it in. You can change this later in Settings → Logins & Keychain.'" /></span>
                <UnlockModePane bare :status="secrets" @status="(x) => (secrets = x)" @editing="(e) => (unlockEditing = e)" />
              </div>
            </div>
          </div>
        </template>

        <!-- App -->
        <template v-else-if="current === 'app'">
          <h2>How MoleCP runs</h2>
          <p class="lead">MoleCP lives in the menu bar (Linux: the system tray) and stays out of the way.</p>
          <div class="box">
            <div class="r top"><Switch :model-value="s.menuBarEnabled" @update:model-value="st.patch({ menuBarEnabled: $event })" /><div class="col grow"><span>Menu bar / tray icon</span><span class="muted small">Shows at a glance which tunnels are up; click it for quick actions.</span></div></div>
            <div class="r top"><Switch :model-value="s.launchAtLogin" @update:model-value="st.patch({ launchAtLogin: $event })" /><div class="col grow"><span>Open at login</span><span class="muted small">Your tunnels are one click away right after you log in.</span></div></div>
            <div class="r top"><Switch :model-value="s.showWindowAtLaunch" @update:model-value="st.patch({ showWindowAtLaunch: $event })" /><div class="col grow"><span>Show the window at launch</span><span class="muted small">Off: MoleCP starts quietly in the background.</span></div></div>
            <div class="r"><span class="lbl">Appearance</span><Segmented :model-value="s.appearance" :options="[{ value: 'system', label: 'System' }, { value: 'light', label: 'Light' }, { value: 'dark', label: 'Dark' }]" @update:model-value="appearance" /><span class="muted small">applies right away</span></div>
            <div class="r top"><Switch :model-value="s.reconnectOnNetworkChange" @update:model-value="st.patch({ reconnectOnNetworkChange: $event })" /><div class="col grow"><span>Reconnect after a network change</span><span class="muted small">Switching between Wi-Fi and cable reconnects your tunnels and mounts on its own.</span></div></div>
          </div>
        </template>

        <!-- AI assistants -->
        <template v-else-if="current === 'ai'">
          <h2>AI assistants <span class="muted optional">optional</span></h2>
          <p class="lead">Let Claude, Codex, Copilot &amp; co. read your databases and shared files – read-only, and you approve every tunnel.</p>
          <ProviderNotice />
          <div class="box">
            <div class="r top">
              <Switch :model-value="s.mcpEnabled" @update:model-value="st.patch({ mcpEnabled: $event })" />
              <div class="col grow"><span class="row">MCP server <Icon name="info" class="info" v-tip="'MCP (Model Context Protocol) is how AI assistants talk to tools. MoleCP only allows reading; a tunnel opens only after you approve it in a MoleCP dialog.'" /></span><span class="muted small">Assistants can list your servers, search the data catalog and run read-only queries.</span></div>
            </div>
            <template v-if="s.mcpEnabled">
              <div class="r"><span class="section-title grow">Set up in</span><span class="muted small">installed on this computer</span></div>
              <div v-for="c in shownClients" :key="c.id" class="r">
                <span class="col grow">
                  <span :class="{ muted: !c.installed }">{{ c.name }}</span>
                  <span v-if="c.installed && c.taskNote" class="muted small">{{ c.taskNote }}</span>
                </span>
                <span v-if="!c.installed" class="faint small">not installed</span>
                <span v-else-if="c.status === 'registered'" class="green small row nowrap"><Icon name="checkCircle" :size="12" />set up</span>
                <button v-else-if="c.setup === 'command'" class="btn small" v-tip="(c.command ?? '') + '\n\nCopies the command – run it in a terminal. MoleCP never runs it itself.'" @click="setupClient(c)"><Icon name="copy" :size="12" />Copy command</button>
                <button v-else class="btn small" :disabled="c.pending" @click="setupClient(c)"><Icon :name="c.setup === 'link' ? 'openExternal' : 'plus'" :size="12" />Add</button>
              </div>
              <div v-for="c in shownClients.filter((x) => x.message)" :key="`${c.id}-m`" class="r muted small">{{ c.name }}: {{ c.message }}</div>
              <div class="r muted small">The setup also adds hooks that tell MoleCP when a task starts and ends. They never pass on your messages.</div>
              <div v-if="hiddenClients" class="r"><button class="link small" @click="showAllClients = !showAllClients">{{ showAllClients ? "Hide assistants that are not installed" : `Show ${hiddenClients} more (not installed)` }}</button></div>
            </template>
          </div>
          <template v-if="s.mcpEnabled">
            <div class="col">
              <b>How often should assistants ask?</b>
              <span class="muted small">A task is everything an assistant does to answer one of your messages. You can switch this any time in the menu bar.</span>
            </div>
            <AskModeRadios :model-value="s.aiAskMode" @update:model-value="st.patch({ aiAskMode: $event })" />
          </template>
          <div class="box">
            <div class="r top">
              <Switch :model-value="s.mcpLogEnabled" :disabled="!s.mcpEnabled" @update:model-value="st.patch({ mcpLogEnabled: $event })" />
              <div class="col grow"><span class="row">Activity log <Icon name="info" class="info" v-tip="'Stores the requests of every tool call (never the answers or query results) in a file per day. Off by default – requests may contain personal data.'" /></span><span class="muted small">Keeps a list of what assistants asked for – useful to see what an AI did.</span></div>
              <select :value="s.mcpLogDays" :disabled="!s.mcpEnabled || !s.mcpLogEnabled" @change="st.patch({ mcpLogDays: Number(($event.target as HTMLSelectElement).value) })">
                <option v-for="d in DAY_CHOICES.includes(s.mcpLogDays) ? DAY_CHOICES : [...DAY_CHOICES, s.mcpLogDays].sort((a, b) => a - b)" :key="d" :value="d">{{ d === 1 ? "1 day" : `${d} days` }}</option>
              </select>
            </div>
          </div>
        </template>

        <!-- Monitor (ADR 0058) -->
        <template v-else-if="current === 'monitor'">
          <h2>Watch web pages? <span class="muted optional">optional</span></h2>
          <p class="lead">Monitor checks status and HTML pages on a schedule – directly or through a tunnel – and tells you when something breaks.</p>
          <div class="box">
            <div class="r top">
              <Switch :model-value="s.monitorEnabled" @update:model-value="st.patch({ monitorEnabled: $event })" />
              <div class="col grow"><span>Monitor page</span><span class="muted small">Rules raise notice, warning, failure or blocker (e.g. “text contains degraded”, “certificate expires in 14 days”); notifications per check. Off: no tab and no requests – switch it on later in Settings → General.</span></div>
            </div>
            <div class="r top">
              <Switch :model-value="s.monitorMcp" :disabled="!s.monitorEnabled || !s.mcpEnabled" @update:model-value="st.patch({ monitorMcp: $event })" />
              <div class="col grow"><span>Let AI assistants ask about checks</span><span class="muted small">Only checks you share – each check decides: off, status only, or status and page text.</span></div>
            </div>
          </div>
        </template>

        <!-- Done -->
        <template v-else>
          <div class="hero">
            <div class="done-badge"><Icon name="check" :size="34" /></div>
            <h2>MoleCP is ready</h2>
            <span class="muted">Everything can be changed in Settings – or run this setup again from Settings → General.</span>
          </div>
          <div class="box">
            <div class="r"><Icon name="key" /><span class="grow">{{ identitySummary }}</span><button class="link small" @click="go(2)">Change</button></div>
            <div class="r"><Icon name="server" /><span class="grow">{{ cs.drafts.length }} connection{{ cs.drafts.length === 1 ? "" : "s" }} · {{ s.connectServers.length }} shown in Connect</span><button class="link small" @click="go(3)">Change</button></div>
            <div class="r"><Icon name="lock" /><span class="grow">Saved values {{ s.askpassAutoFill ? "filled in" : "asked every time" }} · {{ s.secretLockEnabled ? `lock after ${s.secretLockMinutes} minutes` : "no lock" }}{{ secrets ? ` · ${MODE_TEXT[secrets.vault.mode]()}` : "" }}</span><button class="link small" @click="go(4)">Change</button></div>
            <div class="r"><Icon name="window" /><span class="grow">{{ s.menuBarEnabled ? "Menu bar / tray icon" : "No menu bar icon" }} · {{ s.launchAtLogin ? "open at login" : "not at login" }}</span><button class="link small" @click="go(5)">Change</button></div>
            <div class="r"><Icon name="sparkles" /><span class="grow">{{ s.mcpEnabled ? `MCP on · ${clients.filter((c) => c.status === "registered").length} assistant(s) set up` : "AI assistants off" }}</span><button class="link small" @click="go(6)">Change</button></div>
            <div class="r"><Icon name="heartbeat" /><span class="grow">{{ s.monitorEnabled ? "Monitor on" : "Monitor off" }}</span><button class="link small" @click="go(7)">Change</button></div>
          </div>
        </template>
      </div>

      <div class="foot">
        <button v-if="step === 0" class="link" @click="finish">Skip setup</button>
        <button v-else class="btn" @click="go(step - 1)"><Icon name="chevronLeft" />Back</button>
        <span class="spacer" />
        <button v-if="STEPS[step]?.optional" class="btn" @click="go(step + 1)">Skip</button>
        <button v-if="current === 'done'" class="btn primary" @click="finish"><Icon name="check" />Open Connect</button>
        <button v-else class="btn primary" :disabled="current === 'security' && unlockEditing" v-tip="current === 'security' && unlockEditing ? 'Set the password or cancel the change first' : null" @click="go(step + 1)">{{ step === 0 ? "Start" : "Next" }}<Icon name="chevronRight" /></button>
      </div>
    </main>

    <ImportDialog v-if="showImport" :preset="importPreset" @close="closeImport" />
    <SshConfigImport v-if="showSshImport" @close="showSshImport = false" @review="reviewSshConfig" />
    <NewConnectionWizard v-if="showWizard" @close="showWizard = false" @import="showWizard = false; showImport = true" @import-ssh-config="showWizard = false; showSshImport = true" />
  </div>
</template>

<style scoped>
.setup { display: flex; height: 100vh; background: var(--bg); }
.side { width: 190px; flex: none; padding: 14px 10px; border-right: 0.5px solid var(--line); display: flex; flex-direction: column; gap: 2px; }
.side .s { display: flex; align-items: center; gap: 8px; padding: 5px 8px; border-radius: 6px; color: var(--muted); cursor: pointer; }
.side .s:hover { background: var(--row-hover); }
.side .s.active { background: var(--row-select); color: var(--fg); font-weight: 600; }
.side .s.done { color: var(--fg); }
.n { width: 17px; height: 17px; border-radius: 50%; border: 1px solid currentColor; display: inline-flex; align-items: center; justify-content: center; font-size: 10px; flex: none; }
.s.done .n { border-color: var(--green); color: var(--green); }
.opt { margin-left: auto; font-size: 10px; font-weight: 400; color: var(--faint); }
.main { flex: 1; display: flex; flex-direction: column; min-width: 0; }
.content { flex: 1; overflow: auto; padding: 18px 20px; display: flex; flex-direction: column; gap: 12px; user-select: text; }
.foot { flex: none; display: flex; align-items: center; gap: 8px; padding: 10px 14px; border-top: 0.5px solid var(--line); }
h2 { margin: 0; font-size: 17px; font-weight: 650; }
.optional { font-weight: 400; font-size: 13px; }
.lead { color: var(--muted); margin: -6px 0 0; }
.box { background: var(--pane); border: 0.5px solid var(--line-strong); border-radius: 8px; }
.box > .r { display: flex; align-items: center; gap: 10px; padding: 8px 11px; border-top: 0.5px solid var(--line); min-height: 34px; }
.box > .r:first-child { border-top: none; }
.r.top, .row.top { align-items: flex-start; }
.r.sel { background: var(--row-select); }
.r .all { gap: 10px; }
.lbl { width: 100px; flex: none; color: var(--muted); display: inline-flex; align-items: center; gap: 4px; }
.tiles { display: grid; grid-template-columns: repeat(2, 1fr); gap: 8px; }
.tile { display: flex; flex-direction: column; align-items: flex-start; gap: 3px; padding: 12px; border-radius: 8px; text-align: left; border: 0.5px solid var(--line-strong); background: var(--pane); }
.tile:hover { border-color: var(--accent); }
.tile :deep(.icon), .accent { color: var(--accent); }
.hero { display: flex; flex-direction: column; align-items: center; text-align: center; gap: 8px; padding: 14px 10px 4px; }
.logo { width: 76px; height: 76px; }
.done-badge { width: 64px; height: 64px; border-radius: 16px; background: var(--green); color: #fff; display: flex; align-items: center; justify-content: center; }
.feat { display: grid; grid-template-columns: repeat(2, 1fr); gap: 8px; }
.feat > .box { padding: 10px; gap: 9px; }
.callout { gap: 8px; padding: 8px 10px; border-radius: 7px; background: var(--accent-soft); }
.info { color: var(--faint); cursor: help; flex: none; }
.info:hover { color: var(--accent); }
select { height: 20px; }
</style>
