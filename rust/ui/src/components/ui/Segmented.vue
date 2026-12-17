<script setup lang="ts" generic="T extends string">
// `count`: something waiting in that section (orange number after the label, e.g. Sources reviews) – absent or 0 = none.
defineProps<{ modelValue: T; options: { value: T; label: string; count?: number }[]; disabled?: boolean }>();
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
      {{ o.label }}<span v-if="o.count" class="count">{{ o.count > 99 ? "99+" : o.count }}</span>
    </button>
  </div>
</template>

<style scoped>
.segmented { display: inline-flex; background: rgba(128, 128, 128, 0.2); border-radius: 6px; padding: 1px; flex: none; }
.segmented button { border: none; background: none; height: 20px; padding: 0 10px; border-radius: 5px; color: var(--fg); }
.segmented button.active { background: var(--button); box-shadow: 0 0.5px 2px rgba(0, 0, 0, 0.2); }
.segmented.disabled { opacity: 0.5; }
.count { margin-left: 5px; font-size: 10px; font-weight: 600; color: var(--orange); }
:root[data-theme="dark"] .segmented button.active { background: #636366; }
</style>
