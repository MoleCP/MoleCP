// A favorite while it connects (ADR 0071 addendum 2026-12-22): one row per tunnel, mount and AI source of its members –
// what is up, what logs in, what waits its turn. Only what the backend reports, no guess about touches to come.
import type { AiSourceView, ServerView } from "./api";
import type { TipLine } from "./tip";

/** The backend's text while a tunnel waits for another login (`overview.rs` WAITING_FOR_LOGIN). */
const QUEUED = "Waiting for another login…";

export interface MemberRow {
  key: string;
  server: string;
  /** Module name and where it is reached ("mysql", "localhost:33238"). */
  module: string;
  address: string;
  label: string;
  state: "done" | "busy" | "queued" | "idle" | "failed";
  text: string;
  /** This login asks for the touch right now. */
  touch: boolean;
  /** Ends this login (Cancel) – null = nothing to end. */
  cancel: { kind: "tunnel" | "mount"; id: string } | null;
}

/** @param members `overview.membersOf(group)` – partial members name only their part
 *  @param touch the touch notice's text (names the server it is for)
 *  @param mounts mounting is possible on this computer */
export function memberRows(members: ServerView[], touch: string | null, mounts: boolean): MemberRow[] {
  const rows: MemberRow[] = [];
  for (const s of members) {
    const touching = touch !== null && touch.split(/[^\w.+-]+/).includes(s.id);
    const forwards = s.hasTunnel ? s.forwards.filter((f) => !f.off && f.portText !== "") : [];
    for (const f of forwards) {
      const t = f.tunnel;
      const queued = t.state === "connecting" && t.message === QUEUED;
      const busy = t.state === "connecting" && !queued;
      rows.push({
        key: f.key,
        server: s.id,
        module: f.label || f.target,
        address: `localhost:${f.portText}`,
        label: s.forwards.length > 1 || f.label ? `${s.id} · ${f.label || f.target}` : s.id,
        state: t.state === "connected" ? "done" : t.state === "failed" ? "failed" : queued ? "queued" : busy ? "busy" : "idle",
        text: t.state === "connected" ? "connected" : t.state === "failed" ? (t.message ?? "failed") : queued ? "next" : busy ? (t.message ?? "logging in") : "not started",
        touch: busy && touching,
        cancel: t.state === "connecting" ? { kind: "tunnel", id: f.key } : null,
      });
    }
    if (s.sftp && mounts) {
      const m = s.mount;
      const busy = m.state === "busy";
      rows.push({
        key: `${s.id}:mount`,
        server: s.id,
        module: "mount",
        address: s.sftp.mountPath ?? "",
        label: `${s.id} · mount`,
        state: m.state === "mounted" ? "done" : m.state === "failed" ? "failed" : busy ? "busy" : "idle",
        text: m.state === "mounted" ? "mounted" : m.state === "failed" ? (m.message ?? "failed") : busy ? (m.message ?? "mounting") : "not started",
        touch: busy && touching && !forwards.some((f) => f.tunnel.state === "connecting"),
        cancel: busy && m.message !== "Unmounting…" ? { kind: "mount", id: s.id } : null,
      });
    }
    for (const a of s.ai) rows.push(aiRow(s, a));
  }
  return rows;
}

function aiRow(s: ServerView, a: AiSourceView): MemberRow {
  const state: MemberRow["state"] = a.state === "on" ? "done" : a.state === "busy" ? "busy" : "idle";
  return {
    key: a.id,
    server: s.id,
    module: `${a.module} (AI access)`,
    address: "",
    label: `${s.id} · ${a.module} (AI)`,
    state,
    text: state === "done" ? "open" : state === "busy" ? (a.message ?? "logging in") : (a.message ?? "not started"),
    touch: false,
    cancel: null,
  };
}

const TIP_LINES = 24;
const DOT = { done: "green", busy: "orange", queued: "orange", failed: "red", idle: "" } as const;

/** Tooltip of a favorite: per connection its modules with address and state (user, 2026-12-22 – before, only the
 *  connection names). `mountBlocker`: why this computer cannot mount – those mounts are listed, but not counted. */
export function memberTip(members: ServerView[], mountBlocker: string | null): TipLine[] {
  const lines: TipLine[] = [];
  const rows = memberRows(members, null, true);
  for (const id of new Set(members.map((s) => s.id))) {
    lines.push({ title: id });
    const own = rows.filter((r) => r.server === id);
    if (!own.length) lines.push({ text: "no tunnel, mount or AI access switched on" });
    for (const r of own) {
      lines.push({ dot: DOT[r.state], text: r.module, detail: [r.address, r.text].filter(Boolean).join(" · ") });
    }
  }
  if (lines.length > TIP_LINES) lines.splice(TIP_LINES, lines.length, { text: `… and ${lines.length - TIP_LINES} more lines` });
  if (mountBlocker && members.some((s) => s.sftp)) lines.push({ title: "" }, { text: `SFTP mounts are not counted: ${mountBlocker}` });
  return lines;
}
