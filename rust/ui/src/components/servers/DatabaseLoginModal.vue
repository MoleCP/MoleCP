<script setup lang="ts">
// New / edit a personal database login. The password is sent to Rust once (secret store), never shown again.
// `server`: database source id the login is assigned to (null = Settings → Logins & Keychain, no assignment); `engine`
// null = used by several kinds of databases or none yet. `choose`: opened from a denied login or Connect (ADR 0077) –
// a saved login can be taken instead of a new one. "Test Login" tries the typed values without saving them.
import { computed, onMounted, ref, watch } from "vue";
import { api, type DatabaseEngine, type DatabaseLogin, type DatabaseLoginTest } from "../../lib/api";
import { sourceTitle } from "../../lib/format";
import { API_KEY_USER } from "../../lib/databaseLogin";
import { storeName, thisDevice } from "../../lib/platform";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import PasswordInput from "../ui/PasswordInput.vue";
import Spinner from "../ui/Spinner.vue";

const props = defineProps<{
  login: DatabaseLogin | null;
  server: string | null;
  engine: DatabaseEngine | null;
  choose?: boolean;
  /** What saving does next, on the button ("Save and Retry"). */
  saveLabel?: string;
}>();
const emit = defineEmits<{ close: []; saved: [] }>();
const o = useOverview();
const st = useSettings();
/** The login being edited; null = a new one. */
const current = ref<DatabaseLogin | null>(props.login);
const name = ref("");
const user = ref("");
const database = ref("");
const password = ref("");
const error = ref<string | null>(null);
const busy = ref<"save" | "test" | null>(null);
const test = ref<DatabaseLoginTest | null>(null);
const passwordField = ref<InstanceType<typeof PasswordInput> | null>(null);
const userField = ref<HTMLInputElement | null>(null);

function fill(login: DatabaseLogin | null) {
  current.value = login;
  name.value = login?.name ?? "";
  user.value = login?.user ?? "";
  database.value = login?.database ?? "";
  password.value = "";
  error.value = null;
}
fill(props.login);
// a result belongs to the values it was made with
watch([current, user, database, password], () => (test.value = null));

const logins = computed(() => st.settings?.databaseLogins ?? []);
const usedBy = computed(() =>
  current.value
    ? Object.entries(st.settings?.databaseLoginAssignments ?? {})
        .filter(([source, id]) => id === current.value?.id && source !== (props.choose ? props.server : null))
        .map(([k]) => sourceTitle(k))
    : [],
);
/** Redis: a plain password belongs to the user "default"; Elasticsearch: without a user the password is an API key – Rust
 *  fills in both. */
const userOptional = computed(() => props.engine === "redis" || props.engine === "elasticsearch");
const elastic = computed(() => props.engine === "elasticsearch");
const valid = computed(() => (userOptional.value || !!user.value.trim()) && !/\s/.test(user.value.trim()));
const title = computed(() => {
  if (props.choose && props.server) return `Login for ${sourceTitle(props.server)}`;
  return current.value ? "Edit Database Login" : "New Database Login";
});
const loginTitle = (l: DatabaseLogin) => (l.name ? `${l.name} (${l.user})` : l.user);

onMounted(() => {
  // Data windows do not load the settings on their own
  if (!st.settings) void st.load();
  if (current.value) passwordField.value?.focus();
  else userField.value?.focus();
});

const input = () => ({ id: current.value?.id ?? null, name: name.value.trim(), user: user.value.trim(), database: database.value.trim() });
/** null = the saved password stays. */
const typed = () => (password.value === "" && current.value ? null : password.value);

async function save() {
  busy.value = "save";
  error.value = null;
  try {
    await api.databaseLoginSave(input(), typed(), props.server ?? undefined);
    password.value = "";
    await Promise.all([o.refresh(), st.load()]);
    emit("saved");
    emit("close");
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = null;
  }
}
async function runTest() {
  if (!props.server) return;
  busy.value = "test";
  error.value = null;
  test.value = null;
  const tested = [current.value?.id, user.value, database.value, password.value].join("\n");
  try {
    const result = await api.databaseLoginTest(props.server, input(), typed());
    if (tested === [current.value?.id, user.value, database.value, password.value].join("\n")) test.value = result;
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = null;
  }
}
async function remove() {
  if (!props.login) return;
  await o.run(() => api.databaseLoginDelete(props.login!.id));
  emit("close");
}
const TEST = {
  ok: { icon: "checkCircle", title: "Login works", class: "ok" },
  rejected: { icon: "xCircle", title: "Login rejected", class: "bad" },
  failed: { icon: "warning", title: "Could not test the login", class: "warn" },
} as const;
</script>

<template>
  <Modal :title="title" :width="480" @close="emit('close')">
    <p class="private">
      <Icon name="lock" :size="13" />
      <span><b>Private</b> – user and password stay on {{ thisDevice() }}. They are not saved in the connection and never part of an export, so your team does not get them.</span>
    </p>
    <div class="grid">
      <template v-if="choose && logins.length">
        <label class="lbl" for="dbl-choice">Login</label>
        <select id="dbl-choice" :value="current?.id ?? ''" :disabled="busy !== null" @change="fill(logins.find((l) => l.id === ($event.target as HTMLSelectElement).value) ?? null)">
          <option value="">New login</option>
          <option v-for="l in logins" :key="l.id" :value="l.id">{{ loginTitle(l) }}</option>
        </select>
      </template>
      <label class="lbl" for="dbl-user">User</label>
      <div class="col">
        <input id="dbl-user" ref="userField" v-model="user" autocomplete="off" :placeholder="elastic ? 'empty = API key' : userOptional ? 'empty = password only' : 'database user'" />
        <span v-if="elastic" class="muted small">Leave it empty to log in with an API key.</span>
        <span v-else-if="userOptional" class="muted small">Only for Redis ACL users.</span>
      </div>
      <label class="lbl" for="dbl-password">{{ elastic && (!user.trim() || user === API_KEY_USER) ? "API key" : "Password" }}</label>
      <div class="col">
        <PasswordInput id="dbl-password" ref="passwordField" v-model="password" autocomplete="off" :placeholder="current ? 'unchanged – type to replace' : 'empty = no password'" />
        <span class="muted small"><template v-if="elastic && (!user.trim() || user === API_KEY_USER)">The “encoded” key that Kibana shows once when it is created. </template>Saved in the {{ storeName() }}, used only by this app.</span>
      </div>
      <label v-if="!elastic" class="lbl" for="dbl-database">Database</label>
      <div v-if="!elastic" class="col">
        <input id="dbl-database" v-model="database" :placeholder="engine === 'postgresql' ? 'postgres' : engine === 'mongodb' ? 'admin' : engine === 'redis' ? '0' : 'optional'" />
        <span class="muted small">{{
          engine === "postgresql"
            ? "PostgreSQL connects to this database (default: postgres)."
            : engine === "mysql"
              ? "Default database for queries without one."
              : engine === "mongodb"
                ? "MongoDB: the database the user is defined in (authSource, default: admin)."
                : engine === "redis"
                  ? "Redis: the database number (default: 0)."
                  : "MySQL: default database for queries without one. PostgreSQL: the database it connects to (default: postgres)."
        }}</span>
      </div>
      <label class="lbl" for="dbl-name">Name</label><input id="dbl-name" v-model="name" placeholder="optional, e.g. Reporting readonly" />
    </div>
    <p v-if="usedBy.length" class="muted small">{{ choose ? "Also used by" : "Used by" }}: {{ usedBy.join(", ") }}</p>
    <div v-if="test" class="result" :class="TEST[test.outcome].class" role="status">
      <Icon :name="TEST[test.outcome].icon" :size="14" />
      <div class="selectable"><b>{{ TEST[test.outcome].title }}</b><div class="small detail">{{ test.text }}</div></div>
    </div>
    <p v-if="error" class="red small selectable">{{ error }}</p>
    <template #footer>
      <button v-if="login && !choose" class="btn danger" :disabled="busy !== null" @click="remove">Delete</button>
      <button v-if="server" class="btn" :disabled="!valid || busy !== null" v-tip="'Logs in once with these values – nothing is saved'" @click="runTest">
        <Spinner v-if="busy === 'test'" :size="10" /><Icon v-else name="plug" />Test Login
      </button>
      <span class="spacer" />
      <button class="btn" @click="emit('close')">Cancel</button>
      <button class="btn primary" :disabled="!valid || busy !== null" @click="save"><Icon name="check" />{{ saveLabel ?? "Save" }}</button>
    </template>
  </Modal>
</template>

<style scoped>
.private { display: flex; gap: 8px; margin: 0 0 12px; padding: 8px 10px; border-radius: 6px; background: var(--accent-soft); line-height: 1.4; }
.private > :first-child { margin-top: 2px; color: var(--accent); }
.grid { display: grid; grid-template-columns: 80px minmax(0, 1fr); gap: 8px 10px; align-items: baseline; }
.lbl { text-align: right; }
.col { gap: 3px; }
.result { display: flex; gap: 8px; margin-top: 12px; padding: 8px 10px; border-radius: 6px; }
.result > :first-child { margin-top: 1px; }
.result.ok { background: color-mix(in srgb, var(--green) 14%, transparent); }
.result.ok > :first-child { color: var(--green); }
.result.bad { background: color-mix(in srgb, var(--red) 12%, transparent); }
.result.bad > :first-child { color: var(--red); }
.result.warn { background: color-mix(in srgb, var(--orange) 14%, transparent); }
.result.warn > :first-child { color: var(--orange); }
.detail { overflow-wrap: anywhere; white-space: pre-wrap; }
</style>
