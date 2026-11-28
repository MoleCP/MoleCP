<script setup lang="ts">
// Sheet-like dialog (top-centered like a macOS sheet). Esc = close unless `persistent`.
import { onBeforeUnmount, onMounted } from "vue";

const props = withDefaults(defineProps<{ width?: number; persistent?: boolean }>(), { width: 440, persistent: false });
const emit = defineEmits<{ close: [] }>();

function key(event: KeyboardEvent) {
  if (event.key === "Escape" && !props.persistent) {
    event.stopPropagation();
    emit("close");
  }
}
onMounted(() => window.addEventListener("keydown", key, true));
onBeforeUnmount(() => window.removeEventListener("keydown", key, true));
</script>

<template>
  <Teleport to="body">
    <div class="d-float d-modal-backdrop" @mousedown.self="!persistent && emit('close')">
      <div class="d-modal" :style="{ width: `${width}px` }" role="dialog" aria-modal="true">
        <slot />
      </div>
    </div>
  </Teleport>
</template>

<style>
.d-modal-backdrop {
  position: fixed;
  inset: 0;
  z-index: 8000;
  background: rgba(0, 0, 0, 0.22);
  display: flex;
  justify-content: center;
  align-items: flex-start;
  padding-top: 8vh;
}
.d-modal {
  max-width: calc(100vw - 32px);
  max-height: 84vh;
  overflow: auto;
  background: var(--d-bar);
  color: var(--d-fg);
  border-radius: 10px;
  box-shadow: var(--d-shadow);
  padding: 18px 20px;
  font-family: var(--d-sans);
  font-size: 13px;
}
.d-modal h2 {
  margin: 0 0 10px;
  font-size: 14px;
  font-weight: 600;
}
.d-modal .d-actions {
  display: flex;
  gap: 8px;
  align-items: center;
  justify-content: flex-end;
  margin-top: 16px;
}
</style>
