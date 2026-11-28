<script setup lang="ts">
// Checkbox for a group of items: checked when all are, mixed when some are.
import { computed, ref, watchEffect } from "vue";
const props = defineProps<{ states: boolean[]; label?: string; disabled?: boolean }>();
const emit = defineEmits<{ change: [on: boolean] }>();
const box = ref<HTMLInputElement | null>(null);
const all = computed(() => props.states.length > 0 && props.states.every(Boolean));
const some = computed(() => props.states.some(Boolean));
watchEffect(() => {
  if (box.value) box.value.indeterminate = some.value && !all.value;
});
</script>

<template>
  <label class="check" :class="{ disabled: disabled || !states.length }" @click.stop>
    <input
      ref="box"
      type="checkbox"
      :checked="all"
      :disabled="disabled || !states.length"
      @change="emit('change', !all)"
    />
    <span v-if="label">{{ label }}</span>
    <slot />
  </label>
</template>
