// Entries of the command palette (⌘K, ADR 0061): pages of the main window, Settings tabs, favorite groups and the
// actions of every connection's Connect row. Built from the overview the window has anyway; every action calls a
// command the window already uses (no new backend surface). What the palette lists of them, with tables and saved
// queries: `lib/paletteSearch.ts`. Filtering follows the shared search rule (`lib/search.ts`,
// `|` separates alternatives – rule 00).
import { memberRows } from "./favoriteProgress";
import { memberEntry } from "./favorites";
import type { FavoriteGroup, MainPage, ServerView, SettingsTab } from "./api";
import type { IconName } from "../components/ui/Icon.vue";
import { wordsQuery } from "./search";

export const LOCK_DISCONNECT_TIP = "Forgets the unlocked passwords, passphrases and PINs and ends every connection – like pulling the security key";

export type EntryGroup = "Actions" | "Favorites" | "Tables" | "Queries" | "Go to" | "Settings";

export interface PaletteEntry {
  /** Stable key (list rendering). */
  id: string;
  group: EntryGroup;
  title: string;
  /** Grey text on the right (connection host, page group). */
  detail?: string;
  icon: IconName;
  /** Further words the search looks at (host, group, module name). */
  words: string[];
  /** Names that count as a full match when typed (the connection of an action, a table without its schema). */
  exact?: string[];
  /** Ends or locks something – never listed under Recent, where Return runs the first row right away. */
  ends?: boolean;
  run: () => void;
}

/** What the palette may do – implemented by the main window (`CommandPalette.vue`). */
export interface PaletteActions {
  goTo(page: MainPage): void;
  settings(tab: SettingsTab): void;
  /** Runs a backend action with the window's error handling (`overview.run`). */
  act(action: () => Promise<unknown>): void;
  editConnection(name: string): void;
  connect(key: string): Promise<unknown>;
  disconnect(key: string): Promise<unknown>;
  connectGroup(id: string): Promise<unknown>;
  disconnectGroup(id: string): Promise<unknown>;
  forwardOpen(server: string, index: number): Promise<unknown>;
  openTerminal(server: string): Promise<unknown>;
  openBrowser(server: string): Promise<unknown>;
  mount(server: string): Promise<unknown>;
  unmount(server: string): Promise<unknown>;
}

export interface PaletteSource {
  servers: ServerView[];
  favorites: FavoriteGroup[];
  mcpOn: boolean;
  monitorOn: boolean;
  /** Settings → Logins & … – "Keychain" on macOS, "Secrets" elsewhere. */
  storeTab: string;
}

const PAGES: { id: MainPage; title: string; icon: IconName; group: string; ai?: boolean; monitor?: boolean }[] = [
  { id: "connect", title: "Connect", icon: "boltHorizontal", group: "Work" },
  { id: "data", title: "Data", icon: "stack3d", group: "Work" },
  { id: "monitor", title: "Monitor", icon: "heartbeat", group: "Work", monitor: true },
  { id: "activity", title: "Activity", icon: "pulse", group: "AI Assistants", ai: true },
  { id: "glossary", title: "Glossary", icon: "book", group: "AI Assistants", ai: true },
  { id: "catalog", title: "Data Catalog", icon: "table", group: "AI Assistants", ai: true },
  { id: "sources", title: "Sources", icon: "plug", group: "AI Assistants", ai: true },
  { id: "access", title: "Access", icon: "shield", group: "AI Assistants" },
  { id: "connections", title: "Connections", icon: "rack", group: "Setup" },
  { id: "export", title: "SSH Export", icon: "fileExport", group: "Setup" },
  { id: "requirements", title: "Requirements", icon: "checklist", group: "Setup" },
];

export function settingsTabs(storeTab: string): { id: SettingsTab; title: string; icon: IconName }[] {
  return [
    { id: "general", title: "General", icon: "gear" },
    { id: "logins", title: `Logins & ${storeTab}`, icon: "key" },
    { id: "network", title: "Network & Mounts", icon: "network" },
    { id: "tools", title: "Tools", icon: "terminal" },
  ];
}

const active = (state: string) => state === "connected" || state === "connecting";

/** Actions of one connection, in the order of its Connect row. */
function serverEntries(s: ServerView, a: PaletteActions): PaletteEntry[] {
  const name = s.displayName || s.id;
  const words = [s.id, s.host, s.group, ...s.teams];
  const list: PaletteEntry[] = [];
  const exact = [name, s.id];
  const add = (id: string, title: string, icon: IconName, run: () => void, extra: string[] = []) =>
    list.push({ id: `${s.id}:${id}`, group: "Actions", title: `${title} – ${name}`, detail: s.host, icon, words: [...words, ...extra], exact, ends: /^(disconnect|unmount)\b/.test(id), run });

  const forwards = s.forwards.filter((f) => !f.off && f.portText !== "");
  if (forwards.length > 1) {
    if (active(s.tunnel.state)) add("disconnect", "Disconnect all", "linkOff", () => a.act(() => a.disconnect(s.id)));
    else add("connect", "Connect all", "boltHorizontal", () => a.act(() => a.connect(s.id)));
  }
  for (const f of forwards) {
    const label = f.label || f.target;
    const extra = [label, `:${f.portText}`]; // the port too, like Connect's filter
    if (active(f.tunnel.state)) add(`disconnect:${f.key}`, `Disconnect ${label}`, "linkOff", () => a.act(() => a.disconnect(f.key)), extra);
    else add(`connect:${f.key}`, `Connect ${label}`, "boltHorizontal", () => a.act(() => a.connect(f.key)), extra);
    if (f.open) add(`open:${f.key}`, `Open ${label} in the browser`, "openExternal", () => a.act(() => a.forwardOpen(s.id, f.index)), extra);
  }
  if (s.modules.terminal) add("terminal", "Open Terminal", "terminal", () => a.act(() => a.openTerminal(s.id)), ["shell", "ssh"]);
  if (s.modules.files && !s.modules.filesNote) add("files", "Browse files", "folder", () => a.act(() => a.openBrowser(s.id)), ["sftp"]);
  if (s.modules.mount) {
    if (s.mount.state === "mounted") add("unmount", "Unmount", "eject", () => a.act(() => a.unmount(s.id)), ["sftp"]);
    else add("mount", "Mount", "drive", () => a.act(() => a.mount(s.id)), ["sftp"]);
  }
  list.push({
    id: `${s.id}:edit`,
    group: "Actions",
    title: `Edit connection – ${name}`,
    detail: s.host,
    icon: "pencil",
    words,
    exact,
    run: () => a.editConnection(s.id),
  });
  return list;
}

/** Every entry the palette offers right now. */
export function paletteEntries(src: PaletteSource, a: PaletteActions): PaletteEntry[] {
  const pages: PaletteEntry[] = PAGES.filter((p) => (!p.ai || src.mcpOn) && (!p.monitor || src.monitorOn)).map((p) => ({
    id: `page:${p.id}`,
    group: "Go to",
    title: p.title,
    detail: p.group,
    icon: p.icon,
    words: [p.group],
    run: () => a.goTo(p.id),
  }));
  const settings: PaletteEntry[] = settingsTabs(src.storeTab).map((t) => ({
    id: `settings:${t.id}`,
    group: "Settings",
    title: `Settings → ${t.title}`,
    icon: t.icon,
    words: ["settings", "preferences"],
    run: () => a.settings(t.id),
  }));
  const byId = new Map(src.servers.map((s) => [s.id, s]));
  const favorites: PaletteEntry[] = src.favorites.flatMap((g) => {
    const rows = memberRows(g, byId, null, true);
    const anyActive = rows.some((r) => r.state === "done" || r.state === "busy");
    const members = g.serverIDs.map((e) => byId.get(memberEntry(e).id)).filter((s): s is ServerView => !!s);
    const words = ["favorite", ...members.map((s) => s.displayName)];
    const entry = (what: string, title: string, icon: IconName, run: () => void): PaletteEntry => ({ id: `fav:${g.id}:${what}`, group: "Favorites", title, icon, words, exact: [g.name], ends: what === "off", run });
    const missing = rows.some((r) => r.state !== "done");
    const list: PaletteEntry[] = [];
    // like a click on its tile (ADR 0074): connects what is missing, else shows the windows
    if (missing || !rows.length) list.push(entry("on", `Connect ${g.name}`, "star", () => a.act(() => a.connectGroup(g.id))));
    else if (rows.some((r) => r.opens)) list.push(entry("show", `Show windows of ${g.name}`, "window", () => a.act(() => a.connectGroup(g.id))));
    if (anyActive) list.push(entry("off", `Disconnect ${g.name}`, "linkOff", () => a.act(() => a.disconnectGroup(g.id))));
    return list;
  });
  const servers = src.servers.filter((s) => s.inConnect || active(s.tunnel.state) || s.mount.state === "mounted");
  return [...favorites, ...servers.flatMap((s) => serverEntries(s, a)), ...pages, ...settings];
}

/** Entries matching the search text (`|` alternatives, every word somewhere) – the menu bar panel's search. */
export function filterEntries(entries: PaletteEntry[], text: string, limit = 60): PaletteEntry[] {
  const q = wordsQuery(text);
  return entries.filter((e) => q.matches(e.title, e.detail, ...e.words)).slice(0, limit);
}
