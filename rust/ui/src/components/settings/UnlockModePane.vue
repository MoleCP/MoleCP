<script setup lang="ts">
// "Unlock with" (ADR 0059): Keychain only / Keychain or unlock password / unlock password only. The mode is derived
// by the backend from the file and the store – this pane only shows it and changes it through the checked commands.
// `bare`: without the settings row (setup wizard, Security step).
import { computed, ref, watch } from "vue";
import { api, type SecretsStatus, type UnlockMode } from "../../lib/api";
import { isMac, storeName } from "../../lib/platform";
import Icon from "../ui/Icon.vue";
import SettingsRow from "./SettingsRow.vue";
import UnlockPasswordForm from "./UnlockPasswordForm.vue";

const props = defineProps<{ status: SecretsStatus; bare?: boolean }>();
const emit = defineEmits<{ status: [SecretsStatus]; editing: [boolean] }>();

const vault = computed(() => props.status.vault);
const mode = computed(() => vault.value.mode);
/** Linux without a Secret Service: only "password only" can save values. */
const storeMissing = computed(() => vault.value.state === "unavailable");
const blocked = computed(() => vault.value.needsRecovery);

/** The change being edited: a mode picked in the radio group, or "change" for a new password. */
// Linux without a Secret Service: "password only" is the one mode that saves values – preselected (ADR 0059)
const editing = ref<UnlockMode | "change" | null>(
  props.status.vault.state === "unavailable" && props.status.vault.mode === "keychain" ? "password" : null,
);
watch(editing, (e) => emit("editing", e !== null), { immediate: true });
const busy = ref(false);
const error = ref<string | null>(null);

const cap = (t: string) => t.charAt(0).toUpperCase() + t.slice(1);
const MODES: { id: UnlockMode; title: string; text: () => string }[] = [
  { id: "keychain", title: cap(`${storeName()} only`), text: () => `The master key stays in the ${storeName()}. No extra password.` },
  { id: "keychainOrPassword", title: cap(`${storeName()} or unlock password`), text: () => `The ${storeName()} as now; the password also opens the saved values – on another computer or when the ${storeName()} is unavailable.` },
  { id: "password", title: "Unlock password only", text: () => `The key is removed from the ${storeName()}. You type the password once per app session (your password manager can fill it); the lock forgets the key.` },
];
const disabledMode = (m: UnlockMode) => blocked.value || (storeMissing.value && m !== "password");

function pick(m: UnlockMode) {
  error.value = null;
  editing.value = m === mode.value ? null : m;
}

/** What the form asks for the picked change. */
const form = computed(() => {
  const target = editing.value;
  if (!target) return null;
  if (target === "change") {
    return { newPassword: true, current: mode.value === "password" ? "required" : "optional", label: "Change Password" } as const;
  }
  if (mode.value === "keychain") return { newPassword: true, current: "none", label: "Set Password" } as const;
  // a password exists: switching only needs the current one (required where it becomes / is the only copy)
  return {
    newPassword: false,
    current: target === "password" || mode.value === "password" ? "required" : "optional",
    label: target === "keychain" ? "Remove Password" : "Switch",
  } as const;
});

async function act(f: () => Promise<SecretsStatus>) {
  busy.value = true;
  try {
    emit("status", await f());
    error.value = null;
    editing.value = null;
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}
function submit(v: { password: string; current: string | null }) {
  const target = editing.value;
  if (!target) return;
  if (target === "change") {
    const keep = mode.value === "keychain" ? "keychainOrPassword" : mode.value;
    void act(() => api.secretsSetPassword(v.password, keep, v.current));
  } else if (mode.value === "keychain") {
    void act(() => api.secretsSetPassword(v.password, target, null));
  } else {
    void act(() => api.secretsSetMode(target, v.current));
  }
}
const unlock = () => act(api.secretsUnlock);
</script>

<template>
  <component :is="bare ? 'div' : SettingsRow" label="Unlock with" :class="{ bare }">
    <div class="modes" role="radiogroup" aria-label="Unlock saved values with">
      <label v-for="m in MODES" :key="m.id" class="mode" :class="{ on: (editing ?? mode) === m.id, off: disabledMode(m.id) }">
        <input type="radio" name="unlock-mode" :checked="(editing && editing !== 'change' ? editing : mode) === m.id" :disabled="disabledMode(m.id) || busy" @change="pick(m.id)" />
        <span class="col">
          <span>{{ m.title }}<span v-if="m.id === mode" class="muted"> – current</span></span>
          <span class="muted small">{{ m.text() }}</span>
        </span>
      </label>
    </div>
    <span v-if="storeMissing" class="orange small">No system secret store is running – only the unlock password can save values on this computer.</span>
    <div v-if="vault.needsPassword" class="row">
      <span class="muted">Saved values are locked.</span>
      <button class="btn" :disabled="busy" @click="unlock"><Icon name="lockOpen" />Unlock…</button>
    </div>
    <div v-if="!editing && mode !== 'keychain'" class="row">
      <button class="btn" :disabled="busy || blocked" @click="editing = 'change'"><Icon name="key" />Change Password…</button>
    </div>
    <UnlockPasswordForm
      v-if="form"
      :key="String(editing)"
      :new-password="form.newPassword"
      :current="form.current"
      :submit-label="form.label"
      :busy="busy"
      @submit="submit"
      @cancel="editing = null; error = null"
    />
    <span v-if="busy" class="muted small">Working… {{ isMac() ? "(Touch ID or the Keychain may be asking)" : "(the system may be asking)" }}</span>
    <span v-if="error" class="red selectable">{{ error }}</span>
  </component>
</template>

<style scoped>
.bare { display: flex; flex-direction: column; gap: 6px; align-items: flex-start; }
.modes { display: flex; flex-direction: column; gap: 6px; max-width: 520px; }
.mode { display: flex; align-items: flex-start; gap: 8px; padding: 6px 8px; border: 0.5px solid var(--line); border-radius: 6px; }
.mode.on { border-color: var(--accent); background: var(--accent-soft); }
.mode.off { opacity: 0.5; }
.mode input { margin-top: 2px; }
.col { display: flex; flex-direction: column; gap: 2px; }
</style>
