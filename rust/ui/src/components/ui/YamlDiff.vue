<script setup lang="ts">
// Line diff of two YAML texts (computed in Rust, `molecp_core::proposal::line_diff`): an AI proposal (ADR 0065), a
// version of the connections (ADR 0082).
import type { DiffLine } from "../../lib/api";
defineProps<{ lines: DiffLine[] }>();
</script>

<template>
  <div class="ydiff selectable">
    <template v-for="(l, i) in lines" :key="i">
      <div v-if="l.state === 'gap'" class="gap">… {{ l.count }} unchanged {{ l.count === 1 ? "line" : "lines" }}</div>
      <div v-else :class="l.state">{{ l.state === "added" ? "+ " : l.state === "removed" ? "- " : "  " }}{{ l.text }}</div>
    </template>
  </div>
</template>

<style scoped>
.ydiff { font: 11.5px/1.55 var(--mono); padding: 6px 0; max-height: 360px; overflow: auto; }
.ydiff div { padding: 0 10px; white-space: pre; }
.ydiff .added { background: color-mix(in srgb, var(--green) 14%, transparent); }
.ydiff .removed { background: color-mix(in srgb, var(--red) 12%, transparent); }
.ydiff .same { color: var(--muted); }
.ydiff .gap { color: var(--faint); background: var(--row-hover); }
</style>
