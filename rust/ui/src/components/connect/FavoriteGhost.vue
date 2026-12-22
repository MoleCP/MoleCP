<script setup lang="ts">
// The module under the pointer while it is dragged onto a favorite (`lib/favoriteDrag.ts`).
import { favDrag } from "../../lib/favoriteDrag";
import Icon from "../ui/Icon.vue";
</script>

<template>
  <Teleport to="body">
    <div v-if="favDrag" class="ghost" :style="{ transform: `translate(${favDrag.x + 10}px, ${favDrag.y + 8}px)` }">
      <Icon :name="favDrag.item.icon" :size="12" />{{ favDrag.item.server }}<template v-if="favDrag.item.label !== 'Whole connection'"> · {{ favDrag.item.label }}</template>
    </div>
  </Teleport>
</template>

<style scoped>
.ghost { position: fixed; left: 0; top: 0; z-index: 2000; display: flex; align-items: center; gap: 6px; height: 26px; padding: 0 12px; border: 1px solid var(--accent); border-radius: 13px;
  background: color-mix(in srgb, var(--accent) 22%, var(--pane)); box-shadow: var(--shadow); pointer-events: none; white-space: nowrap; }
</style>
