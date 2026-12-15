<script setup lang="ts">
// macOS-style switch (mini). `mixed`: some of what it switches is on (a fold row of AI sources, ADR 0066) – the knob
// sits in the middle; a click switches everything on.
defineProps<{ modelValue: boolean; disabled?: boolean; small?: boolean; mixed?: boolean }>();
const emit = defineEmits<{ "update:modelValue": [value: boolean] }>();
</script>

<template>
  <button
    type="button"
    role="switch"
    class="switch"
    :class="{ on: modelValue, small, mixed: mixed && !modelValue }"
    :aria-checked="mixed && !modelValue ? 'mixed' : modelValue"
    :disabled="disabled"
    @click.stop="emit('update:modelValue', !modelValue)"
  >
    <span class="knob" />
  </button>
</template>

<style scoped>
.switch {
  position: relative; width: 30px; height: 17px; border-radius: 9px; border: none; padding: 0; flex: none;
  background: var(--line-strong); transition: background 0.15s; cursor: pointer;
}
.switch.small { width: 26px; height: 15px; }
.switch.on { background: var(--accent); }
.switch:disabled { opacity: 0.4; cursor: default; }
.knob {
  position: absolute; top: 2px; left: 2px; width: 13px; height: 13px; border-radius: 50%; background: #fff;
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.3); transition: transform 0.15s;
}
.small .knob { width: 11px; height: 11px; }
.on .knob { transform: translateX(13px); }
.small.on .knob { transform: translateX(11px); }
.mixed { background: color-mix(in srgb, var(--accent) 55%, var(--line-strong)); }
.mixed .knob { transform: translateX(6px); }
.small.mixed .knob { transform: translateX(5px); }
</style>
