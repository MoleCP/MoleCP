<script setup lang="ts">
// The stored structure of a log module (ADR 0062): fields with kind and share of the sampled lines, the time field
// and the files with their time range – never values or lines. Shown in AI Assistants → Sources → Logs and Data
// Catalog → Logs.
import type { LogSourceView } from "../../lib/api";
import { dateText } from "../../components/data/dataFormat";

defineProps<{ source: LogSourceView }>();
const sizeText = (n: number) => (n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`);
const timeText = (ms: number | null) => (ms === null ? "" : dateText(new Date(ms).toISOString()));
</script>

<template>
  <div v-if="source.format === 'table'" class="d-center d-muted d-caption" style="padding: 20px">
    A log table is read with read-only SQL through the database module – its columns are in the catalog of the database.
  </div>
  <div v-else-if="source.catalog" class="d-grow body">
    <div class="d-caption d-muted section">
      Fields · {{ source.catalog.sampledLines }} sampled lines<template v-if="source.catalog.timeField"> · time field {{ source.catalog.timeField }}</template>
    </div>
    <div v-for="f in source.catalog.fields" :key="f.name" class="d-row line">
      <span class="d-ellipsis d-grow selectable mono">{{ f.name }}</span>
      <span class="d-caption d-muted">{{ f.kind }}</span>
      <span class="d-caption d-muted d-num share">{{ f.percent }} %</span>
    </div>
    <div class="d-caption d-muted section">Files</div>
    <div v-for="f in source.catalog.files" :key="f.path" class="d-row line">
      <span class="d-ellipsis d-grow selectable mono">{{ f.path }}</span>
      <span v-if="f.compressed" class="d-caption d-muted">gz</span>
      <span v-if="f.first !== null" class="d-caption d-muted">{{ timeText(f.first) }} – {{ timeText(f.last) }}</span>
      <span class="d-caption d-muted d-num">{{ sizeText(f.size) }}</span>
    </div>
  </div>
  <div v-else class="d-center d-muted d-caption" style="padding: 20px">No structure yet – Access in AI Assistants → Sources → Logs reads the file list and a few lines.</div>
</template>

<style scoped>
.body { overflow-y: auto; padding: 4px 14px 12px; }
.section { padding: 10px 0 4px; }
.line { gap: 10px; padding: 3px 0; border-bottom: 1px solid var(--d-line); }
.share { width: 44px; text-align: right; }
.mono { font-family: var(--d-mono, ui-monospace, monospace); font-size: 12px; }
.selectable { user-select: text; }
</style>
