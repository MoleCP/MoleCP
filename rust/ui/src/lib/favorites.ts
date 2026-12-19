// The ☆ of a Connect row (ADR 0033, 0066; Connect rows plan 2026-12-19): one list per connection with every entry a
// favorites group can hold – the whole connection, each module tunnel `<server>+<module>`, the mount `<server>:mount`,
// AI access of all sources of a kind `<server>:ai:<kind>` or of one source `<server>:ai:<kind>/<module>`.
// Every entry is toggled on its own (user, 2026-11-29). Older, broader entries (`<server>`, `<server>:tunnel`) still
// count for the entries they cover; un-ticking one of those replaces the old entry with the others it covered.
import type { IconName } from "../components/ui/Icon.vue";
import { aiCovers, aiKindEntry, memberEntry } from "../stores/overview";
import { aiIcon, aiSourceLabel } from "./aiRows";
import type { FavoriteGroup, ForwardView, ServerView } from "./api";

export interface FavoriteEntry {
  entry: string;
  label: string;
  icon: IconName;
  meta?: string;
}

/** A SQLite file (ADR 0052) has no tunnel – nothing to connect, so no ☆. */
export const hasTunnel = (f: ForwardView) => f.engine !== "sqlite";
export const forwardIcon = (f: ForwardView): IconName =>
  f.kind === "database" ? "database" : f.kind === "mcp" ? "sparkles" : f.open ? "openExternal" : "transfer";

/** Every entry of the connection's ☆ list, in row order. */
export function favoriteEntries(s: ServerView): FavoriteEntry[] {
  const out: FavoriteEntry[] = [];
  const tunnels = s.forwards.filter(hasTunnel);
  if (tunnels.length + (s.sftp ? 1 : 0) > 1) {
    out.push({ entry: s.id, label: "Whole connection", icon: "server", meta: s.sftp ? "tunnels and mount" : "all tunnels" });
  }
  for (const f of tunnels) out.push({ entry: f.key, label: f.label, icon: forwardIcon(f), meta: f.portText ? `:${f.portText}` : "off" });
  if (s.sftp) out.push({ entry: `${s.id}:mount`, label: "Mount", icon: "drive" });
  for (const kind of ["logs", "files"] as const) {
    const sources = s.ai.filter((a) => a.kind === kind);
    if (sources.length > 1) {
      out.push({ entry: aiKindEntry(s.id, kind), label: `AI: all ${kind === "logs" ? "logs" : "file sources"}`, icon: "sparkles", meta: "also later ones" });
    }
    for (const a of sources) out.push({ entry: a.entry, label: `AI: ${aiSourceLabel(a)}`, icon: aiIcon(a.kind) });
  }
  return out;
}

/** All AI sources of a kind (`<server>:ai:logs`): no module after the kind. */
const isAiKind = (entry: string) => memberEntry(entry).part === "ai" && !entry.slice(entry.indexOf(":ai:") + 4).includes("/");

/** The entries one entry of this connection ticks. */
export function covered(s: ServerView, entry: string): string[] {
  const tunnels = s.forwards.filter(hasTunnel).map((f) => f.key);
  if (entry === s.id) return [entry, ...tunnels, ...(s.sftp ? [`${s.id}:mount`] : [])];
  if (entry === `${s.id}:tunnel`) return [entry, ...tunnels];
  if (isAiKind(entry)) return [entry, ...s.ai.filter((a) => aiCovers(entry, a)).map((a) => a.entry)];
  return [entry];
}

/** The member of the group that ticks this entry (itself or an older, broader one). */
export function coveringEntry(s: ServerView, g: FavoriteGroup, entry: string): string | undefined {
  return g.serverIDs.find((e) => memberEntry(e).id === s.id && covered(s, e).includes(entry));
}

export const inAnyGroup = (s: ServerView, groups: FavoriteGroup[], entry: string) =>
  groups.some((g) => coveringEntry(s, g, entry) !== undefined);

/** How the row's ☆ looks: the whole connection, some of its entries, or none. */
export function rowFavorite(s: ServerView, groups: FavoriteGroup[]): "whole" | "some" | "none" {
  const own = groups.flatMap((g) => g.serverIDs).filter((e) => memberEntry(e).id === s.id);
  if (own.includes(s.id)) return "whole";
  return own.length ? "some" : "none";
}

/** Toggles one entry in a group, through `toggle` (the `favorite_toggle` command). */
export async function toggleFavorite(
  s: ServerView,
  g: FavoriteGroup,
  entry: string,
  toggle: (group: string, entry: string) => Promise<void>,
): Promise<void> {
  const by = coveringEntry(s, g, entry);
  // adding: the backend replaces the overlapping entries itself (`molecp_catalog::favorites::toggle`)
  if (by === undefined || by === entry) {
    await toggle(g.id, entry);
    return;
  }
  // an older entry covers several: keep the others as entries of their own (adding the first one replaces it)
  const rest = covered(s, by).filter((e) => e !== entry && e !== by);
  if (!rest.length) await toggle(g.id, by);
  for (const e of rest) await toggle(g.id, e);
}
