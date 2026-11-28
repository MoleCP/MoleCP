<script setup lang="ts">
// "Touch your security key – 1/2 Jump host X – then Y" while a login waits for the touch (window and panel).
import { computed } from "vue";
import { useOverview } from "../stores/overview";
import Icon from "./ui/Icon.vue";

const o = useOverview();
const touch = computed(() => o.data?.touch ?? null);
</script>

<template>
  <div v-if="touch" class="touch">
    <Icon name="hand" :size="22" class="accent" />
    <div class="col">
      <strong>Touch your security key</strong>
      <span v-if="touch.text !== 'Touch your security key'" class="muted small">{{ touch.text }}</span>
    </div>
  </div>
</template>

<style scoped>
.touch { display: flex; align-items: center; gap: 10px; padding: 8px 14px; background: var(--accent-soft); flex: none; }
.accent { color: var(--accent); }
</style>
