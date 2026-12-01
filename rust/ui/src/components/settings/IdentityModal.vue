<script setup lang="ts">
// Add / edit one SSH identity (ADR 0030): name, optional user, key file or password, default. The caller saves the
// whole list; values the engine would reject are shown here and block Save.
import { computed, ref } from "vue";
import type { SshIdentity } from "../../lib/api";
import { storeName } from "../../lib/platform";
import Modal from "../ui/Modal.vue";
import Segmented from "../ui/Segmented.vue";
import KeyFileField from "../servers/KeyFileField.vue";

const props = defineProps<{
  identity: SshIdentity | null;
  isDefault: boolean;
  /** Only identity: it stays the default and cannot be deleted. */
  only: boolean;
  usedCount: number;
  /** The saved key is a security key (its .pub starts with sk-). */
  securityKey: boolean;
  keys: string[];
  /** Names already taken by other identities. */
  takenNames: string[];
}>();
const emit = defineEmits<{ close: []; save: [identity: SshIdentity, makeDefault: boolean]; remove: [] }>();

const name = ref(props.identity?.name ?? "");
const user = ref(props.identity?.user ?? "");
const auth = ref<"key" | "password">(props.identity?.auth ?? "key");
const key = ref(props.identity?.key ?? "");
const makeDefault = ref(props.isDefault || props.only);
const addToAgent = ref(!!props.identity?.addToAgent);
/** ssh-agent and FIDO keys don't mix (ADR 0049) – the engine skips them too. */
const securityKey = computed(() => {
  const k = key.value.trim();
  return k.endsWith("_sk") || (props.securityKey && k === (props.identity?.key ?? "").trim());
});

const problem = computed(() => {
  const n = name.value.trim();
  if (!n) return "Give the identity a name.";
  if (props.takenNames.some((t) => t.toLowerCase() === n.toLowerCase())) return `“${n}” exists already.`;
  const u = user.value.trim();
  if (/\s/.test(u) || u.startsWith("-")) return "The user must not contain spaces or start with “-”.";
  if (key.value.trim().startsWith("-")) return "The key path must not start with “-”.";
  return null;
});

function save() {
  if (problem.value) return;
  emit(
    "save",
    {
      id: props.identity?.id ?? crypto.randomUUID(),
      name: name.value.trim(),
      user: user.value.trim(),
      auth: auth.value,
      key: auth.value === "key" ? key.value.trim() : "",
      addToAgent: auth.value === "key" && addToAgent.value,
    },
    makeDefault.value,
  );
}
const authOptions = [
  { value: "key", label: "Key file" },
  { value: "password", label: "Password" },
];
</script>

<template>
  <Modal :title="identity ? 'Edit SSH Identity' : 'New SSH Identity'" :width="480" escape @close="emit('close')">
    <div class="grid">
      <span class="lbl">Name</span>
      <input v-model="name" placeholder="e.g. Partner SFTP" />

      <span class="lbl">User</span>
      <div class="col">
        <input v-model="user" placeholder="optional" />
        <span class="muted small">Empty: no User line – ssh uses your local user name (or your ~/.ssh/config).</span>
      </div>

      <span class="lbl">Login</span>
      <div class="col">
        <Segmented v-model="auth" :options="authOptions" />
        <template v-if="auth === 'key'">
          <div class="row"><KeyFileField v-model="key" placeholder="ssh's default keys" :keys="keys" /></div>
          <span class="muted small">Written with IdentitiesOnly yes. A security key (…_sk) asks for PIN and touch.</span>
          <label v-if="!securityKey" class="check" v-tip="'Writes AddKeysToAgent yes for this identity\'s connections into the exported SSH config (your terminal). MoleCP itself never uses an agent. Off: your own ~/.ssh/config decides.'">
            <input v-model="addToAgent" type="checkbox" />
            Add the key to the ssh-agent in your terminal (SSH export)
          </label>
        </template>
        <span v-else class="muted small">Asked on the first login; “Remember” saves it per user@host in the {{ storeName() }}.</span>
      </div>

      <span />
      <label class="check" :class="{ disabled: only || isDefault }">
        <input v-model="makeDefault" type="checkbox" :disabled="only || isDefault" />
        Default for servers without their own login
      </label>
    </div>
    <p v-if="problem && name" class="red small">{{ problem }}</p>
    <template #footer>
      <button
        v-if="identity"
        class="btn danger"
        v-tip="only ? 'Without an identity ssh uses your local user name and its default keys' : usedCount ? `${usedCount} connections fall back to their own login / the default identity` : null"
        @click="emit('remove')"
      >
        Delete
      </button>
      <span class="spacer" />
      <button class="btn" @click="emit('close')">Cancel</button>
      <button class="btn primary" :disabled="!!problem" @click="save">{{ identity ? "Save" : "Add" }}</button>
    </template>
  </Modal>
</template>

<style scoped>
.grid { display: grid; grid-template-columns: 70px 1fr; gap: 10px 12px; align-items: baseline; }
.lbl { text-align: right; }
.col { display: flex; flex-direction: column; gap: 5px; align-items: flex-start; }
.col input:not([type]) { width: 100%; }
.row { display: flex; gap: 6px; width: 100%; }
.row :deep(input) { flex: 1; }
.disabled { opacity: 0.55; }
</style>
