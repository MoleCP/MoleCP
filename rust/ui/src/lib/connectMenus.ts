// The menus and the main action of a connection on the Connect page (ADR 0061 addendum, 0072): the same items behind a
// chip's ▾, a row's "…", a line of "Running now" and the details pane.
import type { IconName } from "../components/ui/Icon.vue";
import type { MenuItem } from "../components/ui/MenuButton.vue";
import { useOverview } from "../stores/overview";
import { api, type AiSourceView, type ForwardView, type ServerView } from "./api";
import { dataApi } from "./api-data";
import { aiSourceLabel, aiStateText, aiSummary } from "./aiRows";
import type { ConnectActions } from "./connectActions";
import { mountCancellable, tunnelsOf, tunnelUp } from "./connectState";
import { favoriteEntries, inAnyGroup } from "./favorites";
import { fileManager } from "./platform";

type Store = ReturnType<typeof useOverview>;

export interface Action {
  label: string;
  icon: IconName;
  disabled: boolean;
  tip?: string;
  run: () => Promise<unknown>;
}

export const portOff = (f: ForwardView) => !f.portText;
export const address = (f: ForwardView) => `127.0.0.1:${f.portText}`;
/** Short state of a denied database login (ADR 0077). */
export const LOGIN_ISSUE = { missing: "Login missing", password: "Password missing", rejected: "No access" } as const;
export const LOGIN_ACTION = { missing: "Set Up Login…", password: "Enter Password…", rejected: "Edit Login…" } as const;
/** The database of a connected tunnel in a Data window of its own – like ⌥ Return in the menu bar panel. */
export const canOpenData = (f: ForwardView) => f.source !== null && f.tunnel.state === "connected";
export const openData = (f: ForwardView) => dataApi.openWindow({ serverId: f.source });

export function mountAction(o: Store, s: ServerView): Action {
  if (s.mount.state === "mounted") return { label: "Unmount", icon: "eject", disabled: false, run: () => api.unmount(s.id) };
  if (mountCancellable(s)) return { label: "Cancel", icon: "x", disabled: false, run: () => api.unmount(s.id) };
  const invalid = !s.sftp || s.sftp.mountPath === null;
  return {
    label: "Mount",
    icon: "drive",
    disabled: s.mount.state === "busy" || !!o.mountBlocker || invalid,
    tip: o.mountBlocker ?? (invalid ? "Set a valid mount point (mount ▾)" : "Mount with sshfs"),
    run: () => api.mount(s.id),
  };
}

/** The one main button of a connection: its tunnels, else the mount, else the terminal. */
export function mainAction(o: Store, s: ServerView): Action | null {
  const tunnels = tunnelsOf(s);
  if (tunnels.length) {
    if (tunnels.some((f) => tunnelUp(f.tunnel))) return { label: "Disconnect", icon: "stop", disabled: false, run: () => api.disconnect(s.id) };
    return {
      label: "Connect",
      icon: "boltHorizontal",
      disabled: !!o.blocker || !s.hasTunnel,
      tip: s.hasTunnel ? undefined : "Every module is turned off – set a local port",
      run: () => api.connect(s.id),
    };
  }
  if (s.sftp) return mountAction(o, s);
  if (s.modules.terminal) return { label: "Terminal", icon: "terminal", disabled: !!o.blocker, run: () => api.openTerminal(s.id) };
  return null;
}

/** A module tunnel: connect / disconnect, open, copy, local port, favorites, log. */
export function forwardItems(o: Store, s: ServerView, f: ForwardView, act: ConnectActions, favorites: () => void): MenuItem[] {
  const active = tunnelUp(f.tunnel);
  const list: MenuItem[] = [{ header: `${f.label} → ${f.target}` }];
  list.push(
    active
      ? { label: "Disconnect", icon: "stop", action: () => void o.run(() => api.disconnect(f.key)) }
      : { label: "Connect", icon: "boltHorizontal", disabled: portOff(f) || !!o.blocker, action: () => void o.run(() => api.connect(f.key)) },
  );
  if (f.source) list.push({ label: "Open in Data", icon: "stack3d", disabled: !canOpenData(f), action: () => void o.run(() => openData(f)) });
  if (f.source && f.engine !== "sqlite") {
    list.push({
      label: f.loginIssue ? LOGIN_ACTION[f.loginIssue] : "Database Login…",
      icon: "key",
      meta: f.loginIssue ? LOGIN_ISSUE[f.loginIssue] : undefined,
      tip: "Only on this computer",
      action: () => act.login(s.id, f.index),
    });
  }
  if (f.open) {
    list.push({
      label: "Open in Browser",
      icon: "openExternal",
      meta: f.open,
      disabled: f.tunnel.state !== "connected",
      action: () => void o.run(() => api.forwardOpen(s.id, f.index)),
    });
  }
  list.push({ divider: true }, ...copyItems(f));
  list.push({
    label: "Local Port…",
    icon: "pencil",
    meta: f.portText || "off",
    disabled: active,
    tip: active ? "Disconnect first" : "Only on this computer",
    action: () => act.port(s.id, f.index),
  });
  list.push({ divider: true });
  list.push({ label: "Favorites…", icon: "star", checked: inAnyGroup(o.data?.favorites ?? [], f.key), action: favorites });
  list.push({ label: "Show Log", icon: "log", disabled: !f.hasLog, action: () => act.log(f.key, "tunnel") });
  return list;
}

/** Address, client command, JDBC / connection URL – empty without a local port. */
export function copyItems(f: ForwardView): MenuItem[] {
  if (portOff(f)) return [];
  return [
    { label: "Copy Address", icon: "copy", meta: address(f), action: () => void api.copyText(address(f)) },
    ...f.copyItems.map((c) => ({ label: `Copy ${c.title}`, icon: "copy" as const, tip: c.value, action: () => void api.copyText(c.value) })),
  ];
}

export function mountEndpoint(s: ServerView): string {
  const m = s.sftp;
  return m ? `${m.hostName}${m.port ? `:${m.port}` : ""}:${m.path}${m.auth === "password" ? " (password)" : ""}` : "";
}

/** The mount: mount / unmount, Finder, upload, its endpoint's file browser, your settings, favorites, log. */
export function mountItems(o: Store, s: ServerView, act: ConnectActions, favorites: () => void): MenuItem[] {
  const a = mountAction(o, s);
  return [
    { header: `Mount ${mountEndpoint(s)}` },
    { label: a.label, icon: a.icon, disabled: a.disabled, action: () => void o.run(a.run) },
    { label: `Show in ${fileManager()}`, icon: "folder", disabled: s.mount.state !== "mounted", action: () => void o.run(() => api.openMountFolder(s.id)) },
    { label: "Upload…", icon: "upload", disabled: !!o.blocker, action: () => void o.run(() => api.uploadChoose(s.id)) },
    { label: "Browse Files", icon: "transfer", meta: s.sftp?.hostName, disabled: !!o.blocker, action: () => void o.run(() => api.openBrowser(s.id, true)) },
    { divider: true },
    { label: "User and Mount Point…", icon: "pencil", meta: s.sftp?.mountText || s.sftp?.defaultMount, action: () => act.mountSettings(s.id) },
    { label: "Favorites…", icon: "star", checked: inAnyGroup(o.data?.favorites ?? [], `${s.id}:mount`), action: favorites },
    { label: "Show SFTP Log", icon: "log", disabled: !s.logs.mount, action: () => act.log(s.id, "mount") },
  ];
}

export const aiAccess = (o: Store, ids: string[]) => void o.run(() => api.aiAccess(ids), "AI access failed");
export const aiEnd = (o: Store, ids: string[]) => void o.run(() => api.aiEndAccess(ids));

/** AI access of the logs or file sources: a switch per source, all at once, favorites. */
export function aiItems(o: Store, s: ServerView, kind: AiSourceView["kind"], sources: AiSourceView[], favorites: () => void): MenuItem[] {
  const list: MenuItem[] = [{ header: `AI access · ${kind === "logs" ? "logs" : "file sources"}` }];
  for (const a of sources) {
    list.push({
      label: aiSourceLabel(a),
      meta: a.target || (a.kind === "files" ? "login folder" : ""),
      checked: a.state === "on",
      disabled: a.state === "busy" || (a.state === "off" && !!o.blocker),
      tip: aiStateText(a),
      keepOpen: true,
      action: () => (a.state === "on" ? aiEnd(o, [a.id]) : aiAccess(o, [a.id])),
    });
  }
  list.push({ divider: true });
  const sum = aiSummary(sources);
  if (sum.open === sum.total) {
    list.push({ label: "End All", icon: "stop", action: () => aiEnd(o, sources.map((a) => a.id)) });
  } else {
    const closed = sources.filter((a) => a.state === "off").map((a) => a.id);
    list.push({ label: sources.length > 1 ? "Access All" : "Access", icon: "sparkles", disabled: !closed.length || !!o.blocker, action: () => aiAccess(o, closed) });
  }
  const fav = sources.some((a) => inAnyGroup(o.data?.favorites ?? [], a.entry));
  list.push({ label: "Favorites…", icon: "star", checked: fav, action: favorites });
  return list;
}

/** AI assistants on this connection (ADR 0076): end the access of the running task, block it / allow it again. */
export function aiAccessItems(o: Store, s: ServerView): MenuItem[] {
  if (!o.data?.mcpEnabled) return [];
  const list: MenuItem[] = [{ divider: true }];
  if (o.grantsOf(s.id).length) {
    list.push({ label: "End AI Access", icon: "stop", tip: "Assistants ask again; tunnels they opened for this task are closed", action: () => void o.run(() => api.aiEndConnection(s.id)) });
  }
  list.push(
    o.blockedSince(s.id) === null
      ? { label: "Block for AI Assistants", icon: "lock", tip: "Refused without a dialog, even while the tunnel is up – only on this computer", action: () => void o.run(() => api.aiBlock(s.id, true)) }
      : { label: "Allow for AI Assistants", icon: "lockOpen", tip: "Assistants may ask for this connection again", action: () => void o.run(() => api.aiBlock(s.id, false)) },
  );
  return list;
}

/** The "…" menu of a connection. */
export function connectionItems(o: Store, s: ServerView, act: ConnectActions, favorites: () => void): MenuItem[] {
  const list: MenuItem[] = [];
  const main = mainAction(o, s);
  const tunnels = tunnelsOf(s);
  if (main) list.push({ label: main.label, icon: main.icon, disabled: main.disabled, meta: "↩", action: () => void o.run(main.run) });
  list.push({ label: "Details", icon: "info", action: () => act.details(s.id) });
  if (tunnels.length > 1) {
    list.push({ header: "Modules" });
    for (const f of tunnels) {
      const up = tunnelUp(f.tunnel);
      list.push({
        label: `${up ? "Disconnect" : "Connect"} ${f.label}`,
        icon: up ? "stop" : "boltHorizontal",
        meta: f.portText ? `:${f.portText}` : "off",
        disabled: !up && (portOff(f) || !!o.blocker),
        action: () => void o.run(() => (up ? api.disconnect(f.key) : api.connect(f.key))),
      });
    }
  }
  if (s.sftp && tunnels.length) {
    const a = mountAction(o, s);
    list.push({ label: a.label === "Cancel" ? "Cancel Mount" : a.label, icon: a.icon, disabled: a.disabled, action: () => void o.run(a.run) });
  }
  list.push({ divider: true });
  if (s.modules.terminal) list.push({ label: "Open Terminal", icon: "terminal", disabled: !!o.blocker, action: () => void o.run(() => api.openTerminal(s.id)) });
  if (s.session.terminalReady) list.push({ label: "Close Terminal Connection", icon: "x", action: () => void o.run(() => api.closeTerminal(s.id)) });
  if (s.sftp) {
    list.push({ label: `Show in ${fileManager()}`, icon: "folder", disabled: s.mount.state !== "mounted", action: () => void o.run(() => api.openMountFolder(s.id)) });
    list.push({ label: "Upload…", icon: "upload", disabled: !!o.blocker, action: () => void o.run(() => api.uploadChoose(s.id)) });
  }
  list.push({ divider: true });
  list.push({ label: "Copy Host", icon: "copy", meta: s.host, action: () => void api.copyText(s.host) });
  if (favoriteEntries(s).length) list.push({ label: "Favorites…", icon: "star", action: favorites });
  const only = tunnels.length === 1 ? tunnels[0] : undefined;
  if (only) list.push({ label: "Show Log", icon: "log", disabled: !s.logs.tunnel, action: () => act.log(s.id, "tunnel") });
  list.push(...aiAccessItems(o, s));
  return list;
}

/** Keys of a focused connection (row or "Running now" block): ↑ / ↓ between them, Return = main action, Space / the
 *  context menu key = its menu, → = details. */
export function connectionKey(e: KeyboardEvent, o: Store, s: ServerView, act: ConnectActions, menu: () => void) {
  if (e.target !== e.currentTarget) return;
  const row = e.currentTarget as HTMLElement;
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    const rows = [...(row.closest("[data-connect-list]")?.querySelectorAll<HTMLElement>("[data-connect-row]") ?? [])];
    rows[rows.indexOf(row) + (e.key === "ArrowDown" ? 1 : -1)]?.focus();
  } else if (e.key === "Enter") {
    const main = mainAction(o, s);
    if (!main || main.disabled) return;
    void o.run(main.run);
  } else if (e.key === "ArrowRight") act.details(s.id);
  else if (e.key === " " || e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) menu();
  else return;
  e.preventDefault();
}
