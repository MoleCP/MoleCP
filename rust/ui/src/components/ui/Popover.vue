<script setup lang="ts">
// A floating box at an element (the ☆ of a Connect row, a favorite's ▾): below it, above it without room, inside the
// window. Closes with Escape or a click outside – the anchor itself counts as inside, its button toggles.
import { nextTick, onBeforeUnmount, onMounted, ref } from "vue";

const props = defineProps<{ anchor: HTMLElement | null; label: string }>();
const emit = defineEmits<{ close: [] }>();
const box = ref<HTMLElement | null>(null);
const pos = ref({ left: 0, top: 0 });

function place() {
  const r = props.anchor?.getBoundingClientRect();
  const b = box.value?.getBoundingClientRect();
  if (!r || !b) return;
  const left = Math.max(6, Math.min(r.left, window.innerWidth - b.width - 6));
  let top = r.bottom + 5;
  if (top + b.height > window.innerHeight - 6) top = r.top - b.height - 5 >= 6 ? r.top - b.height - 5 : Math.max(6, window.innerHeight - b.height - 6);
  pos.value = { left, top };
}
const size = new ResizeObserver(place);
function outside(e: MouseEvent) {
  const t = e.target as Node;
  if (!box.value?.contains(t) && !props.anchor?.contains(t)) emit("close");
}
function key(e: KeyboardEvent) {
  if (e.key !== "Escape") return;
  e.stopPropagation();
  emit("close");
}
onMounted(async () => {
  window.addEventListener("mousedown", outside, true);
  window.addEventListener("keydown", key, true);
  window.addEventListener("resize", place);
  await nextTick();
  place();
  if (box.value) size.observe(box.value);
});
onBeforeUnmount(() => {
  size.disconnect();
  window.removeEventListener("mousedown", outside, true);
  window.removeEventListener("keydown", key, true);
  window.removeEventListener("resize", place);
});
</script>

<template>
  <Teleport to="body">
    <div ref="box" class="popover" role="dialog" :aria-label="label" data-popover :style="{ left: `${pos.left}px`, top: `${pos.top}px` }"><slot /></div>
  </Teleport>
</template>

<style scoped>
.popover { position: fixed; z-index: 900; max-width: calc(100vw - 12px); max-height: calc(100vh - 12px); overflow: auto; padding: 10px 12px; background: var(--pane);
  border-radius: 9px; box-shadow: var(--shadow); }
</style>
