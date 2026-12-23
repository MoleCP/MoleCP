<script setup lang="ts">
// Result grid: fixed rows of 20 px, only the visible rows are rendered (10k+ rows
// scroll smoothly), sticky header with key symbols and sort indicators, column resize, type colors, NULL grey.
// Click selects (⌘ toggles, ⇧ extends) and frames the cell (⌘C copies that value; several rows: tab-separated rows),
// ← → move the framed cell, double-click opens the value viewer, right-click: header / cell menus.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { copyText, type ColumnKind, type ColumnMarks, type SortKey, type TabularResult } from "../../lib/api-data";
import { flatValue, kindClass, markSymbols, tsv } from "./dataFormat";
import { cellMenu, headerMenu, type GridMenuContext } from "./gridMenus";
import { openMenu, type MenuItem } from "./menu";
import { hideTip, showTip, showValueTip, tipColumn } from "./tooltip";
import DIcon from "./DIcon.vue";

const props = withDefaults(
  defineProps<{
    result: TabularResult;
    /** Identity of the shown result – a new one resets selection, scroll and widths */
    version: number;
    order?: SortKey[];
    fallbackColumns?: string[];
    types?: Record<string, string>;
    marks?: Record<string, ColumnMarks>;
    hidden?: string[];
    serverSort?: boolean;
    quickFilter?: boolean;
    openInQuery?: boolean;
    exportable?: boolean;
    /** Further items for a value's right-click menu (an MCP answer: "Open in <tool>"), on top */
    cellItems?: (column: string, value: string | null, x: number, y: number) => MenuItem[];
  }>(),
  { order: () => [], fallbackColumns: () => [], types: () => ({}), marks: () => ({}), hidden: () => [], serverSort: false, quickFilter: false, openInQuery: false, exportable: true, cellItems: undefined },
);
const emit = defineEmits<{
  sort: [column: string, additive: boolean];
  setOrder: [order: SortKey[]];
  filter: [column: string, values: (string | null)[]];
  hide: [names: string[]];
  export: [rows: number[]];
  openInQuery: [rows: number[]];
  showValue: [request: { column: string; row: number; value: string | null; kind: ColumnKind; type: string | null }];
}>();

const ROW = 20;
const HEADER = 22;
const OVERSCAN = 10;

const scroller = ref<HTMLElement | null>(null);
const scrollTop = ref(0);
const viewport = ref(400);
const widths = ref<number[]>([]);
const selected = ref<Set<number>>(new Set());
const anchor = ref<number | null>(null);
const focusColumn = ref<number | null>(null);
let columnSignature = "";

const columns = computed(() => (props.result.columns.length ? props.result.columns : props.fallbackColumns));
const rows = computed(() => props.result.rows);
const visible = computed(() => columns.value.map((_c, i) => i).filter((i) => !props.hidden.includes(columns.value[i] ?? "")));
const totalWidth = computed(() => visible.value.reduce((sum, i) => sum + (widths.value[i] ?? 100), 0));
const range = computed(() => {
  const start = Math.max(0, Math.floor(scrollTop.value / ROW) - OVERSCAN);
  const end = Math.min(rows.value.length, Math.ceil((scrollTop.value + viewport.value) / ROW) + OVERSCAN);
  const list: number[] = [];
  for (let i = start; i < end; i++) list.push(i);
  return list;
});
const sortPosition = (name: string) => (props.order.length > 1 ? props.order.findIndex((k) => k.column === name) + 1 : 0);
const sortKey = (name: string) => props.order.find((k) => k.column === name);

/** Width from the header (+ symbols) and the first 50 values: 60–360 px */
function initialWidth(index: number, name: string): number {
  let longest = 0;
  for (const row of rows.value.slice(0, 50)) longest = Math.max(longest, Math.min((row[index] ?? "NULL").length, 60));
  const symbols = markSymbols(props.marks[name]).length;
  const header = name.length * 7 + symbols * 14 + 30;
  return Math.round(Math.min(Math.max(Math.max(longest * 7.5 + 16, header), 60), 360));
}

watch(
  () => props.version,
  () => {
    selected.value = new Set();
    anchor.value = null;
    focusColumn.value = null;
    const signature = columns.value.join("\u0001");
    if (signature !== columnSignature || widths.value.length !== columns.value.length) {
      columnSignature = signature;
      widths.value = columns.value.map((name, i) => initialWidth(i, name));
    }
    if (scroller.value) scroller.value.scrollTop = 0;
    scrollTop.value = 0;
  },
  { immediate: true },
);
// marks arrive after the rows (structure loads in parallel): make room for the symbols
watch(
  () => props.marks,
  () => {
    widths.value = widths.value.map((w, i) => {
      const name = columns.value[i] ?? "";
      return Math.max(w, Math.min(name.length * 7 + markSymbols(props.marks[name]).length * 14 + 30, 360));
    });
  },
);

let frame = 0;
function onScroll() {
  if (frame) return;
  frame = requestAnimationFrame(() => {
    frame = 0;
    if (scroller.value) scrollTop.value = scroller.value.scrollTop;
  });
  hideTip();
}
let observer: ResizeObserver | null = null;
onMounted(() => {
  if (!scroller.value) return;
  observer = new ResizeObserver(() => (viewport.value = scroller.value?.clientHeight ?? 400));
  observer.observe(scroller.value);
  viewport.value = scroller.value.clientHeight;
});
onBeforeUnmount(() => {
  observer?.disconnect();
  cancelAnimationFrame(frame);
  hideTip();
});

// MARK: Selection

function cellAt(event: Event): { row: number; column: number | null } | null {
  const el = (event.target as HTMLElement | null)?.closest?.("[data-r]") as HTMLElement | null;
  if (!el) return null;
  const cell = (event.target as HTMLElement).closest("[data-c]") as HTMLElement | null;
  return { row: Number(el.dataset.r), column: cell ? Number(cell.dataset.c) : null };
}

function select(row: number, event: MouseEvent | KeyboardEvent) {
  const next = new Set(event.shiftKey || event.metaKey || event.ctrlKey ? selected.value : []);
  if (event.shiftKey && anchor.value !== null) {
    const [a, b] = [Math.min(anchor.value, row), Math.max(anchor.value, row)];
    for (let i = a; i <= b; i++) next.add(i);
  } else if (event.metaKey || event.ctrlKey) {
    if (next.has(row)) next.delete(row);
    else next.add(row);
    anchor.value = row;
  } else {
    next.add(row);
    anchor.value = row;
  }
  selected.value = next;
}

function onMouseDown(event: MouseEvent) {
  const hit = cellAt(event);
  if (!hit) return;
  if (event.button === 2) {
    if (!selected.value.has(hit.row)) {
      selected.value = new Set([hit.row]);
      anchor.value = hit.row;
    }
  } else select(hit.row, event);
  if (hit.column !== null) focusColumn.value = hit.column;
  scroller.value?.focus({ preventScroll: true });
}

function sortedSelection(): number[] {
  return [...selected.value].filter((r) => r < rows.value.length).sort((a, b) => a - b);
}

function showValue(row: number, column: number) {
  const name = columns.value[column];
  if (name === undefined) return;
  emit("showValue", { column: name, row, value: rows.value[row]?.[column] ?? null, kind: props.result.kinds[column] ?? "text", type: props.types[name] ?? null });
}

function onDoubleClick(event: MouseEvent) {
  const hit = cellAt(event);
  if (hit && hit.column !== null) showValue(hit.row, hit.column);
}

function copyRows(list: number[]) {
  if (!list.length) return;
  const lines = [columns.value.join("\t"), ...list.map((r) => (rows.value[r] ?? []).map(tsv).join("\t"))];
  void copyText(lines.join("\n"));
}

/** ⌘C: the framed cell when one row is selected, else the selected rows */
function copySelection() {
  const list = sortedSelection();
  const row = list[0];
  if (list.length === 1 && row !== undefined && focusColumn.value !== null) void copyText(rows.value[row]?.[focusColumn.value] ?? "NULL");
  else copyRows(list);
}

function scrollRowIntoView(row: number) {
  const el = scroller.value;
  if (!el) return;
  const top = row * ROW;
  if (top < el.scrollTop) el.scrollTop = top;
  else if (top + ROW > el.scrollTop + el.clientHeight - HEADER) el.scrollTop = top + ROW - el.clientHeight + HEADER;
}

function scrollColumnIntoView(column: number) {
  const el = scroller.value;
  if (!el) return;
  let left = 0;
  for (const i of visible.value) {
    if (i === column) break;
    left += widths.value[i] ?? 100;
  }
  const width = widths.value[column] ?? 100;
  if (left < el.scrollLeft) el.scrollLeft = left;
  else if (left + width > el.scrollLeft + el.clientWidth) el.scrollLeft = left + width - el.clientWidth;
}

function onKey(event: KeyboardEvent) {
  const mod = event.metaKey || event.ctrlKey;
  if (mod && event.key.toLowerCase() === "c") {
    event.preventDefault();
    copySelection();
  } else if (mod && event.key.toLowerCase() === "a") {
    event.preventDefault();
    selected.value = new Set(rows.value.map((_r, i) => i));
  } else if (event.key === "ArrowDown" || event.key === "ArrowUp" || event.key === "PageDown" || event.key === "PageUp") {
    event.preventDefault();
    if (!rows.value.length) return;
    const page = Math.max(1, Math.floor(viewport.value / ROW) - 2);
    const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : event.key === "PageDown" ? page : -page;
    const current = anchor.value ?? -1;
    const row = Math.min(rows.value.length - 1, Math.max(0, current + step));
    if (event.shiftKey && anchor.value !== null) {
      const next = new Set(selected.value);
      next.add(row);
      selected.value = next;
      anchor.value = row;
    } else {
      selected.value = new Set([row]);
      anchor.value = row;
    }
    scrollRowIntoView(row);
  } else if ((event.key === "ArrowLeft" || event.key === "ArrowRight") && focusColumn.value !== null && selected.value.size === 1) {
    event.preventDefault();
    const position = visible.value.indexOf(focusColumn.value);
    const next = visible.value[Math.max(0, Math.min(visible.value.length - 1, position + (event.key === "ArrowLeft" ? -1 : 1)))];
    if (next !== undefined) {
      focusColumn.value = next;
      void nextTick(() => scrollColumnIntoView(next));
    }
  } else if (event.key === "Enter" && focusColumn.value !== null && anchor.value !== null) {
    event.preventDefault();
    showValue(anchor.value, focusColumn.value);
  }
}

// MARK: Menus, tooltips

function menuContext(): GridMenuContext {
  return {
    columns: columns.value,
    hidden: props.hidden,
    order: props.order,
    serverSort: props.serverSort,
    quickFilter: props.quickFilter,
    openInQuery: props.openInQuery,
    exportable: props.exportable,
    onSetOrder: (order) => emit("setOrder", order),
    onHide: (names) => emit("hide", names),
    onFilter: (column, values) => emit("filter", column, values),
    onCopyText: (text) => void copyText(text),
    onCopyRows: copyRows,
    onShowValue: showValue,
    onOpenInQuery: (list) => emit("openInQuery", list),
    onExport: (list) => emit("export", list),
  };
}

function onCellMenu(event: MouseEvent) {
  const hit = cellAt(event);
  if (!hit) return;
  event.preventDefault();
  hideTip();
  const { clientX: x, clientY: y } = event;
  const name = hit.column === null ? undefined : columns.value[hit.column];
  const extra = name === undefined || hit.column === null ? [] : (props.cellItems?.(name, rows.value[hit.row]?.[hit.column] ?? null, x, y) ?? []);
  openMenu(x, y, [...extra, ...(extra.length ? [{ separator: true } as const] : []), ...cellMenu(menuContext(), rows.value, sortedSelection(), hit.row, hit.column)]);
}

function onHeaderMenu(event: MouseEvent, column: number | null) {
  event.preventDefault();
  hideTip();
  openMenu(event.clientX, event.clientY, headerMenu(menuContext(), column));
}

function onCellHover(event: MouseEvent) {
  const target = event.target as HTMLElement;
  const cell = target.closest("[data-c]") as HTMLElement | null;
  const rowEl = target.closest("[data-r]") as HTMLElement | null;
  if (!cell || !rowEl) return hideTip();
  const row = Number(rowEl.dataset.r);
  const column = Number(cell.dataset.c);
  const value = rows.value[row]?.[column] ?? null;
  // short single-line values are fully visible – no tooltip
  if (value === null || (!value.includes("\n") && cell.scrollWidth <= cell.clientWidth)) return hideTip();
  const name = columns.value[column] ?? "";
  showValueTip(`cell ${props.version} ${row} ${column}`, event.clientX, event.clientY, name, props.types[name] ?? null, props.result.kinds[column] ?? "text", value);
}

function onHeaderHover(event: MouseEvent, column: number) {
  const name = columns.value[column] ?? "";
  showTip(`header ${name}`, event.clientX, event.clientY, () => tipColumn(name, props.types[name] ?? null, props.marks[name], true));
}

// MARK: Header click and resize

let resizing = false;
function startResize(event: PointerEvent, column: number) {
  event.stopPropagation();
  event.preventDefault();
  const el = event.currentTarget as HTMLElement;
  el.setPointerCapture(event.pointerId);
  const start = event.clientX;
  const initial = widths.value[column] ?? 100;
  resizing = true;
  const move = (e: PointerEvent) => {
    const next = [...widths.value];
    next[column] = Math.max(40, Math.round(initial + e.clientX - start));
    widths.value = next;
  };
  const up = () => {
    el.removeEventListener("pointermove", move);
    el.removeEventListener("pointerup", up);
    setTimeout(() => (resizing = false), 0);
  };
  el.addEventListener("pointermove", move);
  el.addEventListener("pointerup", up);
}

function headerClick(event: MouseEvent, column: number) {
  if (resizing) return;
  hideTip();
  const name = columns.value[column];
  if (name !== undefined) emit("sort", name, event.shiftKey);
}
</script>

<template>
  <div
    ref="scroller"
    class="d-grid"
    tabindex="0"
    @scroll="onScroll"
    @keydown="onKey"
    @mouseleave="hideTip()"
  >
    <div class="g-inner" :style="{ width: `${totalWidth}px`, height: `${HEADER + rows.length * ROW}px` }">
      <div class="g-head" :style="{ width: `${totalWidth}px` }" @contextmenu="onHeaderMenu($event, null)">
        <div
          v-for="c in visible"
          :key="c"
          class="g-hcell"
          :style="{ width: `${widths[c]}px` }"
          @click="headerClick($event, c)"
          @contextmenu.stop="onHeaderMenu($event, c)"
          @mouseenter="onHeaderHover($event, c)"
          @mouseleave="hideTip()"
        >
          <template v-for="(symbol, s) in markSymbols(marks[columns[c] ?? ''])" :key="s">
            <DIcon :name="symbol.kind" :size="11" :style="{ color: symbol.color, opacity: symbol.faded ? 0.55 : 1 }" />
          </template>
          <span class="g-hname">{{ columns[c] }}</span>
          <span v-if="sortPosition(columns[c] ?? '')" class="g-sortpos">{{ sortPosition(columns[c] ?? "") }}</span>
          <DIcon v-if="sortKey(columns[c] ?? '')" :name="sortKey(columns[c] ?? '')?.descending ? 'arrow-down' : 'arrow-up'" :size="10" class="g-sortdir" />
          <span class="g-resize" @pointerdown="startResize($event, c)" @click.stop />
        </div>
      </div>
      <div
        class="g-body"
        :style="{ height: `${rows.length * ROW}px` }"
        @mousedown="onMouseDown"
        @dblclick="onDoubleClick"
        @contextmenu="onCellMenu"
        @mousemove="onCellHover"
      >
        <div
          v-for="r in range"
          :key="r"
          class="g-row"
          :class="{ 'g-alt': r % 2 === 1, 'g-sel': selected.has(r) }"
          :style="{ transform: `translateY(${r * ROW}px)`, width: `${totalWidth}px` }"
          :data-r="r"
        >
          <div
            v-for="c in visible"
            :key="c"
            class="g-cell"
            :class="[(rows[r]?.[c] ?? null) === null ? 'k-null' : kindClass(result.kinds[c]), { 'g-focus': focusColumn === c && selected.has(r) }]"
            :style="{ width: `${widths[c]}px` }"
            :data-c="c"
          >{{ (rows[r]?.[c] ?? null) === null ? "NULL" : flatValue(rows[r]?.[c] ?? "") }}</div>
        </div>
      </div>
    </div>
  </div>
</template>

<style>
.d-grid {
  position: relative;
  overflow: auto;
  outline: none;
  background: var(--d-bg);
  font-family: var(--d-mono);
  font-size: 12px;
  user-select: none;
  min-height: 0;
  min-width: 0;
  contain: strict;
}
.d-grid .g-inner {
  position: relative;
  min-width: 100%;
}
.d-grid .g-head {
  position: sticky;
  top: 0;
  z-index: 3;
  display: flex;
  height: 22px;
  background: var(--d-bar);
  border-bottom: 1px solid var(--d-line);
  font-family: var(--d-sans);
  font-size: 11.5px;
  min-width: 100%;
}
.d-grid .g-hcell {
  position: relative;
  flex: none;
  display: flex;
  align-items: center;
  gap: 3px;
  padding: 0 6px;
  border-right: 1px solid var(--d-line-soft);
  overflow: hidden;
  white-space: nowrap;
  cursor: default;
  font-weight: 500;
}
.d-grid .g-hcell:hover {
  background: var(--d-hover);
}
.d-grid .g-hname {
  overflow: hidden;
  text-overflow: ellipsis;
  min-width: 0;
}
.d-grid .g-sortpos {
  font-size: 10px;
  font-weight: 800;
  color: var(--d-accent);
}
.d-grid .g-sortdir {
  margin-left: auto;
  color: var(--d-muted);
}
.d-grid .g-resize {
  position: absolute;
  top: 0;
  right: 0;
  width: 6px;
  height: 100%;
  cursor: col-resize;
}
.d-grid .g-body {
  position: relative;
}
.d-grid .g-row {
  position: absolute;
  top: 0;
  left: 0;
  height: 20px;
  display: flex;
  will-change: transform;
}
.d-grid .g-row.g-alt {
  background: var(--d-alt);
}
.d-grid .g-row.g-sel {
  background: var(--d-sel);
}
.d-grid:focus .g-row.g-sel {
  background: var(--d-sel-strong);
}
.d-grid .g-cell {
  flex: none;
  height: 20px;
  line-height: 20px;
  padding: 0 6px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  border-right: 1px solid var(--d-line-soft);
}
.d-grid .g-cell.g-focus {
  box-shadow: inset 0 0 0 1.5px rgba(255, 255, 255, 0.9), inset 0 0 0 2.5px var(--d-accent);
  border-radius: 3px;
}
</style>
