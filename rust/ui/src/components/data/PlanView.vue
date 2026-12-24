<script setup lang="ts">
// Answer of "Explain" (ADR 0080): what the plan says for certain on top (full scans with the planner's estimate), below
// the plan – as text with these lines marked, or as a grid for MySQL / MariaDB (their plan is a table).
import { computed, ref, watch } from "vue";
import type { QueryPlan, TabularResult } from "../../lib/api-data";
import type { ValueViewRequest } from "../../stores/dataBrowser";
import { vDtip } from "./tooltip";
import DIcon from "./DIcon.vue";
import ResultGrid from "./ResultGrid.vue";

const props = defineProps<{ plan: QueryPlan; result: TabularResult; version: number }>();
const emit = defineEmits<{ sort: [column: string]; export: [rows: number[]]; showValue: [request: Omit<ValueViewRequest, "context">] }>();
const marked = computed(() => new Set(props.plan.facts.map((f) => f.line)));
/** Only for this plan – the tab's hidden columns belong to its results */
const hidden = ref<string[]>([]);
watch(() => props.version, () => (hidden.value = []));
</script>

<template>
  <div class="d-col d-grow">
    <div class="d-plan-facts">
      <template v-if="plan.facts.length">
        <span
          v-for="(fact, i) in plan.facts"
          :key="i"
          v-dtip="'Estimated by the database when it planned the query – the query did not run. For a small table a full scan is normal, and a LIMIT can end it early.'"
          class="d-warn-text d-row"
          style="gap: 5px"
        >
          <DIcon name="warning" :size="12" /> {{ fact.text }}
        </span>
      </template>
      <span v-else class="d-muted">No full table scan in this plan. The query did not run.</span>
    </div>
    <pre v-if="plan.lines.length" class="d-plan-text d-grow"><span v-for="(line, i) in plan.lines" :key="i" :class="{ 'd-plan-mark': marked.has(i) }">{{ line }}
</span></pre>
    <ResultGrid
      v-else
      class="d-grow"
      :result="result"
      :version="version"
      :hidden="hidden"
      @sort="emit('sort', $event)"
      @hide="hidden = $event"
      @export="emit('export', $event)"
      @show-value="emit('showValue', $event)"
    />
  </div>
</template>

<style>
.d-plan-facts {
  display: flex;
  flex-direction: column;
  flex: none;
  gap: 3px;
  max-height: 110px;
  overflow-y: auto;
  padding: 7px 10px;
  border-bottom: 1px solid var(--d-line);
}
.d-plan-text {
  margin: 0;
  padding: 8px 0;
  overflow: auto;
  font-family: var(--d-mono);
  font-size: 12px;
  line-height: 1.5;
  user-select: text;
}
.d-plan-text > span {
  display: block;
  min-width: max-content;
  padding: 0 10px;
}
.d-plan-mark {
  color: var(--d-warn);
  font-weight: 600;
}
</style>
