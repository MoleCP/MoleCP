<script setup lang="ts">
import { computed } from "vue";
import type { SettingsTab } from "../../lib/api";
import { storeName } from "../../lib/platform";
import { useSettings } from "../../stores/settings";
import IdentitiesEditor from "./IdentitiesEditor.vue";
import PinRetries from "./PinRetries.vue";
import SettingsRow from "./SettingsRow.vue";

const emit = defineEmits<{ tab: [tab: SettingsTab] }>();
const st = useSettings();
const s = computed(() => st.settings);
const status = computed(() => st.status);

/** Whole number from a number field, `fallback` when empty or invalid, clamped to 1…`max`. */
function wholeNumber(event: Event, fallback: number, max: number): number {
  const value = Math.round(Number((event.target as HTMLInputElement).value));
  return Number.isFinite(value) && value >= 1 ? Math.min(value, max) : fallback;
}
</script>

<template>
  <template v-if="s">
    <SettingsRow label="Identities">
      <IdentitiesEditor />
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
    <SettingsRow label="Lost mount">
      <label class="check">
        <input type="checkbox" :checked="s.autoRemount" @change="st.patch({ autoRemount: !s.autoRemount })" />
        Mount again automatically when the connection was lost (server restarted)
      </label>
      <div class="row sub" :class="{ dim: !s.autoRemount }">
        <span>Up to</span>
        <input
          type="number"
          min="1"
          max="1000"
          class="num"
          :value="s.remountAttempts"
          :disabled="!s.autoRemount"
          @change="st.patch({ remountAttempts: wholeNumber($event, 10, 1000) })"
        />
        <span>attempts,</span>
        <input
          type="number"
          min="1"
          max="3600"
          class="num"
          :value="s.remountPauseSeconds"
          :disabled="!s.autoRemount"
          @change="st.patch({ remountPauseSeconds: wholeNumber($event, 10, 3600) })"
        />
        <span>seconds apart</span>
      </div>
      <span class="muted">A new attempt only while the server does not answer – a rejected or cancelled login stops at once. Each attempt is one login of MoleCP (saved passphrase, PIN or password; a security key needs a touch). Few, slow attempts keep firewalls that limit new connections from blocking you.</span>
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
.num { width: 64px; }
.dim { opacity: 0.5; }
</style>
