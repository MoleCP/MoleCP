<script setup lang="ts">
// New / edit a personal database login. The password is sent to Rust once (secret store), never shown again.
// `server`: database source id the new login is assigned to (null = Settings → Logins & Keychain, no assignment); `engine`
// null = used by several kinds of databases or none yet.
import { computed, ref } from "vue";
import { api, type DatabaseEngine, type DatabaseLogin } from "../../lib/api";
import { sourceTitle } from "../../lib/format";
import { storeName } from "../../lib/platform";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import Modal from "../ui/Modal.vue";
import PasswordInput from "../ui/PasswordInput.vue";

const props = defineProps<{ login: DatabaseLogin | null; server: string | null; engine: DatabaseEngine | null }>();
const emit = defineEmits<{ close: [] }>();
const o = useOverview();
const st = useSettings();
const name = ref(props.login?.name ?? "");
const user = ref(props.login?.user ?? "");
const database = ref(props.login?.database ?? "");
const password = ref("");
const error = ref<string | null>(null);
const usedBy = computed(() =>
  props.login
    ? Object.entries(st.settings?.databaseLoginAssignments ?? {})
        .filter(([, v]) => v === props.login?.id)
        .map(([k]) => sourceTitle(k))
    : [],
);

async function save() {
  try {
    await api.databaseLoginSave(
      { id: props.login?.id ?? null, name: name.value.trim(), user: user.value.trim(), database: database.value.trim() },
      password.value === "" && props.login ? null : password.value,
      props.login ? undefined : (props.server ?? undefined),
    );
    password.value = "";
    await o.refresh();
    emit("close");
  } catch (e) {
    error.value = String(e);
  }
}
async function remove() {
  if (!props.login) return;
  await o.run(() => api.databaseLoginDelete(props.login!.id));
  emit("close");
}
</script>

<template>
  <Modal :title="login ? 'Edit Database Login' : 'New Database Login'" :width="460" @close="emit('close')">
    <div class="grid">
      <span class="lbl">Name</span><input v-model="name" placeholder="e.g. Reporting readonly" />
      <span class="lbl">User</span><input v-model="user" placeholder="database user" />
      <span class="lbl">Password</span>
      <div class="col">
        <PasswordInput v-model="password" autocomplete="off" :placeholder="login ? 'unchanged – type to replace' : 'empty = no password'" />
        <span class="muted small">Saved in the {{ storeName() }}, used only by this app.</span>
      </div>
      <span class="lbl">Database</span>
      <div class="col">
        <input v-model="database" :placeholder="engine === 'postgresql' ? 'postgres' : engine === 'mongodb' ? 'admin' : engine === 'redis' ? '0' : 'optional'" />
        <span class="muted small">{{
          engine === "postgresql"
            ? "PostgreSQL connects to this database (default: postgres)."
            : engine === "mysql"
              ? "Default database for queries without one."
              : engine === "mongodb"
                ? "MongoDB: the database the user is defined in (authSource, default: admin)."
                : engine === "redis"
                  ? "Redis: the database number (default: 0); the user is an ACL user – empty or \"default\" for a plain password."
              : "MySQL: default database for queries without one. PostgreSQL: the database it connects to (default: postgres)."
        }}</span>
      </div>
    </div>
    <p v-if="usedBy.length" class="muted small">Used by: {{ usedBy.join(", ") }}</p>
    <p v-if="error" class="red small selectable">{{ error }}</p>
    <template #footer>
      <button v-if="login" class="btn danger" @click="remove">Delete</button>
      <span class="spacer" />
      <button class="btn" @click="emit('close')">Cancel</button>
      <button class="btn primary" :disabled="!user.trim()" @click="save">Save</button>
    </template>
  </Modal>
</template>

<style scoped>
.grid { display: grid; grid-template-columns: 80px 1fr; gap: 8px 10px; align-items: baseline; }
.lbl { text-align: right; }
.col { gap: 3px; }
</style>
