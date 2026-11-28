<script setup lang="ts">
// Signature (current argument highlighted), summary and example of the function around the cursor.
import type { FunctionHint } from "../../lib/api-data";

defineProps<{ hint: FunctionHint }>();
</script>

<template>
  <div class="d-hintbar">
    <div class="d-row" style="align-items: baseline; gap: 8px">
      <span class="d-mono">
        <b style="color: var(--d-function)">{{ hint.name }}</b>(<template v-for="(arg, i) in hint.arguments" :key="i"
          ><template v-if="i > 0">, </template
          ><span :class="{ 'd-hint-current': i === hint.argument }">{{ arg }}</span></template
        >)
      </span>
      <span v-if="hint.engines !== 'both'" class="d-hint-engine">{{ hint.engines === "mysql" ? "MySQL" : "PostgreSQL" }}</span>
    </div>
    <div class="d-muted d-caption">{{ hint.summary }}</div>
    <div v-if="hint.example" class="d-mono d-faint" style="font-size: 11px">e.g. {{ hint.example }}</div>
  </div>
</template>

<style>
.d-hintbar {
  padding: 4px 10px 5px;
  background: var(--d-bar);
  border-top: 1px solid var(--d-line);
  user-select: text;
  flex: none;
}
.d-hint-current {
  font-weight: 700;
  color: var(--d-accent);
  text-decoration: underline;
}
.d-hint-engine {
  font-size: 10px;
  color: var(--d-muted);
  background: var(--d-hover);
  border-radius: 7px;
  padding: 0 5px;
}
</style>
