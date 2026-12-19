// What is up, by kind (ADR 0071): the chips of the menu bar panel's header and of the Connect page's toolbar – one per
// kind that is up, a click shows only the connections with that kind, a second click all again.
import type { ServerView } from "./api";
import type { IconName } from "../components/ui/Icon.vue";

export type ActiveKind = "tunnel" | "mount" | "terminal" | "ai";

/** The name of a kind (heading of a filtered list). */
export const KIND_TITLE: Record<ActiveKind, string> = { tunnel: "Tunnels", mount: "Mounted", terminal: "Terminals", ai: "AI access" };

export interface ActiveCounts {
  activeTunnels: number;
  mounted: number;
  terminalsReady: number;
  readyMasters: number;
  aiOpen: number;
}
export const NO_COUNTS: ActiveCounts = { activeTunnels: 0, mounted: 0, terminalsReady: 0, readyMasters: 0, aiOpen: 0 };

export interface ActiveChip {
  kind: ActiveKind;
  count: number;
  icon: IconName;
  tip: string;
}

/** The chips of the kinds that are up (count > 0). */
export function activeChips(c: ActiveCounts): ActiveChip[] {
  const list: ActiveChip[] = [
    { kind: "tunnel", count: c.activeTunnels, icon: "transfer", tip: `${c.activeTunnels} tunnel${c.activeTunnels === 1 ? "" : "s"}` },
    { kind: "mount", count: c.mounted, icon: "drive", tip: `${c.mounted} mounted` },
    { kind: "terminal", count: c.readyMasters, icon: "terminal", tip: `${c.readyMasters} terminal connection${c.readyMasters === 1 ? "" : "s"}` },
    { kind: "ai", count: c.aiOpen, icon: "sparkles", tip: `${c.aiOpen} source${c.aiOpen === 1 ? "" : "s"} open for AI assistants` },
  ];
  return list.filter((x) => x.count > 0);
}

/** Does this connection have something of the kind up? `tunnelActive` / `aiOpen` come from the overview store. */
export function hasKind(
  kind: ActiveKind,
  s: ServerView,
  o: { tunnelActive: (s: ServerView) => boolean; aiOpen: (s: ServerView) => boolean },
): boolean {
  switch (kind) {
    case "tunnel":
      return o.tunnelActive(s);
    case "mount":
      return s.mount.state === "mounted";
    case "terminal":
      return s.session.state === "ready";
    case "ai":
      return o.aiOpen(s);
  }
}
