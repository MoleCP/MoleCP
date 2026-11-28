<script setup lang="ts">
// Remote file list: virtualized rows, sortable columns, multi-selection, context menu,
// double-click/Return opens. Rows can be dragged to another file browser (server to server copy) – never to the Finder: nothing is
// downloaded while dragging.
import { useVirtualizer } from "@tanstack/vue-virtual";
import { computed, ref } from "vue";
import type { RemoteFile } from "../../lib/api";
import { bytes, date } from "../../lib/format";
import { primaryMod } from "../../lib/platform";
import Icon, { type IconName } from "../ui/Icon.vue";

export type SortKey = "name" | "size" | "modified";
const props = defineProps<{
  entries: RemoteFile[];
  selection: Set<string>;
  sort: { key: SortKey; asc: boolean };
  dropDir: string | null;
}>();
const emit = defineEmits<{
  select: [names: Set<string>];
  open: [name: string];
  sort: [key: SortKey];
  context: [e: MouseEvent, names: string[]];
  dragStart: [names: string[]];
  dragEnd: [];
}>();

const scroller = ref<HTMLElement | null>(null);
const anchor = ref<string | null>(null);
const virtualizer = useVirtualizer(
  computed(() => ({
    count: props.entries.length,
    getScrollElement: () => scroller.value,
    estimateSize: () => 22,
    overscan: 12,
  })),
);
const rows = computed(() => virtualizer.value.getVirtualItems());
const icon = (f: RemoteFile): IconName => (f.kind === "directory" ? "folder" : f.kind === "symlink" ? "arrowRight" : "log");

function click(e: MouseEvent, f: RemoteFile, index: number) {
  const next = new Set(props.selection);
  if (e.shiftKey && anchor.value) {
    const a = props.entries.findIndex((x) => x.name === anchor.value);
    const [from, to] = a < index ? [a, index] : [index, a];
    for (let i = from; i <= to; i++) next.add(props.entries[i]!.name);
  } else if (primaryMod(e)) {
    if (next.has(f.name)) next.delete(f.name);
    else next.add(f.name);
    anchor.value = f.name;
  } else {
    next.clear();
    next.add(f.name);
    anchor.value = f.name;
  }
  emit("select", next);
}
function context(e: MouseEvent, f: RemoteFile | null) {
  if (f && !props.selection.has(f.name)) emit("select", new Set([f.name]));
  const names = f ? (props.selection.has(f.name) ? [...props.selection] : [f.name]) : [];
  emit("context", e, names);
}
/** In-app type only (no text/plain or file URLs): other apps, the Finder included, cannot accept the drag. */
const DRAG_TYPE = "application/x-molecp-remote-files";
function dragStart(e: DragEvent, f: RemoteFile) {
  const names = props.selection.has(f.name) ? [...props.selection] : [f.name];
  if (!e.dataTransfer) return e.preventDefault();
  e.dataTransfer.setData(DRAG_TYPE, String(names.length));
  e.dataTransfer.effectAllowed = "copy";
  emit("dragStart", names);
}
function key(e: KeyboardEvent) {
  if (!props.entries.length) return;
  const idx = props.entries.findIndex((x) => x.name === anchor.value);
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    const n = Math.max(0, Math.min(props.entries.length - 1, idx + (e.key === "ArrowDown" ? 1 : -1)));
    const name = props.entries[n]!.name;
    anchor.value = name;
    emit("select", new Set([name]));
    virtualizer.value.scrollToIndex(n);
  } else if (e.key === "Enter" && props.selection.size === 1) {
    emit("open", [...props.selection][0]!);
  } else if (primaryMod(e) && e.key.toLowerCase() === "a") {
    e.preventDefault();
    emit("select", new Set(props.entries.map((x) => x.name)));
  }
}
const arrow = (k: SortKey) => (props.sort.key === k ? (props.sort.asc ? "▲" : "▼") : "");
</script>

<template>
  <div class="table" tabindex="0" @keydown="key">
    <div class="thead">
      <span class="c-name" @click="emit('sort', 'name')">Name <i>{{ arrow("name") }}</i></span>
      <span class="c-size" @click="emit('sort', 'size')">Size <i>{{ arrow("size") }}</i></span>
      <span class="c-date" @click="emit('sort', 'modified')">Modified <i>{{ arrow("modified") }}</i></span>
      <span class="c-perm">Permissions</span>
    </div>
    <div ref="scroller" class="tbody" @contextmenu="context($event, null)" @click.self="emit('select', new Set())">
      <div :style="{ height: `${virtualizer.getTotalSize()}px`, position: 'relative' }">
        <div
          v-for="r in rows"
          :key="entries[r.index]!.name"
          class="trow"
          :class="{ sel: selection.has(entries[r.index]!.name), odd: r.index % 2 === 1, drop: dropDir === entries[r.index]!.name }"
          :style="{ transform: `translateY(${r.start}px)` }"
          :data-dir="entries[r.index]!.kind === 'directory' ? entries[r.index]!.name : undefined"
          draggable="true"
          @click="click($event, entries[r.index]!, r.index)"
          @dblclick="emit('open', entries[r.index]!.name)"
          @contextmenu.stop="context($event, entries[r.index]!)"
          @dragstart="dragStart($event, entries[r.index]!)"
          @dragend="emit('dragEnd')"
        >
          <span class="c-name ellipsis"><Icon :name="icon(entries[r.index]!)" :class="entries[r.index]!.kind === 'directory' ? 'accent' : 'muted'" /> {{ entries[r.index]!.name }}</span>
          <span class="c-size muted">{{ entries[r.index]!.kind === "directory" ? "–" : bytes(entries[r.index]!.size) }}</span>
          <span class="c-date muted">{{ date(entries[r.index]!.modified) }}</span>
          <span class="c-perm muted mono">{{ entries[r.index]!.permissions ?? "" }}</span>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.table { display: flex; flex-direction: column; height: 100%; outline: none; background: var(--pane); }
.thead, .trow { display: grid; grid-template-columns: minmax(160px, 1fr) 90px 150px 100px; align-items: center; column-gap: 8px; padding: 0 10px; }
.thead { height: 24px; border-bottom: 0.5px solid var(--line-strong); font-size: 11.5px; color: var(--muted); flex: none; }
.thead span { cursor: pointer; }
.thead i { font-style: normal; font-size: 8px; }
.tbody { flex: 1; overflow: auto; min-height: 0; }
.trow { position: absolute; left: 0; right: 0; height: 22px; }
.trow.odd { background: var(--row-hover); }
.trow.sel { background: var(--accent); color: #fff; }
.trow.sel .muted, .trow.sel .accent { color: rgba(255, 255, 255, 0.85); }
.trow.drop { outline: 2px solid var(--accent); outline-offset: -2px; }
.c-size { text-align: right; font-variant-numeric: tabular-nums; }
.c-perm { font-size: 11px; }
.accent { color: var(--accent); }
</style>
