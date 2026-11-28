<script setup lang="ts">
import { computed } from "vue";
import type { SettingsTab } from "../../lib/api";
import { storeName } from "../../lib/platform";
import { useSettings } from "../../stores/settings";
import Segmented from "../ui/Segmented.vue";
import IdentitiesEditor from "./IdentitiesEditor.vue";
import PinRetries from "./PinRetries.vue";
import SettingsRow from "./SettingsRow.vue";

const emit = defineEmits<{ tab: [tab: SettingsTab] }>();
const st = useSettings();
const s = computed(() => st.settings);
const status = computed(() => st.status);
const agent = computed({
  get: () => (s.value?.addKeysToAgent ? "yes" : "no"),
  set: (v: "yes" | "no") => void st.patch({ addKeysToAgent: v === "yes" }),
});
</script>

<template>
  <template v-if="s">
    <SettingsRow label="Identities">
      <IdentitiesEditor />
    </SettingsRow>
    <SettingsRow label="AddKeysToAgent">
      <Segmented v-model="agent" :options="[{ value: 'no', label: 'no' }, { value: 'yes', label: 'yes' }]" v-tip="'Set in every Host block (default: no)'" />
    </SettingsRow>
    <SettingsRow label="Passwords">
      <div class="row">
        <span class="muted">{{
          status?.hasSavedSecrets
            ? `Passwords, passphrases and PINs are saved in the ${storeName()}.`
            : `Passphrases, PINs and passwords are asked for once and can be saved in the ${storeName()}.`
        }}</span>
        <button class="link" @click="emit('tab', 'secrets')">{{ storeName() === "Keychain" ? "Keychain" : "Secrets" }} Settings…</button>
      </div>
    </SettingsRow>
    <SettingsRow label="Network">
      <label class="check">
        <input type="checkbox" :checked="s.reconnectOnNetworkChange" @change="st.patch({ reconnectOnNetworkChange: !s.reconnectOnNetworkChange })" />
        Reconnect tunnels and SFTP mounts after a network change (e.g. LAN ↔ WLAN)
      </label>
    </SettingsRow>
    <SettingsRow label="Dropped tunnel">
      <label class="check"><input type="checkbox" :checked="s.notifyTunnelDrop" @change="st.patch({ notifyTunnelDrop: !s.notifyTunnelDrop })" /> Show a notification – click it to reconnect</label>
      <label class="check">
        <input type="checkbox" :checked="s.autoReconnectTunnels" @change="st.patch({ autoReconnectTunnels: !s.autoReconnectTunnels })" />
        Reconnect automatically when the login needs no security key (password, other key)
      </label>
      <span class="muted">With a security key, every reconnect needs a touch, so it only starts when you click the notification.</span>
    </SettingsRow>
    <SettingsRow label="Security key">
      <label class="check">
        <input type="checkbox" :checked="s.keyRemovalWatch" @change="st.patch({ keyRemovalWatch: !s.keyRemovalWatch })" />
        Watch the security key (YubiKey) – when it is unplugged:
      </label>
      <div class="col sub">
        <label class="check" :class="{ disabled: !s.keyRemovalWatch }">
          <input type="checkbox" :checked="s.keyRemovalDisconnect" :disabled="!s.keyRemovalWatch" @change="st.patch({ keyRemovalDisconnect: !s.keyRemovalDisconnect })" />
          End all connections – tunnels, SFTP mounts, terminal sessions and the shared ssh connections (ControlMaster, jump hosts)
        </label>
        <div class="row">
          <label class="check" :class="{ disabled: !s.keyRemovalWatch || !s.secretLockEnabled }">
            <input type="checkbox" :checked="s.keyRemovalLock" :disabled="!s.keyRemovalWatch || !s.secretLockEnabled" @change="st.patch({ keyRemovalLock: !s.keyRemovalLock })" />
            Lock passphrase/PIN
          </label>
          <span v-if="!s.secretLockEnabled" class="muted">needs “Lock after … min” in the {{ storeName() === "Keychain" ? "Keychain" : "Secrets" }} tab</span>
        </div>
      </div>
      <span v-if="s.keyRemovalWatch && !status?.securityKeyRequired" class="muted">Only applies when an identity's key is a security key (e.g. id_ed25519_sk).</span>
      <PinRetries />
    </SettingsRow>
  </template>
</template>

<style scoped>
.w260 { width: 260px; }
.sub { padding-left: 20px; gap: 4px; }
</style>
