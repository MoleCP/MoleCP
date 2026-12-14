<script setup lang="ts">
// Master key of the secrets file (ADR 0043, addendum 2026-11-30): it lives in the Keychain / secret store; "Show
// Master Key" (after Touch ID / the system's confirmation – the only secret the UI ever shows) lets the user keep a
// backup copy in a password manager; recovery with a typed key or discarding a file whose key is lost. The key is kept
// only in this component while shown.
import { computed, ref } from "vue";
import { api, type SecretsStatus } from "../../lib/api";
import { isMac, isWindows, storeName } from "../../lib/platform";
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

/** Linux: the Secret Service is whatever the desktop runs – name the one serving it, so nobody looks in the wrong
 *  place (a KeePassXC user sees KeePassXC's dialog on unlock, not "the keyring"). */
const storeText = () => {
  if (isMac()) return "your login Keychain";
  if (isWindows()) return "Windows Credential Manager (MoleCP/master-key)";
  const p = vault.value.provider;
  return p ? `${p} (the system secret store)` : "the system secret store (GNOME Keyring, KWallet or KeePassXC – whichever your desktop runs; not running right now)";
};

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
</script>

<template>
  <SettingsRow label="Master key">
    <template v-if="vault.needsRecovery">
      <span class="red selectable">{{ vault.problem }}</span>
      <div class="row">
        <input v-model="recoveryKey" class="mono grow" placeholder="MCPK1-…" spellcheck="false" autocomplete="off" />
        <button class="btn primary" :disabled="busy || !recoveryKey.trim()" @click="recover"><Icon name="key" />Unlock with Key</button>
      </div>
      <span class="muted small">The copy from your password manager (or noted when you showed it). It is saved in {{ storeText() }} again; saved values stay untouched until it matches.</span>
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
        Saved values are encrypted in <span class="mono selectable">{{ vault.file }}</span>. The master key is kept in {{ storeText() }}.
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
      <span class="muted small">Optional backup: copy it into your password manager. With it, saved values can be recovered after a new {{ storeName() }} or on another computer (“Unlock with Key”).</span>
    </template>
    <span v-if="busy" class="muted small">Working… (the system may be asking)</span>
    <span v-if="error" class="red selectable">{{ error }}</span>
  </SettingsRow>
</template>

<style scoped>
.key { word-break: break-all; max-width: 520px; }
</style>
