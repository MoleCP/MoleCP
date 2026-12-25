// What a Connect row, the "Running now" section and the details pane say about a connection (ADR 0072) – one reading
// of the overview for all three. Pure functions, no API calls except in the `retry` closures.
import type { IconName } from "../components/ui/Icon.vue";
import { api, type AiSourceView, type BrowserConnState, type ForwardView, type LogChannel, type ServerView, type TunnelStatus } from "./api";
import { hasKind, type ActiveKind } from "./activeKinds";
import { aiKinds } from "./aiRows";
import { hasTunnel } from "./favorites";

export const tunnelsOf = (s: ServerView): ForwardView[] => s.forwards.filter(hasTunnel);
export const tunnelUp = (t: TunnelStatus) => t.state === "connecting" || t.state === "connected";
/** A mount that waits (security key, next remount attempt) can be cancelled, a running one not. */
export const mountCancellable = (s: ServerView) => s.mount.waitingForKey || s.mount.reconnecting;

export function dotOf(s: ServerView): "red" | "orange" | "green" | "" {
  const t = tunnelsOf(s).map((f) => f.tunnel.state);
  const mount = s.sftp ? s.mount.state : null;
  if (t.includes("failed") || mount === "failed") return "red";
  if (t.includes("connecting") || mount === "busy" || s.ai.some((a) => a.state === "busy")) return "orange";
  if (t.includes("connected") || mount === "mounted" || s.session.terminalReady || s.ai.some((a) => a.state === "on")) return "green";
  return "";
}

// ---- status lines ---------------------------------------------------------------------------------------------
export interface StatusLine {
  key: string;
  text: string;
  /** progress = something is on its way, failed = red, note = a faded failure (grey). */
  kind: "progress" | "failed" | "note";
  /** The remount countdown belongs behind the text (`withCountdown`). */
  countdown?: boolean;
  log?: { server: string; channel: LogChannel };
  /** "Try Again" – exactly the part that failed. */
  retry?: () => Promise<unknown>;
  /** Retrying needs sshfs too (`mountBlocker`). */
  mount?: boolean;
}

/** Modules that failed (or faded) with the same text share one line: the connection dropped for all of them at once. */
function sameFailure(tunnels: ForwardView[]): ForwardView[][] {
  const groups: ForwardView[][] = [];
  const says = (f: ForwardView) => (f.tunnel.state === "failed" ? `!${f.tunnel.message}` : f.tunnel.state === "disconnected" && f.tunnel.note ? f.tunnel.note : null);
  for (const f of tunnels) {
    const same = says(f) === null ? undefined : groups.find((g) => g[0] && says(g[0]) === says(f));
    if (same) same.push(f);
    else groups.push([f]);
  }
  return groups;
}

export function statusLines(s: ServerView): StatusLine[] {
  const out: StatusLine[] = [];
  const tunnels = tunnelsOf(s);
  const named = tunnels.length > 1 || !!s.sftp;
  for (const group of sameFailure(tunnels)) {
    const [f] = group;
    if (!f) continue;
    const pre = named ? `${group.map((x) => x.label).join(", ")}: ` : "";
    const logged = group.find((x) => x.hasLog);
    const usable = group.filter((x) => x.portText);
    const base = {
      key: f.key,
      log: logged ? { server: logged.key, channel: "tunnel" as const } : undefined,
      retry: usable.length ? async () => { for (const x of usable) await api.connect(x.key); } : undefined,
    };
    const t = f.tunnel;
    if (t.state === "failed") out.push({ ...base, text: pre + (t.message ?? "Failed"), kind: "failed" });
    else if (t.state === "connecting" && t.message) out.push({ ...base, text: pre + t.message, kind: "progress" });
    else if (t.state === "disconnected" && t.note) out.push({ ...base, text: pre + t.note, kind: "note" });
  }
  if (s.sftp) {
    const m = s.mount;
    const pre = named ? "mount: " : "";
    const base = {
      key: "mount",
      mount: true,
      log: s.logs.mount ? { server: s.id, channel: "mount" as const } : undefined,
      retry: s.sftp.mountPath === null ? undefined : () => api.mount(s.id),
    };
    if (m.state === "busy") out.push({ ...base, text: pre + (m.message ?? "Mounting…"), kind: "progress", countdown: true });
    else if (m.state === "failed") out.push({ ...base, text: pre + (m.message ?? "Failed"), kind: "failed" });
    else if (m.state === "unmounted" && m.note) out.push({ ...base, text: pre + m.note, kind: "note" });
  }
  const ses = s.session;
  if (ses.terminalRequested) {
    const base = { key: "terminal", retry: () => api.openTerminal(s.id) };
    if (ses.state === "connecting") out.push({ ...base, text: `Terminal: ${ses.message ?? "Logging in…"}`, kind: "progress" });
    else if (ses.state === "failed") out.push({ ...base, text: `Terminal: ${ses.message ?? "failed"}`, kind: "failed" });
    else if (ses.note) out.push({ ...base, text: `Terminal: ${ses.note}`, kind: "note" });
  }
  return out;
}

/** Something to look at: a failure (also a faded one) or a known_hosts entry that bypasses the pinned key. */
export const hasProblem = (s: ServerView) => s.knownHostConflicts.length > 0 || statusLines(s).some((l) => l.kind !== "progress");

// ---- file browser targets -------------------------------------------------------------------------------------
export interface BrowserTarget {
  label: string;
  where: string;
  state: BrowserConnState | null;
  open: () => Promise<void>;
}
/** What the file browser can open: the files modules (ADR 0048) and the mount's SFTP endpoint – that one when it is
 *  another host, or when there is no files module. */
export function browserTargets(s: ServerView): BrowserTarget[] {
  const list: BrowserTarget[] = [];
  if (s.modules.files) {
    const m = s.fileModules.find((x) => x.key === "files");
    list.push({ label: "Files", where: m?.path || m?.defaultPath || "home folder", state: s.browser.ssh, open: () => api.openBrowser(s.id, false) });
  }
  for (const m of s.fileModules.filter((x) => x.named && !x.scp)) {
    list.push({ label: m.key, where: m.path || m.defaultPath || "login folder", state: m.browser, open: () => api.openBrowser(m.serverRef, false) });
  }
  if (s.sftp && (s.sftp.ownHost || !s.modules.files)) {
    list.push({ label: "Mount endpoint", where: `${s.sftp.hostName}:${s.sftp.path}`, state: s.browser.sftp, open: () => api.openBrowser(s.id, true) });
  }
  return list;
}

// ---- running ---------------------------------------------------------------------------------------------------
/** One line of "Running now": a module that is up or on its way. */
export type RunItem =
  | { key: string; kind: "tunnel"; busy: boolean; forward: ForwardView }
  | { key: string; kind: "mount" | "terminal"; busy: boolean }
  | { key: string; kind: "files"; busy: boolean; target: BrowserTarget }
  | { key: string; kind: "ai"; busy: boolean; ai: AiSourceView["kind"]; sources: AiSourceView[] };

export function runItems(s: ServerView): RunItem[] {
  const out: RunItem[] = [];
  for (const f of tunnelsOf(s)) if (tunnelUp(f.tunnel)) out.push({ key: f.key, kind: "tunnel", busy: f.tunnel.state === "connecting", forward: f });
  if (s.sftp && (s.mount.state === "mounted" || s.mount.state === "busy")) out.push({ key: `${s.id}:mount`, kind: "mount", busy: s.mount.state === "busy" });
  const loggingIn = s.session.terminalRequested && s.session.state === "connecting";
  if (s.session.terminalReady || loggingIn) out.push({ key: `${s.id}:terminal`, kind: "terminal", busy: loggingIn });
  for (const t of browserTargets(s)) {
    if (t.state === "ready" || t.state === "connecting") out.push({ key: `${s.id}:files:${t.label}`, kind: "files", busy: t.state === "connecting", target: t });
  }
  for (const k of aiKinds(s)) {
    if (k.sources.some((a) => a.state !== "off")) {
      out.push({ key: k.key, kind: "ai", busy: k.sources.some((a) => a.state === "busy"), ai: k.kind, sources: k.sources });
    }
  }
  return out;
}
export const isRunning = (s: ServerView) => runItems(s).length > 0;

// ---- filter chips ----------------------------------------------------------------------------------------------
export type ConnectFilter = ActiveKind | "active" | "problems" | "favorites";
export interface FilterChip {
  filter: ConnectFilter | null;
  label: string;
  icon: IconName;
  count: number;
  tip: string;
}

export function matchesConnectFilter(
  filter: ConnectFilter | null,
  s: ServerView,
  o: { tunnelActive: (s: ServerView) => boolean; aiOpen: (s: ServerView) => boolean; isFavorite: (s: ServerView) => boolean },
): boolean {
  switch (filter) {
    case null:
      return true;
    case "active":
      return isRunning(s);
    case "problems":
      return hasProblem(s);
    case "favorites":
      return o.isFavorite(s);
    default:
      return hasKind(filter, s, o);
  }
}
