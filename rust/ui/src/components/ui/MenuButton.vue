<script setup lang="ts">
// Flat pop-up menu (no submenus – UX preference). Items: label, optional check mark, disabled, danger, divider, a
// section header, a grey detail on the right (`meta`), and items that keep the menu open (switches like the ☆ list
// of a Connect row – the menu shows the new state at once).
import { nextTick, onBeforeUnmount, ref } from "vue";
import { vTip } from "../../lib/tip";
import Icon, { type IconName } from "./Icon.vue";

export interface MenuItem {
  label?: string;
  checked?: boolean;
  disabled?: boolean;
  danger?: boolean;
  divider?: boolean;
  tip?: string;
  /** A section title instead of an item (not clickable). */
  header?: string;
  /** Grey detail on the right (a port, a path). */
  meta?: string;
  /** Picking it keeps the menu open (a switch among several). */
  keepOpen?: boolean;
  /** Leading icon (icons help recognition – rules/00). */
  icon?: IconName;
  action?: () => void;
}

const props = defineProps<{
  items: MenuItem[];
  disabled?: boolean;
  tip?: string;
  align?: "left" | "right";
  buttonClass?: string;
  ariaLabel?: string;
}>();
const emit = defineEmits<{ close: [] }>();
const open = ref(false);
const root = ref<HTMLElement | null>(null);
const pos = ref({ left: 0, top: 0 });
const menu = ref<HTMLElement | null>(null);

async function toggle() {
  if (props.disabled) return;
  open.value = !open.value;
  if (!open.value || !root.value) return;
  const r = root.value.getBoundingClientRect();
  pos.value = { left: r.left, top: r.bottom + 3 };
  await nextTick();
  const m = menu.value?.getBoundingClientRect();
  if (m) {
    let left = props.align === "left" ? r.left : r.right - m.width;
    left = Math.max(6, Math.min(left, window.innerWidth - m.width - 6));
    let top = r.bottom + 3;
    if (top + m.height > window.innerHeight - 6) top = Math.max(6, r.top - m.height - 3);
    pos.value = { left, top };
  }
  window.addEventListener("mousedown", outside, true);
}
function outside(e: MouseEvent) {
  if (menu.value?.contains(e.target as Node) || root.value?.contains(e.target as Node)) return;
  close();
}
function close() {
  if (open.value) emit("close");
  open.value = false;
  window.removeEventListener("mousedown", outside, true);
}
function pick(item: MenuItem) {
  if (item.disabled || item.header !== undefined) return;
  if (!item.keepOpen) close();
  item.action?.();
}
/** Opens the menu from code (e.g. again after an item loaded more entries). */
function show() {
  if (!open.value) void toggle();
}
defineExpose({ show });
onBeforeUnmount(close);
</script>

<template>
  <span ref="root" class="menu-root">
    <button
      type="button"
      :class="buttonClass ?? 'icon-btn'"
      :disabled="disabled"
      :aria-label="ariaLabel"
      :aria-expanded="open"
      v-tip="tip"
      @click.stop="toggle"
    >
      <slot />
    </button>
    <Teleport to="body">
      <div v-if="open" ref="menu" class="menu" :style="{ left: `${pos.left}px`, top: `${pos.top}px` }" role="menu">
        <template v-for="(item, i) in items" :key="i">
          <div v-if="item.divider" class="sep" />
          <div v-else-if="item.header !== undefined" class="header">{{ item.header }}</div>
          <div
            v-else
            class="item"
            :class="{ disabled: item.disabled, danger: item.danger }"
            role="menuitem"
            v-tip="item.tip"
            @click="pick(item)"
          >
            <span class="mark">{{ item.checked ? "✓" : "" }}</span><Icon v-if="item.icon" :name="item.icon" :size="13" class="micon" />{{ item.label }}<span v-if="item.meta" class="meta">{{ item.meta }}</span>
          </div>
        </template>
      </div>
    </Teleport>
  </span>
</template>

<style scoped>
.menu-root { display: inline-flex; flex: none; }
.menu {
  position: fixed; z-index: 1000; min-width: 160px; max-width: 520px; max-height: 70vh; overflow: auto; padding: 4px;
  background: var(--pane); border-radius: 7px; box-shadow: var(--shadow);
}
.item { display: flex; align-items: center; padding: 3px 10px 3px 4px; border-radius: 4px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.item:hover:not(.disabled) { background: var(--accent); color: #fff; }
.item.disabled { opacity: 0.4; }
.item.danger { color: var(--red); }
.item.danger:hover { color: #fff; }
.mark { width: 16px; flex: none; text-align: center; font-size: 11px; }
.sep { height: 0.5px; background: var(--line-strong); margin: 4px 6px; }
.micon { margin-right: 6px; vertical-align: -2px; }
.header { padding: 4px 10px 2px 20px; font-size: 11px; font-weight: 600; color: var(--muted); white-space: nowrap; }
.meta { margin-left: auto; padding-left: 16px; font-size: 11px; opacity: 0.6; font-variant-numeric: tabular-nums; overflow: hidden; text-overflow: ellipsis; }
</style>
