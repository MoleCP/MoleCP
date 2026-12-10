<script setup lang="ts">
// Password field with an eye button to show the typed text for a moment (user, 2026-12-10). Every attribute and
// listener (autocomplete, name, class, @keydown.enter, :disabled, …) goes to the input itself, so password managers
// see the same field as before. Shown only while toggled – it falls back to hidden when the field is emptied (after a
// submit) and never outlives the component. The button keeps the focus in the field (mousedown prevented).
import { ref, watch } from "vue";
import Icon from "./Icon.vue";

defineOptions({ inheritAttrs: false });
const model = defineModel<string>({ required: true });
const visible = ref(false);
const input = ref<HTMLInputElement | null>(null);

watch(model, (v) => {
  if (v === "") visible.value = false;
});

defineExpose({ focus: () => input.value?.focus() });
</script>

<template>
  <span class="pw password-input">
    <input ref="input" v-model="model" v-bind="$attrs" :type="visible ? 'text' : 'password'" spellcheck="false" />
    <button
      type="button"
      class="eye icon-btn grey"
      tabindex="-1"
      :aria-label="visible ? 'Hide password' : 'Show password'"
      v-tip="visible ? 'Hide' : 'Show'"
      @mousedown.prevent
      @click="visible = !visible"
    >
      <Icon :name="visible ? 'eyeOff' : 'eye'" :size="13" />
    </button>
  </span>
</template>

<style scoped>
.pw { position: relative; display: flex; align-items: center; min-width: 0; }
.pw > input { flex: 1; min-width: 0; padding-right: 24px; }
.eye { position: absolute; right: 1px; width: 20px; height: 20px; }
</style>
