<script setup lang="ts">
// Monitor (ADR 0058): add / edit one check – URL, optional module it depends on (searchable), login, rules added with
// "+", notifications and what AI assistants may see. Rust checks everything again on save (`CheckDraft::to_check`).
// A login value travels to Rust once and never back ("saved" only). `template`: a new check prefilled from another one
// ("Use as Template") – everything but the id and the saved login value, which a copy never takes over. `folder`: the
// folder a new check starts in (New Check of a folder – ADR 0058 addendum 2026-12-19).
import { computed, onMounted, ref } from "vue";
import { api, type CertState, type CheckDraft, type DependencyOption, type MonitorAuthKind, type MonitorRuleDraft, type MonitorShowFrom, type MonitorTestResult } from "../../lib/api";
import { CONDITIONS, STATE_LOOK } from "../../lib/monitorLevels";
import { SHOW_FROM_TITLE } from "../../lib/monitorFolders";
import { storeName } from "../../lib/platform";
import { LEVELS, useMonitor } from "../../stores/monitor";
import CertificateRows from "../servers/CertificateRows.vue";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import PasswordInput from "../ui/PasswordInput.vue";
import SearchSelect, { type SearchOption } from "../ui/SearchSelect.vue";

const props = defineProps<{ id: string | null; template?: string | null; folder?: string | null }>();
const emit = defineEmits<{ close: []; saved: [id: string] }>();

const draft = ref<CheckDraft | null>(null);
const deps = ref<DependencyOption[]>([]);
const secret = ref("");
const userId = ref("");
const certPass = ref("");
const certState = ref<CertState | null>(null);
const error = ref<string | null>(null);
const saving = ref(false);
const testing = ref(false);
const test = ref<MonitorTestResult | null>(null);

onMounted(async () => {
  try {
    const [d, list] = await Promise.all([api.monitorDraft(props.id ?? props.template ?? null), api.monitorDependencies()]);
    // a copy: empty id = a new check on save; it starts active like any new check
    draft.value = props.template && !props.id ? { ...d, id: "", name: `${d.name} (copy)`, active: true, secretSaved: false } : d;
    if (!props.id && !props.template && props.folder) draft.value.folder = props.folder;
    deps.value = list;
  } catch (e) {
    error.value = String(e);
  }
});

const mon = useMonitor();
const folders = computed(() => mon.view?.folders ?? []);
const currentFolder = computed(() => folders.value.find((f) => f.id === draft.value?.folder) ?? null);
/** The check's own "always show" – "" = the folder's. */
const showFrom = computed<MonitorShowFrom | "">({
  get: () => draft.value?.showFrom ?? "",
  set: (v) => {
    if (draft.value) draft.value.showFrom = v || null;
  },
});
const SHOW_CHOICES: MonitorShowFrom[] = ["never", "notice", "warning", "failure", "blocker", "always"];

const KIND_TITLE: Record<DependencyOption["kind"], string> = { forward: "forward", database: "database", mcp: "MCP server" };
const depOptions = computed<SearchOption[]>(() => {
  const list: SearchOption[] = deps.value.map((d) => ({
    value: `${d.connection}/${d.module}`,
    label: d.label,
    detail: `${KIND_TITLE[d.kind]}${d.port ? ` · port ${d.port}` : ""}`,
    group: d.group || "other",
  }));
  // a dependency that no longer exists stays visible (broken) until another is chosen
  const cur = draft.value?.dependency;
  if (cur && !list.some((o) => o.value === `${cur.connection}/${cur.module}`)) {
    list.unshift({ value: `${cur.connection}/${cur.module}`, label: cur.label, detail: "no longer exists", group: "broken" });
  }
  return list;
});
const depValue = computed<string | null>({
  get: () => (draft.value?.dependency ? `${draft.value.dependency.connection}/${draft.value.dependency.module}` : null),
  set: (v) => {
    if (!draft.value) return;
    const d = deps.value.find((x) => `${x.connection}/${x.module}` === v);
    draft.value.dependency = d ? { connection: d.connection, module: d.module, label: d.label } : v ? draft.value.dependency : null;
    if (d && !draft.value.url.includes("{port}") && /^https?:\/\/(127\.0\.0\.1|localhost)(:\d+)?/.test(draft.value.url)) {
      draft.value.url = draft.value.url.replace(/^(https?:\/\/[^/:]+)(:\d+)?/, "$1:{port}");
    }
  },
});

const INTERVALS = [30, 60, 120, 300, 600, 900, 1800, 3600, 21600, 86400];
const intervalLabel = (s: number) => (s < 60 ? `${s} s` : s < 3600 ? `${s / 60} min` : `${s / 3600} h`);
const TIMEOUTS = [5, 10, 20, 30, 60];

/** The module logins without a browser – a check runs in the background (ADR 0070). */
const KINDS: { value: MonitorAuthKind; label: string }[] = [
  { value: "none", label: "None" },
  { value: "api-key", label: "API key" },
  { value: "bearer", label: "Bearer token" },
  { value: "basic", label: "Basic (user + password)" },
  { value: "digest", label: "Digest" },
  { value: "ntlm", label: "NTLM" },
  { value: "negotiate", label: "Kerberos (Negotiate)" },
  { value: "oauth-client", label: "OAuth client credentials" },
  { value: "aws-sigv4", label: "AWS Signature V4" },
];
const secretLabel = computed(() => {
  switch (draft.value?.auth.kind) {
    case "api-key": return "API key";
    case "bearer": return "Token";
    case "basic": case "digest": case "ntlm": return "Password";
    case "oauth-client": return "Client secret";
    case "aws-sigv4": return "Secret access key";
    default: return "";
  }
});
/** The second value: AWS access key id, or the user name when the check names none (saved on this device). */
const idLabel = computed(() => {
  const a = draft.value?.auth;
  if (a?.kind === "aws-sigv4") return "Access key id";
  return "";
});
const usesUser = computed(() => ["basic", "digest", "ntlm"].includes(draft.value?.auth.kind ?? ""));
const needsPass = computed(() => !!draft.value?.auth.mtls && !!certState.value?.certificate?.needsPass);
const savedPlaceholder = computed(() => (draft.value?.secretSaved ? "saved – type to replace" : props.template ? "enter again – a copy never takes it over" : "not saved yet"));

function addRule() {
  draft.value?.rules.push({ level: "warning", when: "text-contains", value: "" });
}
function removeRule(i: number) {
  draft.value?.rules.splice(i, 1);
}
const needs = (r: MonitorRuleDraft) => CONDITIONS.find((c) => c.value === r.when) ?? CONDITIONS[0]!;

/** Problems the form can see itself; Rust checks again. */
const problem = computed(() => {
  const d = draft.value;
  if (!d) return null;
  if (!d.name.trim()) return "Give the check a name.";
  if (!/^https?:\/\/[^\s/?#]+/.test(d.url.trim())) return "The URL must start with http:// or https:// and name a host.";
  if (d.url.includes("{port}") && !d.dependency) return "{port} needs a module the check depends on.";
  if (d.timeout >= d.interval) return "The timeout must be shorter than the interval.";
  if (usesUser.value && (!d.auth.user.trim() || d.auth.user.includes(":"))) return "Enter the user name (without “:”).";
  if (d.auth.kind === "oauth-client" && (!d.auth.tokenUrl.trim() || !d.auth.clientId.trim())) return "Enter the token URL and the client id.";
  if (d.auth.kind === "api-key" && !d.auth.keyName.trim()) return "Enter the name of the key (header, query or cookie).";
  if (d.auth.kind === "aws-sigv4" && (!d.auth.region.trim() || !d.auth.service.trim())) return "Enter the AWS region and service.";
  for (const r of d.rules) {
    const n = needs(r).needs;
    if (n !== "none" && !r.value.trim()) return `“${needs(r).label}” needs a value.`;
  }
  return null;
});

async function save() {
  if (!draft.value || problem.value) return;
  saving.value = true;
  error.value = null;
  try {
    const id = await api.monitorSave(draft.value, secret.value || null, userId.value || null, certPass.value || null);
    emit("saved", id);
  } catch (e) {
    error.value = String(e);
  } finally {
    saving.value = false;
  }
}
async function runTest() {
  if (!draft.value) return;
  testing.value = true;
  test.value = null;
  try {
    test.value = await api.monitorTest(draft.value, secret.value || null, userId.value || null, certPass.value || null);
  } catch (e) {
    test.value = { state: "error", summary: String(e), matched: [] };
  } finally {
    testing.value = false;
  }
}
const testLook = computed(() => (test.value && test.value.state !== "error" ? STATE_LOOK[test.value.state] : null));
</script>

<template>
  <Modal :title="id ? 'Edit Check' : template ? 'New Check from Template' : 'New Check'" :width="620" escape @close="emit('close')">
    <p v-if="!draft && error" class="red">{{ error }}</p>
    <div v-else-if="draft" class="form">
      <div class="grid">
        <span class="lbl">Name</span>
        <input v-model="draft.name" placeholder="e.g. Shop checkout" />

        <template v-if="folders.length">
          <span class="lbl">Folder</span>
          <div class="row">
            <select v-model="draft.folder">
              <option :value="null">No folder</option>
              <option v-for="f in folders" :key="f.id" :value="f.id">{{ f.name }}</option>
            </select>
            <span class="muted">always show</span>
            <select v-model="showFrom" :disabled="!draft.folder" v-tip="'Shown under the folder line while the folder is collapsed – in Monitor and the menu bar panel'">
              <option value="">Folder default{{ currentFolder ? ` (${SHOW_FROM_TITLE[currentFolder.showFrom].toLowerCase()})` : "" }}</option>
              <option v-for="v in SHOW_CHOICES" :key="v" :value="v">{{ SHOW_FROM_TITLE[v] }}</option>
            </select>
          </div>
        </template>

        <span class="lbl">Depends on</span>
        <div class="col">
          <SearchSelect v-model="depValue" :options="depOptions" empty-label="Nothing – direct request" placeholder="Search modules – a|b finds either" />
          <span class="muted small">Runs only while that module's tunnel is connected – a check never opens a tunnel. <code>{port}</code> in the URL is its local port.</span>
        </div>

        <span class="lbl">URL</span>
        <input v-model="draft.url" class="mono" spellcheck="false" placeholder="https://status.example.com/" />

        <span class="lbl">Every</span>
        <div class="row">
          <select v-model.number="draft.interval">
            <option v-for="s in INTERVALS" :key="s" :value="s">{{ intervalLabel(s) }}</option>
          </select>
          <span class="muted">timeout</span>
          <select v-model.number="draft.timeout">
            <option v-for="s in TIMEOUTS" :key="s" :value="s">{{ s }} s</option>
          </select>
          <label class="check"><input v-model="draft.active" type="checkbox" />Active</label>
        </div>

        <span class="lbl">Login</span>
        <div class="col">
          <div class="row">
            <select v-model="draft.auth.kind">
              <option v-for="k in KINDS" :key="k.value" :value="k.value">{{ k.label }}</option>
            </select>
            <label class="check" v-tip="'A client certificate, with any login – chosen on this computer, never exported'"><input v-model="draft.auth.mtls" type="checkbox" />Client certificate</label>
          </div>
          <div v-if="draft.auth.kind === 'api-key'" class="row wide">
            <span class="muted">Key</span>
            <select v-model="draft.auth.keyIn" class="short">
              <option value="">in a header</option>
              <option value="query">in the query</option>
              <option value="cookie">in a cookie</option>
            </select>
            <input v-model="draft.auth.keyName" placeholder="name, e.g. X-Api-Key" />
          </div>
          <div v-if="usesUser" class="row wide"><span class="muted">User</span><input v-model="draft.auth.user" /></div>
          <template v-if="draft.auth.kind === 'oauth-client'">
            <div class="row wide"><span class="muted">Token URL</span><input v-model="draft.auth.tokenUrl" class="mono" placeholder="https://login.example.com/oauth/token" /></div>
            <div class="row wide"><span class="muted">Client id</span><input v-model="draft.auth.clientId" /><span class="muted">Scopes</span><input v-model="draft.auth.scope" placeholder="optional" /></div>
          </template>
          <div v-if="draft.auth.kind === 'aws-sigv4'" class="row wide">
            <span class="muted">Region</span><input v-model="draft.auth.region" placeholder="eu-central-1" class="short" />
            <span class="muted">Service</span><input v-model="draft.auth.service" placeholder="execute-api" class="short" />
          </div>
          <div v-if="idLabel" class="row wide">
            <span class="muted">{{ idLabel }}</span>
            <input v-model="userId" autocomplete="off" :placeholder="savedPlaceholder" />
          </div>
          <div v-if="secretLabel" class="row wide">
            <span class="muted">{{ secretLabel }}</span>
            <PasswordInput v-model="secret" autocomplete="off" :placeholder="savedPlaceholder" />
          </div>
          <template v-if="draft.auth.mtls">
            <CertificateRows v-if="draft.id && id" owner="monitor" :owner-key="draft.id" :mtls="true" plain @state="certState = $event" />
            <span v-else class="muted small">Save the check first, then choose its certificate here.</span>
            <div v-if="needsPass" class="row wide">
              <span class="muted">Passphrase</span>
              <PasswordInput v-model="certPass" autocomplete="off" placeholder="of the certificate file" />
            </div>
          </template>
          <span v-if="draft.auth.kind !== 'none' || draft.auth.mtls" class="muted small">Saved in the {{ storeName() }} – never exported. It is sent only to this URL's host{{ draft.auth.kind === 'oauth-client' ? ' and the token URL' : '' }}.</span>
        </div>
      </div>

      <div class="section">Rules <span class="muted small">– the highest matching level wins; text is the visible page text, case-insensitive</span></div>
      <div v-for="(r, i) in draft.rules" :key="i" class="rule">
        <span class="lvl-icon"><Icon :name="STATE_LOOK[r.level].icon" :style="{ color: STATE_LOOK[r.level].color }" /></span>
        <select v-model="r.level" class="lvl">
          <option v-for="l in LEVELS" :key="l" :value="l">{{ STATE_LOOK[l].title }}</option>
        </select>
        <select v-model="r.when" class="when" @change="r.value = ''">
          <option v-for="c in CONDITIONS" :key="c.value" :value="c.value">{{ c.label }}</option>
        </select>
        <input
          v-if="needs(r).needs !== 'none'"
          v-model="r.value"
          class="value"
          :placeholder="needs(r).placeholder"
          v-tip="needs(r).needs === 'words' ? 'Several words separated by commas – any of them' : null"
        />
        <span v-else class="value muted small">no value</span>
        <span class="muted small unit">{{ needs(r).unit ?? "" }}</span>
        <button class="icon-btn grey" aria-label="Remove rule" v-tip="'Remove rule'" @click="removeRule(i)"><Icon name="x" /></button>
      </div>
      <div class="row">
        <button class="link" @click="addRule"><Icon name="plus" />Add Rule</button>
        <span v-if="!draft.rules.some((r) => r.when === 'unreachable')" class="muted small">Without an “Unreachable” rule an unreachable page counts as Failure.</span>
      </div>

      <div class="section">Notifications and AI assistants</div>
      <div class="grid">
        <span class="lbl">Notify</span>
        <div class="row">
          <label class="check"><input v-model="draft.notify.enabled" type="checkbox" />On</label>
          <select v-model="draft.notify.from" :disabled="!draft.notify.enabled">
            <option v-for="l in LEVELS" :key="l" :value="l">from {{ STATE_LOOK[l].title }}</option>
          </select>
          <span class="muted">after</span>
          <select v-model.number="draft.notify.after" :disabled="!draft.notify.enabled">
            <option v-for="n in [1, 2, 3, 5, 10]" :key="n" :value="n">{{ n }}</option>
          </select>
          <span class="muted">check(s) in a row</span>
          <label class="check" :class="{ disabled: !draft.notify.enabled }"><input v-model="draft.notify.recovery" type="checkbox" :disabled="!draft.notify.enabled" />When OK again</label>
        </div>
        <span class="lbl">MCP</span>
        <div class="col">
          <select v-model="draft.mcp">
            <option value="off">Off – hidden from AI assistants</option>
            <option value="status">Status only</option>
            <option value="content">Status + page text</option>
          </select>
          <span class="muted small">Needs MCP and AI Assistants → Access → Monitor. Page text = visible text of the last check (≤ 100 KB), never headers or cookies.</span>
        </div>
      </div>

      <div class="row testrow">
        <button class="btn" :disabled="testing || !!problem" @click="runTest"><Icon name="play" />Test Now</button>
        <span v-if="testing" class="muted">Checking…</span>
        <span v-else-if="test" class="row grow" :style="{ color: testLook?.color ?? 'var(--red)' }">
          <Icon :name="testLook?.icon ?? 'xCircle'" />
          <span class="selectable ellipsis">{{ testLook ? `${testLook.title} – ` : "" }}{{ test.summary }}</span>
        </span>
      </div>
      <p v-if="problem && (draft.name || id)" class="red small">{{ problem }}</p>
      <p v-if="error" class="red small selectable">{{ error }}</p>
    </div>
    <template #footer>
      <span class="spacer" />
      <button class="btn" @click="emit('close')">Cancel</button>
      <button class="btn primary" :disabled="!draft || !!problem || saving" @click="save">{{ id ? "Save" : "Add" }}</button>
    </template>
  </Modal>
</template>

<style scoped>
.form { display: flex; flex-direction: column; gap: 8px; }
.grid { display: grid; grid-template-columns: 82px 1fr; gap: 8px 12px; align-items: baseline; }
.lbl { text-align: right; }
.col { display: flex; flex-direction: column; gap: 5px; align-items: stretch; min-width: 0; }
.col > select { align-self: flex-start; }
.wide input { flex: 1; min-width: 0; }
.wide .password-input { flex: 1; }
.section { font-weight: 600; margin-top: 8px; padding-top: 8px; border-top: 0.5px solid var(--line); }
.rule { display: grid; grid-template-columns: 18px 100px 170px 1fr 34px 22px; gap: 6px; align-items: center; }
.lvl-icon { display: inline-flex; justify-content: center; }
.value { min-width: 0; }
.unit { text-align: left; }
.testrow { margin-top: 6px; }
.disabled { opacity: 0.5; }
code { font-family: var(--mono); font-size: 11px; }
</style>
