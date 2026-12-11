<script setup lang="ts">
// Login of a connection (ADR 0030): your SSH identity from Settings → Logins & Keychain first – one choice instead of typing user and
// key – then the login written into the connection for colleagues. The identity is a device setting
// (`identityAssignments`): applied at once for a saved connection, for a new one when it is saved
// (`pendingIdentities` in the connections store); never part of the draft, connections.yaml or an export.
// Resolution stays `molecp_core::config::server_login`: personal identity > written login > default identity.
import { computed, ref, watch } from "vue";
import { api, type ConnectionDraft, type IdentityStatus } from "../../lib/api";
import { storeName } from "../../lib/platform";
import { useConnections } from "../../stores/connections";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import FormRow from "../ui/FormRow.vue";
import FormSection from "../ui/FormSection.vue";
import Icon from "../ui/Icon.vue";
import Segmented from "../ui/Segmented.vue";
import KeyFileField from "./KeyFileField.vue";

const props = defineProps<{ draft: ConnectionDraft }>();
const cs = useConnections();
const o = useOverview();
const st = useSettings();
st.start();

const d = computed(() => props.draft);
const savedId = computed(() => cs.savedId(d.value));
const server = computed(() => (savedId.value ? (o.byId.get(savedId.value) ?? null) : null));
const identities = computed<IdentityStatus[]>(() => st.status?.identities ?? []);
const title = (i: IdentityStatus) => i.name || i.user || "Identity";

/** Shown until the overview has the new assignment (the select would jump back otherwise). */
const picked = ref<string | null>(null);
const assigned = computed(() => (savedId.value ? (server.value?.identity ?? "") : (cs.pendingIdentities[d.value.id] ?? "")));
watch(assigned, () => (picked.value = null));
const current = computed(() => picked.value ?? assigned.value);
const chosen = computed(() => identities.value.find((i) => i.id === current.value) ?? null);
/** A connected tunnel keeps its login – change the identity after disconnecting (same rule as before). */
const busy = computed(() => {
  const s = server.value;
  return !!s && (s.tunnel.state === "connecting" || s.tunnel.state === "connected");
});

const written = computed(() => d.value.user.trim() !== "" || d.value.key.trim() !== "" || d.value.auth === "password");
/** With an identity and nothing written, the fields for colleagues stay folded. */
const showWritten = ref(written.value || !current.value);
const defaultIdentity = computed(() => identities.value.find((i) => i.isDefault) ?? null);
const noneLabel = computed(() => {
  if (written.value) return "None – the login below";
  return defaultIdentity.value ? `Default identity (${title(defaultIdentity.value)})` : "None – ssh's own user and keys";
});
function summary(i: IdentityStatus): string {
  const user = i.user.trim() || "local user";
  return i.auth === "password" ? `${user} · password` : `${user} · ${i.key.trim() || "ssh's default keys"}`;
}
function choose(value: string) {
  picked.value = value;
  if (!value) showWritten.value = true;
  const id = savedId.value;
  if (id) void o.run(() => api.setIdentity(id, value || null), "Could not set the identity");
  else cs.setPendingIdentity(d.value.id, value || null);
}
const placeholder = computed(() => (chosen.value ? "empty = colleagues use their own identity" : "empty = your default identity"));
const footer = computed(() => {
  const auth = chosen.value?.auth ?? d.value.auth;
  return auth === "password"
    ? `The password is asked for at the first login and can be saved in the ${storeName()}.`
    : `The key's passphrase, if any, is asked for at the first login and can be saved in the ${storeName()}.`;
});
</script>

<template>
  <FormSection title="Login" :footer="footer">
    <FormRow label="Your identity" hint="this computer only">
      <!-- .stop: a device setting, not part of the draft – it must not mark the connections unsaved -->
      <select :value="current" :disabled="busy" @input.stop @change.stop="choose(($event.target as HTMLSelectElement).value)">
        <option value="">{{ noneLabel }}</option>
        <option v-for="i in identities" :key="i.id" :value="i.id">{{ title(i) }}{{ i.isDefault ? " (default)" : "" }} – {{ summary(i) }}</option>
        <option v-if="current && !chosen" :value="current">{{ current }} (missing)</option>
      </select>
      <Icon
        name="info"
        class="muted"
        v-tip="'An identity from Settings → Logins & Keychain (user + key or password). It replaces the login written into the connection – only for you, on this computer: never saved in the connection or included in exports.'"
      />
    </FormRow>
    <FormRow v-if="busy">
      <span class="muted small">Disconnect the connection to change the identity – a running login keeps its own.</span>
    </FormRow>
    <FormRow v-else-if="!identities.length">
      <span class="muted small">No identities yet – add your logins once in Settings → Logins & Keychain, then pick them here.</span>
    </FormRow>
    <FormRow v-else-if="chosen && !savedId">
      <span class="muted small">Applied when the connection is saved.</span>
    </FormRow>
    <FormRow v-if="chosen && !showWritten">
      <button class="link" @click="showWritten = true"><Icon name="plus" />Write a login into the connection (for colleagues)…</button>
    </FormRow>
    <template v-if="showWritten">
      <FormRow v-if="chosen">
        <span class="muted small">Login written into the connection – used by colleagues, and by you without an identity:</span>
      </FormRow>
      <FormRow label="User"><input v-model="d.user" :placeholder="placeholder" /></FormRow>
      <FormRow label="Login with">
        <Segmented v-model="d.auth" :options="[{ value: 'key', label: 'key' }, { value: 'password', label: 'password' }]" @update:model-value="cs.drafts.includes(d) && cs.touch()" />
      </FormRow>
      <FormRow v-if="d.auth === 'key'" label="Key"><KeyFileField v-model="d.key" :placeholder="placeholder" /></FormRow>
    </template>
  </FormSection>
</template>
