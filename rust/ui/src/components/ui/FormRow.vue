<script setup lang="ts">
// "Label … control" row inside a FormSection.
defineProps<{ label?: string; hint?: string }>();
</script>

<template>
  <div class="frow">
    <div v-if="label !== undefined" class="flabel">
      <span>{{ label }}</span>
      <span v-if="hint" class="muted small">{{ hint }}</span>
    </div>
    <div class="fctl"><slot /></div>
  </div>
</template>

<style scoped>
.frow { display: flex; align-items: center; gap: 12px; min-height: 32px; padding: 5px 0; }
.flabel { width: 150px; flex: none; display: flex; flex-direction: column; }
.fctl { flex: 1; min-width: 0; display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.fctl > :deep(input:not([type="checkbox"])), .fctl > :deep(select) { flex: 1; min-width: 120px; }
</style>
