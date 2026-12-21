// Monitor folders (ADR 0058 addendum 2026-12-19): the checks grouped by folder, which checks stay visible under a
// collapsed folder ("always show"), and the folder's summary – counts per level, worst state, combined history. Shared
// by the Monitor tab and the menu bar panel so both show the same.
import type { MonitorCheckView, MonitorFolderView, MonitorLevel, MonitorShowFrom, MonitorState, MonitorView } from "./api";
import { STATE_ORDER } from "../stores/monitor";

export interface FolderGroup {
  /** `null` = the checks without a folder. */
  folder: MonitorFolderView | null;
  checks: MonitorCheckView[];
}

/** The folders in their order with their checks, then the checks without a folder (only when there are any). */
export function groupChecks(view: MonitorView | null, checks: MonitorCheckView[] = view?.checks ?? []): FolderGroup[] {
  const folders = view?.folders ?? [];
  const groups: FolderGroup[] = folders.map((f) => ({ folder: f, checks: checks.filter((c) => c.folder === f.id) }));
  const known = new Set(folders.map((f) => f.id));
  const loose = checks.filter((c) => !c.folder || !known.has(c.folder));
  if (loose.length || !folders.length) groups.push({ folder: null, checks: loose });
  return groups;
}

const RANK: Record<MonitorLevel, number> = { ok: 0, notice: 1, warning: 2, failure: 3, blocker: 4 };
const isLevel = (s: MonitorState): s is MonitorLevel => s in RANK;

/** The "always show" that applies: the check's own, else its folder's. */
export function shownFrom(check: MonitorCheckView, folder: MonitorFolderView | null): MonitorShowFrom {
  return check.showFrom ?? folder?.showFrom ?? "never";
}

/** The check stays visible under its collapsed folder. Only result levels count – a paused or waiting check is not
 *  news; "Login missing" and a broken dependency need a click, so they count like a warning. */
export function showsCollapsed(check: MonitorCheckView, folder: MonitorFolderView | null): boolean {
  const from = shownFrom(check, folder);
  if (from === "never") return false;
  if (from === "always") return true;
  const level: MonitorLevel | null = isLevel(check.state) ? check.state : check.state === "login" || check.state === "broken" ? "warning" : null;
  return level !== null && RANK[level] >= RANK[from];
}

/** A check that needs a look: a warning or worse, a missing login, a broken dependency – the menu bar panel's "Only
 *  problems" (ADR 0071 addendum 2026-12-21). A notice, paused, waiting or locked check is not one. */
export function isProblem(check: MonitorCheckView): boolean {
  return ["blocker", "failure", "warning", "login", "broken"].includes(check.state);
}

export const SHOW_FROM_TITLE: Record<MonitorShowFrom, string> = {
  never: "Never",
  notice: "From Notice",
  warning: "From Warning",
  failure: "From Failure",
  blocker: "Only Blocker",
  always: "Always (also when OK)",
};

export interface FolderSummary {
  /** Checks per state, worst first – only states that occur. */
  counts: { state: MonitorState; count: number }[];
  /** The worst result level of the active checks (`null` = nothing checked yet). */
  worst: MonitorState | null;
  /** "1 failure · 2 warnings", "All OK", "All OK · 1 paused", "No checks". */
  text: string;
  /** Worst result per run, oldest first – the histories aligned at their newest end. */
  history: (MonitorLevel | "none")[];
  /** Share of OK results in the kept history, 0–100 (`null` = none yet). */
  okShare: number | null;
}

const WORD: Partial<Record<MonitorState, string>> = { blocker: "blocker", failure: "failure", warning: "warning", notice: "notice", login: "login missing", broken: "broken" };

export function summarize(checks: MonitorCheckView[]): FolderSummary {
  const map = new Map<MonitorState, number>();
  for (const c of checks) map.set(c.state, (map.get(c.state) ?? 0) + 1);
  const counts = STATE_ORDER.filter((s) => map.get(s)).map((s) => ({ state: s, count: map.get(s) ?? 0 }));
  const worst = STATE_ORDER.find((s) => map.get(s) && s !== "paused" && s !== "pending") ?? null;
  const bad = counts.filter((c) => WORD[c.state]).map((c) => `${c.count} ${WORD[c.state]}${c.count > 1 && !["login", "broken"].includes(c.state) ? "s" : ""}`);
  const paused = map.get("paused") ?? 0;
  const text = !checks.length ? "No checks" : bad.length ? bad.join(" · ") : `All OK${paused ? ` · ${paused} paused` : ""}`;
  const length = Math.max(0, ...checks.map((c) => c.history.length));
  const history: (MonitorLevel | "none")[] = [];
  for (let i = 0; i < length; i++) {
    let best: MonitorLevel | "none" = "none";
    for (const c of checks) {
      const h = c.history[c.history.length - length + i];
      if (h && h.state !== "none" && (best === "none" || RANK[h.state] > RANK[best])) best = h.state;
    }
    history.push(best);
  }
  let ok = 0;
  let all = 0;
  for (const c of checks)
    for (const h of c.history) {
      if (h.state === "none") continue;
      all++;
      if (h.state === "ok") ok++;
    }
  return { counts, worst, text, history, okShare: all ? Math.round((ok / all) * 100) : null };
}
