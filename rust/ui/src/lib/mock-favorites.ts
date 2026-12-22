// Mock of the favorites (ADR 0074): the twin of `molecp_catalog::{favorites, favorite_run}` and
// `commands/connect/favorites.rs`, simple enough to try the Connect page and take its screenshots.
import type { FavoriteGroup, FavoriteRun, OpenWindows, ServerView } from "./api";
import { covers, favModules, memberEntry, opensWindow, type FavModule } from "./favorites";

export interface FavoriteDeps {
  groups: () => FavoriteGroup[];
  setGroups: (groups: FavoriteGroup[]) => void;
  views: () => ServerView[];
  start: (m: FavModule) => void;
  stop: (m: FavModule) => void;
  open: (m: FavModule) => void;
  changed: () => void;
}

export const favoriteRuns = new Map<string, FavoriteRun>();

export function favoriteHandlers(d: FavoriteDeps): Record<string, (a: Record<string, unknown>) => unknown> {
  const find = (a: Record<string, unknown>): FavoriteGroup => {
    const g = d.groups().find((x) => x.id === a["group"]);
    if (!g) throw new Error("This favorite no longer exists");
    return g;
  };
  const all = () => d.views().flatMap(favModules);
  const members = (g: FavoriteGroup): FavModule[] => {
    const list = all();
    const own = g.serverIDs.flatMap((e) => list.filter((m) => m.ready && (m.entry === e || covers(e, m.entry))));
    return own.filter((m, i) => own.findIndex((x) => x.entry === m.entry) === i);
  };
  const split = (g: FavoriteGroup, entry: string): void => {
    const at = g.serverIDs.findIndex((e) => covers(e, entry));
    const broad = g.serverIDs[at];
    if (broad !== undefined) g.serverIDs.splice(at, 1, ...all().filter((m) => covers(broad, m.entry)).map((m) => m.entry));
  };
  const saved = (g: FavoriteGroup): FavoriteGroup => {
    g.open = g.open.filter((e) => g.serverIDs.includes(e));
    d.changed();
    return structuredClone(g);
  };
  const run = (g: FavoriteGroup, rest: boolean): void => {
    if (favoriteRuns.has(g.id)) return;
    const wanted = members(g);
    const up = new Set(wanted.filter((m) => m.state === "on").map((m) => m.entry));
    const wants = (m: FavModule) => opensWindow(g, m.entry) && !(rest && up.has(m.entry));
    if (up.size === wanted.length) {
      wanted.filter(wants).forEach(d.open);
      return;
    }
    const state: FavoriteRun = { group: g.id, waiting: wanted.filter((m) => !up.has(m.entry)).map((m) => m.entry) };
    favoriteRuns.set(g.id, state);
    const opened = new Set<string>();
    const show = (m: FavModule) => {
      if (m.state !== "on" || !wants(m) || opened.has(m.entry) || g.openWindows === "manual") return;
      opened.add(m.entry);
      d.open(m);
    };
    const tick = () => {
      if (favoriteRuns.get(g.id) !== state) return;
      const now = members(g);
      const busy = now.some((m) => m.state === "busy");
      if (g.openWindows === "each") now.forEach(show);
      if (!busy) {
        const next = now.find((m) => state.waiting.includes(m.entry));
        if (next) {
          state.waiting = state.waiting.filter((e) => e !== next.entry);
          d.start(next);
        } else {
          now.forEach(show);
          favoriteRuns.delete(g.id);
        }
        d.changed();
      }
      window.setTimeout(tick, 150);
    };
    tick();
  };
  const stop = (g: FavoriteGroup, states: FavModule["state"][]): void => {
    favoriteRuns.delete(g.id);
    members(g).filter((m) => states.includes(m.state)).reverse().forEach(d.stop);
    d.changed();
  };
  return {
    favorite_create: (a) => {
      const g: FavoriteGroup = { id: `g${Date.now()}`, name: String(a["name"]), serverIDs: a["server"] ? [String(a["server"])] : [], open: [], openWindows: "together" };
      d.setGroups([...d.groups(), g]);
      return saved(g);
    },
    favorite_rename: (a) => {
      const g = find(a);
      g.name = String(a["name"]);
      saved(g);
    },
    favorite_order: (a) => {
      const sorted = (a["groups"] as string[]).map((id) => d.groups().find((g) => g.id === id)).filter((g): g is FavoriteGroup => !!g);
      if (sorted.length === d.groups().length) d.setGroups(sorted);
      d.changed();
    },
    favorite_delete: (a) => {
      d.setGroups(d.groups().filter((x) => x.id !== a["group"]));
      d.changed();
    },
    favorite_put: (a) => {
      const g = find(a);
      const entry = String(a["entry"]);
      const open = a["open"] as boolean | undefined;
      let index = a["index"] as number | undefined;
      if (g.serverIDs.some((e) => covers(e, entry))) {
        if (index === undefined && !open) return structuredClone(g);
        const before = g.serverIDs.length;
        const at = g.serverIDs.findIndex((e) => covers(e, entry));
        split(g, entry);
        if (index !== undefined && at < index) index += g.serverIDs.length - before;
      }
      const gone = (e: string) => e === entry || covers(entry, e);
      if (index !== undefined || !g.serverIDs.includes(entry)) {
        const first = g.serverIDs.findIndex((e) => covers(entry, e));
        const last = g.serverIDs.map((e) => memberEntry(e).id).lastIndexOf(memberEntry(entry).id);
        const gap = index ?? (first >= 0 ? first : last >= 0 ? last + 1 : g.serverIDs.length);
        const before = g.serverIDs.slice(0, gap).filter((e) => !gone(e));
        g.serverIDs = [...before, entry, ...g.serverIDs.slice(gap).filter((e) => !gone(e))];
      }
      if (open !== undefined) g.open = [...g.open.filter((e) => e !== entry), ...(open ? [entry] : [])];
      return saved(g);
    },
    favorite_remove: (a) => {
      const g = find(a);
      split(g, String(a["entry"]));
      g.serverIDs = g.serverIDs.filter((e) => e !== a["entry"]);
      return saved(g);
    },
    favorite_entries_order: (a) => {
      const g = find(a);
      g.serverIDs = [...(a["entries"] as string[])];
      return saved(g);
    },
    favorite_windows: (a) => {
      const g = find(a);
      g.openWindows = a["windows"] as OpenWindows;
      return saved(g);
    },
    favorite_duplicate: (a) => {
      const g = find(a);
      const copy = { ...structuredClone(g), id: `g${Date.now()}`, name: `${g.name} copy` };
      d.setGroups(d.groups().flatMap((x) => (x.id === g.id ? [x, copy] : [x])));
      return saved(copy);
    },
    group_connect: (a) => run(find(a), a["rest"] === true),
    group_cancel: (a) => stop(find(a), ["busy"]),
    group_disconnect: (a) => stop(find(a), ["busy", "on"]),
    group_show: (a) => {
      const g = find(a);
      members(g).filter((m) => m.state === "on" && (a["entry"] ? m.entry === a["entry"] : opensWindow(g, m.entry))).forEach(d.open);
    },
    group_switch: (a) => {
      const m = members(find(a)).find((x) => x.entry === a["entry"]);
      if (m) (a["on"] ? d.start : d.stop)(m);
    },
  };
}
