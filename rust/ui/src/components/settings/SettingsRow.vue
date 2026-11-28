<script setup lang="ts">
// One settings grid row: right-aligned label, content (first text baselines aligned).
defineProps<{ label: string }>();
</script>

<template>
  <div class="srow">
    <div class="slabel">{{ label }}</div>
    <div class="scontent"><slot /></div>
  </div>
</template>

<style scoped>
.srow { display: grid; grid-template-columns: 130px 1fr; column-gap: 12px; align-items: baseline; }
.slabel { text-align: right; }
.scontent { display: flex; flex-direction: column; gap: 5px; min-width: 0; align-items: flex-start; }
.scontent > :deep(.row) { flex-wrap: wrap; }
</style>
