<script setup lang="ts" generic="T extends string">
defineProps<{ modelValue: T; options: { value: T; label: string }[]; disabled?: boolean }>();
const emit = defineEmits<{ "update:modelValue": [value: T] }>();
</script>

<template>
  <div class="segmented" :class="{ disabled }">
    <button
      v-for="o in options"
      :key="o.value"
      type="button"
      :class="{ active: o.value === modelValue }"
      :disabled="disabled"
      @click="emit('update:modelValue', o.value)"
    >
      {{ o.label }}
    </button>
  </div>
</template>

<style scoped>
.segmented { display: inline-flex; background: rgba(128, 128, 128, 0.2); border-radius: 6px; padding: 1px; flex: none; }
.segmented button { border: none; background: none; height: 20px; padding: 0 10px; border-radius: 5px; color: var(--fg); }
.segmented button.active { background: var(--button); box-shadow: 0 0.5px 2px rgba(0, 0, 0, 0.2); }
.segmented.disabled { opacity: 0.5; }
:root[data-theme="dark"] .segmented button.active { background: #636366; }
</style>
