<script setup lang="ts">
// "Sorting (n)": ORDER BY columns – column, ascending/descending, remove, add, reset (like HeidiSQL).
import { computed } from "vue";
import { shiftClick } from "../../lib/platform";
import { useBrowser } from "./browserKey";
import { openMenuBelow } from "./menu";
import DIcon from "./DIcon.vue";

const browser = useBrowser();
const unused = computed(() => browser.allColumns.filter((c) => !browser.order.some((k) => k.column === c)));

function setColumn(index: number, column: string) {
  browser.setOrder(browser.order.map((k, i) => (i === index ? { ...k, column } : k)));
}
function setDescending(index: number, descending: boolean) {
  browser.setOrder(browser.order.map((k, i) => (i === index ? { ...k, descending } : k)));
}
function remove(index: number) {
  browser.setOrder(browser.order.filter((_k, i) => i !== index));
}
function add(event: MouseEvent) {
  openMenuBelow(
    event.currentTarget as HTMLElement,
    unused.value.map((column) => ({ label: column, action: () => browser.setOrder([...browser.order, { column, descending: false }]) })),
  );
}
</script>

<template>
  <div class="d-col" style="gap: 10px">
    <h4>Sorting</h4>
    <div v-if="!browser.order.length" class="d-muted d-caption">Not sorted. Add a column – or click a column header ({{ shiftClick() }} adds more).</div>
    <div v-for="(key, index) in browser.order" :key="index" class="d-row" style="gap: 8px">
      <span class="d-muted d-num" style="width: 18px; text-align: right">{{ index + 1 }}.</span>
      <select class="d-select" style="width: 190px" :value="key.column" @change="setColumn(index, ($event.target as HTMLSelectElement).value)">
        <option v-for="c in browser.allColumns.filter((c) => c === key.column || !browser.order.some((k) => k.column === c))" :key="c" :value="c">{{ c }}</option>
      </select>
      <span class="d-segmented">
        <button :class="{ 'd-active': !key.descending }" title="Ascending (A → Z, 0 → 9)" @click="setDescending(index, false)"><DIcon name="arrow-up" :size="11" /></button>
        <button :class="{ 'd-active': key.descending }" title="Descending (Z → A, 9 → 0)" @click="setDescending(index, true)"><DIcon name="arrow-down" :size="11" /></button>
      </span>
      <button class="d-icon-btn" title="Remove from the sort" @click="remove(index)"><DIcon name="minus" /></button>
    </div>
    <div style="height: 1px; background: var(--d-line)" />
    <div class="d-row">
      <button class="d-btn" :disabled="!unused.length" @click="add"><DIcon name="plus" :size="11" /> Add Column</button>
      <span class="d-spacer" />
      <button class="d-btn" :disabled="!browser.order.length" @click="browser.setOrder([])">Reset Sorting</button>
    </div>
  </div>
</template>
