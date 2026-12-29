<script setup lang="ts">
// Small inline icon set (stroke icons, 16×16) – bundled, no remote fonts (strict CSP).
import { computed } from "vue";

export type IconName = keyof typeof paths;

const paths = {
  // drag handle of sortable rows (two columns of dots)
  grip: "M6 3.5h.01M10 3.5h.01M6 8h.01M10 8h.01M6 12.5h.01M10 12.5h.01",
  search: "M7 12.5a5.5 5.5 0 1 0 0-11 5.5 5.5 0 0 0 0 11zM11 11l3.5 3.5",
  // Cog with 8 teeth – the former ray version looked like a sun and was hard to find as "Settings".
  gear: "M6.63 2.88L6.95 .98h2.1l.32 1.9 1.28.53 1.57-1.12 1.49 1.49-1.12 1.57.53 1.28 1.9.32v2.1l-1.9.32-.53 1.28 1.12 1.57-1.49 1.49-1.57-1.12-1.28.53-.32 1.9h-2.1l-.32-1.9-1.28-.53-1.57 1.12-1.49-1.49 1.12-1.57-.53-1.28-1.9-.32v-2.1l1.9-.32.53-1.28-1.12-1.57 1.49-1.49 1.57 1.12zM8 10.2a2.2 2.2 0 1 0 0-4.4 2.2 2.2 0 0 0 0 4.4z",
  lifebuoy: "M8 14.5a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13zM8 10.75a2.75 2.75 0 1 0 0-5.5 2.75 2.75 0 0 0 0 5.5zM3.4 3.4l2.65 2.65M9.95 9.95l2.65 2.65M12.6 3.4 9.95 6.05M6.05 9.95 3.4 12.6",
  power: "M8 1.5v6M4.6 3.6a5.5 5.5 0 1 0 6.8 0",
  terminal: "M1.5 2.5h13v11h-13zM4 6l2.5 2L4 10M8 10.5h4",
  star: "M8 1.5l1.9 4.1 4.4.5-3.3 3 .9 4.4L8 11.3l-3.9 2.2.9-4.4-3.3-3 4.4-.5z",
  folder: "M1.5 3.5h4.5l1.5 1.5h7v8.5h-13z",
  folderPlus: "M1.5 3.5h4.5l1.5 1.5h7v8.5h-13zM8 7.5v4M6 9.5h4",
  // local folder module (ADR 0037): a folder on a laptop base – files/mount use "folder"/"drive"
  folderLocal: "M3 3.5h3.5l1.2 1.2h5.3v6.3H3zM1 12.5h14",
  upload: "M8 11V2.5M4.5 6 8 2.5 11.5 6M2.5 11v3h11v-3",
  download: "M8 2.5V11M4.5 7.5 8 11l3.5-3.5M2.5 11v3h11v-3",
  transfer: "M8 15A7 7 0 1 0 8 1a7 7 0 0 0 0 14zM6 4.5v7M4 6.5l2-2 2 2M10 11.5v-7M8 9.5l2 2 2-2",
  log: "M3 1.5h6.5L13 5v9.5H3zM9.5 1.5V5H13M9.5 12.5l1.5 1.5M8 12.5a1.8 1.8 0 1 0 0-3.6 1.8 1.8 0 0 0 0 3.6z",
  drive: "M2 7h12l-1.5-4.5h-9zM2 7v4h12V7M4.5 9h.01M8 11v2.5M3 13.5h10",
  lock: "M3.5 7h9v7.5h-9zM5.5 7V4.5a2.5 2.5 0 0 1 5 0V7",
  lockOpen: "M3.5 7h9v7.5h-9zM5.5 7V4.5a2.5 2.5 0 0 1 5 0",
  hand: "M5.5 8V3a1 1 0 0 1 2 0v4.5M7.5 7V2a1 1 0 0 1 2 0v5M9.5 7V3a1 1 0 0 1 2 0v6c0 3-1.8 5.5-4.5 5.5-2 0-3-1-4.2-3L1.6 9a1 1 0 0 1 1.7-1l2.2 2",
  chevronRight: "M6 3.5 10.5 8 6 12.5",
  chevronLeft: "M10 3.5 5.5 8l4.5 4.5",
  arrowUp: "M8 13.5V2.5M3.5 7 8 2.5 12.5 7",
  arrowLeft: "M13.5 8h-11M7 3.5 2.5 8 7 12.5",
  /** two connections become one (ADR 0086) */
  mergeInto: "M3 2v2.5C3 7 8 7 8 9.5V14M13 2v2.5C13 7 8 7 8 9.5M5.5 11.5 8 14l2.5-2.5",
  arrowRight: "M2.5 8h11M9 3.5 13.5 8 9 12.5",
  pin: "M10 1.5 14.5 6l-2 .5-3 3 .5 3-1 1-3-3-3.5 3.5M5.5 8.5l-1-1 1-1 3 .5 3-3 .5-2",
  pencil: "M11 2.5l2.5 2.5L6 12.5H3.5V10zM9.5 4l2.5 2.5",
  people: "M5.5 7.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM1 14c0-2.5 2-4 4.5-4s4.5 1.5 4.5 4M11 7.5a2 2 0 1 0 0-4M12 10c1.8.3 3 1.6 3 3.5",
  tag: "M1.5 1.5h6l7 7-6 6-7-7zM5 5h.01",
  link: "M6.5 9.5l3-3M7 4.5l1.5-1.5a2.5 2.5 0 0 1 3.5 3.5L10.5 8M9 11.5 7.5 13a2.5 2.5 0 0 1-3.5-3.5L5.5 8",
  skip: "M3 3.5 7.5 8 3 12.5M7.5 3.5 12 8l-4.5 4.5M13.5 3v10",
  shield: "M8 1.5 13.5 3.5v4c0 3.5-2.5 6-5.5 7-3-1-5.5-3.5-5.5-7v-4zM5.8 8l1.6 1.6L10.5 6.5",
  openExternal: "M9 2.5h4.5V7M13.5 2.5 7 9M11.5 9.5v4h-9v-9h4",
  trash: "M2.5 4h11M6 4V2.5h4V4M4 4l.7 10h6.6L12 4M6.5 6.5v5M9.5 6.5v5",
  plus: "M8 3v10M3 8h10",
  // sidebar of the main window (ADR 0061): glossary, sources, SSH export, collapse toggle
  book: "M1.5 3h4.5A2 2 0 0 1 8 5v8.5A1.5 1.5 0 0 0 6.5 12h-5zM14.5 3H10a2 2 0 0 0-2 2v8.5A1.5 1.5 0 0 1 9.5 12h5z",
  plug: "M5.5 1.5v3M10.5 1.5v3M3.5 4.5h9v3a4.5 4.5 0 0 1-9 0zM8 12v2.5",
  fileExport: "M3 1.5h6.5L13 5v2.5M9.5 1.5V5H13M3 1.5v13h6M9.5 11.5h5M12.5 9.5l2 2-2 2",
  sidebar: "M1.5 2.5h13v11h-13zM5.5 2.5v11",
  eject: "M8 3 13 9H3zM3 12h10",
  refresh: "M13.5 8a5.5 5.5 0 1 1-1.6-3.9M13.5 2v3.5H10",
  /** clock with an arrow back – earlier versions (ADR 0082) */
  history: "M2.6 5.5A6 6 0 1 1 2 8M2.5 2v3.5H6M8 4.8V8l2.3 1.4",
  undo: "M5.5 3.5 2.5 6.5l3 3M2.5 6.5H10a3.5 3.5 0 0 1 0 7H7",
  eye: "M1 8s2.5-5 7-5 7 5 7 5-2.5 5-7 5-7-5-7-5zM8 10a2 2 0 1 0 0-4 2 2 0 0 0 0 4z",
  eyeOff: "M2 2l12 12M6.6 3.2A6.5 6.5 0 0 1 8 3c4.5 0 7 5 7 5a12 12 0 0 1-2 2.6M10.2 10.6A2.9 2.9 0 0 1 8 11c-4.5 0-7-3-7-3a12.5 12.5 0 0 1 3.2-3.7",
  copy: "M5.5 5.5h8v8h-8zM10.5 5.5v-3h-8v8h3",
  warning: "M8 1.8 15 14H1zM8 6v4M8 12h.01",
  check: "M3 8.5 6.5 12 13 4.5",
  checkCircle: "M8 15A7 7 0 1 0 8 1a7 7 0 0 0 0 14zM5 8.3 7 10.3 11 6",
  xOctagon: "M5.1 1.5h5.8l3.6 3.6v5.8l-3.6 3.6H5.1l-3.6-3.6V5.1zM6 6l4 4M10 6l-4 4",
  server: "M2 2.5h12v4.5H2zM2 9h12v4.5H2zM4.5 4.75h.01M4.5 11.25h.01",
  branch: "M4.5 2v12M4.5 9c0-3 7-2 7-5.5M11.5 2v1.5",
  x: "M4 4l8 8M12 4l-8 8",
  info: "M8 15A7 7 0 1 0 8 1a7 7 0 0 0 0 14zM8 7.2v4.3M8 4.8h.01",
  xCircle: "M8 15A7 7 0 1 0 8 1a7 7 0 0 0 0 14zM5.8 5.8l4.4 4.4M10.2 5.8l-4.4 4.4",
  ellipsis: "M8 15A7 7 0 1 0 8 1a7 7 0 0 0 0 14zM5 8h.01M8 8h.01M11 8h.01",
  person: "M8 8a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM2.5 14.5c.5-3 2.7-4.5 5.5-4.5s5 1.5 5.5 4.5",
  database: "M2.5 3.5C2.5 2.4 5 1.5 8 1.5s5.5.9 5.5 2-2.5 2-5.5 2-5.5-.9-5.5-2zM2.5 3.5v9c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2v-9M2.5 8c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2",
  key: "M10.5 8a3.5 3.5 0 1 0-3.3-2.3L1.5 11.5v3h3v-1.5H6V11.5h1.5l1.2-1.2A3.5 3.5 0 0 0 10.5 8zM11 4.5h.01",
  // main window tabs, shaped like the SF Symbols bolt.horizontal, square.stack.3d.up, server.rack
  boltHorizontal: "M1.5 7 9 12.5V8.5l5.5.5L7 3.5v4z",
  stack3d: "M8 1.5 14 4.5 8 7.5 2 4.5zM2 8l6 3 6-3M2 11.5l6 3 6-3",
  rack: "M2 1.5h12v13H2zM2 5.83h12M2 10.17h12M4.5 3.67h.01M4.5 8h.01M4.5 12.33h.01",
  network: "M8 3.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM3 15a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM13 15a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM7.3 3.3l-3.6 8.4M8.7 3.3l3.6 8.4M4.5 13.5h7",
  /** Saved query – the text cursor of the Data page's Query tabs (`DIcon`). */
  cursor: "M5.5 2.5h5M5.5 13.5h5M8 2.5v11",
  table: "M1.5 2.5h13v11h-13zM1.5 6h13M1.5 9.75h13M6 6v7.5",
  // API module (ADR 0060): curly braces
  braces: "M5.5 2.5c-1.4 0-2 .6-2 1.9v1.7c0 .9-.5 1.6-1.5 1.9 1 .3 1.5 1 1.5 1.9v1.7c0 1.3.6 1.9 2 1.9M10.5 2.5c1.4 0 2 .6 2 1.9v1.7c0 .9.5 1.6 1.5 1.9-1 .3-1.5 1-1.5 1.9v1.7c0 1.3-.6 1.9-2 1.9",
  sparkles: "M6 1.5 7.3 5.2 11 6.5 7.3 7.8 6 11.5 4.7 7.8 1 6.5 4.7 5.2zM12 9.5l.7 1.8 1.8.7-1.8.7-.7 1.8-.7-1.8-1.8-.7 1.8-.7z",
  checklist: "M2 3.5l1 1 2-2M2 8l1 1 2-2M2 12.5l1 1 2-2M7.5 3.5h7M7.5 8h7M7.5 12.5h7",
  window: "M1.5 2.5h13v11h-13zM1.5 5.5h13",
  // MCP activity tab (ADR 0040): a pulse line
  pulse: "M1 8.5h3l2-5 4 9 2-4h3",
  stop: "M4 4h8v8H4z",
  // connection map (plan 2026-12-connection-map.md): this computer, a cloud entry, the view switch
  laptop: "M3 3.5h10v7H3zM1 12.5h14",
  cloud: "M4.5 12.5a3 3 0 0 1-.4-6A4.5 4.5 0 0 1 12.6 6a3.25 3.25 0 0 1-.1 6.5z",
  map: "M1.5 3.5l4-1.5 5 2 4-1.5v10l-4 1.5-5-2-4 1.5zM5.5 2v10M10.5 4v10",
  list: "M2 3.5h.01M2 8h.01M2 12.5h.01M5 3.5h9M5 8h9M5 12.5h9",
  // Monitor (ADR 0058): a heart with a pulse line (the tab), notification switches, paused / broken checks
  heartbeat: "M8 14 2.4 8.4A3.3 3.3 0 0 1 8 3.9a3.3 3.3 0 0 1 5.6 4.5L8 14zM1.5 8.5h3l1.2-2 1.6 3.5 1.2-1.5h6",
  bell: "M4 11.5V7a4 4 0 0 1 8 0v4.5l1.2 1.5H2.8zM6.5 13.5a1.5 1.5 0 0 0 3 0",
  bellOff: "M4 11.5V7a4 4 0 0 1 8 0v4.5l1.2 1.5H2.8zM6.5 13.5a1.5 1.5 0 0 0 3 0M2 2l12 12",
  pause: "M8 15A7 7 0 1 0 8 1a7 7 0 0 0 0 14zM6.5 5.5v5M9.5 5.5v5",
  linkOff: "M7 4.5l1.5-1.5a2.5 2.5 0 0 1 3.5 3.5L10.5 8M9 11.5 7.5 13a2.5 2.5 0 0 1-3.5-3.5L5.5 8M2 2l12 12",
  play: "M8 15A7 7 0 1 0 8 1a7 7 0 0 0 0 14zM6.5 5.2v5.6L11 8z",
  // how often AI assistants ask (ADR 0076): speech bubble with a check / a question mark, a crossed out plug
  askOnce: "M2 2.5h12v8.5H8l-3.5 3V11H2zM5.3 6.8l1.9 1.9 3.6-3.8",
  askTask: "M2 2.5h12v8.5H8l-3.5 3V11H2zM6.4 5.6a1.6 1.6 0 1 1 2.3 1.4c-.5.3-.7.5-.7 1M8 9.3h.01",
  askClose: "M5.5 1.5v3M10.5 1.5v3M3.5 4.5h9v3a4.5 4.5 0 0 1-9 0zM8 12v2.5M1.5 14 14.5 2",
  // client certificates (ADR 0070): a certificate with its seal; a smart card
  cert: "M1.5 2.5h13v8.5h-5M1.5 2.5v8.5h4M4 5h8M4 7.5h3.5M10.5 8a1.8 1.8 0 1 0 .01 0zM9.6 11.2l-.6 3.3 1.5-.9 1.5.9-.6-3.3",
  card: "M1.5 3.5h13v9h-13zM3.5 6h3v3h-3zM9 6.5h3.5M9 9h2",
} as const;

const props = defineProps<{ name: IconName; size?: number; filled?: boolean }>();
const d = computed(() => paths[props.name]);
</script>

<template>
  <svg
    class="icon"
    :width="size ?? 14"
    :height="size ?? 14"
    viewBox="0 0 16 16"
    :fill="filled ? 'currentColor' : 'none'"
    stroke="currentColor"
    stroke-width="1.3"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path :d="d" />
  </svg>
</template>

<style scoped>
.icon { flex: none; display: inline-block; vertical-align: -2px; }
</style>
