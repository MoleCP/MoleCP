<script setup lang="ts">
// Popover below its trigger (Sorting, Columns, table picker): click outside or Esc closes.
import { onBeforeUnmount, ref, watch } from "vue";

const props = withDefaults(defineProps<{ open: boolean; width?: number; align?: "left" | "right" }>(), { width: 340, align: "left" });
const emit = defineEmits<{ close: [] }>();
const root = ref<HTMLElement | null>(null);

function outside(event: MouseEvent) {
  if (root.value && event.target instanceof Node && !root.value.contains(event.target) && !(event.target as Element).closest?.(".d-menu")) emit("close");
}
function key(event: KeyboardEvent) {
  if (event.key === "Escape") {
    event.stopPropagation();
    emit("close");
  }
}
watch(
  () => props.open,
  (open) => {
    if (open) {
      window.addEventListener("mousedown", outside, true);
      window.addEventListener("keydown", key, true);
    } else {
      window.removeEventListener("mousedown", outside, true);
      window.removeEventListener("keydown", key, true);
    }
  },
  { immediate: true },
);
onBeforeUnmount(() => {
  window.removeEventListener("mousedown", outside, true);
  window.removeEventListener("keydown", key, true);
});
</script>

<template>
  <span ref="root" class="d-popover-anchor">
    <slot name="trigger" />
    <div v-if="open" class="d-popover" :class="`d-popover-${align}`" :style="{ width: `${width}px` }">
      <slot />
    </div>
  </span>
</template>

<style>
.d-popover-anchor {
  position: relative;
  display: inline-flex;
}
.d-popover {
  position: absolute;
  top: calc(100% + 7px);
  z-index: 500;
  background: var(--d-bar);
  border-radius: 9px;
  box-shadow: var(--d-shadow);
  padding: 12px 14px;
  cursor: default;
  font-size: 13px;
}
.d-popover-left {
  left: 0;
}
.d-popover-right {
  right: 0;
}
.d-popover h4 {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
}
</style>
