<script setup lang="ts">
// Group of connections: unfolds while hovered (stays open while the mouse is inside, like a submenu); click pins it.
// The rows stay rendered while folded (height 0, hidden): the panel reserves the height of the biggest folded group,
// so unfolding on hover never resizes the window (it jumped while the mouse moved over the groups, 2026-11-28).
import { computed } from "vue";
import type { ServerView } from "../../lib/api";
import { useOverview } from "../../stores/overview";
import Icon from "../ui/Icon.vue";
import PanelServerRow from "./PanelServerRow.vue";

const props = defineProps<{ name: string; servers: ServerView[]; pinned: boolean; hovered: boolean }>();
const emit = defineEmits<{ togglePin: []; hover: [inside: boolean] }>();
const o = useOverview();
const expanded = computed(() => props.pinned || props.hovered);
const p = computed(() => o.progress(props.servers));
</script>

<template>
  <div class="dep" @mouseenter="emit('hover', true)" @mouseleave="emit('hover', false)">
    <div class="head" :class="{ open: expanded }" @click="emit('togglePin')">
      <Icon name="chevronRight" :size="11" class="chev muted" :class="{ rot: expanded }" />
      <span class="grow">{{ name }}</span>
      <span class="small digits" :class="p.total > 0 && p.connected === p.total ? 'green' : 'muted'" v-tip="`${p.connected} of ${p.total} connected`">
        {{ p.total === 0 ? servers.length : `${p.connected}/${p.total}` }}
      </span>
      <Icon v-if="pinned" name="pin" :size="11" class="muted" />
    </div>
    <div class="rows" :class="{ folded: !expanded }" :data-hover-reserve="pinned ? null : ''">
      <div class="rows-inner">
        <PanelServerRow v-for="s in servers" :key="s.id" :server="s" />
      </div>
    </div>
  </div>
</template>

<style scoped>
.dep { padding: 0 8px; }
.head { display: flex; align-items: center; gap: 6px; padding: 4px 6px; border-radius: 5px; }
.head.open { background: var(--row-hover); }
.chev { transition: transform 0.12s; }
.chev.rot { transform: rotate(90deg); }
.digits { font-variant-numeric: tabular-nums; }
.rows-inner { padding: 0 6px 2px 22px; }
/* folded: no height and out of the tab order / accessibility tree, but still laid out – scrollHeight is its height */
.rows.folded { height: 0; overflow: hidden; visibility: hidden; }
</style>
