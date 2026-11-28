<script setup lang="ts">
// Grouped form section (macOS `.formStyle(.grouped)`): header, rounded box with rows, footer note.
defineProps<{ title?: string; footer?: string }>();
</script>

<template>
  <section class="fsec">
    <div v-if="title || $slots.header" class="fhead"><slot name="header">{{ title }}</slot></div>
    <div class="fbox"><slot /></div>
    <div v-if="footer" class="ffoot muted small">{{ footer }}</div>
  </section>
</template>

<style scoped>
.fsec { margin-bottom: 14px; }
.fhead { font-weight: 600; font-size: 12px; margin: 0 4px 5px; display: flex; align-items: center; gap: 6px; }
.fbox { background: var(--pane); border: 0.5px solid var(--line); border-radius: 8px; padding: 2px 10px; }
.fbox > :deep(*:not(:last-child)) { border-bottom: 0.5px solid var(--line); }
.ffoot { margin: 5px 4px 0; }
</style>
