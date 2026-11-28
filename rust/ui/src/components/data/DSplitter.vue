<script setup lang="ts">
// Drag handle between two panes. `axis` x = a vertical bar (left | right), y = horizontal bar (top / bottom).
// The model is the size of the pane before the bar, or after it with `after`.
const props = withDefaults(defineProps<{ axis: "x" | "y"; size: number; min?: number; max?: number; after?: boolean }>(), {
  min: 60,
  max: 4000,
  after: false,
});
const emit = defineEmits<{ "update:size": [number] }>();

function down(event: PointerEvent) {
  const el = event.currentTarget as HTMLElement;
  el.setPointerCapture(event.pointerId);
  const start = props.axis === "x" ? event.clientX : event.clientY;
  const initial = props.size;
  const move = (e: PointerEvent) => {
    const delta = (props.axis === "x" ? e.clientX : e.clientY) - start;
    const next = initial + (props.after ? -delta : delta);
    emit("update:size", Math.round(Math.min(props.max, Math.max(props.min, next))));
  };
  const up = () => {
    el.removeEventListener("pointermove", move);
    el.removeEventListener("pointerup", up);
    el.removeEventListener("pointercancel", up);
  };
  el.addEventListener("pointermove", move);
  el.addEventListener("pointerup", up);
  el.addEventListener("pointercancel", up);
  event.preventDefault();
}
</script>

<template>
  <div class="d-splitter" :class="axis === 'x' ? 'd-splitter-x' : 'd-splitter-y'" @pointerdown="down" />
</template>

<style>
.d-splitter {
  flex: none;
  background: var(--d-line);
  position: relative;
  z-index: 2;
}
.d-splitter-x {
  width: 1px;
  cursor: col-resize;
}
.d-splitter-y {
  height: 1px;
  cursor: row-resize;
}
.d-splitter::after {
  content: "";
  position: absolute;
}
.d-splitter-x::after {
  inset: 0 -3px;
}
.d-splitter-y::after {
  inset: -3px 0;
}
</style>
