<script setup lang="ts">
// Keychain / Secrets tab: auto-fill, timeout lock, values unlocked in this session, saved entries (names only –
// listed only after "Show Entries" unless already read in this app run), pinned host keys.
import { onBeforeUnmount, onMounted, ref } from "vue";
import { api, type SecretKind, type SecretsStatus } from "../../lib/api";
import { storeName, unlockWith } from "../../lib/platform";
import { onEvent } from "../../stores/events";
import { useSettings } from "../../stores/settings";
import LockIndicator from "../LockIndicator.vue";
import MasterKeyPane from "./MasterKeyPane.vue";
import UnlockModePane from "./UnlockModePane.vue";
import Icon, { type IconName } from "../ui/Icon.vue";
import SettingsRow from "./SettingsRow.vue";

const st = useSettings();
const status = ref<SecretsStatus | null>(null);
const error = ref<string | null>(null);
async function run(f: () => Promise<SecretsStatus>) {
  try {
    status.value = await f();
    error.value = null;
  } catch (e) {
    error.value = String(e);
  }
}
onMounted(() => run(api.secretsStatus));
const off = onEvent((e) => {
  if (e.kind === "stateChanged") void run(api.secretsStatus);
});
onBeforeUnmount(off);

const icon = (k: SecretKind): IconName => ({ passphrase: "key", pin: "key", password: "person", database: "database" })[k] as IconName;
function minutes(e: Event) {
  const v = Math.round(Number((e.target as HTMLInputElement).value));
  if (Number.isFinite(v) && v >= 1 && v <= 240) void st.patch({ secretLockMinutes: v });
}
</script>

<template>
  <template v-if="st.settings">
    <SettingsRow label="Use">
      <label class="check" v-tip="'A saved PIN or password is tried automatically at most once per login. If it is rejected, it is removed and you are asked again.'">
        <input type="checkbox" :checked="st.settings.askpassAutoFill" @change="st.patch({ askpassAutoFill: !st.settings!.askpassAutoFill })" />
        Use passwords, passphrases and PINs saved in the {{ storeName() }} without asking
      </label>
      <span class="muted">To save a value, tick “Remember in {{ storeName() }}” in the dialog. Passphrases are checked against the key file first.</span>
    </SettingsRow>
    <SettingsRow label="Lock">
      <div class="row">
        <label class="check"><input type="checkbox" :checked="st.settings.secretLockEnabled" @change="st.patch({ secretLockEnabled: !st.settings!.secretLockEnabled })" /> Lock after</label>
        <input type="number" min="1" max="240" class="mins" :value="st.settings.secretLockMinutes" :disabled="!st.settings.secretLockEnabled" @change="minutes" />
        <span class="muted">min – after that, {{ status?.vault.mode === "password" ? "the unlock password" : st.settings.secretLockPassword && status?.vault.mode === "keychainOrPassword" ? "the unlock password" : unlockWith() }} is required to use saved values again</span>
      </div>
      <label v-if="status?.vault.mode === 'keychainOrPassword'" class="check" :class="{ disabled: !st.settings.secretLockEnabled }">
        <input type="checkbox" :checked="st.settings.secretLockPassword" :disabled="!st.settings.secretLockEnabled" @change="st.patch({ secretLockPassword: !st.settings!.secretLockPassword })" />
        Unlock with the unlock password instead of {{ unlockWith() }}
      </label>
      <LockIndicator />
    </SettingsRow>
    <SettingsRow label="This session">
      <span v-if="!status?.session.length" class="muted">Nothing unlocked – values are asked for (or read from the {{ storeName() }}) at the next login.</span>
      <template v-else>
        <span v-for="e in status.session" :key="e.account" class="row ellipsis"><Icon :name="icon(e.kind)" />{{ e.label }}</span>
        <button class="btn" v-tip="`Forget the passwords, passphrases and PINs held in memory – the ${storeName()} keeps them`" @click="api.lockNow().then(() => run(api.secretsStatus))">
          Forget Now
        </button>
      </template>
    </SettingsRow>
    <SettingsRow label="Saved">
      <span v-if="!status?.hasSaved" class="muted">Nothing saved yet.</span>
      <template v-else-if="status.entries">
        <span v-if="!status.entries.length" class="muted">No saved entries.</span>
        <div v-for="e in status.entries" :key="e.account" class="entry">
          <Icon :name="icon(e.kind)" class="muted" />
          <div class="col grow">
            <span class="ellipsis">{{ e.label }}</span>
            <span v-if="e.usage" class="muted small">{{ e.usage }}</span>
          </div>
          <button class="icon-btn" v-tip="'Remove – you will be asked again at the next login'" @click="run(() => api.secretRemove(e.account))"><Icon name="trash" /></button>
        </div>
        <button class="btn" @click="run(api.secretsRemoveAll)">Remove All</button>
      </template>
      <div v-else class="row">
        <span class="muted">All values in one encrypted file – read once per app session.</span>
        <button class="btn" v-tip="'Lists the saved entries (names only, no values) – the system may ask for your password first'" @click="run(api.secretsShowEntries)">Show Entries</button>
        <button class="btn" @click="run(api.secretsRemoveAll)">Remove All</button>
      </div>
      <span v-if="error" class="red selectable">{{ error }}</span>
    </SettingsRow>
    <UnlockModePane v-if="status" :status="status" @status="(s) => (status = s)" />
    <MasterKeyPane v-if="status" :status="status" @status="(s) => (status = s)" />
  </template>
</template>

<style scoped>
.mins { width: 56px; text-align: right; }
.entry { display: flex; align-items: center; gap: 8px; width: 100%; max-width: 520px; }
</style>
