<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, watch } from "vue";
import { contextMenu } from "../../lib/contextMenu";
import Icon from "./Icon.vue";
import type { MenuItem } from "./MenuButton.vue";

const el = ref<HTMLElement | null>(null);
const pos = ref({ left: 0, top: 0 });
watch(contextMenu, async (m) => {
  if (!m) return;
  pos.value = { left: m.x, top: m.y };
  await nextTick();
  const r = el.value?.getBoundingClientRect();
  if (r) {
    pos.value = {
      left: Math.max(4, Math.min(m.x, window.innerWidth - r.width - 4)),
      top: Math.max(4, Math.min(m.y, window.innerHeight - r.height - 4)),
    };
  }
});
function close() {
  contextMenu.value = null;
}
function outside(e: MouseEvent) {
  if (contextMenu.value && !el.value?.contains(e.target as Node)) close();
}
window.addEventListener("mousedown", outside, true);
window.addEventListener("blur", close);
onBeforeUnmount(() => {
  window.removeEventListener("mousedown", outside, true);
  window.removeEventListener("blur", close);
});
function pick(item: MenuItem) {
  if (item.disabled || item.header !== undefined) return;
  close();
  item.action?.();
}
</script>

<template>
  <Teleport to="body">
    <div v-if="contextMenu" ref="el" class="menu" :style="{ left: `${pos.left}px`, top: `${pos.top}px` }" role="menu" @contextmenu.prevent>
      <template v-for="(item, i) in contextMenu.items" :key="i">
        <div v-if="item.divider" class="sep" />
        <div v-else-if="item.header !== undefined" class="header">{{ item.header }}</div>
        <div v-else class="item" :class="{ disabled: item.disabled, danger: item.danger }" @click="pick(item)">
          <span class="mark">{{ item.checked ? "✓" : "" }}</span><Icon v-if="item.icon" :name="item.icon" :size="13" class="micon" />{{ item.label
          }}<span v-if="item.meta" class="meta">{{ item.meta }}</span>
        </div>
      </template>
    </div>
  </Teleport>
</template>

<style scoped>
.menu { position: fixed; z-index: 1001; min-width: 180px; max-width: 520px; padding: 4px; background: var(--pane); border-radius: 7px; box-shadow: var(--shadow); }
.item { display: flex; align-items: center; padding: 3px 10px 3px 4px; border-radius: 4px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.item:hover:not(.disabled) { background: var(--accent); color: #fff; }
.item.disabled { opacity: 0.4; }
.item.danger { color: var(--red); }
.item.danger:hover { color: #fff; }
.mark { width: 16px; flex: none; text-align: center; font-size: 11px; }
.sep { height: 0.5px; background: var(--line-strong); margin: 4px 6px; }
.micon { margin-right: 6px; vertical-align: -2px; flex: none; }
.header { padding: 4px 10px 2px 20px; font-size: 11px; font-weight: 600; color: var(--muted); white-space: nowrap; }
.meta { margin-left: auto; padding-left: 16px; font-size: 11px; opacity: 0.6; overflow: hidden; text-overflow: ellipsis; }
</style>
