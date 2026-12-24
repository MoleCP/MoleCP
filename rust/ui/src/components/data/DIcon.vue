<script setup lang="ts">
// Small stroke icons for the Data / MCP tabs (SF-Symbol-like, drawn inline – no icon font, no remote assets).
import { computed } from "vue";

const props = withDefaults(defineProps<{ name: string; size?: number; fill?: boolean }>(), { size: 14, fill: false });

const paths: Record<string, string> = {
  "chevron-left": "M15 6l-6 6 6 6",
  "chevron-right": "M9 6l6 6-6 6",
  "chevron-down": "M6 9l6 6 6-6",
  "first-page": "M6 5v14M17 6l-6 6 6 6",
  reload: "M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7",
  reset: "M4 11a8 8 0 1 1 2.3 5.7M4 4v7h7",
  "x-circle": "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM9 9l6 6M15 9l-6 6",
  x: "M6 6l12 12M18 6L6 18",
  plus: "M12 5v14M5 12h14",
  minus: "M5 12h14",
  "window-plus": "M3 6a2 2 0 0 1 2-2h11a2 2 0 0 1 2 2v3M3 9h15M3 6v11a2 2 0 0 0 2 2h7M18 14v7M14.5 17.5h7",
  // two tabs side by side
  split: "M3 5h18v14H3zM12 5v14",
  table: "M3 5h18v14H3zM3 10h18M3 15h18M9 5v14",
  eye: "M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12zM12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
  cylinder: "M4 6c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3zM4 6v12c0 1.7 3.6 3 8 3s8-1.3 8-3V6M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3",
  key: "M14.5 9.5a4.5 4.5 0 1 1-1.3-3.2 4.5 4.5 0 0 1 1.3 3.2zM13.2 12.8L21 20.6M17.5 17l2-2M19.5 19l1.5-1.5",
  link: "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1",
  sort: "M7 4v16M3.5 7.5L7 4l3.5 3.5M17 20V4M13.5 16.5L17 20l3.5-3.5",
  columns: "M3 5h18v14H3zM9 5v14M15 5v14",
  export: "M12 3v12M8 7l4-4 4 4M5 13v6h14v-6",
  copy: "M8 8h11v13H8zM5 16H4V3h11v1",
  play: "M7 4l13 8-13 8z",
  history: "M3 12a9 9 0 1 0 2.6-6.4M3 4v5h5M12 7v5l3 2",
  warning: "M12 3l10 18H2zM12 10v5M12 18v.5",
  info: "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 11v6M12 7.5v.5",
  search: "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM21 21l-5-5",
  sparkles: "M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8zM19 15l.8 2.2L22 18l-2.2.8L19 21l-.8-2.2L16 18l2.2-.8z",
  book: "M4 4h6a3 3 0 0 1 3 3v13a2 2 0 0 0-2-2H4zM20 4h-6a3 3 0 0 0-3 3v13a2 2 0 0 1 2-2h7z",
  trash: "M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3",
  ellipsis: "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM8 12h.01M12 12h.01M16 12h.01",
  cursor: "M9 4h6M9 20h6M12 4v16",
  "arrow-up": "M12 20V4M6 10l6-6 6 6",
  "arrow-down": "M12 4v16M6 14l6 6 6-6",
  check: "M5 12l5 5 9-10",
  external: "M14 4h6v6M20 4l-9 9M17 14v6H4V7h6",
  hand: "M8 13V5.5a1.5 1.5 0 0 1 3 0V12M11 11V4.5a1.5 1.5 0 0 1 3 0V12M14 11.5V6a1.5 1.5 0 0 1 3 0v8a7 7 0 0 1-7 7h-.5A6.5 6.5 0 0 1 4 16l-1.6-3.4a1.5 1.5 0 0 1 2.6-1.5L8 15",
  lock: "M6 11h12v10H6zM8 11V7a4 4 0 0 1 8 0v4",
  tray: "M3 13l3-8h12l3 8v6H3zM3 13h5l1 3h6l1-3h5",
  "open-query": "M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5",
  wrench: "M14.7 6.3a4 4 0 0 0-5.4 5.4L3.5 17.5a2.1 2.1 0 0 0 3 3l5.8-5.8a4 4 0 0 0 5.4-5.4l-2.6 2.6-2.3-.5-.5-2.3z",
  lines: "M4 6h16M4 12h10M4 18h13",
  dot: "M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8z",
  // temporary query tab (not saved) and "Keep" (save it)
  clock: "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 7v5l3 2",
  pencil: "M4 20l1-4L16 5l3 3L8 19zM14 7l3 3",
  filter: "M3 5h18l-7 8v6l-4-2v-4z",
  bars: "M5 20V11M12 20V5M19 20v-6M3 20h18",
  "eye-off": "M3 3l18 18M10.6 10.6a2 2 0 0 0 2.8 2.8M6.7 6.7C3.9 8.4 2 12 2 12s3.6 7 10 7c1.9 0 3.6-.6 5-1.5M9.9 5.2A9.6 9.6 0 0 1 12 5c6.4 0 10 7 10 7s-.8 1.6-2.4 3.3",
  save: "M5 3h11l3 3v15H5zM8 3v5h7V3M8 21v-7h8v7",
  // "Format" in the Query tab: lines with indented ones
  format: "M4 5h16M8 10h12M8 15h12M4 20h16",
};

const d = computed(() => paths[props.name] ?? "");
</script>

<template>
  <svg
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    :fill="fill ? 'currentColor' : 'none'"
    stroke="currentColor"
    stroke-width="2"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
    style="flex: none"
  >
    <path :d="d" />
  </svg>
</template>
