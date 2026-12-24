<script setup lang="ts">
// "Your settings" of one module (ADR 0035): database login, own local port, SFTP user and mount point – where the
// module is defined, so nobody has to look for them under the connection. Files and mount modules also take your own
// login (an SSH identity), path and AI access (ADR 0048). Only for this machine: never written to
// connections.yaml or exports, applied immediately (no Save). Shown for the saved module only – the settings are
// keyed by the saved connection and module name. API modules and MCP servers take your login values and a login test
// (ModuleLogin, ADR 0034 addendum 2026-12-15).
import { computed, nextTick, ref, watch } from "vue";
import { dataApi } from "../../lib/api-data";
import { api, type ConnectionDraft, type FileModuleView, type ForwardView, type ModuleDraft } from "../../lib/api";
import { reveal } from "../../lib/reveal";
import { useConnections } from "../../stores/connections";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import ForwardPortField from "../connect/ForwardPortField.vue";
import FormRow from "../ui/FormRow.vue";
import Icon from "../ui/Icon.vue";
import DatabaseLoginPicker from "./DatabaseLoginPicker.vue";
import ModuleLogin from "./ModuleLogin.vue";

/** compact: one summary line for the module tile instead of the fields */
const props = defineProps<{ draft: ConnectionDraft; module: ModuleDraft; compact?: boolean }>();
const o = useOverview();
const st = useSettings();
const cs = useConnections();
const server = computed(() => {
  const id = cs.savedId(props.draft);
  return id ? (o.byId.get(id) ?? null) : null;
});

/** Module types with settings of their own on this machine. */
const relevant = computed(() => {
  const m = props.module;
  return m.type === "database" || m.type === "forward" || m.type === "mount" || m.type === "files" || m.type === "mcp" || m.type === "api";
});

/** API / MCP module: its login on this machine – needs the saved connection (the module is found by its name). */
const loginKind = computed(() => (props.module.type === "api" || props.module.type === "mcp" ? props.module.type : null));
const savedConnection = computed(() => cs.savedId(props.draft));

/** The saved files / mount module with your settings (ADR 0048). */
const fileModule = computed<FileModuleView | null>(() => {
  const m = props.module;
  if (m.type !== "files" && m.type !== "mount") return null;
  const key = m.type === "mount" ? "mount" : m.name.trim() || "files";
  return server.value?.fileModules.find((f) => f.key === key && f.mount === (m.type === "mount")) ?? null;
});
const identities = computed(() => st.settings?.sshIdentities ?? []);
const myPath = ref("");
watch(
  fileModule,
  (f) => {
    if (f && !document.activeElement?.classList.contains("p-path")) myPath.value = f.path ?? "";
  },
  { immediate: true },
);
function saveFileModule(change: { identity?: string; path?: string; ai?: string }) {
  const f = fileModule.value;
  if (!f || !server.value) return;
  const id = server.value.id;
  void o.run(() =>
    api.setFileModuleSettings(id, f.key, change.identity ?? f.identity, change.path ?? (f.path ?? ""), change.ai ?? (f.ai ?? "")),
  );
}
/** A SQLite file on a server read as a copy here (ADR 0052): no port; the cache encryption is your choice. */
const sqliteCopy = computed(() => forward.value?.engine === "sqlite" && props.module.sqliteProcess !== "server" && !!server.value?.host);
const cacheEncrypted = computed(() => !(forward.value?.source && st.settings?.sqliteCachePlain.includes(forward.value.source)));
const encryptionTip = [
  "Encrypted (default): the copy is stored with XChaCha20-Poly1305, its key in the system keychain – a backup, another user or a lost disk sees no data. Every query decrypts the whole copy first (Linux: in memory, macOS: a private temp file) – for files of several hundred MB about a second or more per query.",
  "",
  "Not encrypted: sqlite3 opens the cached file directly – faster for big files, no keychain needed. The data lies readable in MoleCP's private cache folder (only your user) until it expires.",
  "",
  "Switching removes the current copy; the next read fetches it again.",
].join("\n");
function setCacheEncrypted(on: boolean) {
  const source = forward.value?.source;
  if (source) void o.run(() => dataApi.sqliteSetPlain(source, !on)).then(() => st.load());
}
const aiNames: Record<string, string> = { auto: "offered", named: "only when named", off: "not shared" };

/** Name the engine gives an unnamed forward (`ForwardEntry::label`). */
function label(m: ModuleDraft): string {
  if (m.name.trim()) return m.name.trim();
  const target = m.target.trim();
  if (target.endsWith("mysqld.sock")) return "mysql";
  return target.split("/").filter(Boolean).pop() ?? target;
}

/** The saved forward of this module – none while the module is new or renamed and not saved yet. */
const forward = computed<ForwardView | null>(() => {
  const m = props.module;
  if (m.type !== "database" && m.type !== "forward" && m.type !== "mcp") return null;
  const name = label(m);
  return server.value?.forwards.find((f) => f.kind === m.type && f.label === name) ?? null;
});
/** "Open in Connections" of a denied login led here (ADR 0077): the login row is marked and shown. */
const loginMarked = computed(
  () => !props.compact && !!cs.loginMark && cs.loginMark.connection === savedConnection.value && cs.loginMark.module === props.module.name,
);
const loginRow = ref<HTMLElement | null>(null);
watch(
  () => loginMarked.value && !!loginRow.value,
  (ready) => {
    if (ready) void nextTick(() => reveal(loginRow.value?.querySelector("select") ?? null));
  },
  { immediate: true },
);
const sftp = computed(() => (props.module.type === "mount" ? (server.value?.sftp ?? null) : null));
const available = computed(() =>
  props.module.type === "mount" ? !!sftp.value : props.module.type === "files" ? !!fileModule.value : !!forward.value,
);
const portBusy = computed(() => {
  const state = forward.value?.tunnel.state;
  return state === "connecting" || state === "connected";
});
const mountBusy = computed(() => !!server.value && (server.value.mount.state === "mounted" || server.value.mount.state === "busy"));

/** Tile line: the login and anything that differs from the connection's defaults. */
const summary = computed(() => {
  const parts: string[] = [];
  const f = forward.value;
  if (f?.engine && f.source) {
    const id = st.settings?.databaseLoginAssignments[f.source];
    const login = st.settings?.databaseLogins.find((l) => l.id === id);
    parts.push(login ? `login ${login.name || login.user}` : `login: SSH user ${server.value?.sshUser ?? ""}`);
  }
  if (sqliteCopy.value && !cacheEncrypted.value) parts.push("cache not encrypted");
  if (f && f.engine !== "sqlite" && f.portText !== (f.defaultPort?.toString() ?? "")) parts.push(f.portText ? `local port ${f.portText}` : "forward off");
  const s = sftp.value;
  if (s && s.user !== s.defaultUser) parts.push(`SFTP user ${s.user}`);
  if (s && s.mountText && s.mountText !== s.defaultMount) parts.push(`mount ${s.mountText}`);
  const fm = fileModule.value;
  if (fm?.identity) parts.push(`login ${identities.value.find((i) => i.id === fm.identity)?.name ?? fm.user}`);
  if (fm?.path) parts.push(`path ${fm.path}`);
  if (fm?.ai) parts.push(`AI ${aiNames[fm.ai]}`);
  return parts.join(" · ");
});

const sftpUser = ref("");
const mountText = ref("");
watch(
  sftp,
  (s) => {
    if (!s) return;
    if (!document.activeElement?.classList.contains("p-user")) sftpUser.value = s.user === s.defaultUser ? "" : s.user;
    if (!document.activeElement?.classList.contains("p-mount")) mountText.value = s.mountText;
  },
  { immediate: true },
);
</script>

<template>
  <span v-if="compact" v-show="relevant && summary" class="muted small ellipsis row compact" v-tip="'Your settings – only on this machine, not exported'">
    <Icon name="person" :size="11" />{{ summary }}
  </span>
  <!-- .stop: these fields are not part of the connection draft – they must not mark it unsaved -->
  <div v-else-if="relevant" class="mine" @input.stop @change.stop>
    <div class="row mine-head">
      <Icon name="person" :size="12" />
      <b>Your settings</b>
      <span class="muted small">only on this machine – not saved in the connection or exported; changes apply immediately</span>
    </div>
    <template v-if="server && available">
      <div v-if="forward?.engine && forward.source" ref="loginRow" class="login" :class="{ marked: loginMarked }">
        <FormRow label="Login" hint="Data tab, AI assistants, data catalog">
          <DatabaseLoginPicker :server="forward.source" :engine="forward.engine" :ssh-user="server.sshUser" @changed="cs.loginMark = null" />
        </FormRow>
      </div>
      <FormRow v-if="sqliteCopy" label="Cache" hint="the copy kept on this computer">
        <label class="row check">
          <input type="checkbox" :checked="cacheEncrypted" :disabled="module.cacheHours.trim() === '0'" @change="setCacheEncrypted(($event.target as HTMLInputElement).checked)" />
          Encrypted
        </label>
        <span class="info-tip" tabindex="0" role="img" aria-label="About the encryption" v-tip="encryptionTip">
          <Icon name="info" class="muted" />
        </span>
      </FormRow>
      <FormRow v-if="forward && forward.engine !== 'sqlite'" label="Local port" hint="empty = this forward is off">
        <ForwardPortField :server="server.id" :forward="forward" :disabled="portBusy" show-reset hide-label />
        <span v-if="portBusy" class="muted small">disconnect the tunnel to change it</span>
      </FormRow>
      <template v-if="sftp">
        <FormRow v-if="mountBusy"><span class="muted small">Unmount to change the SFTP user or the mount point.</span></FormRow>
        <FormRow label="SFTP user">
          <input v-model="sftpUser" class="p-user" :placeholder="sftp.defaultUser" :disabled="mountBusy" @input="o.run(() => api.setSftpUser(server!.id, sftpUser))" />
        </FormRow>
        <FormRow label="Mount point">
          <input v-model="mountText" class="p-mount" :placeholder="sftp.defaultMount" :disabled="mountBusy" @input="o.run(() => api.setMountText(server!.id, mountText))" />
        </FormRow>
      </template>
      <template v-if="fileModule">
        <FormRow label="Login" hint="user + key or password – identities in Settings → Logins & Keychain; applies at the next connect">
          <select :value="fileModule.identity" @change="saveFileModule({ identity: ($event.target as HTMLSelectElement).value })">
            <option value="">Like the connection{{ fileModule.mount ? " / its SFTP endpoint" : "" }}</option>
            <option v-for="i in identities" :key="i.id" :value="i.id">{{ i.name || i.user }} ({{ i.user || "local user" }}, {{ i.auth === "password" ? "password" : "key" }})</option>
          </select>
          <span v-if="fileModule.ownLogin" class="muted small">own login as {{ fileModule.user || "local user" }}</span>
        </FormRow>
        <FormRow :label="fileModule.mount ? 'Remote path' : 'Start folder'" hint="also the root for AI assistants">
          <input
            v-model="myPath"
            class="p-path"
            :placeholder="fileModule.defaultPath || 'the login folder'"
            :disabled="fileModule.mount && mountBusy"
            @change="saveFileModule({ path: myPath })"
          />
        </FormRow>
        <FormRow label="AI assistants" hint="every access still asks you first">
          <select :value="fileModule.ai ?? ''" class="short" @change="saveFileModule({ ai: ($event.target as HTMLSelectElement).value })">
            <option value="">Like the connection ({{ aiNames[fileModule.defaultAi] }})</option>
            <option value="off">Files: not shared</option>
            <option value="auto">Files: offered</option>
            <option value="named">Files: only when named</option>
          </select>
        </FormRow>
      </template>
    </template>
    <FormRow v-else-if="!loginKind || (module.tunnel && savedConnection)">
      <span class="muted small">
        Save the connection first – then you set {{ module.type === "database" ? "your login and local port" : module.type === "mount" ? "your login, SFTP user, path and mount point" : module.type === "files" ? "your login, start folder and AI access" : "your local port" }} here.
      </span>
    </FormRow>
    <template v-if="loginKind">
      <ModuleLogin v-if="savedConnection" :kind="loginKind" :connection="savedConnection" :module="module.name.trim()" :draft="module.api" />
      <FormRow v-else label="Login"><span class="muted small">Save the connection first – then you enter your login values here.</span></FormRow>
    </template>
  </div>
</template>

<style scoped>
.login.marked { margin: 0 -6px; padding: 0 6px; border-radius: 6px; background: color-mix(in srgb, var(--orange) 14%, transparent); }
.mine {
  margin: 6px -4px 2px;
  padding: 4px 8px 2px;
  border-radius: 6px;
  background: var(--accent-soft);
}
.compact {
  gap: 4px;
}
.check {
  gap: 5px;
}
.info-tip {
  display: inline-flex;
  cursor: help;
}
.mine-head {
  gap: 5px;
  min-height: 22px;
  font-size: 12px;
}
.mine-head .small {
  margin-left: 4px;
}
</style>
