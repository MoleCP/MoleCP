<script setup lang="ts">
// Title line of a main window page (ADR 0061): the page name, one grey sentence what it is for, actions on the right.
defineProps<{ title: string; description?: string }>();
</script>

<template>
  <header class="page-header">
    <h1>{{ title }}</h1>
    <span v-if="description" class="muted ellipsis desc" v-tip="description">{{ description }}</span>
    <span class="spacer" />
    <slot />
  </header>
</template>

<style scoped>
.page-header { display: flex; align-items: center; gap: 12px; padding: 0 14px; height: 40px; flex: none; min-width: 0; border-bottom: 0.5px solid var(--line-strong); }
h1 { margin: 0; font-size: 14px; font-weight: 600; white-space: nowrap; }
.desc { min-width: 0; }
</style>
