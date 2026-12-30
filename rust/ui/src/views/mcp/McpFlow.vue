<script setup lang="ts">
// Activity tab: data flow view of the MCP activity log (ADR 0040, the user's "solar system feeding a house"
// picture). AI clients on the left, MoleCP in the middle, targets on the right (catalog & glossary, databases, file
// sources, remote MCP servers). A running call moves dashes along its edges, a finished call pulses back in its status
// colour, edge width = calls of the last minute. Nodes are HTML (ellipsis, icons; hover outlines the matching rows of
// the list, click filters, Ctrl-/Cmd-click adds or removes – also "+n more" for all it hides); the edges are an
// SVG layer in the same coordinates: x in percent of the width (vector-effect keeps the strokes even), y in pixels.
// No moving parts with "reduce motion"; the parent ticks `now` only while something moves.
import { computed } from "vue";
import type { McpLogEntry } from "../../lib/api";
import { FLOW_WINDOW_MS, PULSE_MS, bytesText, clientTitle, endTime, isRunning, targetKey, targetTitle, useMcpActivity, type Side } from "../../stores/mcpActivity";
import { byUser } from "../../lib/activityFilter";
import { groupBatches } from "../../lib/mcpBatches";
import { keys, primaryMod } from "../../lib/platform";
import Icon from "../../components/ui/Icon.vue";
import type { IconName } from "../../components/ui/Icon.vue";

const act = useMcpActivity();

const NODE_H = 34;
const GAP = 10;
const PAD = 10;
const MAX_NODES = 6;
/** Column edges in percent of the width. */
const LEFT_END = 27;
const MID_START = 37;
const MID_END = 63;
const RIGHT_START = 73;

interface Node {
  key: string;
  /** Filter keys the node stands for: its own, or every hidden one ("+n more") */
  keys: string[];
  /** Names behind "+n more" (tooltip) */
  hidden: string[];
  title: string;
  icon: IconName;
  y: number;
  count: number;
  /** Bytes of the answers that went through this node */
  bytes: number;
  edge: Edge;
}
interface Edge {
  width: number;
  running: boolean;
  pulse: "ok" | "warn" | "error" | null;
}

const KIND_ICON: Record<string, IconName> = {
  catalog: "table",
  database: "database",
  files: "folder",
  remote: "sparkles",
  api: "braces",
  monitor: "heartbeat",
  config: "gear",
  logs: "log",
  other: "ellipsis",
};

/** Calls still shown: running or finished within the linger time. A run_parallel call is no target of its own – its
 *  parts are (ADR 0068). */
const visible = computed(() =>
  act.live.filter((e) => e.kind !== "batch" && !byUser(e) && (isRunning(e) || act.now - endTime(e) < act.NODE_LINGER_MS)),
);

function edgeOf(entries: McpLogEntry[]): Edge {
  const count = entries.filter((e) => act.now - e.time < FLOW_WINDOW_MS).length;
  const running = entries.some(isRunning);
  const finished = entries.filter((e) => !isRunning(e)).sort((a, b) => endTime(b) - endTime(a))[0];
  let pulse: Edge["pulse"] = null;
  // a running call wins over the pulse of one that just ended on the same edge (it drew green dashes)
  if (!running && finished && act.now - endTime(finished) < PULSE_MS) {
    pulse = finished.status === "ok" ? "ok" : finished.status === "denied" || finished.status === "rejected" || finished.status === "excluded" || finished.status === "cancelled" ? "warn" : "error";
  }
  return { width: count ? 1.5 + Math.min(5, count * 0.6) : 1, running, pulse };
}

/** Groups by key, sorted by activity (user, 2026-12-10): nodes with a running call first (in the order they started –
 *  stable while they run), then the others by their latest call, newest first. At most MAX_NODES, the rest is one "+n"
 *  node – but a node with a running call is never hidden in it, even past MAX_NODES. */
function nodes(keyOf: (e: McpLogEntry) => string, titleOf: (e: McpLogEntry) => string, iconOf: (e: McpLogEntry) => IconName): Node[] {
  const groups = new Map<string, McpLogEntry[]>();
  for (const e of visible.value) {
    const key = keyOf(e);
    groups.set(key, [...(groups.get(key) ?? []), e]);
  }
  const all = [...groups.entries()];
  const active = all.filter(([, l]) => l.some(isRunning)).sort((a, b) => firstRunning(a[1]) - firstRunning(b[1]));
  const idle = all.filter(([, l]) => !l.some(isRunning)).sort((a, b) => latest(b[1]) - latest(a[1]));
  const sorted = [...active, ...idle];
  const limit = Math.max(MAX_NODES, active.length);
  const shown: Node[] = sorted.slice(0, limit).map(([key, list]) => ({
    key,
    keys: [key],
    hidden: [],
    title: titleOf(list[0]!),
    icon: iconOf(list[0]!),
    y: 0,
    count: list.length,
    bytes: bytesOf(list),
    edge: edgeOf(list),
  }));
  const rest = sorted.slice(limit);
  if (rest.length) {
    const list = rest.flatMap(([, l]) => l);
    shown.push({
      key: "+more",
      keys: rest.map(([key]) => key),
      hidden: rest.map(([, l]) => titleOf(l[0]!)),
      title: `+${rest.length} more`,
      icon: "ellipsis",
      y: 0,
      count: list.length,
      bytes: bytesOf(list),
      edge: edgeOf(list),
    });
  }
  return shown;
}
const firstRunning = (list: McpLogEntry[]) => Math.min(...list.filter(isRunning).map((e) => e.time));
const latest = (list: McpLogEntry[]) => Math.max(...list.map(endTime));
const bytesOf = (list: McpLogEntry[]) => list.reduce((sum, e) => sum + (e.bytes ?? 0), 0);

/** "batch 5/6 done" in the hub while a run_parallel batch runs: its calls finished / its calls – the same count as the
 *  batch's row in the list (a "running now" count read like progress backwards, and counted calls that still waited
 *  for a free place; how many calls run is the hub's second line). Several batches at once are added up. */
const batchText = computed(() => {
  const { parts: batches } = groupBatches(act.live);
  const partsOf = (b: McpLogEntry) => batches.get(b.id) ?? [];
  const running = act.live.filter((e) => partsOf(e).some(isRunning));
  if (!running.length) return "";
  let done = 0;
  let total = 0;
  for (const b of running) {
    const parts = partsOf(b);
    done += parts.filter((e) => !isRunning(e)).length;
    total += Number(b.details?.calls ?? 0) || parts.length;
  }
  return `batch ${done}/${total} done`;
});
const clients = computed(() => nodes(clientTitle, clientTitle, () => "window"));
const targets = computed(() =>
  nodes(targetKey, (e) => targetTitle(e.kind, e.kind === "catalog" ? "" : (e.target ?? "")), (e) => KIND_ICON[e.kind] ?? "ellipsis"),
);

const rows = computed(() => Math.max(clients.value.length, targets.value.length, 1));
const height = computed(() => PAD * 2 + rows.value * NODE_H + (rows.value - 1) * GAP);
const centerY = computed(() => height.value / 2);

/** Column nodes centred vertically. */
function placed(list: Node[]): Node[] {
  const total = list.length * NODE_H + Math.max(0, list.length - 1) * GAP;
  const top = (height.value - total) / 2;
  return list.map((n, i) => ({ ...n, y: top + i * (NODE_H + GAP) }));
}
const left = computed(() => placed(clients.value));
const right = computed(() => placed(targets.value));
const recentMinute = computed(() => act.live.filter((e) => act.now - e.time < FLOW_WINDOW_MS));
const total = computed(() => recentMinute.value.length);
const totalBytes = computed(() => bytesOf(recentMinute.value));

function path(x1: number, y1: number, x2: number, y2: number): string {
  const mid = (x1 + x2) / 2;
  return `M ${x1} ${y1} C ${mid} ${y1}, ${mid} ${y2}, ${x2} ${y2}`;
}
const edgeClass = (e: Edge) => ({ running: e.running, [`pulse-${e.pulse}`]: !!e.pulse });

function tip(n: Node): string {
  const head = n.hidden.length ? `${n.hidden.join(", ")}` : n.title;
  return `${head}: ${n.count} call(s), ${bytesText(n.bytes)} answered – click to filter, ${keys("⌘")}-click to add or remove`;
}
const isOn = (side: Side, n: Node) => {
  const list = side === "client" ? act.filter.clients : act.filter.targets;
  return n.keys.length > 0 && n.keys.every((k) => list.includes(k));
};
function click(side: Side, n: Node, event: MouseEvent) {
  act.pick(side, n.keys, primaryMod(event));
}
function enter(side: Side, n: Node) {
  act.hover = { side, keys: n.keys };
}
function leave() {
  act.hover = null;
}
</script>

<template>
  <div class="flow" :style="{ height: `${height}px` }">
    <svg class="edges" :viewBox="`0 0 100 ${height}`" preserveAspectRatio="none" aria-hidden="true">
      <path
        v-for="n in left"
        :key="`c-${n.key}`"
        :d="path(LEFT_END, n.y + NODE_H / 2, MID_START, centerY)"
        class="edge"
        :class="edgeClass(n.edge)"
        :style="{ strokeWidth: `${n.edge.width}px` }"
        vector-effect="non-scaling-stroke"
      />
      <path
        v-for="n in right"
        :key="`t-${n.key}`"
        :d="path(MID_END, centerY, RIGHT_START, n.y + NODE_H / 2)"
        class="edge"
        :class="edgeClass(n.edge)"
        :style="{ strokeWidth: `${n.edge.width}px` }"
        vector-effect="non-scaling-stroke"
      />
    </svg>
    <button
      v-for="n in left"
      :key="`cn-${n.key}`"
      class="node"
      :class="{ on: isOn('client', n), busy: n.edge.running }"
      :style="{ top: `${n.y}px`, left: 0, width: `${LEFT_END}%` }"
      :title="tip(n)"
      @click="click('client', n, $event)"
      @mouseenter="enter('client', n)"
      @mouseleave="leave"
    >
      <Icon :name="n.icon" :size="14" /><span class="label">{{ n.title }}</span><span class="count">{{ n.count }}</span>
    </button>
    <div class="node hub" :class="{ busy: act.running.length > 0 }" :style="{ top: `${centerY - 26}px`, left: `${MID_START}%`, width: `${MID_END - MID_START}%` }">
      <strong>MoleCP<span v-if="batchText" class="batch" title="Calls of the running run_parallel batch that are finished / all its calls">{{ batchText }}</span></strong>
      <span class="sub">{{ act.running.length ? `${act.running.length} running` : `${total} call(s) / min` }}{{ totalBytes ? ` · ${bytesText(totalBytes)}` : "" }}</span>
    </div>
    <button
      v-for="n in right"
      :key="`tn-${n.key}`"
      class="node"
      :class="{ on: isOn('target', n), busy: n.edge.running }"
      :style="{ top: `${n.y}px`, left: `${RIGHT_START}%`, width: `${100 - RIGHT_START}%` }"
      :title="tip(n)"
      @click="click('target', n, $event)"
      @mouseenter="enter('target', n)"
      @mouseleave="leave"
    >
      <Icon :name="n.icon" :size="14" /><span class="label">{{ n.title }}</span><span class="count">{{ n.count }}</span>
    </button>
    <div v-if="!left.length" class="idle d-muted d-caption" :style="{ top: `${centerY - 8}px`, width: `${LEFT_END}%` }">No AI assistant active</div>
  </div>
</template>

<style scoped>
.hub .batch { margin-left: 6px; padding: 0 6px; border-radius: 8px; background: var(--d-accent); color: #fff; font-size: 10.5px; font-weight: 600; vertical-align: 1px; }
.flow { position: relative; flex: none; margin: 10px 14px 4px; }
.edges { position: absolute; inset: 0; width: 100%; height: 100%; overflow: visible; }
.edge { fill: none; stroke: var(--d-line); transition: stroke 0.4s; }
.edge.running { stroke: var(--d-orange); stroke-dasharray: 6 7; }
.edge.pulse-ok { stroke: var(--d-ok); }
.edge.pulse-warn { stroke: var(--d-orange); }
.edge.pulse-error { stroke: var(--d-error); }
@media (prefers-reduced-motion: no-preference) {
  .edge.running { animation: flow 0.7s linear infinite; }
}
@keyframes flow { to { stroke-dashoffset: -13; } }
.node {
  position: absolute; height: 34px; box-sizing: border-box; display: flex; align-items: center; gap: 6px;
  padding: 0 9px; border: 1px solid var(--d-line); border-radius: 7px; background: var(--d-bg); color: inherit;
  font: inherit; font-size: 12px; text-align: left; cursor: pointer; transition: border-color 0.3s;
}
.node:hover { border-color: var(--d-faint); }
.node.on { border-color: var(--d-accent); box-shadow: 0 0 0 1px var(--d-accent); }
.node.busy { border-color: var(--d-orange); }
.label { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.count { color: var(--d-muted); font-variant-numeric: tabular-nums; }
.hub { height: 52px; flex-direction: column; justify-content: center; gap: 1px; cursor: default; text-align: center; background: var(--d-side); }
.hub .sub { color: var(--d-muted); font-size: 11px; }
.idle { position: absolute; left: 0; text-align: center; }
</style>
