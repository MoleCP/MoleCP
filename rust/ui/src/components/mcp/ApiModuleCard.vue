<script setup lang="ts">
// One API module (ADR 0060) in Settings → MCP → APIs: the stored description (load from URL / upload / remove – only on
// click), the login values of this device (sent to Rust once, shown as "saved" only), the browser / device login, the
// client certificate files, write access with a warning, and the operation review (Read / Write / Excluded – team
// exclusions locked). Only reviewed, unchanged operations reach AI assistants; excluded ones stay invisible and are
// refused.
import { computed, ref } from "vue";
import { api, type ApiAccess, type ApiModuleView } from "../../lib/api";
import { wordsQuery } from "../../lib/search";
import { thisDevice } from "../../lib/platform";
import { API_AUTH } from "../../stores/connections";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import PasswordInput from "../ui/PasswordInput.vue";
import Spinner from "../ui/Spinner.vue";

const props = defineProps<{ module: ApiModuleView; deviceCode: { userCode: string; url: string } | null }>();
const emit = defineEmits<{ update: [view: ApiModuleView]; open: [] }>();

const busy = ref<string | null>(null);
const error = ref<string | null>(null);
const confirmWrite = ref(false);
const search = ref("");
const choices = ref<Record<string, ApiAccess>>({});
const secret = ref("");
const keyId = ref("");
const certPass = ref("");

async function run(what: string, f: () => Promise<ApiModuleView | null>) {
  busy.value = what;
  error.value = null;
  try {
    const view = await f();
    if (view) {
      choices.value = {};
      emit("update", view);
    }
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = null;
  }
}
const m = () => props.module;
const tunnelDown = computed(() => !!m().tunnelServer && m().tunnelState !== "connected");
const browserLogin = computed(() => ["oauth-code", "oidc", "oauth-device"].includes(m().auth));
/** What the secret field holds for this login kind ("" = no saved value). */
const secretLabel = computed(() => {
  switch (m().auth) {
    case "api-key": return "API key";
    case "bearer": return "Token";
    case "basic": case "digest": case "ntlm": return "Password";
    case "oauth-client": return "Client secret";
    case "oauth-code": return "Client secret (optional)";
    case "aws-sigv4": return "Secret access key";
    default: return "";
  }
});
const authLabel = computed(() => API_AUTH.find((a) => a.value === m().auth)?.label ?? m().auth);
const saved = (v: boolean | null) => (v === null ? "locked" : v ? "saved" : "not saved");
function saveLogin() {
  const [s, i, c] = [secret.value, keyId.value, certPass.value];
  secret.value = keyId.value = certPass.value = "";
  void run("login-save", () => api.apiSaveLogin(m().key, s || null, i || null, c || null, false));
}

const choice = (id: string, fallback: ApiAccess) => choices.value[id] ?? fallback;
function choose(id: string, access: ApiAccess) {
  choices.value = { ...choices.value, [id]: access };
}
const shown = computed(() => {
  const q = wordsQuery(search.value);
  return m().operations.filter((o) => q.matches(o.id, `${o.method} ${o.path}`, o.summary, o.tags.join(" ")));
});
const changed = () => m().operations.filter((o) => !o.locked && (o.pending || choices.value[o.id] !== undefined));
function confirm() {
  const decisions = changed().map((o) => ({ operation: o.id, access: choice(o.id, o.choice) }));
  void run("review", () => api.apiReview(m().key, decisions));
}
/** Bulk choice for the shown operations (after a search: per tag, per method). */
function chooseShown(access: ApiAccess) {
  const next = { ...choices.value };
  for (const o of shown.value) if (!o.locked) next[o.id] = access;
  choices.value = next;
}
const ACCESS: { value: ApiAccess; label: string }[] = [
  { value: "read", label: "Read" },
  { value: "write", label: "Write" },
  { value: "excluded", label: "Excluded" },
];
function stateText(o: ApiModuleView["operations"][number]): { text: string; cls: string } {
  if (o.locked) return { text: "excluded by the connections file", cls: "muted" };
  if (o.pending) return { text: o.excluded === "changed since your review" ? "changed – excluded" : "new – excluded", cls: "orange" };
  if (o.choice === "write" && !o.offered) return { text: "writing is off", cls: "muted" };
  return { text: "", cls: "" };
}
const size = (n: number) => (n > 1024 * 1024 ? `${(n / 1024 / 1024).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1024))} KB`);
</script>

<template>
  <section class="api">
    <div class="row head">
      <Icon name="braces" />
      <span class="title grow">{{ module.title }}</span>
      <span v-if="module.tunnelServer" class="muted small row" v-tip="`Reached through the tunnel of ${module.tunnelServer}`">
        <Icon name="transfer" :size="12" />{{ module.tunnelState === "connected" ? "tunnel connected" : "tunnel not connected" }}
      </span>
      <span v-else class="muted small row" v-tip="'Reached by its URL – no tunnel'"><Icon name="transfer" :size="12" />direct</span>
      <span class="muted small" v-tip="'AI access of the module (Settings → Connections)'">AI: {{ module.ai === "auto" ? "automatic" : module.ai === "named" ? "only when named" : "off" }}</span>
    </div>
    <div class="row sub">
      <span class="muted small selectable grow">{{ module.baseUrl }} · id for assistants: <span class="mono">{{ module.id }}</span></span>
      <button class="link small row" v-tip="'Edit the connection of this API'" @click="emit('open')"><Icon name="rack" :size="11" />Connection {{ module.connection }}</button>
    </div>
    <p v-if="module.warning" class="orange selectable row small"><Icon name="warning" />{{ module.warning }}</p>
    <p v-if="error" class="red selectable row small"><Icon name="xOctagon" />{{ error }}</p>

    <!-- the description in the data catalog -->
    <div class="block">
      <div class="row">
        <span class="label">Description</span>
        <span v-if="module.loaded" class="small grow selectable">
          {{ module.specTitle }}<span v-if="module.specVersion" class="muted"> {{ module.specVersion }}</span>
          <span class="muted"> · {{ module.specFormat }} · {{ module.operations.length }} operations · {{ size(module.bytes) }} · from {{ module.loadedFrom }} · {{ module.loaded }}</span>
        </span>
        <span v-else class="muted small grow">not loaded – AI assistants see no operation until it is</span>
        <button
          v-if="module.specSource && !module.specIsFile"
          class="btn"
          :disabled="busy !== null || tunnelDown"
          v-tip="tunnelDown ? `Connect ${module.tunnelServer} in Connect first` : `Loads ${module.specSource} now – never automatically`"
          @click="run('load', () => api.apiLoad(module.key))"
        ><Spinner v-if="busy === 'load'" :size="10" /><Icon v-else name="refresh" />{{ module.loaded ? "Refresh" : "Load from URL" }}</button>
        <button class="btn" :disabled="busy !== null" v-tip="'OpenAPI 3 or Swagger 2, JSON or YAML'" @click="run('upload', () => api.apiUpload(module.key))">
          <Spinner v-if="busy === 'upload'" :size="10" /><Icon v-else name="upload" />{{ module.loaded ? "Upload New Version…" : "Upload File…" }}
        </button>
        <button v-if="module.loaded" class="icon-btn grey" aria-label="Remove description" v-tip="'Remove the stored description'" :disabled="busy !== null" @click="run('remove', () => api.apiRemoveSpec(module.key))"><Icon name="trash" /></button>
      </div>
      <p v-if="module.unusedRules.length" class="muted small">Team rules that match no operation (typo?): <span class="mono">{{ module.unusedRules.join(", ") }}</span></p>
    </div>

    <!-- login of this device -->
    <div class="block">
      <div class="row">
        <span class="label">Login</span>
        <span class="small grow">{{ authLabel }}<span v-if="module.mtls"> + client certificate</span></span>
        <template v-if="browserLogin">
          <span class="small row" :class="module.loggedIn ? 'green' : 'muted'"><Icon :name="module.loggedIn ? 'lockOpen' : 'lock'" :size="12" />{{ module.loggedIn === null ? "locked" : module.loggedIn ? "logged in" : "not logged in" }}</span>
          <button class="btn" :disabled="busy !== null" v-tip="'Opens the login page in your browser'" @click="run('login', () => api.apiLogin(module.key))">
            <Spinner v-if="busy === 'login'" :size="10" /><Icon v-else name="person" />{{ module.loggedIn ? "Log in Again…" : "Log in…" }}
          </button>
        </template>
        <button
          v-if="module.secretSaved || module.idSaved || module.certPassSaved || module.loggedIn"
          class="btn"
          :disabled="busy !== null"
          @click="run('login-clear', () => api.apiSaveLogin(module.key, null, null, null, true))"
        ><Icon name="trash" />Forget Login</button>
      </div>
      <p v-if="deviceCode" class="small row selectable">Confirm the code <b class="mono">{{ deviceCode.userCode }}</b> on {{ deviceCode.url }}</p>
      <div v-if="secretLabel || module.auth === 'aws-sigv4' || module.mtls" class="row fields">
        <input v-if="module.auth === 'aws-sigv4'" v-model="keyId" :placeholder="`Access key id (${saved(module.idSaved)})`" autocomplete="off" />
        <PasswordInput v-if="secretLabel" v-model="secret" :placeholder="`${secretLabel} (${saved(module.secretSaved)})`" autocomplete="off" />
        <PasswordInput v-if="module.mtls" v-model="certPass" :placeholder="`Key passphrase (${saved(module.certPassSaved)})`" autocomplete="off" />
        <button class="btn" :disabled="busy !== null || !(secret || keyId || certPass)" @click="saveLogin()"><Icon name="key" />Save</button>
      </div>
      <div v-if="module.mtls" class="row files small">
        <span class="muted">Certificate:</span>
        <span class="selectable mono grow ellipsis">{{ module.clientCert || "not chosen" }}</span>
        <button class="link" @click="run('cert', () => api.apiPickFile(module.key, 'clientCert', false))">Choose…</button>
        <span class="muted">Key:</span>
        <span class="selectable mono ellipsis">{{ module.clientKey || "in the certificate file" }}</span>
        <button class="link" @click="run('key', () => api.apiPickFile(module.key, 'clientKey', false))">Choose…</button>
      </div>
      <div class="row files small">
        <span class="muted">Own CA:</span>
        <span class="selectable mono grow ellipsis">{{ module.caFile || "system certificates" }}</span>
        <button class="link" v-tip="'For an internal TLS certificate – the check is never switched off'" @click="run('ca', () => api.apiPickFile(module.key, 'caFile', false))">Choose…</button>
        <button v-if="module.caFile" class="link" @click="run('ca', () => api.apiPickFile(module.key, 'caFile', true))">Remove</button>
      </div>
    </div>

    <div class="row write">
      <label class="check" v-tip="'Operations you marked as Write are offered to the AI assistant, but each call still needs your approval'">
        <input
          type="checkbox"
          :checked="module.writeAccess"
          @change="($event.target as HTMLInputElement).checked ? ((confirmWrite = true), (($event.target as HTMLInputElement).checked = false)) : run('write', () => api.apiWriteAccess(module.key, false))"
        />
        <Icon name="warning" :size="12" :class="module.writeAccess ? 'orange' : 'muted'" /> Allow writing operations on {{ thisDevice() }}
      </label>
    </div>

    <template v-if="module.operations.length">
      <div class="row tools-head">
        <input v-model="search" class="grow" placeholder="Search operations – method, path, tag; | for alternatives" />
        <span class="muted small">set shown:</span>
        <button v-for="a in ACCESS" :key="a.value" class="link small" @click="chooseShown(a.value)">{{ a.label }}</button>
      </div>
      <table class="ops">
        <tr v-for="o in shown" :key="o.id" :class="{ excluded: o.locked || (!o.offered && !o.pending) }">
          <td class="method mono small">{{ o.method }}</td>
          <td class="path">
            <span class="mono selectable">{{ o.path }}</span>
            <span class="muted small"> {{ o.summary }}</span>
            <span v-if="o.tags.length" class="muted small"> · {{ o.tags.join(", ") }}</span>
            <span v-if="o.deprecated" class="muted small"> · deprecated</span>
          </td>
          <td class="state small" :class="stateText(o).cls">{{ stateText(o).text }}</td>
          <td>
            <select v-if="!o.locked" :value="choice(o.id, o.choice)" @change="choose(o.id, ($event.target as HTMLSelectElement).value as ApiAccess)">
              <option v-for="a in ACCESS" :key="a.value" :value="a.value">{{ a.label }}</option>
            </select>
            <span v-else class="muted small row" v-tip="o.excluded ?? ''"><Icon name="lock" :size="11" />Excluded</span>
          </td>
        </tr>
      </table>
      <div class="row foot">
        <span class="muted small grow">{{ module.pending ? `${module.pending} operation${module.pending === 1 ? " is" : "s are"} waiting for your review and excluded until then.` : "All operations reviewed." }}</span>
        <button class="btn primary" :disabled="busy !== null || changed().length === 0" @click="confirm()"><Icon name="check" />Confirm {{ changed().length || "" }}</button>
      </div>
    </template>

    <Modal v-if="confirmWrite" title="Allow writing operations?" :width="420">
      <p>Operations you marked as <b>Write</b> on {{ module.title }} will be offered to your AI assistant. They may change
        data through this API. MoleCP asks you before each call.</p>
      <template #footer>
        <button class="btn" @click="confirmWrite = false">Cancel</button>
        <button class="btn primary" @click="run('write', () => api.apiWriteAccess(module.key, true)), (confirmWrite = false)">
          <Icon name="warning" />Allow writing operations
        </button>
      </template>
    </Modal>
  </section>
</template>

<style scoped>
.api { border: 0.5px solid var(--line-strong); border-radius: 8px; padding: 8px 12px; margin-bottom: 12px; display: flex; flex-direction: column; gap: 6px; }
.head, .sub, .write, .foot, .tools-head, .fields, .files { gap: 8px; }
.title { font-weight: 600; }
.block { border-top: 0.5px solid var(--line); padding-top: 6px; display: flex; flex-direction: column; gap: 4px; }
.label { width: 82px; flex: none; color: var(--faint); font-size: 12px; }
.fields > * { flex: 1; min-width: 0; }
.fields > .btn { flex: none; }
.ops { width: 100%; border-collapse: collapse; }
.ops td { padding: 4px 6px; border-top: 0.5px solid var(--line); vertical-align: top; }
.ops tr.excluded td { opacity: 0.55; }
.method { white-space: nowrap; font-weight: 600; }
.path { width: 100%; }
.state { white-space: nowrap; }
.link.row { gap: 4px; white-space: nowrap; }
</style>
