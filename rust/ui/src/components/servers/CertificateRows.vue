<script setup lang="ts">
// The Certificate / Key / Own CA rows of a login (ADR 0070) – Connections → an API / MCP module → Your settings →
// Login, AI Assistants → Sources → APIs and a Monitor check's login. A certificate comes from a file (.p12 / .pfx /
// PEM – recognized by content, nothing to convert), the macOS Keychain or the Windows certificate store; the own CA
// from a file or the Keychain. Only public certificate details reach this view – never a key or a passphrase.
import { computed, ref, watch } from "vue";
import { api, type CertOwner, type CertPart, type CertSource, type CertState, type CertStoreEntry, type CertValidity, type CertView } from "../../lib/api";
import { phraseQuery } from "../../lib/search";
import FormRow from "../ui/FormRow.vue";
import Icon from "../ui/Icon.vue";
import MenuButton, { type MenuItem } from "../ui/MenuButton.vue";
import Modal from "../ui/Modal.vue";
import Spinner from "../ui/Spinner.vue";

const props = defineProps<{ owner: CertOwner; ownerKey: string; mtls: boolean; plain?: boolean }>();
const emit = defineEmits<{ state: [CertState | null] }>();

const state = ref<CertState | null>(null);
const error = ref<string | null>(null);
const busy = ref<string | null>(null);

async function load() {
  try {
    state.value = await api.certState(props.owner, props.ownerKey);
    error.value = null;
  } catch (e) {
    state.value = null;
    error.value = String(e);
  }
  emit("state", state.value);
}
watch(() => [props.owner, props.ownerKey], () => void load(), { immediate: true });
defineExpose({ load });

async function run(what: string, f: () => Promise<CertState>) {
  busy.value = what;
  error.value = null;
  try {
    state.value = await f();
    emit("state", state.value);
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = null;
  }
}
const choose = (part: CertPart, source: CertSource, id: string | null = null) =>
  run(part, () => api.certChoose(props.owner, props.ownerKey, part, source, id));

const storeLabel = computed(() => (state.value?.store === "certStore" ? "Certificate Store" : "Keychain"));
function menu(part: "certificate" | "ca"): MenuItem[] {
  const store = state.value?.store;
  // Windows' curl can't use a certificate file – the store is the way there (the own CA may still be a file)
  const items: MenuItem[] =
    part === "certificate" && state.value?.files === false
      ? []
      : [{ label: "File…", icon: "folder", action: () => void choose(part, "file") }];
  if (store === "keychain" || (store === "certStore" && part === "certificate"))
    items.push({ label: `From ${storeLabel.value}…`, icon: store === "keychain" ? "key" : "shield", action: () => void openPicker(part) });
  return items;
}

// ---- picker (Keychain / certificate store)
const picker = ref<{ part: "certificate" | "ca"; entries: CertStoreEntry[] | null; error: string | null } | null>(null);
const search = ref("");
const selected = ref<CertStoreEntry | null>(null);
async function openPicker(part: "certificate" | "ca") {
  picker.value = { part, entries: null, error: null };
  search.value = "";
  selected.value = null;
  try {
    picker.value.entries = await api.certStoreList(part);
  } catch (e) {
    picker.value.error = String(e);
  }
}
const shown = computed(() => {
  const q = phraseQuery(search.value);
  return (picker.value?.entries ?? []).filter((e) => q.matches(e.info.name, e.info.issuer, e.info.subject));
});
function take() {
  const p = picker.value;
  const e = selected.value;
  if (!p || !e) return;
  picker.value = null;
  const source: CertSource = state.value?.store === "certStore" ? "certStore" : "keychain";
  void choose(p.part, source, source === "certStore" ? e.thumbprint : e.info.sha256);
}

// ---- texts
const day = (unix: number) => new Date(unix * 1000).toISOString().slice(0, 10);
function validityText(v: CertValidity | null, until: number): string {
  if (!v) return "";
  switch (v.state) {
    case "expired": return `expired ${day(until)}`;
    case "notYetValid": return "not valid yet";
    case "expiring": return `valid until ${day(until)} – ${v.days} days left`;
    default: return `valid until ${day(until)}`;
  }
}
const validityClass = (v: CertValidity | null) => (v?.state === "expired" || v?.state === "notYetValid" ? "red" : v?.state === "expiring" ? "orange" : "muted");
const sourceText = (c: CertView) => (c.source === "file" ? c.file ?? "file" : c.source === "certStore" ? "Certificate Store" : "Keychain");
const sourceIcon = (c: CertView) => (c.source === "file" ? "folder" : c.source === "certStore" ? "shield" : "key");
const cert = computed(() => state.value?.certificate ?? null);
const ca = computed(() => state.value?.ca ?? null);
const showKey = computed(() => !!cert.value && cert.value.source === "file" && (cert.value.needsKey || !!cert.value.keyPath));
</script>

<template>
  <component :is="plain ? 'div' : FormRow" v-if="mtls" :label="plain ? undefined : 'Certificate'" :class="{ prow: plain }">
    <span v-if="plain" class="muted">Certificate:</span>
    <template v-if="cert">
      <span class="cert grow">
        <Icon name="cert" :size="13" />
        <span class="ellipsis selectable">
          <b>{{ cert.info?.name ?? cert.file ?? "certificate" }}</b>
          <span v-if="cert.info" class="muted"> · {{ cert.info.issuer }}</span>
          <span v-if="cert.info" :class="validityClass(cert.validity)"> · {{ validityText(cert.validity, cert.info.notAfter) }}</span>
        </span>
        <span class="src" v-tip="cert.path ?? undefined"><Icon :name="sourceIcon(cert)" :size="10" />{{ sourceText(cert) }}</span>
      </span>
    </template>
    <span v-else class="muted grow">not chosen<template v-if="state?.files === false"> – import a .p12 / .pfx into your certificate store (double-click it), then choose it here</template></span>
    <Spinner v-if="busy === 'certificate'" :size="10" />
    <MenuButton :items="menu('certificate')" button-class="link small" align="left" :disabled="busy !== null">Choose…</MenuButton>
    <button v-if="cert" class="link small" :disabled="busy !== null" @click="choose('certificate', 'none')">Remove</button>
  </component>
  <component :is="plain ? 'div' : FormRow" v-if="mtls && cert?.problem" :class="{ prow: plain }">
    <span class="small row" :class="cert.problem.includes('passphrase') ? 'orange' : 'red'"><Icon name="warning" :size="12" />{{ cert.problem }}</span>
  </component>
  <component :is="plain ? 'div' : FormRow" v-if="mtls && showKey" :label="plain ? undefined : 'Key'" :class="{ prow: plain }">
    <span v-if="plain" class="muted">Key:</span>
    <span v-if="cert?.keyPath" class="selectable mono grow ellipsis small" v-tip="cert.keyPath">{{ cert.keyPath.split(/[\\/]/).pop() }}</span>
    <span v-else class="orange grow small">The certificate file holds no key – choose the key file</span>
    <button class="link small" :disabled="busy !== null" @click="choose('key', 'file')">Choose…</button>
    <button v-if="cert?.keyPath" class="link small" :disabled="busy !== null" @click="choose('key', 'none')">Remove</button>
  </component>
  <component :is="plain ? 'div' : FormRow" v-if="mtls && cert?.source === 'keychain'" :class="{ prow: plain }">
    <label class="check small" v-tip="'Off: macOS asks once per app run. On: the exported certificate and key are sealed in MoleCP\'s saved values – macOS asks only once'">
      <input type="checkbox" :checked="cert.keepCopy === true" :disabled="busy !== null || cert.keepCopy === null" @change="run('copy', () => api.certKeepCopy(owner, ownerKey, ($event.target as HTMLInputElement).checked))" />
      Keep a copy in MoleCP's saved values<span v-if="cert.keepCopy === null" class="muted"> (locked)</span>
    </label>
    <Spinner v-if="busy === 'copy'" :size="10" />
  </component>
  <component :is="plain ? 'div' : FormRow" :label="plain ? undefined : 'Own CA'" :class="{ prow: plain }">
    <span v-if="plain" class="muted">Own CA:</span>
    <span v-if="ca" class="cert grow">
      <Icon name="shield" :size="13" />
      <span class="ellipsis selectable">
        <b>{{ ca.info?.name ?? ca.file }}</b>
        <span v-if="ca.info" :class="validityClass(ca.validity)"> · {{ validityText(ca.validity, ca.info.notAfter) }}</span>
        <span v-if="ca.problem" class="red"> · {{ ca.problem }}</span>
      </span>
      <span class="src" v-tip="ca.path ?? undefined"><Icon :name="sourceIcon(ca)" :size="10" />{{ sourceText(ca) }}</span>
    </span>
    <span v-else class="muted grow small">system certificates</span>
    <Spinner v-if="busy === 'ca'" :size="10" />
    <MenuButton :items="menu('ca')" button-class="link small" align="left" :disabled="busy !== null" tip="For an internal TLS certificate – the check is never switched off">Choose…</MenuButton>
    <button v-if="ca" class="link small" :disabled="busy !== null" @click="choose('ca', 'none')">Remove</button>
  </component>
  <component :is="plain ? 'div' : FormRow" v-if="error" :class="{ prow: plain }"><span class="small red selectable">{{ error }}</span></component>

  <Modal v-if="picker" :title="picker.part === 'ca' ? `CA from the ${storeLabel}` : `Certificate from the ${storeLabel}`" :width="520" escape @close="picker = null">
    <input v-model="search" class="search" placeholder="Search name or issuer ( | for alternatives)" autocomplete="off" />
    <div class="list">
      <div v-if="picker.error" class="red small pad">{{ picker.error }}</div>
      <div v-else-if="!picker.entries" class="muted small pad"><Spinner :size="10" /> Reading the {{ storeLabel }}…</div>
      <div v-else-if="!shown.length" class="muted small pad">{{ picker.entries.length ? "Nothing matches the search" : picker.part === "ca" ? "No trusted CA certificates found" : "No certificates with a key found" }}</div>
      <div
        v-for="e in shown"
        :key="e.info.sha256"
        class="entry"
        :class="{ off: !!e.unusable, sel: selected === e }"
        @click="e.unusable ? undefined : (selected = e)"
        @dblclick="e.unusable ? undefined : ((selected = e), take())"
      >
        <Icon :name="e.place.toLowerCase().includes('card') ? 'card' : picker.part === 'ca' ? 'shield' : 'cert'" :size="15" />
        <div class="grow ellipsis">
          <div class="ellipsis"><b>{{ e.info.name }}</b></div>
          <div class="small ellipsis" :class="selected === e ? '' : 'muted'">
            {{ e.info.issuer }} · <span :class="selected === e ? '' : validityClass(e.validity)">{{ validityText(e.validity, e.info.notAfter) }}</span>
            <span v-if="e.unusable"> · {{ e.unusable }}</span>
          </div>
        </div>
        <span class="small" :class="selected === e ? '' : 'muted'">{{ e.place }}</span>
      </div>
    </div>
    <p v-if="picker.part === 'certificate' && state?.store === 'keychain'" class="muted small">
      When MoleCP uses the certificate for the first time in an app run, macOS asks whether MoleCP may use its key.
    </p>
    <template #footer>
      <button class="btn" @click="picker = null">Cancel</button>
      <button class="btn primary" :disabled="!selected" @click="take()"><Icon name="check" />Choose</button>
    </template>
  </Modal>
</template>

<style scoped>
.prow { display: flex; align-items: center; gap: 8px; min-height: 26px; flex-wrap: wrap; font-size: 12px; }
.cert { display: inline-flex; align-items: center; gap: 6px; min-width: 0; font-size: 12px; }
.src { display: inline-flex; align-items: center; gap: 3px; flex: none; padding: 1px 6px; border-radius: 9px; background: var(--accent-soft); color: var(--muted); font-size: 10.5px; }
.grow { flex: 1; min-width: 0; }
.row { display: inline-flex; align-items: center; gap: 4px; }
.search { width: 100%; margin-bottom: 8px; }
.list { border: 0.5px solid var(--line-strong); border-radius: 6px; max-height: 320px; overflow: auto; }
.entry { display: flex; align-items: center; gap: 10px; padding: 6px 10px; cursor: default; }
.entry + .entry { border-top: 0.5px solid var(--line); }
.entry.sel { background: var(--row-select); }
.entry.off { opacity: 0.45; }
.pad { padding: 10px; }
</style>
