<script setup lang="ts">
// Settings of a saved connection that only apply on this machine (ADR 0021): Connect selection and SSH identity
// (ADR 0030). Database login, own local ports, SFTP user and mount point belong to a module and are set there
// ("Your settings", ADR 0035). Applied immediately, never written to connections.yaml or exports.
import { computed } from "vue";
import { api, type ConnectionDraft } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import { useConnections } from "../../stores/connections";
import FormRow from "../ui/FormRow.vue";
import FormSection from "../ui/FormSection.vue";
import Icon from "../ui/Icon.vue";

const props = defineProps<{ draft: ConnectionDraft }>();
const o = useOverview();
const sv = useConnections();
const id = computed(() => sv.savedId(props.draft));
const server = computed(() => (id.value ? o.byId.get(id.value) ?? null : null));
const busy = computed(() => {
  const s = server.value;
  return !!s && (s.tunnel.state === "connecting" || s.tunnel.state === "connected");
});
const defaultTitle = computed(() => o.data?.identities.find((i) => i.isDefault)?.title ?? null);
/** What "no personal identity" means for this server: its own login, else the default identity. */
const fallbackLabel = computed(() => {
  if (props.draft.user || props.draft.key || props.draft.auth === "password") return "Login of the connection";
  return defaultTitle.value ? `Default identity (${defaultTitle.value})` : "No identity (ssh defaults)";
});
function chooseIdentity(value: string) {
  const s = server.value;
  if (s) o.run(() => api.setIdentity(s.id, value || null));
}
</script>

<template>
  <!-- .stop: these settings are not part of the connection draft – they must not mark it unsaved -->
  <div @input.stop @change.stop>
  <FormSection footer="Only for you on this machine: not saved in the connection or included in exports – colleagues set their own. Changes apply immediately, without Save. Database login, local ports and mount point are under “Your settings” in each module.">
    <template #header><Icon name="person" /> Personal settings</template>
    <template v-if="server">
      <FormRow>
        <label class="check">
          <input type="checkbox" :checked="server.inConnect" @change="o.run(() => api.setConnect([server!.id], ($event.target as HTMLInputElement).checked))" />
          Show in the Connect tab and the menu bar
        </label>
      </FormRow>
      <FormRow label="SSH identity" hint="user + key or password – Settings → SSH">
        <select :value="server.identity ?? ''" :disabled="busy" @change="chooseIdentity(($event.target as HTMLSelectElement).value)">
          <option value="">{{ fallbackLabel }}</option>
          <option v-for="i in o.data?.identities ?? []" :key="i.id" :value="i.id">{{ i.title }}{{ i.isDefault ? " (default)" : "" }}</option>
        </select>
      </FormRow>
    </template>
    <FormRow v-else>
      <span class="muted small">Save the connection first – then you can show it in the Connect tab.</span>
    </FormRow>
  </FormSection>
  </div>
</template>
