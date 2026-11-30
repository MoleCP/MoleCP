<script setup lang="ts">
// Master key of the secrets file (ADR 0043): where it lives (secret store or a password manager), "Show Master Key"
// (after Touch ID / the system's confirmation – the only secret the UI ever shows), recovery with a typed key or
// discarding a file whose key is lost. The key is kept only in this component while shown.
import { computed, ref, watch } from "vue";
import { api, type SecretKeyKind, type SecretKeySource, type SecretsStatus } from "../../lib/api";
import { isMac, storeName } from "../../lib/platform";
import Icon from "../ui/Icon.vue";
import SettingsRow from "./SettingsRow.vue";

const props = defineProps<{ status: SecretsStatus }>();
const emit = defineEmits<{ status: [SecretsStatus] }>();

const vault = computed(() => props.status.vault);
const shown = ref<string | null>(null);
const busy = ref(false);
const error = ref<string | null>(null);
const recoveryKey = ref("");
const discardAsked = ref(false);

const kinds: { kind: SecretKeyKind; label: string; hint: string }[] = [
  { kind: "secretStore", label: "", hint: "" },
  { kind: "onePassword", label: "1Password (op)", hint: "op://Private/MoleCP/password" },
  { kind: "protonPass", label: "Proton Pass (pass-cli)", hint: "pass://Personal/MoleCP/password" },
  { kind: "bitwarden", label: "Bitwarden (rbw)", hint: "MoleCP" },
  { kind: "custom", label: "Other command", hint: "" },
];
const kindLabel = (k: SecretKeyKind) => (k === "secretStore" ? (isMac() ? "Keychain" : "Secret store") : kinds.find((x) => x.kind === k)?.label ?? k);

const draft = ref<SecretKeySource>({ kind: "secretStore", reference: "", command: [] });
const commandText = ref("");
function reset() {
  draft.value = { ...vault.value.source, command: [...vault.value.source.command] };
  commandText.value = vault.value.source.command.join("\n");
}
watch(() => vault.value.source, reset, { immediate: true });
const changed = computed(
  () =>
    draft.value.kind !== vault.value.source.kind ||
    draft.value.reference.trim() !== vault.value.source.reference ||
    (draft.value.kind === "custom" && commandText.value.trim() !== vault.value.source.command.join("\n")),
);

async function act(f: () => Promise<SecretsStatus | void>) {
  busy.value = true;
  try {
    const s = await f();
    if (s) emit("status", s);
    error.value = null;
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}
const show = () =>
  act(async () => {
    shown.value = (await api.secretsMasterKey()).key;
  });
const hide = () => {
  shown.value = null;
};
const recover = () =>
  act(async () => {
    const s = await api.secretsRecover(recoveryKey.value);
    recoveryKey.value = "";
    return s;
  });
const discard = () =>
  act(async () => {
    discardAsked.value = false;
    return api.secretsDiscard();
  });
const useSource = () =>
  act(() =>
    api.secretsKeySource({
      kind: draft.value.kind,
      reference: draft.value.kind === "custom" ? "" : draft.value.reference.trim(),
      command: draft.value.kind === "custom" ? commandText.value.split("\n").map((l) => l.trim()).filter((l) => l) : [],
    }),
  );
const hint = computed(() => kinds.find((k) => k.kind === draft.value.kind)?.hint ?? "");
</script>

<template>
  <SettingsRow label="Master key">
    <template v-if="vault.needsRecovery">
      <span class="red selectable">{{ vault.problem }}</span>
      <div class="row">
        <input v-model="recoveryKey" class="mono grow" placeholder="MCPK1-…" spellcheck="false" autocomplete="off" />
        <button class="btn primary" :disabled="busy || !recoveryKey.trim()" @click="recover"><Icon name="key" />Unlock with Key</button>
      </div>
      <span class="muted small">The key saved in your password manager (or noted when you showed it). Saved values stay untouched until it matches.</span>
      <div v-if="vault.state === 'commandFailed'" class="row">
        <button class="btn" :disabled="busy" @click="act(api.secretsShowEntries)"><Icon name="refresh" />Try Again</button>
        <span class="muted small">After unlocking or fixing the entry in your password manager ({{ kindLabel(vault.source.kind) }}).</span>
      </div>
      <div class="row">
        <button v-if="!discardAsked" class="btn" :disabled="busy" @click="discardAsked = true"><Icon name="trash" />Discard Saved Values…</button>
        <template v-else>
          <span class="red">Discard every saved password, passphrase and PIN? This cannot be undone.</span>
          <button class="btn danger" :disabled="busy" @click="discard"><Icon name="trash" />Discard</button>
          <button class="btn" @click="discardAsked = false"><Icon name="x" />Cancel</button>
        </template>
      </div>
    </template>
    <template v-else>
      <span class="muted">
        Saved values are encrypted in <span class="mono selectable">{{ vault.file }}</span>. The master key is kept in:
        <b>{{ kindLabel(vault.source.kind) }}</b>.
      </span>
      <span v-if="vault.problem" class="red selectable">{{ vault.problem }}</span>
      <div v-if="shown" class="row">
        <span class="mono selectable key">{{ shown }}</span>
        <button class="icon-btn" v-tip="'Copy the master key'" aria-label="Copy the master key" @click="api.copyText(shown!)"><Icon name="copy" /></button>
        <button class="icon-btn" v-tip="'Hide'" aria-label="Hide the master key" @click="hide"><Icon name="eyeOff" /></button>
      </div>
      <div v-else class="row">
        <button class="btn" :disabled="busy || vault.state === 'unavailable'" v-tip="isMac() ? 'Touch ID or your Mac password is required' : 'You confirm first'" @click="show"><Icon name="eye" />Show Master Key</button>
      </div>
      <span class="muted small">Keep a copy in your password manager: with it, saved values can be recovered after a new {{ storeName() }} or on another computer.</span>

      <div class="row">
        <select v-model="draft.kind" :disabled="busy">
          <option v-for="k in kinds" :key="k.kind" :value="k.kind">{{ kindLabel(k.kind) }}</option>
        </select>
        <input v-if="draft.kind !== 'secretStore' && draft.kind !== 'custom'" v-model="draft.reference" class="mono grow" :placeholder="hint" spellcheck="false" />
        <button class="btn" :disabled="busy || !changed" @click="useSource"><Icon name="check" />Use</button>
        <button v-if="changed" class="btn" :disabled="busy" @click="reset"><Icon name="undo" />Revert</button>
      </div>
      <textarea v-if="draft.kind === 'custom'" v-model="commandText" class="mono cmd" rows="3" placeholder="Program (full path), then one argument per line" spellcheck="false" />
      <span v-if="draft.kind !== 'secretStore'" class="muted small">
        MoleCP runs this command once per app start (never through a shell); your password manager may ask you to unlock it. Save the master key there
        first – switching checks that the command prints the same key, then removes it from the {{ storeName() }}.
      </span>
      <span v-else-if="vault.source.kind !== 'secretStore'" class="muted small">Switching back saves the key in the {{ storeName() }} again.</span>
    </template>
    <span v-if="busy" class="muted small">Working… (your password manager or the system may be asking)</span>
    <span v-if="error" class="red selectable">{{ error }}</span>
  </SettingsRow>
</template>

<style scoped>
.key { word-break: break-all; max-width: 520px; }
.cmd { width: 100%; max-width: 520px; }
</style>
