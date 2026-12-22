// A favorite as single modules (ADR 0071 addendum 2026-12-22, 0074): what is up, what logs in, what waits its turn –
// the tile's segments and list, the panel, the tooltips. Only what the backend reports, no guess about touches to come.
import type { IconName } from "../components/ui/Icon.vue";
import type { FavoriteGroup, FavoriteRun, ServerView } from "./api";
import { covers, favModules, memberEntry, opensWindow, windowName, type WindowKind } from "./favorites";
import { plural } from "./format";
import type { TipLine } from "./tip";

/** The backend's text while a tunnel waits for another login (`overview.rs` WAITING_FOR_LOGIN). */
const QUEUED = "Waiting for another login…";

export interface MemberRow {
  /** The module's own entry (`<server>+<module>`, …) – also when the favorite holds the whole connection. */
  key: string;
  server: string;
  /** Module name and where it is reached ("mysql", ":33238"). */
  module: string;
  address: string;
  label: string;
  icon: IconName;
  state: "done" | "busy" | "queued" | "idle" | "failed";
  text: string;
  /** This login asks for the touch right now. */
  touch: boolean;
  window: WindowKind | null;
  /** The favorite opens that window. */
  opens: boolean;
}

/** @param touch the touch notice's text (names the server it is for)
 *  @param mounts mounting is possible on this computer – else mounts are left out (they cannot start) */
export function memberRows(g: FavoriteGroup, byId: Map<string, ServerView>, touch: string | null, mounts: boolean, run?: FavoriteRun): MemberRow[] {
  const rows: MemberRow[] = [];
  const asked = touch?.split(/[^\w.+-]+/) ?? [];
  const touched = new Set<string>();
  for (const entry of g.serverIDs) {
    const s = byId.get(memberEntry(entry).id);
    if (!s) continue;
    for (const m of favModules(s)) {
      if (!m.ready || (m.entry !== entry && !covers(entry, m.entry)) || rows.some((r) => r.key === m.entry)) continue;
      const part = memberEntry(m.entry).part;
      if (part === "mount" && !mounts) continue;
      const waits = m.state === "busy" && m.message === QUEUED;
      const waiting = (m.state === "off" || m.state === "failed") && run?.waiting.includes(m.entry);
      const state = m.state === "on" ? "done" : waits || waiting ? "queued" : m.state === "failed" ? "failed" : m.state === "busy" ? "busy" : "idle";
      // one login asks at a time: the connection's first busy module
      const touching = state === "busy" && asked.includes(s.id) && !touched.has(s.id);
      if (touching) touched.add(s.id);
      const up = part === "mount" ? "mounted" : part === "terminal" || part === "files" ? "logged in" : part === "ai" ? "open" : "connected";
      rows.push({
        key: m.entry,
        server: s.id,
        module: m.label,
        address: m.meta,
        label: `${s.id} · ${m.label}`,
        icon: m.icon,
        state,
        text: { done: up, queued: "waiting", failed: m.message || "failed", busy: m.message || "logging in", idle: "not connected" }[state],
        touch: touching,
        window: m.window,
        opens: m.window !== null && opensWindow(g, m.entry),
      });
    }
  }
  return rows;
}

export const doneCount = (rows: MemberRow[]) => rows.filter((r) => r.state === "done").length;
export const onItsWay = (r: MemberRow) => r.state === "busy" || r.state === "queued";

/** What a click on the tile does – said before it happens (user, 2026-12-22: no surprise windows). */
export function clickTip(g: FavoriteGroup, rows: MemberRow[], running: boolean): string {
  if (!rows.length) return "Nothing to connect yet – click to choose what it starts";
  if (running) return "Connecting… ▾ shows every login and Cancel";
  const names = rows.filter((r) => r.opens && r.window).map((r) => windowName(r.window as WindowKind));
  const windows = plural(names.length, "window");
  const list = names.length ? `\n${names.join(", ")}` : "";
  const open = rows.length - doneCount(rows);
  if (!open) return names.length ? `All connected – click: show its ${windows}${list}` : "All connected";
  const connect = `Click: connect ${open < rows.length ? `the other ${open}` : rows.length > 1 ? `all ${rows.length}` : "it"}`;
  if (!names.length) return connect;
  return g.openWindows === "manual" ? `${connect}\n${windows} open with ▾: ${names.join(", ")}` : `${connect} and open ${windows}${list}`;
}

const TIP_LINES = 24;
const DOT = { done: "green", busy: "orange", queued: "orange", failed: "red", idle: "" } as const;

/** Tooltip of a favorite: per connection its modules with address and state (user, 2026-12-22 – before, only the
 *  connection names). `mountBlocker`: why this computer cannot mount – mounts are left out then. */
export function memberTip(rows: MemberRow[], mountBlocker: string | null): TipLine[] {
  const lines: TipLine[] = [];
  for (const id of new Set(rows.map((r) => r.server))) {
    lines.push({ title: id });
    for (const r of rows.filter((x) => x.server === id)) {
      lines.push({ dot: DOT[r.state], text: r.module, detail: [r.address, r.text].filter(Boolean).join(" · ") });
    }
  }
  if (lines.length > TIP_LINES) lines.splice(TIP_LINES, lines.length, { text: `… and ${lines.length - TIP_LINES} more lines` });
  if (!lines.length) lines.push({ text: "no tunnel, mount or AI access switched on" });
  if (mountBlocker) lines.push({ title: "" }, { text: `SFTP mounts are not counted: ${mountBlocker}` });
  return lines;
}
