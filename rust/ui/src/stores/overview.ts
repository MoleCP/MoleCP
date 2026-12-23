// Live state of the Connect tab and the panel: the engine's overview, refetched (throttled) on events.
import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { api, type FavoriteGroup, type Overview, type ServerView } from "../lib/api";
import { doneCount, memberRows, onItsWay } from "../lib/favoriteProgress";
import { aiCovers, memberEntry } from "../lib/favorites";
import { onEvent, throttle } from "./events";

export interface Toast {
  id: number;
  title: string;
  message: string;
}

/** What Connect and the menu bar show of a connection: modules switched off on this device are left out
 *  (ADR 0053). The settings keep the full view (`byId`) – your port of a switched-off forward stays editable. */
export function connectView(s: ServerView): ServerView {
  if (!s.modulesOff.length) return s;
  return {
    ...s,
    forwards: s.forwards.filter((f) => !f.off),
    fileModules: s.fileModules.filter((f) => !f.off),
    sftp: s.modules.mount ? s.sftp : null,
    ai: s.ai.filter((a) => !s.modulesOff.includes(a.deviceKey)),
  };
}

/** The menu bar's team filter (ADR 0063): modules with own teams that do not name `team` are left out of the row.
 *  Modules without own teams (every team of the connection) and personal modules stay. */
export function teamView(s: ServerView, team: string): ServerView {
  const own = s.moduleTeams ?? {};
  if (!team || !Object.keys(own).length) return s;
  const hidden = (deviceKey: string) => {
    const teams = own[deviceKey];
    return !!teams && !teams.includes(team);
  };
  // a file module's key is "files", "mount" or its name; the device keys of the single ones start with ":"
  const fileKey = (key: string) => (key === "files" || key === "mount" ? `:${key}` : key);
  const sftp = hidden(":mount") ? null : s.sftp;
  return {
    ...s,
    forwards: s.forwards.filter((f) => !hidden(f.key.slice(f.key.lastIndexOf("+") + 1))),
    fileModules: s.fileModules.filter((f) => !hidden(fileKey(f.key))),
    ai: s.ai.filter((a) => !hidden(a.deviceKey)),
    sftp,
    modules: {
      ...s.modules,
      terminal: s.modules.terminal && !hidden(":terminal"),
      files: s.modules.files && (!hidden(":files") || !!sftp),
      mount: s.modules.mount && !!sftp,
    },
  };
}

export const useOverview = defineStore("overview", () => {
  const data = ref<Overview | null>(null);
  const error = ref<string | null>(null);
  const toasts = ref<Toast[]>([]);
  /** Local countdown between refreshes (the engine sends the remaining time with each overview). */
  const lockRemaining = ref<number | null>(null);
  let lockBase = 0;
  let toastSeq = 0;

  async function refresh() {
    try {
      const o = await api.overview();
      data.value = o;
      error.value = null;
      lockRemaining.value = o.lock.remainingSeconds;
      lockBase = Date.now();
    } catch (e) {
      error.value = String(e);
    }
  }
  const throttled = throttle(() => void refresh(), 120);
  /** Hidden windows (the panel between clicks) skip the refresh and catch up when shown – they used to fetch the whole
   *  overview on every engine event while nobody looked (2026-12-09, memory of a long-running web view). */
  let stale = false;
  function scheduleRefresh() {
    if (document.visibilityState === "hidden") {
      stale = true;
      return;
    }
    stale = false;
    throttled();
  }

  let started = false;
  function start() {
    if (started) return;
    started = true;
    void refresh();
    onEvent((e) => {
      if (e.kind === "stateChanged" || e.kind === "touch" || (e.kind === "status" && !e.server.startsWith("test:") && !e.server.startsWith("login-test:"))) scheduleRefresh();
      if (e.kind === "alert") pushToast(e.title, e.message);
    });
    window.setInterval(() => {
      const o = data.value;
      if (!o || o.lock.remainingSeconds === null) return;
      const left = o.lock.remainingSeconds - (Date.now() - lockBase) / 1000;
      lockRemaining.value = left > 0 ? left : null;
      if (left <= 0) scheduleRefresh();
    }, 1000);
    window.addEventListener("focus", scheduleRefresh);
    document.addEventListener("visibilitychange", () => {
      if (stale) scheduleRefresh();
    });
  }

  function pushToast(title: string, message: string) {
    const id = ++toastSeq;
    toasts.value.push({ id, title, message });
    window.setTimeout(() => dismissToast(id), 12_000);
  }
  function dismissToast(id: number) {
    toasts.value = toasts.value.filter((t) => t.id !== id);
  }

  /** Runs an action, shows its error as a toast (the engine's messages name cause and next step). */
  async function run(action: () => Promise<unknown>, title = "Action failed") {
    try {
      await action();
    } catch (e) {
      pushToast(title, String(e));
    }
    scheduleRefresh();
  }

  /** Connect tab and menu bar: modules switched off on this device left out (`connectView`). */
  const servers = computed(() => (data.value?.servers ?? []).map(connectView));
  const connectById = computed(() => new Map(servers.value.map((s) => [s.id, s])));
  /** Full view – Connections (your settings of every module). */
  const byId = computed(() => new Map((data.value?.servers ?? []).map((s) => [s.id, s])));
  /** Saved values are locked (the countdown runs out here a moment before the backend's event). */
  const locked = computed(() => {
    const l = data.value?.lock;
    return !!l && (l.enabled ? lockRemaining.value === null : l.locked);
  });
  const blocker = computed(() => data.value?.connectionBlocker ?? null);
  const mountBlocker = computed(() => data.value?.mountBlocker ?? null);

  /** The connections of a favorite, once per entry and only with the part it names – for filters and searches. What is
   *  up is counted per module (`rowsOf`). */
  const membersOf = (g: FavoriteGroup): ServerView[] => g.serverIDs.flatMap(memberView);
  /** One member entry (favorites, the panel's recent rows – ADR 0071) as the part of its connection it names; [] when
   *  the connection or module is gone or switched off. */
  const memberView = (entry: string): ServerView[] => {
    const { id, part } = memberEntry(entry);
    const full = connectById.value.get(id);
    if (!full) return [];
    if (part === "ai") {
      const ai = full.ai.filter((a) => aiCovers(entry, a));
      if (!ai.length) return [];
      return [{
        ...full, ai, forwards: [], hasTunnel: false, canForward: false, sftp: null,
        tunnel: { state: "disconnected" as const }, mount: { ...full.mount, state: "unmounted" as const },
        modules: { ...full.modules, mount: false },
      }];
    }
    const s: ServerView = { ...full, ai: [] };
    if (part === "terminal" || part === "files") {
      return [{
        ...s, forwards: [], hasTunnel: false, canForward: false, sftp: null,
        tunnel: { state: "disconnected" as const }, mount: { ...s.mount, state: "unmounted" as const },
        modules: { ...s.modules, mount: false },
      }];
    }
    if (part === "tunnel") return [{ ...s, sftp: null, modules: { ...s.modules, mount: false } }];
    if (part === "module") {
      const f = s.forwards.find((x) => x.key === entry);
      if (!f) return [];
      return [{ ...s, forwards: [f], tunnel: f.tunnel, hasTunnel: f.portText !== "", canForward: true, sftp: null, modules: { ...s.modules, mount: false } }];
    }
    if (part === "mount") return [{ ...s, hasTunnel: false, canForward: false, tunnel: { state: "disconnected" as const } }];
    return [s];
  };
  const countsMount = (s: ServerView) => s.sftp !== null && mountBlocker.value === null;
  const tunnelActive = (s: ServerView) => s.tunnel.state === "connecting" || s.tunnel.state === "connected";

  const aiOpen = (s: ServerView) => s.ai.some((a) => a.state === "on");
  const aiAllOpen = (s: ServerView) => s.ai.every((a) => a.state === "on");

  /** Of the servers that have something to connect: how many are fully up (Favorites.connectionProgress). */
  function progress(list: ServerView[]): { connected: number; total: number } {
    const members = list.filter((s) => s.hasTunnel || countsMount(s) || s.ai.length > 0);
    const connected = members.filter(
      (s) => (!s.hasTunnel || s.tunnel.state === "connected") && (!countsMount(s) || s.mount.state === "mounted") && aiAllOpen(s),
    ).length;
    return { connected, total: members.length };
  }
  /** AI access for a task (ADR 0076) and "Blocked for AI" of a connection. */
  const grantsOf = (server: string) => data.value?.aiGrants.filter((g) => g.connection === server) ?? [];
  const blockedSince = (server: string) => data.value?.aiBlocked.find((b) => b.connection === server)?.since ?? null;
  const runOf = (g: FavoriteGroup) => data.value?.favoriteRuns.find((r) => r.group === g.id);
  /** A favorite as single modules with their state (ADR 0074). */
  const rowsOf = (g: FavoriteGroup) => memberRows(g, connectById.value, data.value?.touch?.text ?? null, mountBlocker.value === null, runOf(g));
  const groupPartlyActive = (g: FavoriteGroup) => rowsOf(g).some((r) => r.state === "done" || r.state === "busy");
  const groupBusy = (g: FavoriteGroup) => !!runOf(g) || rowsOf(g).some(onItsWay);
  function groupActive(g: FavoriteGroup): boolean {
    const rows = rowsOf(g);
    return rows.length > 0 && doneCount(rows) === rows.length;
  }
  const isFavorite = (s: ServerView) => (data.value?.favorites ?? []).some((g) => g.serverIDs.some((e) => memberEntry(e).id === s.id));
  const isActive = (s: ServerView) => tunnelActive(s) || s.mount.state === "mounted" || s.session.state === "ready" || aiOpen(s);

  /** Menu bar icon progress: done/target, failed. */
  const iconProgress = computed(() => {
    let done = 0;
    let target = 0;
    let failed = false;
    for (const s of servers.value) {
      if (s.tunnel.state === "connected") (done++, target++);
      else if (s.tunnel.state === "connecting") target++;
      else if (s.tunnel.state === "failed") failed = true;
      if (s.mount.state === "mounted") (done++, target++);
      else if (s.mount.state === "busy" && s.mount.message !== "Unmounting…") target++;
      else if (s.mount.state === "failed") failed = true;
    }
    return { done, target, failed };
  });

  /** Failures on Connect (`molecp_engine::failures`): `red` = still failed, `notes` = faded to a grey note.
   *  Clear Errors shows while there is either. */
  const failures = computed(() => {
    let red = 0;
    let notes = 0;
    const add = (failed: boolean, note: string | null | undefined) => {
      if (failed) red++;
      else if (note) notes++;
    };
    for (const s of servers.value) {
      for (const t of s.forwards.length > 1 ? s.forwards.map((f) => f.tunnel) : [s.tunnel]) add(t.state === "failed", t.note);
      add(s.mount.state === "failed", s.mount.note);
      if (s.session.terminalRequested) add(s.session.state === "failed", s.session.note);
    }
    return { red, notes };
  });
  /** Connect or the panel is on screen: the failures shown start their time to fade (the engine counts each once). */
  function seeFailures() {
    if (failures.value.red && document.visibilityState === "visible") void api.failuresSeen().catch(() => undefined);
  }

  return {
    failures, seeFailures,
    data, error, toasts, lockRemaining, locked, servers, byId, blocker, mountBlocker, iconProgress,
    start, refresh, run, pushToast, dismissToast, membersOf, memberView, grantsOf, blockedSince, runOf, rowsOf, progress, groupPartlyActive, groupBusy, groupActive,
    isFavorite, isActive, tunnelActive, aiOpen,
  };
});
