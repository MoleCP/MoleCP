<script setup lang="ts">
// Connect tab → Map (plan 2026-12-connection-map.md): the way every login takes – this computer → cloud entry /
// jump hosts → servers → module targets – with the live state of the list. The tree comes from `connect_topology`
// (molecp_core::topology), the state from the overview the list uses (no second polling). Hover = path + everything
// behind a node, click = the row's quick actions. Nodes are HTML (ellipsis, icons), edges an SVG layer in the same
// coordinates; no animation with "reduce motion".
import { computed, nextTick, onMounted, ref, watch } from "vue";
import { api, type ServerView, type TopologyNode, type TopologyView } from "../../lib/api";
import { chain, dependants, dependantsText, edgePath, layout, matching, NODE_H, states, visibleMap, type MapState } from "../../lib/topology";
import { useOverview } from "../../stores/overview";
import { useSettings } from "../../stores/settings";
import Icon, { type IconName } from "../ui/Icon.vue";

const props = defineProps<{ filter: string }>();
const emit = defineEmits<{ log: [server: string, channel: "tunnel" | "mount"] }>();
const o = useOverview();
const st = useSettings();

const map = ref<TopologyView | null>(null);
const error = ref<string | null>(null);
async function load() {
  try {
    map.value = await api.connectTopology();
    error.value = null;
  } catch (e) {
    error.value = String(e);
  }
}
onMounted(load);
// the tree changes only with the connections file – reload when the overview's connections change, not on every state
const shape = computed(() => o.servers.map((s) => `${s.id}>${s.proxy ?? ""}:${s.forwards.map((f) => f.key).join(",")}`).join("|"));
watch(shape, () => void load());

const showAll = computed({
  get: () => st.ui("connectMapAll") ?? false,
  set: (v: boolean) => st.setUi("connectMapAll", v),
});
const onlyActive = ref(false);
const zoom = ref(1);
const hover = ref<string | null>(null);
const selected = ref<string | null>(null);

const servers = computed(() => new Map(o.servers.map((s) => [s.id, s])));
const shown = computed<TopologyView | null>(() => {
  if (!map.value) return null;
  const v = visibleMap(map.value, o.servers, showAll.value);
  if (!onlyActive.value) return v;
  const s = states(v, o.servers);
  const keep = new Set<string>();
  for (const n of v.nodes) {
    const state = s.get(n.key);
    if (n.kind !== "this" && state !== "idle" && state !== "local") chain(v, n.key).forEach((c) => keep.add(c.key));
  }
  keep.add("@this");
  return { nodes: v.nodes.filter((n) => keep.has(n.key)), serversColumn: v.serversColumn };
});
const state = computed(() => (shown.value ? states(shown.value, o.servers) : new Map<string, MapState>()));
const lay = computed(() => (shown.value ? layout(shown.value) : null));

/** What stays bright: the hovered / selected node's path and dependants, else the search hits. */
const focus = computed<Set<string> | null>(() => {
  const m = shown.value;
  if (!m) return null;
  const f = hover.value ?? selected.value;
  if (f) return new Set([...chain(m, f).map((n) => n.key), ...dependants(m, f).map((n) => n.key)]);
  return matching(m, props.filter);
});
const dim = (key: string) => !!focus.value && !focus.value.has(key);

const ICON: Record<TopologyNode["kind"], IconName> = {
  this: "laptop",
  cloud: "cloud",
  jump: "branch",
  server: "server",
  endpoint: "server",
  database: "database",
  forward: "transfer",
  mcp: "sparkles",
  mount: "drive",
  folder: "folderLocal",
};
const STATE_TEXT: Record<MapState, string> = {
  idle: "Not connected",
  connecting: "Connecting…",
  key: "Waiting for the security key",
  connected: "Connected",
  failed: "Failed – see the log",
  local: "Reached directly from this computer",
};

const edges = computed(() => {
  const l = lay.value;
  const m = shown.value;
  if (!l || !m) return [];
  return m.nodes.flatMap((n) => {
    const from = n.parent ? l.placed.get(n.parent) : undefined;
    const to = l.placed.get(n.key);
    if (!from || !to) return [];
    return [{
      key: n.key,
      d: edgePath(from, to),
      kind: n.edge,
      state: state.value.get(n.key) ?? "idle",
      label: n.port ? `:${n.port}` : "",
      lx: to.x - 6,
      ly: to.y + NODE_H / 2,
      on: !!focus.value && focus.value.has(n.key) && !!n.parent && focus.value.has(n.parent) && !!(hover.value ?? selected.value),
    }];
  });
});

const server = (n: TopologyNode): ServerView | undefined => (n.server ? servers.value.get(n.server) : undefined);
const terminalReady = (n: TopologyNode) => (n.kind === "jump" || n.kind === "server") && !!server(n)?.session.terminalReady;
const forwardOf = (n: TopologyNode) => server(n)?.forwards.find((f) => f.key === n.key);

const info = computed(() => {
  const m = shown.value;
  const f = hover.value ?? selected.value;
  if (!m || !f) return null;
  const node = m.nodes.find((n) => n.key === f);
  if (!node) return null;
  return { chain: chain(m, f), behind: dependantsText(m, f), state: STATE_TEXT[state.value.get(f) ?? "idle"] };
});

// ---- actions of the popover: the same commands as the list's buttons ----
const sel = computed(() => (selected.value && shown.value ? shown.value.nodes.find((n) => n.key === selected.value) ?? null : null));
const selPos = computed(() => {
  const l = lay.value;
  const p = sel.value ? l?.placed.get(sel.value.key) : undefined;
  if (!l || !p) return null;
  return { left: Math.min(p.x + 16, l.width - 270), top: p.y + NODE_H + 6 };
});
const tunnelKeysBehind = (key: string) => (shown.value ? dependants(shown.value, key).filter((n) => n.edge === "forward" && forwardOf(n)?.engine !== "sqlite").map((n) => n.key) : []);
const run = (f: () => Promise<unknown>) => void o.run(f);
function toggleTunnel(n: TopologyNode) {
  const s = state.value.get(n.key);
  if (s === "connected" || s === "connecting" || s === "key") run(() => api.disconnect(n.key));
  else run(() => api.connect(n.key));
}
function toggleMount(n: TopologyNode) {
  const sv = server(n);
  if (!sv) return;
  if (sv.mount.state === "mounted" || sv.mount.state === "busy" || sv.mount.waitingForKey) run(() => api.unmount(sv.id));
  else run(() => api.mount(sv.id));
}
function openForward(n: TopologyNode) {
  const f = forwardOf(n);
  if (n.server && f) run(() => api.forwardOpen(n.server ?? "", f.index));
}
function showMount(n: TopologyNode) {
  if (n.server) run(() => api.openMountFolder(n.server ?? ""));
}
const selBehind = computed(() => (sel.value && shown.value ? dependantsText(shown.value, sel.value.key) : ""));
const tunnelOn = (n: TopologyNode) => ["connected", "connecting", "key"].includes(state.value.get(n.key) ?? "");

function openTerminal(n: TopologyNode) {
  run(() => api.openTerminal(n.key));
}
function openFiles(n: TopologyNode) {
  run(() => api.openBrowser(n.key, false));
}
function connectBehind(n: TopologyNode) {
  const keys = tunnelKeysBehind(n.key);
  if (keys.length) run(() => api.connectMany(keys));
}
const pop = ref<HTMLElement | null>(null);
function pick(n: TopologyNode) {
  selected.value = n.kind === "this" || selected.value === n.key ? null : n.key;
  hover.value = null;
  // a node near the bottom: scroll its popover into view
  void nextTick(() => pop.value?.scrollIntoView({ block: "nearest" }));
}
function wheel(e: WheelEvent) {
  if (!(e.metaKey || e.ctrlKey)) return;
  e.preventDefault();
  zoom.value = Math.min(1.6, Math.max(0.5, Math.round((zoom.value - Math.sign(e.deltaY) * 0.1) * 10) / 10));
}
const wrap = ref<HTMLElement | null>(null);
function fit() {
  const l = lay.value;
  const w = wrap.value;
  if (!l || !w) return;
  zoom.value = Math.max(0.5, Math.min(1, (w.clientWidth - 8) / l.width, (w.clientHeight - 8) / l.height));
}
</script>

<template>
  <div class="cmap">
    <div class="bar row">
      <label class="row small"><input v-model="showAll" type="checkbox" />All connections</label>
      <label class="row small"><input v-model="onlyActive" type="checkbox" />Only active</label>
      <span class="spacer" />
      <button class="icon-btn" aria-label="Zoom out" v-tip="'Zoom out (⌘/Ctrl + scroll)'" @click="zoom = Math.max(0.5, zoom - 0.1)">−</button>
      <span class="muted small zoom">{{ Math.round(zoom * 100) }} %</span>
      <button class="icon-btn" aria-label="Zoom in" v-tip="'Zoom in (⌘/Ctrl + scroll)'" @click="zoom = Math.min(1.6, zoom + 0.1)">+</button>
      <button class="btn small" @click="fit">Fit</button>
    </div>
    <div v-if="error" class="pad red selectable">{{ error }}</div>
    <div ref="wrap" class="canvas scroll" @wheel="wheel" @click.self="selected = null">
      <div
        v-if="lay && shown"
        class="plane"
        :style="{ width: `${lay.width}px`, height: `${lay.height}px`, transform: `scale(${zoom})` }"
        @click.self="selected = null"
        @mouseleave="hover = null"
      >
        <div v-for="b in lay.bands" :key="b.group + b.top" class="band" :style="{ top: `${b.top}px`, height: `${b.bottom - b.top}px`, left: `${lay.serversX}px` }">
          <span class="band-label">{{ b.group === "\u0000direct" ? "Direct & local" : b.group || "Other" }}</span>
        </div>
        <div v-for="c in lay.columns" :key="c.x" class="colhead" :style="{ left: `${c.x}px` }">{{ c.title }}</div>
        <svg class="edges" :width="lay.width" :height="lay.height" aria-hidden="true">
          <path v-for="e in edges" :key="e.key" class="e" :class="[e.kind, `s-${e.state}`, { dim: dim(e.key), on: e.on }]" :d="e.d" />
        </svg>
        <template v-for="e in edges" :key="`l-${e.key}`">
          <span v-if="e.label" class="elabel" :class="{ dim: dim(e.key) }" :style="{ left: `${e.lx}px`, top: `${e.ly}px` }">{{ e.label }}</span>
        </template>
        <button
          v-for="[key, p] in lay.placed"
          :key="key"
          type="button"
          class="node"
          :class="[`k-${p.node.kind}`, `st-${state.get(key) ?? 'idle'}`, { dim: dim(key), sel: selected === key }]"
          :style="{ left: `${p.x}px`, top: `${p.y}px`, width: `${p.w}px` }"
          :aria-label="`${p.node.label} – ${STATE_TEXT[state.get(key) ?? 'idle']}`"
          @mouseenter="hover = p.node.kind === 'this' ? null : key"
          @click="pick(p.node)"
        >
          <span class="ic"><Icon :name="ICON[p.node.kind]" :size="14" /><span v-if="p.node.kind !== 'this'" class="sdot" /></span>
          <span class="tx">
            <span class="nm">{{ p.node.label }}</span>
            <span class="sb">{{ p.node.kind === "this" ? "" : p.node.detail }}</span>
          </span>
          <span v-if="p.node.kind === 'jump' || p.node.kind === 'server'" class="chips">
            <span v-if="server(p.node)?.modules.terminal" :class="{ on: terminalReady(p.node) }"><Icon name="terminal" :size="11" /></span>
            <span v-if="server(p.node)?.modules.files"><Icon name="folder" :size="11" /></span>
          </span>
        </button>

        <div v-if="sel && selPos" ref="pop" class="pop" :style="{ left: `${selPos.left}px`, top: `${selPos.top}px` }" @click.stop>
          <div class="row">
            <Icon :name="ICON[sel.kind]" />
            <b class="grow ellipsis">{{ sel.label }}</b>
            <button class="icon-btn" aria-label="Close" @click="selected = null"><Icon name="x" :size="11" /></button>
          </div>
          <span class="muted small selectable">{{ sel.detail }}<template v-if="sel.port"> · local port {{ sel.port }}</template></span>
          <span class="small">{{ STATE_TEXT[state.get(sel.key) ?? "idle"] }}<template v-if="selBehind"> · behind it: {{ selBehind }}</template></span>
          <span v-if="sel.edge === 'forward' && forwardOf(sel)?.tunnel.message && state.get(sel.key) !== 'connected'" class="small muted selectable">{{ forwardOf(sel)?.tunnel.message }}</span>
          <div class="acts">
            <template v-if="sel.edge === 'forward' && forwardOf(sel) && forwardOf(sel)?.engine !== 'sqlite'">
              <button class="btn small" :disabled="!tunnelOn(sel) && !!o.blocker" @click="toggleTunnel(sel)">
                <Icon :name="tunnelOn(sel) ? 'stop' : 'power'" :size="11" />{{ tunnelOn(sel) ? "Disconnect" : "Connect" }}
              </button>
              <button
                v-if="forwardOf(sel)?.open"
                class="btn small"
                :disabled="state.get(sel.key) !== 'connected'"
                @click="openForward(sel)"
              ><Icon name="openExternal" :size="11" />Open</button>
              <button class="btn small" :disabled="!forwardOf(sel)?.hasLog" @click="emit('log', sel.key, 'tunnel')"><Icon name="log" :size="11" />Log</button>
            </template>
            <template v-else-if="sel.kind === 'mount' && server(sel)">
              <button class="btn small" :disabled="!tunnelOn(sel) && !!o.blocker" @click="toggleMount(sel)">
                <Icon :name="tunnelOn(sel) ? 'eject' : 'drive'" :size="11" />{{ tunnelOn(sel) ? "Unmount" : "Mount" }}
              </button>
              <button class="btn small" :disabled="server(sel)?.mount.state !== 'mounted'" @click="showMount(sel)">
                <Icon name="folder" :size="11" />Show
              </button>
              <button class="btn small" :disabled="!server(sel)?.logs.mount" @click="emit('log', sel.server ?? '', 'mount')"><Icon name="log" :size="11" />Log</button>
            </template>
            <template v-else-if="(sel.kind === 'jump' || sel.kind === 'server') && server(sel)">
              <button v-if="server(sel)?.modules.terminal" class="btn small" :disabled="!!o.blocker" @click="openTerminal(sel)">
                <Icon name="terminal" :size="11" />Terminal
              </button>
              <button v-if="server(sel)?.modules.files" class="btn small" :disabled="!!o.blocker" @click="openFiles(sel)">
                <Icon name="transfer" :size="11" />Files
              </button>
              <button
                v-if="tunnelKeysBehind(sel.key).length"
                class="btn small"
                :disabled="!!o.blocker"
                @click="connectBehind(sel)"
              ><Icon name="power" :size="11" />{{ sel.kind === "jump" ? "Connect everything behind it" : "Connect all" }}</button>
            </template>
          </div>
        </div>
      </div>
    </div>
    <div class="info row small">
      <template v-if="info">
        <span class="chain row">
          <template v-for="(c, i) in info.chain" :key="c.key">
            <Icon v-if="i > 0" name="chevronRight" :size="10" class="muted" />
            <b>{{ c.label }}</b>
          </template>
        </span>
        <span class="spacer" />
        <span v-if="info.behind" class="muted">Depends on it: {{ info.behind }}</span>
        <span class="muted">· {{ info.state }}</span>
      </template>
      <span v-else class="muted">Hover a node to see its path and what depends on it · click for actions · ⌘/Ctrl + scroll zooms</span>
    </div>
    <div class="legend small muted">
      <span><i class="l-idle" />not connected</span>
      <span><i class="l-connecting" />connecting</span>
      <span><i class="l-connected" />connected</span>
      <span><i class="l-key" />waiting for the security key</span>
      <span><i class="l-failed" />failed</span>
      <span><i class="l-dash" />own SFTP login · direct URL · on this computer</span>
      <span><i class="l-dot" />cloud entry</span>
    </div>
  </div>
</template>

<style scoped>
.cmap { flex: 1; display: flex; flex-direction: column; min-height: 0; background: var(--pane); }
.bar { flex: none; gap: 12px; padding: 6px 12px; border-bottom: 0.5px solid var(--line); background: var(--bg); }
.bar label { gap: 5px; }
.zoom { width: 38px; text-align: center; }
.pad { padding: 12px; }
.canvas { flex: 1; min-height: 0; overflow: auto; position: relative; }
.plane { position: relative; transform-origin: 0 0; }
.colhead { position: absolute; top: 8px; font-size: 10.5px; font-weight: 600; text-transform: uppercase; color: var(--faint); letter-spacing: 0.03em; }
.band { position: absolute; right: 0; background: rgba(128, 128, 128, 0.05); border-top: 0.5px dashed var(--line); }
.band-label { position: absolute; left: 10px; top: 2px; font-size: 10.5px; color: var(--faint); }
.edges { position: absolute; left: 0; top: 0; overflow: visible; pointer-events: none; }
.e { fill: none; stroke: var(--line-strong); stroke-width: 1.5; transition: opacity 0.15s; }
.e.cloud { stroke-dasharray: 2 3; }
.e.sftp, .e.url, .e.local { stroke-dasharray: 5 4; }
.e.s-connected { stroke: var(--green); stroke-width: 2.2; }
.e.s-connecting { stroke: var(--accent); stroke-width: 2.2; stroke-dasharray: 6 5; animation: flow 0.9s linear infinite; }
.e.s-key { stroke: var(--orange); stroke-width: 2.2; stroke-dasharray: 6 5; animation: flow 1.6s linear infinite; }
.e.s-failed { stroke: var(--red); stroke-width: 2.2; }
.e.s-local { stroke: var(--line-strong); }
.e.on { stroke-width: 3; }
@keyframes flow { to { stroke-dashoffset: -22; } }
@media (prefers-reduced-motion: reduce) { .e { animation: none !important; } }
.elabel { position: absolute; transform: translate(-100%, -130%); font-family: var(--mono); font-size: 10px; color: var(--muted);
  background: var(--pane); padding: 0 3px; border-radius: 3px; pointer-events: none; white-space: nowrap; }
.node { position: absolute; height: 40px; display: flex; align-items: center; gap: 7px; padding: 0 8px 0 7px; text-align: left;
  border-radius: 7px; background: var(--pane); border: 0.5px solid var(--line-strong); box-shadow: 0 1px 2px rgba(0, 0, 0, 0.06);
  color: var(--fg); font: inherit; cursor: default; transition: opacity 0.15s; }
.node:hover, .node.sel { border-color: var(--accent); box-shadow: 0 0 0 3px var(--accent-soft); }
.ic { position: relative; width: 24px; height: 24px; border-radius: 6px; flex: none; display: inline-flex; align-items: center;
  justify-content: center; background: var(--row-hover); color: var(--muted); }
.sdot { position: absolute; right: -3px; bottom: -3px; width: 9px; height: 9px; border-radius: 50%; background: var(--grey-dot);
  border: 1.5px solid var(--pane); }
.tx { display: flex; flex-direction: column; min-width: 0; flex: 1; }
.nm { font-weight: 600; font-size: 12px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.sb { font-size: 10.5px; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.chips { display: flex; gap: 2px; color: var(--muted); }
.chips span { width: 17px; height: 17px; border-radius: 4px; display: inline-flex; align-items: center; justify-content: center; background: var(--row-hover); }
.chips span.on { color: var(--green); }
.k-this { background: var(--accent); border-color: var(--accent); color: #fff; }
.k-this .ic { background: rgba(255, 255, 255, 0.2); color: #fff; }
.st-connected .sdot, .st-local .sdot { background: var(--green); }
.st-connected .ic { color: var(--green); }
.st-connecting .sdot { background: var(--accent); }
.st-key .sdot { background: var(--orange); }
.st-key .ic { color: var(--orange); }
.st-failed { border-color: var(--red); }
.st-failed .sdot { background: var(--red); }
.st-failed .ic { color: var(--red); }
.dim { opacity: 0.18; }
.pop { position: absolute; z-index: 3; width: 260px; display: flex; flex-direction: column; gap: 6px; padding: 10px;
  background: var(--pane); border-radius: 9px; box-shadow: var(--shadow); }
.acts { display: flex; flex-wrap: wrap; gap: 5px; }
.acts:empty { display: none; }
.info { flex: none; gap: 8px; min-height: 30px; padding: 5px 12px; border-top: 0.5px solid var(--line); background: var(--bg); }
.chain { gap: 4px; flex-wrap: wrap; }
.legend { flex: none; display: flex; flex-wrap: wrap; gap: 3px 14px; padding: 0 12px 7px; background: var(--bg); }
.legend span { display: inline-flex; align-items: center; gap: 5px; }
.legend i { display: inline-block; width: 20px; border-top: 2px solid var(--line-strong); }
.legend .l-connecting { border-top: 2px dashed var(--accent); }
.legend .l-connected { border-color: var(--green); }
.legend .l-key { border-top: 2px dashed var(--orange); }
.legend .l-failed { border-color: var(--red); }
.legend .l-dash { border-top-style: dashed; }
.legend .l-dot { border-top-style: dotted; }
</style>
