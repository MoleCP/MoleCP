<script setup lang="ts">
// "Columns (shown/all)": show or hide columns of the grid (kept per table); long ENUM types shortened.
import { computed } from "vue";
import { useBrowser } from "./browserKey";
import { kindClass, kindOfType, shortType } from "./dataFormat";
import { hideTip, showTip, tipHeader } from "./tooltip";
import { h } from "vue";
import { phraseQuery } from "../../lib/search";

const browser = useBrowser();
const all = computed(() => browser.allColumns);
const hidden = computed(() => browser.hidden(browser.tableHiddenKey));
const listed = computed(() => {
  const query = phraseQuery(browser.columnSearch);
  return query.empty ? all.value : all.value.filter((c) => query.matches(c));
});

function toggle(column: string, show: boolean) {
  const next = show ? hidden.value.filter((c) => c !== column) : [...hidden.value, column];
  // keep at least one column
  if (next.length < all.value.length) browser.setHidden(browser.tableHiddenKey, next);
}
function tip(event: MouseEvent, column: string) {
  const type = browser.columnTypes[column] ?? null;
  showTip(`column ${column}`, event.clientX, event.clientY, () => h("div", tipHeader(column, type)));
}
</script>

<template>
  <div class="d-col" style="gap: 8px">
    <div class="d-row">
      <h4>Columns</h4>
      <span class="d-spacer" />
      <button class="d-btn" :disabled="!hidden.length" @click="browser.setHidden(browser.tableHiddenKey, [])">Show All</button>
      <button class="d-btn" :disabled="all.length < 2" title="Hides all but the first column" @click="browser.setHidden(browser.tableHiddenKey, all.slice(1))">Hide All</button>
    </div>
    <input v-model="browser.columnSearch" class="d-input" placeholder="Find column" />
    <div class="d-col" style="max-height: 340px; overflow-y: auto; gap: 1px">
      <label v-for="column in listed" :key="column" class="d-check d-colrow" @mouseenter="tip($event, column)" @mouseleave="hideTip()">
        <input type="checkbox" :checked="!hidden.includes(column)" @change="toggle(column, ($event.target as HTMLInputElement).checked)" />
        <span class="d-ellipsis" style="flex: 1">{{ column }}</span>
        <span v-if="browser.columnTypes[column]" class="d-mono d-ellipsis" :class="kindClass(kindOfType(browser.columnTypes[column]))" style="font-size: 11px; max-width: 130px">{{
          shortType(browser.columnTypes[column] ?? "")
        }}</span>
      </label>
    </div>
  </div>
</template>

<style>
.d-colrow {
  padding: 2px 2px;
  min-height: 21px;
}
</style>
