<script setup lang="ts">
// Empty state: fills the space, icon + title + description + actions slot.
import Icon, { type IconName } from "./Icon.vue";
defineProps<{ icon?: IconName; title: string; description?: string }>();
</script>

<template>
  <div class="empty">
    <Icon v-if="icon" :name="icon" :size="34" class="muted" />
    <div class="title">{{ title }}</div>
    <div v-if="description" class="muted desc selectable">{{ description }}</div>
    <div class="actions"><slot /></div>
  </div>
</template>

<style scoped>
.empty { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 8px; padding: 30px; text-align: center; min-height: 0; }
.title { font-size: 15px; font-weight: 600; }
.desc { max-width: 460px; white-space: pre-line; }
.actions { display: flex; flex-direction: column; align-items: center; gap: 8px; margin-top: 4px; }
</style>
