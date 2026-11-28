<script setup lang="ts">
defineProps<{ size?: number }>();
</script>

<template>
  <span class="spinner" :style="{ width: `${size ?? 12}px`, height: `${size ?? 12}px` }" aria-label="busy" />
</template>

<style scoped>
.spinner {
  display: inline-block; flex: none; border-radius: 50%; border: 1.6px solid var(--line-strong);
  border-top-color: var(--muted); animation: spin 0.8s linear infinite;
}
@keyframes spin { to { transform: rotate(360deg); } }
</style>
