// Search of the menu bar panel beyond the connections (ADR 0071 addendum 2026-12-22): modules and their ports, data,
// favorites and the actions of the command palette (`lib/commands.ts` – same titles, same filter rule). A connection
// that matches itself is a full row of its own, so its modules and actions are not repeated below it.
import type { ServerView } from "./api";
import type { IconName } from "../components/ui/Icon.vue";
import { filterEntries, paletteEntries, type PaletteActions, type PaletteEntry, type PaletteSource } from "./commands";
import { wordsQuery } from "./search";

export type HitGroup = "Modules" | "Data" | "Actions";

export interface PanelHit {
  id: string;
  group: HitGroup;
  title: string;
  detail: string;
  icon: IconName;
  /** What Return does ("connect", "open"). */
  verb: string;
  /** The connection and database behind the hit – ⌘/Ctrl+Return, ⌥/Alt+Return. */
  server?: ServerView;
  source?: string | null;
  run: () => void;
}

export interface PanelSearchActions extends PaletteActions {
  copy(text: string, hit: string): void;
  openData(source: string): void;
}

const LIMIT: Record<HitGroup, number> = { Modules: 8, Data: 4, Actions: 8 };
const PORTS_ONLY = /^:?\d+$/;

/** The panel's own actions next to the palette's (same shape). */
export interface OwnAction {
  id: string;
  title: string;
  detail?: string;
  icon: IconName;
  words: string[];
  verb: string;
  run: () => void;
}

/** @param servers every connection of the panel
 *  @param shown the connections the search lists as rows already */
export function panelHits(text: string, servers: ServerView[], shown: ServerView[], src: PaletteSource, own: OwnAction[], a: PanelSearchActions): PanelHit[] {
  const q = wordsQuery(text);
  if (q.empty) return [];
  const listed = new Set(shown.map((s) => s.id));
  const modules: PanelHit[] = [];
  const data: PanelHit[] = [];
  const copies: PanelHit[] = [];
  for (const s of servers) {
    if (listed.has(s.id)) continue;
    for (const f of s.forwards) {
      if (f.off || f.portText === "") continue;
      const label = f.label || f.target;
      if (!q.matches(s.displayName, s.host, s.group, label, f.engine ?? "", `:${f.portText}`)) continue;
      const on = f.tunnel.state === "connected" || f.tunnel.state === "connecting";
      const base = { server: s, source: f.source };
      modules.push({
        ...base, id: f.key, group: "Modules", title: `${s.displayName} · ${label}`, detail: f.portText, icon: f.source ? "database" : f.kind === "mcp" ? "plug" : "transfer",
        verb: on ? "disconnect" : "connect", run: () => a.act(() => (on ? a.disconnect(f.key) : a.connect(f.key))),
      });
      const source = f.source;
      if (source) {
        data.push({ ...base, id: `data:${f.key}`, group: "Data", title: `${s.displayName} · ${label}`, detail: "open tables", icon: "table", verb: "open", run: () => a.openData(source) });
      }
      const address = `127.0.0.1:${f.portText}`;
      const id = `copy:${f.key}`;
      copies.push({ ...base, id, group: "Actions", title: `Copy ${address}`, detail: `${s.displayName} · ${label}`, icon: "copy", verb: "copy", run: () => a.copy(address, id) });
    }
  }
  // the palette without what the rows above do already (module switches, every action of a listed connection) and
  // without "Edit connection" – the editor is only in the main window
  const forwards = new Set(servers.flatMap((s) => s.forwards.flatMap((f) => [`${s.id}:connect:${f.key}`, `${s.id}:disconnect:${f.key}`])));
  const ofListed = (e: PaletteEntry) => shown.some((s) => e.id.startsWith(`${s.id}:`));
  const palette = filterEntries(paletteEntries(src, a).filter((e) => !forwards.has(e.id) && !ofListed(e) && !e.id.endsWith(":edit")), text).map(paletteHit);
  const ownHits = own.filter((e) => q.matches(e.title, e.detail, ...e.words)).map((e): PanelHit => ({ ...e, group: "Actions", detail: e.detail ?? "" }));
  const favorites = palette.filter((h) => h.id.startsWith("fav:"));
  const rest = palette.filter((h) => !h.id.startsWith("fav:"));
  // a port asks for its address; a module's name for what one does with it
  const address = PORTS_ONLY.test(text.trim()) ? copies : copies.length === 1 ? copies : [];
  const actions = [...favorites, ...address, ...ownHits, ...rest];
  return [...modules.slice(0, LIMIT.Modules), ...data.slice(0, LIMIT.Data), ...actions.slice(0, LIMIT.Actions)];
}

function paletteHit(e: PaletteEntry): PanelHit {
  const favorite = e.group === "Favorites";
  return {
    id: e.id,
    group: "Actions",
    title: e.group === "Go to" ? `Open ${e.title}` : e.title,
    detail: e.detail ?? (favorite ? "favorite" : ""),
    icon: e.icon,
    verb: favorite ? (e.id.endsWith(":off") ? "disconnect" : e.id.endsWith(":show") ? "show" : "connect") : e.group === "Actions" ? "run" : "open",
    run: e.run,
  };
}
