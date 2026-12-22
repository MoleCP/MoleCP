// What a favorite can hold and which of it is up (ADR 0033, 0066, 0074) – the web view's twin of
// `molecp_catalog::favorites` and the module list of `commands/connect/favorites.rs`. An entry names a whole connection
// `<id>`, all its tunnels `<id>:tunnel`, one module tunnel `<id>+<module>`, the mount `<id>:mount`, a terminal
// `<id>:terminal`, a file browser `<id>:files[/<name>|/mount]` or AI access `<id>:ai:<logs|files>[/<module>]`.
// Connection names never contain ":" or "+".
import type { IconName } from "../components/ui/Icon.vue";
import { aiIcon, aiSourceLabel } from "./aiRows";
import type { AiSourceView, BrowserConnState, FavoriteGroup, ForwardView, ServerView } from "./api";
import { fileManager } from "./platform";

export type EntryPart = "whole" | "tunnel" | "mount" | "module" | "ai" | "terminal" | "files";
export function memberEntry(entry: string): { id: string; part: EntryPart } {
  const ai = entry.indexOf(":ai:");
  if (ai > 0) return { id: entry.slice(0, ai), part: "ai" };
  const files = /^([^:+]+):files(\/[^/:+]+)?$/.exec(entry);
  if (files) return { id: files[1] ?? entry, part: "files" };
  const plus = entry.lastIndexOf("+");
  if (plus > 0) return { id: entry.slice(0, plus), part: "module" };
  const m = /^(.*):(tunnel|mount|terminal)$/.exec(entry);
  return m ? { id: m[1] ?? entry, part: m[2] as "tunnel" | "mount" | "terminal" } : { id: entry, part: "whole" };
}

/** The favorite entry of every AI source of a kind (the fold row's ☆, ADR 0066). */
export const aiKindEntry = (server: string, kind: AiSourceView["kind"]) => `${server}:ai:${kind}`;

/** An AI entry covers the source: the same kind, and all of it or the same module. */
export function aiCovers(entry: string, a: AiSourceView): boolean {
  const at = entry.indexOf(":ai:");
  if (at <= 0) return false;
  const rest = entry.slice(at + 4);
  const slash = rest.indexOf("/");
  const kind = slash < 0 ? rest : rest.slice(0, slash);
  return kind === a.kind && (slash < 0 || rest.slice(slash + 1) === a.module);
}

/** `broad` stands for `entry` too. Terminal and file browser are never part of another entry. */
export function covers(broad: string, entry: string): boolean {
  if (broad === entry) return false;
  const a = memberEntry(broad);
  const b = memberEntry(entry);
  if (a.id !== b.id) return false;
  if (a.part === "whole") return b.part === "tunnel" || b.part === "module" || b.part === "mount";
  if (a.part === "tunnel") return b.part === "module";
  return a.part === "ai" && b.part === "ai" && entry.startsWith(`${broad}/`);
}

/** A SQLite file (ADR 0052) has no tunnel – nothing to connect, so no ☆. */
export const hasTunnel = (f: ForwardView) => f.engine !== "sqlite";
export const forwardIcon = (f: ForwardView): IconName =>
  f.kind === "database" ? "database" : f.kind === "mcp" ? "sparkles" : f.open ? "openExternal" : "transfer";

// ---- windows ---------------------------------------------------------------------------------------------------
export type WindowKind = "data" | "web" | "folder" | "terminal" | "files";
export const windowIcon: Record<WindowKind, IconName> = { data: "stack3d", web: "openExternal", folder: "folder", terminal: "terminal", files: "transfer" };
/** Finder / Explorer by name; Linux has no one name for it. */
const folderWindow = () => (fileManager().startsWith("the ") ? { name: "Folder", action: "Show the Folder" } : { name: fileManager(), action: `Show in ${fileManager()}` });
/** "Data", "Finder" – a button, the tile's tip. */
export const windowName = (w: WindowKind) => ({ data: "Data", web: "Browser", folder: folderWindow().name, terminal: "Terminal", files: "Files" })[w];
/** "Open in Data" – the choice after connecting. */
export const windowAction = (w: WindowKind) =>
  ({ data: "Open in Data", web: "Open in Browser", folder: folderWindow().action, terminal: "Open Terminal", files: "Browse Files" })[w];

// ---- modules ---------------------------------------------------------------------------------------------------
export type ModuleState = "off" | "busy" | "on" | "failed";
/** One thing a favorite can start. */
export interface FavModule {
  entry: string;
  server: string;
  label: string;
  icon: IconName;
  /** Where it is reached (":33238", a mount point). */
  meta: string;
  window: WindowKind | null;
  /** Terminal, file browser: the window is the point of it, not a choice. */
  always: boolean;
  /** Can start now (a tunnel with a local port). */
  ready: boolean;
  state: ModuleState;
  message: string;
}

const browserState = (b: BrowserConnState | null): ModuleState => (b === "ready" ? "on" : b === "connecting" ? "busy" : "off");

/** The modules of a connection a favorite can start, in the backend's order (`modules_of`). `s` = the view without the
 *  modules switched off on this device (`connectView`). */
export function favModules(s: ServerView): FavModule[] {
  const base = { server: s.id, always: false, ready: true, message: "" };
  const list: FavModule[] = s.forwards.filter(hasTunnel).map((f) => ({
    ...base,
    entry: f.key,
    label: f.label || f.target,
    icon: forwardIcon(f),
    meta: f.portText ? `:${f.portText}` : "off",
    window: f.source ? "data" : f.open ? "web" : null,
    ready: f.portText !== "",
    state: ({ connected: "on", connecting: "busy", failed: "failed", disconnected: "off" } as const)[f.tunnel.state],
    message: f.tunnel.message ?? "",
  }));
  if (s.sftp) {
    list.push({
      ...base,
      entry: `${s.id}:mount`,
      label: "mount",
      icon: "drive",
      meta: s.sftp.mountPath ?? "",
      window: "folder",
      state: ({ mounted: "on", busy: "busy", failed: "failed", unmounted: "off" } as const)[s.mount.state],
      message: s.mount.message ?? "",
    });
  }
  if (s.modules.terminal) {
    const ses = s.session;
    const asked = ses.terminalRequested && !ses.terminalReady;
    list.push({
      ...base,
      entry: `${s.id}:terminal`,
      label: "Terminal",
      icon: "terminal",
      meta: "",
      window: "terminal",
      always: true,
      state: ses.terminalReady ? "on" : asked && ses.state === "connecting" ? "busy" : asked && ses.state === "failed" ? "failed" : "off",
      message: ses.message ?? "",
    });
  }
  const files = (entry: string, label: string, meta: string, state: BrowserConnState | null) =>
    list.push({ ...base, entry, label, icon: "transfer", meta, window: "files", always: true, state: browserState(state) });
  const own = s.fileModules.find((m) => m.key === "files" && !m.scp);
  if (own) files(`${s.id}:files`, "Files", own.path || own.defaultPath, s.browser.ssh);
  for (const m of s.fileModules) if (m.named && !m.scp) files(`${s.id}:files/${m.key}`, `Files ${m.key}`, m.path || m.defaultPath, m.browser);
  // the mount's SFTP endpoint: where it is another place than the connection's own files
  if (s.sftp && (s.sftp.ownHost || !own)) files(`${s.id}:files/mount`, own ? "Files mount" : "Files", s.sftp.path, s.browser.sftp);
  for (const a of s.ai) {
    list.push({
      ...base,
      entry: a.entry,
      label: `AI ${aiSourceLabel(a)}`,
      icon: aiIcon(a.kind),
      meta: "",
      window: null,
      state: a.state,
      message: a.message ?? "",
    });
  }
  return list;
}

// ---- the ☆ of a connection --------------------------------------------------------------------------------------
export interface FavoriteEntry {
  entry: string;
  label: string;
  icon: IconName;
  meta?: string;
  window: WindowKind | null;
  always: boolean;
}

/** Every entry of the connection's ☆ list, in row order – broader ones where they save clicks. */
export function favoriteEntries(s: ServerView): FavoriteEntry[] {
  const all = favModules(s);
  const isAi = (m: FavModule) => memberEntry(m.entry).part === "ai";
  const out: FavoriteEntry[] = [];
  const tunnels = s.forwards.filter(hasTunnel).length;
  if (tunnels + (s.sftp ? 1 : 0) > 1) {
    out.push({ entry: s.id, label: "Whole connection", icon: "server", meta: s.sftp ? "tunnels and mount" : "all tunnels", window: null, always: false });
  }
  out.push(...all.filter((m) => !m.always && !isAi(m)));
  for (const kind of ["logs", "files"] as const) {
    const sources = s.ai.filter((a) => a.kind === kind);
    if (sources.length > 1) {
      const label = `AI: all ${kind === "logs" ? "logs" : "file sources"}`;
      out.push({ entry: aiKindEntry(s.id, kind), label, icon: "sparkles", meta: "also later ones", window: null, always: false });
    }
    out.push(...all.filter((m) => sources.some((a) => a.entry === m.entry)));
  }
  out.push(...all.filter((m) => m.always));
  return out;
}

/** The member of the group that ticks this entry (itself or a broader one). */
export const coveringEntry = (g: FavoriteGroup, entry: string) => g.serverIDs.find((e) => e === entry || covers(e, entry));
export const inAnyGroup = (groups: FavoriteGroup[], entry: string) => groups.some((g) => coveringEntry(g, entry) !== undefined);

/** How the row's ☆ looks: the whole connection, some of its entries, or none. */
export function rowFavorite(s: ServerView, groups: FavoriteGroup[]): "whole" | "some" | "none" {
  const own = groups.flatMap((g) => g.serverIDs).filter((e) => memberEntry(e).id === s.id);
  if (own.includes(s.id)) return "whole";
  return own.length ? "some" : "none";
}

/** The entry opens a window once it is up. */
export const opensWindow = (g: FavoriteGroup, entry: string) =>
  g.open.includes(entry) || ["terminal", "files"].includes(memberEntry(entry).part);
