// Connection map (plan 2026-12-connection-map.md): what the Connect tab's map draws from the tree of
// `connect_topology` (molecp_core::topology – the graph exists there once) and the overview it already has.
// Pure functions: which nodes are shown, their status, pixel positions. No API calls here.
import type { ServerView, TopologyNode, TopologyView } from "./api";
import { phraseQuery } from "./search";

export type MapState = "idle" | "connecting" | "key" | "connected" | "failed" | "local";

/** Which state wins when a hop sums up what goes through it: anything up makes the hop up. */
const RANK: Record<MapState, number> = { local: 0, idle: 1, failed: 2, connecting: 3, key: 4, connected: 5 };
const WAITING_FOR_KEY = "Waiting for the security key";

export const NODE_H = 40;
const ROW = 50;
const TOP = 46;
const BAND_GAP = 26;
const GAP = 44;
/** Width per column kind: this computer, hops, servers, targets. */
const W_THIS = 150;
const W_HOP = 150;
const W_SERVER = 210;
const W_TARGET = 210;

export interface Placed {
  node: TopologyNode;
  x: number;
  y: number;
  w: number;
}
export interface Band {
  group: string;
  top: number;
  bottom: number;
}
export interface MapLayout {
  placed: Map<string, Placed>;
  bands: Band[];
  /** Left edge and title of every column. */
  columns: { x: number; title: string }[];
  width: number;
  height: number;
  serversX: number;
}

export function children(map: TopologyView, key: string): TopologyNode[] {
  return map.nodes.filter((n) => n.parent === key);
}

/** Keys from this computer to the node (both included). */
export function chain(map: TopologyView, key: string): TopologyNode[] {
  const out: TopologyNode[] = [];
  let n = map.nodes.find((x) => x.key === key);
  while (n && !out.includes(n)) {
    out.unshift(n);
    const parent: string | null = n.parent;
    n = parent === null ? undefined : map.nodes.find((x) => x.key === parent);
  }
  return out;
}

/** Every node behind `key`. */
export function dependants(map: TopologyView, key: string): TopologyNode[] {
  const out: TopologyNode[] = [];
  const walk = (k: string) => {
    for (const c of children(map, k)) {
      out.push(c);
      walk(c.key);
    }
  };
  walk(key);
  return out;
}

export const isLogin = (n: TopologyNode) => n.kind === "jump" || n.kind === "server";
export const isTarget = (n: TopologyNode, map: TopologyView) => n.column > map.serversColumn;

/** "2 connections, 3 tunnels, 1 mount" behind a node. */
export function dependantsText(map: TopologyView, key: string): string {
  const ds = dependants(map, key);
  const count = (k: (n: TopologyNode) => boolean) => ds.filter(k).length;
  const parts: [number, string][] = [
    [count((n) => isLogin(n) || n.kind === "endpoint"), "connection"],
    [count((n) => n.edge === "forward"), "tunnel"],
    [count((n) => n.kind === "mount"), "mount"],
  ];
  return parts
    .filter(([n]) => n > 0)
    .map(([n, w]) => `${n} ${w}${n === 1 ? "" : "s"}`)
    .join(", ");
}

/** Own state of a node from the overview (without what goes through it). */
function ownState(n: TopologyNode, servers: Map<string, ServerView>): MapState {
  if (n.kind === "this") return "connected";
  const s = n.server ? servers.get(n.server) : undefined;
  if (n.edge === "url" || n.edge === "local") return "local";
  if (!s) return "idle";
  if (n.kind === "mount") {
    const m = s.mount;
    if (m.waitingForKey) return "key";
    return ({ unmounted: "idle", busy: "connecting", mounted: "connected", failed: "failed" } as const)[m.state];
  }
  if (n.edge === "forward") {
    const f = s.forwards.find((x) => x.key === n.key);
    if (!f) return "idle";
    if (f.engine === "sqlite") return "local"; // read with the query – nothing to connect (ADR 0052)
    const t = f.tunnel;
    if (t.state === "connecting" && t.message?.startsWith(WAITING_FOR_KEY)) return "key";
    return ({ disconnected: "idle", connecting: "connecting", connected: "connected", failed: "failed" } as const)[t.state];
  }
  if (isLogin(n)) {
    const st = s.session.state;
    return st === "ready" ? "connected" : st === "connecting" ? "connecting" : st === "failed" ? "failed" : "idle";
  }
  return "idle";
}

/** State of every node: targets their own, logins and hops the best of themselves and what goes through them. */
export function states(map: TopologyView, servers: ServerView[]): Map<string, MapState> {
  const byId = new Map(servers.map((s) => [s.id, s]));
  const out = new Map<string, MapState>();
  const visit = (n: TopologyNode): MapState => {
    const cached = out.get(n.key);
    if (cached) return cached;
    let best = ownState(n, byId);
    if (n.kind !== "this" && best !== "local") {
      for (const c of children(map, n.key)) {
        const cs = visit(c);
        if (RANK[cs] > RANK[best]) best = cs;
      }
    } else {
      children(map, n.key).forEach(visit);
    }
    out.set(n.key, best);
    return best;
  };
  map.nodes.forEach(visit);
  return out;
}

/** The nodes the map shows: logins ticked for Connect or active (all with `showAll`), their modules not switched off
 *  on this device (ADR 0053), every hop on their way, and the direct / local targets. */
export function visibleMap(map: TopologyView, servers: ServerView[], showAll: boolean): TopologyView {
  const byId = new Map(servers.map((s) => [s.id, s]));
  const st = states(map, servers);
  const shownLogin = (n: TopologyNode) => {
    const s = n.server ? byId.get(n.server) : undefined;
    if (!s) return n.kind === "endpoint" ? false : !isLogin(n); // a connection without SSH has no overview row
    return showAll || s.inConnect || st.get(n.key) !== "idle";
  };
  const moduleOn = (n: TopologyNode) => {
    const s = n.server ? byId.get(n.server) : undefined;
    if (!s) return true;
    if (n.kind === "mount" || n.kind === "endpoint") return s.modules.mount;
    if (n.edge === "forward") return !s.forwards.find((f) => f.key === n.key)?.off;
    return true;
  };
  const keep = new Set<string>();
  for (const n of map.nodes) {
    const owner = n.server ? map.nodes.find((x) => x.key === n.server) : undefined;
    const ownerShown = owner ? shownLogin(owner) : true;
    const show = isLogin(n) ? shownLogin(n) : n.kind === "this" || n.kind === "cloud" ? false : ownerShown && moduleOn(n);
    if (!show) continue;
    for (const c of chain(map, n.key)) keep.add(c.key);
  }
  keep.add("@this");
  return { nodes: map.nodes.filter((n) => keep.has(n.key)), serversColumn: map.serversColumn };
}

/** Pixel positions: targets and childless servers stacked in display order (a gap where the group changes), every
 *  other node at the middle of its children, nodes of one column pushed apart. */
export function layout(map: TopologyView): MapLayout {
  const sc = map.serversColumn;
  const xs: number[] = [];
  const ws: number[] = [];
  let x = 12;
  for (let c = 0; c <= sc + 1; c++) {
    const w = c === 0 ? W_THIS : c < sc ? W_HOP : c === sc ? W_SERVER : W_TARGET;
    xs.push(x);
    ws.push(w);
    x += w + (c === sc ? GAP + 26 : GAP); // room for the local port label in front of the targets
  }
  const placed = new Map<string, Placed>();
  const place = (n: TopologyNode, y: number) => placed.set(n.key, { node: n, x: xs[n.column] ?? 0, y, w: ws[n.column] ?? W_TARGET });
  const kids = new Map<string, TopologyNode[]>();
  for (const n of map.nodes) if (n.parent) kids.set(n.parent, [...(kids.get(n.parent) ?? []), n]);

  // rows: targets, and logins / endpoints without anything behind them (a jump host with only a terminal too)
  const bands: Band[] = [];
  let y = TOP;
  let band: Band | null = null;
  for (const n of map.nodes) {
    const row = n.column > sc || (n.column >= 1 && n.kind !== "cloud" && !(kids.get(n.key)?.length));
    if (!row) continue;
    const group = n.column > sc && (n.edge === "url" || n.edge === "local") ? "\u0000direct" : n.group;
    if (!band || band.group !== group) {
      if (band) y += BAND_GAP;
      band = { group, top: y - 18, bottom: y + NODE_H };
      bands.push(band);
    }
    place(n, y);
    band.bottom = y + NODE_H + 8;
    y += ROW;
  }
  // parents at the middle of their children, from the servers column back to this computer
  for (let c = sc; c >= 0; c--) {
    const col = map.nodes.filter((n) => n.column === c);
    for (const n of col) {
      if (placed.has(n.key)) continue;
      // this computer sits by its logins – the direct / local targets at the bottom would pull it out of view
      const own = (kids.get(n.key) ?? []).filter((k) => !(n.kind === "this" && (k.edge === "url" || k.edge === "local")));
      const ys = (own.length ? own : kids.get(n.key) ?? []).map((k) => placed.get(k.key)?.y).filter((v): v is number => v !== undefined);
      if (ys.length) place(n, (Math.min(...ys) + Math.max(...ys)) / 2);
    }
    const sorted = col.map((n) => placed.get(n.key)).filter((p): p is Placed => !!p).sort((a, b) => a.y - b.y);
    for (let i = 1; i < sorted.length; i++) {
      const prev = sorted[i - 1];
      const cur = sorted[i];
      if (prev && cur && cur.y < prev.y + ROW) cur.y = prev.y + ROW;
    }
  }
  const this_ = map.nodes.find((n) => n.kind === "this");
  if (this_ && !placed.has(this_.key)) place(this_, TOP);
  const maxY = Math.max(TOP + NODE_H, ...[...placed.values()].map((p) => p.y + NODE_H));
  const titles = xs.map((_, c) => (c === 0 ? "This computer" : c < sc ? (sc > 2 ? `Hop ${c}` : "Jump hosts") : c === sc ? "Servers" : "Tunnels & targets"));
  return {
    placed,
    bands,
    columns: xs.map((cx, c) => ({ x: cx, title: titles[c] ?? "" })),
    width: x - GAP + 12,
    height: maxY + 16,
    serversX: (xs[sc] ?? 0) - 14,
  };
}

/** Curved edge from the right side of the parent to the left side of the child. */
export function edgePath(from: Placed, to: Placed): string {
  const x1 = from.x + from.w;
  const y1 = from.y + NODE_H / 2;
  const x2 = to.x;
  const y2 = to.y + NODE_H / 2;
  const dx = Math.max(30, (x2 - x1) * 0.5);
  return `M${x1},${y1} C${x1 + dx},${y1} ${x2 - dx},${y2} ${x2},${y2}`;
}

/** Search: matching nodes, everything on their way and behind them. `null` = no search. */
export function matching(map: TopologyView, query: string): Set<string> | null {
  const q = phraseQuery(query);
  if (q.empty) return null;
  const out = new Set<string>();
  for (const n of map.nodes) {
    if (n.kind === "this" || !q.matches(n.label, n.detail, n.group)) continue;
    chain(map, n.key).forEach((c) => out.add(c.key));
    dependants(map, n.key).forEach((d) => out.add(d.key));
  }
  return out;
}
