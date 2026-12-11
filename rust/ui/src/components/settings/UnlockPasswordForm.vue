<script setup lang="ts">
// Set / change the unlock password (ADR 0059) – Settings → Logins & Keychain and the setup wizard. A read-only account field
// ("MoleCP unlock", autocomplete username) plus `new-password` fields let a password manager offer to generate and
// save the entry; the same account name in the unlock dialog lets it fill the password later. Values stay in this
// component until submitted and are cleared right after (never kept in the web view).
import { computed, ref } from "vue";
import Icon from "../ui/Icon.vue";
import PasswordInput from "../ui/PasswordInput.vue";

/** The account name password managers store the entry under – the same in the unlock dialog. */
const ACCOUNT = "MoleCP unlock";
/** Mirrors `molecp_ssh::sealed::MIN_PASSWORD_CHARS` – the backend checks again. */
const MIN_CHARS = 12;

const props = withDefaults(
  defineProps<{
    /** "required": the current password must be typed; "optional": Touch ID / the system confirms otherwise. */
    current?: "none" | "optional" | "required";
    /** Ask for a new password (false: only the current one, e.g. to switch to "password only"). */
    newPassword?: boolean;
    submitLabel: string;
    busy?: boolean;
  }>(),
  { current: "none", newPassword: true, busy: false },
);
const emit = defineEmits<{ submit: [{ password: string; current: string | null }]; cancel: [] }>();

const password = ref("");
const repeat = ref("");
const currentValue = ref("");

const length = computed(() => [...password.value].length);
const problem = computed<string | null>(() => {
  if (!props.newPassword) return null;
  if (password.value === "") return null;
  if (length.value < MIN_CHARS) return `At least ${MIN_CHARS} characters (${length.value} so far).`;
  if (repeat.value !== "" && repeat.value !== password.value) return "The two passwords differ.";
  return null;
});
const hint = computed(() => {
  if (!props.newPassword || password.value === "" || problem.value) return null;
  return length.value >= 20 ? "Strong – a long password is what counts." : "OK – longer is stronger (a password manager can generate one).";
});
const ready = computed(() => {
  if (props.current === "required" && currentValue.value === "") return false;
  if (!props.newPassword) return true;
  return length.value >= MIN_CHARS && repeat.value === password.value;
});

function submit() {
  if (!ready.value || props.busy) return;
  emit("submit", { password: password.value, current: currentValue.value === "" ? null : currentValue.value });
  password.value = "";
  repeat.value = "";
  currentValue.value = "";
}
</script>

<template>
  <form class="upw" autocomplete="on" @submit.prevent="submit">
    <label class="fl">Account <input type="text" name="username" autocomplete="username" :value="ACCOUNT" readonly tabindex="-1" class="field muted" /></label>
    <label v-if="current !== 'none'" class="fl">
      Current unlock password{{ current === "optional" ? " (or confirm with the system)" : "" }}
      <PasswordInput v-model="currentValue" name="current-password" autocomplete="current-password" class="field" :disabled="busy" />
    </label>
    <template v-if="newPassword">
      <label class="fl">New unlock password
        <PasswordInput v-model="password" name="new-password" autocomplete="new-password" class="field" :class="{ invalid: !!problem && length < MIN_CHARS && repeat !== '' }" :disabled="busy" />
      </label>
      <label class="fl">Repeat
        <PasswordInput v-model="repeat" name="new-password-repeat" autocomplete="new-password" class="field" :class="{ invalid: repeat !== '' && repeat !== password }" :disabled="busy" />
      </label>
      <span v-if="problem" class="red small">{{ problem }}</span>
      <span v-else-if="hint" class="muted small">{{ hint }}</span>
      <span v-else class="muted small">At least {{ MIN_CHARS }} characters. Save it in your password manager under “{{ ACCOUNT }}”. If both this password and the master key are lost, the saved values cannot be recovered.</span>
    </template>
    <div class="row">
      <button type="submit" class="btn primary" :disabled="!ready || busy"><Icon name="lock" />{{ submitLabel }}</button>
      <button type="button" class="btn" :disabled="busy" @click="emit('cancel')"><Icon name="x" />Cancel</button>
    </div>
  </form>
</template>

<style scoped>
.upw { display: flex; flex-direction: column; gap: 6px; width: 100%; max-width: 360px; }
.fl { display: flex; flex-direction: column; gap: 2px; font-size: 11.5px; color: var(--muted); }
.field { width: 100%; }
</style>
