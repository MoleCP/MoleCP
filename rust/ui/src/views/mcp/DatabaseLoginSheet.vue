<script setup lang="ts">
// New / edit database login: name, user, password (sent to the engine once, kept in the Keychain / Secret Service –
// never shown again), default database.
import { computed } from "vue";
import { API_KEY_USER } from "../../lib/databaseLogin";
import { storeName, thisDevice } from "../../lib/platform";
import { useMcpCatalog } from "../../stores/mcpCatalog";
import { vDtip } from "../../components/data/tooltip";
import DModal from "../../components/data/DModal.vue";
import PasswordInput from "../../components/ui/PasswordInput.vue";

const store = useMcpCatalog();
const draft = computed(() => store.loginDraft);
const user = computed(() => draft.value?.user.trim() ?? "");
// Redis: a plain password belongs to the user "default" – Rust fills it in
const redis = computed(() => draft.value?.engine === "redis");
// Elasticsearch: without a user the password is an API key
const elastic = computed(() => draft.value?.engine === "elasticsearch");
const apiKey = computed(() => elastic.value && (!user.value || user.value === API_KEY_USER));
const valid = computed(() => (redis.value || elastic.value || !!user.value) && !user.value.includes(" "));

function cancel() {
  if (draft.value) draft.value.password = "";
  store.loginDraft = null;
}
</script>

<template>
  <DModal v-if="draft" :width="440" @close="cancel">
    <h2>{{ draft.original ? "Edit Database Login" : "New Database Login" }}</h2>
    <p class="d-muted" style="margin: 0 0 12px; line-height: 1.4"><b>Private</b> – user and password stay on {{ thisDevice() }}. They are not saved in the connection and never part of an export, so your team does not get them.</p>
    <div class="d-export-grid" style="align-items: center">
      <span>Name</span>
      <input v-model="draft.name" class="d-input" placeholder="e.g. Reporting readonly" />
      <span>User</span>
      <input v-model="draft.user" class="d-input" :placeholder="elastic ? 'empty = API key' : redis ? 'empty = password only' : 'database user'" autocomplete="off" />
      <span>{{ apiKey ? "API key" : "Password" }}</span>
      <div class="d-col" style="gap: 3px">
        <PasswordInput
          v-model="draft.password"
          class="d-input"
          autocomplete="new-password"
          :placeholder="draft.original ? (draft.original.hasPassword ? 'saved – type to replace' : 'none saved – type to set') : 'empty = no password'"
        />
        <span class="d-muted d-caption"><template v-if="apiKey">The “encoded” key that Kibana shows once when it is created. </template>Saved in the {{ storeName() }}, used only by this app.</span>
      </div>
      <span v-if="!elastic">Database</span>
      <div v-if="!elastic" class="d-col" style="gap: 3px">
        <input v-model="draft.database" class="d-input" :placeholder="draft.engine === 'postgresql' ? 'postgres' : draft.engine === 'mongodb' ? 'admin' : draft.engine === 'redis' ? '0' : 'optional'" />
        <span class="d-muted d-caption">{{
          draft.engine === "postgresql"
            ? "Default database to connect to – the catalog reads every database the user may connect to."
            : draft.engine === "mongodb"
              ? "The database the user is defined in (authSource, default: admin)."
              : draft.engine === "redis"
                ? "The database number (default: 0)."
                : "Default database for queries without one."
        }}</span>
      </div>
    </div>
    <p v-if="draft.original?.usedBy.length" class="d-muted d-caption" style="margin: 10px 0 0">Used by: {{ draft.original.usedBy.join(", ") }}</p>
    <div class="d-actions">
      <button
        v-if="draft.original"
        v-dtip="'Removes the login and its password – its servers go back to using the SSH user'"
        class="d-btn d-danger"
        @click="store.deleteLogin(draft.original.id)"
      >
        Delete
      </button>
      <span class="d-spacer" />
      <button class="d-btn" @click="cancel">Cancel</button>
      <button class="d-btn d-primary" :disabled="!valid" @click="store.saveLogin()">Save</button>
    </div>
  </DModal>
</template>
