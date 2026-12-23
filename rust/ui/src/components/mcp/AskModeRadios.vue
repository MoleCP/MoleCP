<script setup lang="ts">
// The three modes as radio rows with their explanation (AI Assistants → Access, setup – ADR 0076).
import type { AskMode } from "../../lib/api";
import { ASK_MODES } from "../../lib/askMode";
import Icon from "../ui/Icon.vue";

defineProps<{ modelValue: AskMode; disabled?: boolean }>();
const emit = defineEmits<{ "update:modelValue": [value: AskMode] }>();
</script>

<template>
  <div class="modes" :class="{ disabled }" role="radiogroup" aria-label="How often should assistants ask?">
    <label v-for="m in ASK_MODES" :key="m.mode">
      <input type="radio" name="ask-mode" :value="m.mode" :checked="m.mode === modelValue" :disabled="disabled" @change="emit('update:modelValue', m.mode)" />
      <Icon :name="m.icon" :size="15" :class="m.mode === modelValue ? 'accent' : 'muted'" />
      <span class="col">
        <span>{{ m.title }}<span v-if="m.mode === 'once'" class="muted"> (default)</span></span>
        <span class="muted small">{{ m.detail }}</span>
      </span>
    </label>
  </div>
</template>

<style scoped>
.modes { width: 100%; max-width: 560px; border: 0.5px solid var(--line-strong); border-radius: 8px; background: var(--pane); }
.modes.disabled { opacity: 0.5; }
label { display: flex; align-items: flex-start; gap: 8px; padding: 7px 10px; }
label + label { border-top: 0.5px solid var(--line); }
input { margin: 2px 0 0; accent-color: var(--accent); flex: none; }
.icon { margin-top: 1px; }
.accent { color: var(--accent); }
.col { gap: 1px; min-width: 0; }
</style>
