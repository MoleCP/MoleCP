<script setup lang="ts">
// Sheet inside the window (alerts, prompts, small editors). No Return/Escape shortcuts unless `escape` is set.
import { onBeforeUnmount, onMounted } from "vue";
const props = defineProps<{ title?: string; width?: number; escape?: boolean }>();
const emit = defineEmits<{ close: [] }>();
function key(e: KeyboardEvent) {
  if (props.escape && e.key === "Escape") emit("close");
}
onMounted(() => window.addEventListener("keydown", key));
onBeforeUnmount(() => window.removeEventListener("keydown", key));
</script>

<template>
  <Teleport to="body">
    <div class="backdrop" @mousedown.self="escape && emit('close')">
      <div class="sheet" :style="{ width: `${width ?? 420}px` }" role="dialog">
        <div v-if="title" class="title">{{ title }}</div>
        <div class="body"><slot /></div>
        <div v-if="$slots.footer" class="footer"><slot name="footer" /></div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.backdrop { position: fixed; inset: 0; z-index: 900; background: rgba(0, 0, 0, 0.18); display: flex; align-items: flex-start; justify-content: center; padding-top: 60px; }
.sheet { max-width: calc(100vw - 24px); max-height: calc(100vh - 80px); display: flex; flex-direction: column; background: var(--pane); border-radius: 10px; box-shadow: var(--shadow); overflow: hidden; }
.title { font-weight: 600; font-size: 13px; padding: 14px 16px 4px; }
.body { padding: 8px 16px 12px; overflow: auto; min-height: 0; }
.footer { display: flex; justify-content: flex-end; gap: 8px; padding: 10px 16px 14px; }
</style>
