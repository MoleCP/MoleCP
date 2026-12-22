<script setup lang="ts">
// Your settings → Login of an API module or MCP server (ADR 0034 addendum 2026-12-15): the login values of this device
// (key, token, password, client secret, AWS key, certificate passphrase – sent to Rust once, shown as "saved" only,
// kept in the secret store and never in connections.yaml or an export), the browser / device login, the client
// certificate and own CA (`CertificateRows`, ADR 0070) and "Test Login". Works on the saved module: the connection and module name as saved.
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { api, type CertState, type LoginModuleKind, type ModuleLoginTest, type ModuleLoginView } from "../../lib/api";
import { onDataEvent } from "../../lib/api-data";
import { authLabel, useConnections } from "../../stores/connections";
import FormRow from "../ui/FormRow.vue";
import CertificateRows from "./CertificateRows.vue";
import Icon from "../ui/Icon.vue";
import PasswordInput from "../ui/PasswordInput.vue";
import Spinner from "../ui/Spinner.vue";

/** `draft`: the login as the editor shows it now – it may differ from the saved module this view works on. */
const props = defineProps<{ kind: LoginModuleKind; connection: string; module: string; draft?: { auth: string; mtls: boolean } }>();
const cs = useConnections();

const view = ref<ModuleLoginView | null>(null);
const notSaved = ref<string | null>(null);
const busy = ref<string | null>(null);
const error = ref<string | null>(null);
const test = ref<ModuleLoginTest | null>(null);
const deviceCode = ref<{ userCode: string; url: string } | null>(null);
const secret = ref("");
const id = ref("");
const certPass = ref("");

const args = () => [props.kind, props.connection, props.module] as const;
async function load() {
  try {
    view.value = await api.moduleLogin(...args());
    notSaved.value = null;
  } catch (e) {
    view.value = null;
    notSaved.value = String(e);
  }
}
watch(() => [props.kind, props.connection, props.module], () => {
  test.value = null;
  void load();
}, { immediate: true });
// Save / Revert replace the drafts: the saved module may have another login now (the props above stay the same)
watch(() => cs.drafts, () => void load());

const stop = onDataEvent("api-device-code", (p) => {
  if (p.key === view.value?.key) deviceCode.value = { userCode: p.userCode, url: p.url };
});
onBeforeUnmount(stop);

async function run(what: string, f: () => Promise<ModuleLoginView>) {
  busy.value = what;
  error.value = null;
  try {
    view.value = await f();
    if (what !== "test") test.value = null;
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = null;
    if (what === "browser") deviceCode.value = null;
  }
}
async function runTest() {
  busy.value = "test";
  error.value = null;
  test.value = null;
  try {
    test.value = await api.moduleLoginTest(...args());
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = null;
  }
}

const v = () => view.value;
/** What the secret field holds for this login kind ("" = no saved value). */
const secretLabel = computed(() => {
  switch (v()?.auth) {
    case "api-key": return "API key";
    case "bearer": return "Token";
    case "basic": case "digest": case "ntlm": return "Password";
    case "oauth-client": return "Client secret";
    case "oauth-code": return "Client secret (optional)";
    case "aws-sigv4": return "Secret access key";
    default: return "";
  }
});
/** The second value: AWS access key id, or the user name when the file names none. */
const idLabel = computed(() => {
  const w = v();
  if (!w) return "";
  if (w.auth === "aws-sigv4") return "Access key id";
  if ((w.auth === "basic" || w.auth === "digest" || w.auth === "ntlm") && !w.user) return "User name";
  return "";
});
const anySaved = computed(() => {
  const s = v()?.saved;
  return !!s && (s.secret || s.id || s.certPass || s.tokens);
});
const tunnelDown = computed(() => !!v()?.tunnelServer && v()?.tunnelState !== "connected");
const savedText = (on: boolean | undefined) => (v()?.saved === null ? "locked" : on ? "saved" : "not saved");
function save() {
  const [s, i, c] = [secret.value, id.value, certPass.value];
  secret.value = id.value = certPass.value = "";
  void run("save", () => api.moduleLoginSave(...args(), s || null, i || null, c || null, false)).then(() => certRows.value?.load());
}
const certRows = ref<InstanceType<typeof CertificateRows> | null>(null);
const certState = ref<CertState | null>(null);
/** The chosen certificate file is encrypted (PKCS#12 / encrypted PEM key) – or a passphrase is saved already. */
const needsPass = computed(() => !!v()?.mtls && (!!certState.value?.certificate?.needsPass || !!v()?.saved?.certPass));
/** The editor's login differs from the saved one: values, certificate and test would apply to the old login – the
 *  rows stayed for an unticked "client certificate" or another login kind until the connection was saved. */
const unsaved = computed(() => {
  const d = props.draft;
  const w = v();
  return !!d && !!w && ((d.auth || "none") !== w.auth || d.mtls !== w.mtls);
});
const TEST_ICON = { ok: "checkCircle", reached: "info", refused: "xCircle", failed: "warning" } as const;
const TEST_CLASS = { ok: "green", reached: "muted", refused: "red", failed: "orange" } as const;
</script>

<template>
  <FormRow v-if="notSaved" label="Login"><span class="muted small">{{ notSaved }} – then you enter your login values here.</span></FormRow>
  <FormRow v-else-if="view && unsaved && draft" label="Login">
    <span class="muted small">{{ authLabel(draft.auth) }}<template v-if="draft.mtls"> + client certificate</template> – save the connection first, then you enter your login values here.</span>
  </FormRow>
  <template v-else-if="view">
    <FormRow label="Login" hint="your values – only in this computer's secret store">
      <span class="small">{{ authLabel(view.auth) }}<span v-if="view.mtls"> + client certificate</span><span v-if="view.user" class="muted"> as {{ view.user }}</span></span>
      <span v-if="view.auth !== 'none' && view.auth !== 'negotiate'" class="small row state" :class="view.ready ? 'green' : 'muted'">
        <Icon :name="view.ready ? 'lockOpen' : 'lock'" :size="12" />{{ view.ready === null ? "locked" : view.browser ? (view.ready ? "logged in" : "not logged in") : view.ready ? "saved" : "not complete" }}
      </span>
    </FormRow>
    <FormRow v-if="secretLabel || idLabel || needsPass">
      <input v-if="idLabel" v-model="id" :placeholder="`${idLabel} (${savedText(view.saved?.id)})`" autocomplete="off" class="short" />
      <PasswordInput v-if="secretLabel" v-model="secret" :placeholder="`${secretLabel} (${savedText(view.saved?.secret)})`" autocomplete="off" />
      <PasswordInput v-if="needsPass" v-model="certPass" :placeholder="`Key passphrase (${savedText(view.saved?.certPass)})`" autocomplete="off" />
      <button class="btn" :disabled="busy !== null || !(secret || id || certPass)" @click="save()"><Icon name="key" />Save</button>
    </FormRow>
    <CertificateRows ref="certRows" :owner="kind" :owner-key="view.key" :mtls="view.mtls" @state="certState = $event" />
    <FormRow>
      <button v-if="view.browser" class="btn" :disabled="busy !== null || tunnelDown" v-tip="'Opens the login page in your browser'" @click="run('browser', () => api.moduleLoginBrowser(...args()))">
        <Spinner v-if="busy === 'browser'" :size="10" /><Icon v-else name="person" />{{ view.ready ? "Log in Again…" : "Log in…" }}
      </button>
      <button class="btn" :disabled="busy !== null || tunnelDown" v-tip="kind === 'mcp' ? 'Starts a session with your login and lists the tools' : 'Sends one GET with your login (the description, else the base URL)'" @click="runTest()">
        <Spinner v-if="busy === 'test'" :size="10" /><Icon v-else name="plug" />Test Login
      </button>
      <button v-if="anySaved" class="btn" :disabled="busy !== null" @click="run('clear', () => api.moduleLoginSave(...args(), null, null, null, true))"><Icon name="trash" />Forget Login</button>
      <span v-if="tunnelDown" class="muted small">connect {{ view.tunnelServer }} in Connect first</span>
    </FormRow>
    <FormRow v-if="deviceCode"><span class="small selectable">Confirm the code <b class="mono">{{ deviceCode.userCode }}</b> on {{ deviceCode.url }}</span></FormRow>
    <FormRow v-if="test">
      <span class="small row selectable" :class="TEST_CLASS[test.outcome]"><Icon :name="TEST_ICON[test.outcome]" :size="12" />{{ test.text }}</span>
    </FormRow>
    <FormRow v-if="error"><span class="small red selectable">{{ error }}</span></FormRow>
  </template>
</template>

<style scoped>
.state {
  gap: 4px;
  margin-left: 8px;
}
.row {
  gap: 4px;
}
</style>
