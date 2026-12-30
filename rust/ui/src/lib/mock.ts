// Mock backend for `npm run dev` in a normal browser: realistic fake servers, statuses that change over time and
// dialogs, so every view can be tried and screenshotted without the Rust engine. Never used inside Tauri.
// Dialog demo ids: #/dialog/1 PIN, 2 host key, 3 touch, 4 MCP approval, 5 password, 6 one-time code,
// 7 host key mismatch, 8 overwrite, 9 passphrase, 17–19 configuration changes proposed by an AI assistant (ADR 0065).
import { HELPDESK_KEY, MCP_KEY, helpdeskMock, mcpMock, mockGapSettings, mockLoginSources, mockEmit, reviewMcpMock } from "./mock-data";
import { favoriteHandlers, favoriteRuns } from "./mock-favorites";
import { fileHandlers } from "./mock-files";
import { logHandlers } from "./mock-logs";
import { monitorHandlers } from "./mock-monitor";
import { mcpLogHandlers } from "./mock-mcplog";
import { mergeHandlers } from "./mock-merge";
import { keepVersion, versionHandlers } from "./mock-versions";
import { mockRulesWaiting, rulesCommands } from "./mock-rules";
import { resetHandlers } from "./mock-reset";
import type {
  ModuleLoginTest,
  ModuleLoginView,
  AiSourceView,
  BrowserRef,
  BrowserState,
  DatabaseLogin,
  AiGrantView, Dialog,
  DraftsPayload,
  EngineEvent,
  ExportServer,
  ExportState,
  FavoriteGroup,
  ForwardView,
  LoginTestResult,
  MountStatus,
  DropGroup,
  NetworkRun,
  Overview,
  RecentUse,
  RemoteFile,
  Requirement,
  SecretsStatus,
  UnlockMode,
  VaultInfo,
  ConnectionDraft,
  RemoteServerView,
  ApiAccess,
  ApiModuleView,
  ApiOperationView,
  ModuleDraft,
  ServerView,
  FileModuleView,
  SessionStatus,
  Settings,
  ReviewsWaiting,
  SettingsStatus,
  TopologyNode,
  TopologyView,
  TunnelStatus,
  UpdateAvailable,
  UpdateView,
  UploadStatus,
  CertInfo,
  CertState,
  CertStoreEntry,
} from "./api";
import { connectView } from "../stores/overview";
import { phraseQuery, wordsQuery } from "./search";

// ---------------------------------------------------------------- data
interface MockForward {
  name: string;
  port: number;
  target: string;
}
interface MockServer {
  id: string;
  group: string;
  host: string;
  port: number;
  proxy: string | null;
  user?: string;
  auth?: "key" | "password";
  forwards: MockForward[];
  sftp?: { host?: string; port?: number; user?: string; path: string; mount: string; auth?: "key" | "password" };
  hostKeys?: string[];
  aiNamed?: boolean;
  /** Further named files modules (ADR 0048). */
  fileModules?: { name: string; path: string; ai?: "auto" | "named" | "off" }[];
}

const jumpHosts = [
  { names: ["FinanceJump", "SalesJump"], host: "jump.example.com", port: 2222 },
  { names: ["PartnerJump"], host: "proxy.partner.example.net", port: 22 },
];

const servers: MockServer[] = [
  { id: "shop-db1", group: "finance", host: "shop-db1.example.com", port: 2222, proxy: "FinanceJump",
    forwards: [{ name: "mysql", port: 33238, target: "/var/run/mysqld/mysqld.sock" }] },
  { id: "shop-replica1", group: "finance", host: "shop-replica1.example.com", port: 2222,
    proxy: "FinanceJump", forwards: [{ name: "mysql", port: 33210, target: "/var/run/mysqld/mysqld.sock" }] },
  { id: "reports-sftp1", group: "finance", host: "reports-sftp1.example.com", port: 2222,
    proxy: "FinanceJump", forwards: [],
    sftp: { host: "reports-sftp.example.com", port: 2221, user: "docs_reader", path: "/mnt/reports", mount: "reports" },
    hostKeys: ["SHA256:4bT0q7mS7cE1nXyQhHq3f1r3cWb2nV9z8eTq0ZcYb1A"],
    fileModules: [{ name: "logs", path: "/var/log/reports", ai: "named" }] },
  { id: "partner-sftp1", group: "finance", host: "partner-sftp1.example.com", port: 2222,
    proxy: "FinanceJump", forwards: [],
    sftp: { host: "partner-sftp.example.com", port: 2222, user: "partner_upload", path: "/mnt", mount: "sftp", auth: "password" } },
  { id: "stats1", group: "sales", host: "stats1.example.com", port: 2222, proxy: "SalesJump",
    forwards: [{ name: "mysql", port: 33059, target: "/var/run/mysqld/mysqld.sock" }],
    sftp: { path: "/home", mount: "sales" } },
  { id: "webstats-db1", group: "sales", host: "webstats-db1.example.com", port: 2222,
    proxy: "SalesJump", forwards: [{ name: "mysql", port: 33060, target: "/var/run/mysqld/mysqld.sock" }] },
  { id: "webstats-db2", group: "sales", host: "webstats-db2.example.com", port: 2222, proxy: "SalesJump",
    forwards: [{ name: "mysql", port: 33057, target: "127.0.0.1:3306" }] },
  { id: "bi-dwh1", group: "sales", host: "bi-dwh1.example.com", port: 2222, proxy: "SalesJump",
    forwards: [
      { name: "postgres", port: 48060, target: "127.0.0.1:8060" },
      { name: "admin", port: 48254, target: "127.0.0.1:8850" },
      { name: "mysql-socket", port: 33960, target: "/var/run/mysqld2/mysqld.sock" },
    ] },
  { id: "bi-dwh-restricted1", group: "sales", host: "bi-dwh-restricted1.example.com", port: 2222,
    proxy: "SalesJump", forwards: [{ name: "postgres", port: 48061, target: "127.0.0.1:8060" }], aiNamed: true },
  { id: "ml-tracking1", group: "research", host: "ml-tracking1.example.com", port: 22, proxy: null, forwards: [] },
  { id: "ml-train1", group: "research", host: "ml-train1.example.com", port: 22, proxy: null,
    forwards: [{ name: "jupyter", port: 48888, target: "127.0.0.1:8888" }] },
];

const settings: Settings = {
  sshIdentities: [
    { id: "default", name: "Default", user: "firstname.lastname", auth: "key", key: "~/.ssh/id_ed25519_sk" },
    { id: "partner", name: "Partner SFTP", user: "docs_reader", auth: "password", key: "" },
  ],
  defaultIdentity: "default",
  identityAssignments: { "partner-sftp1": "partner" },
  selectedServers: ["shop-db1", "stats1"],
  connectServers: ["shop-db1", "shop-replica1", "reports-sftp1", "partner-sftp1",
    "stats1", "webstats-db1", "webstats-db2", "bi-dwh1", "ml-tracking1"],
  // one switched-off module, so the list shows a mixed checkbox (ADR 0053)
  disabledModules: ["stats1/:terminal"],
  portOverrides: {},
  mountOverrides: {},
  sftpUserOverrides: {},
  fileModuleSettings: {},
  sqliteCachePlain: [],
  mountBase: "/Users/demo/mnt",
  sshfsPath: "/usr/local/bin/sshfs",
  sshfsOptions: "reconnect,modules=iconv,from_code=UTF-8,to_code=UTF-8-MAC,umask=0000",
  mysqlPath: "/opt/homebrew/bin/mysql",
  psqlPath: "",
  clickhousePath: "",
  sqlitePath: "",
  mongoshPath: "",
  redisCliPath: "",
  terminalApp: "/System/Applications/Utilities/Terminal.app",
  favoriteGroups: [
    {
      id: "g0", name: "Start of day", serverIDs: ["shop-db1+mysql", "shop-db1:terminal", "bi-dwh1+admin", "reports-sftp1:mount"],
      open: ["shop-db1+mysql", "bi-dwh1+admin", "reports-sftp1:mount"], openWindows: "together",
    },
    { id: "g1", name: "Finance", serverIDs: ["shop-db1", "shop-replica1", "reports-sftp1"], open: [], openWindows: "together" },
    { id: "g2", name: "Sales", serverIDs: ["stats1", "stats1:ai:logs", "webstats-db1", "bi-dwh1"], open: [], openWindows: "together" },
  ],
  extraCategories: ["marketing"],
  databaseLogins: [{ id: "l1", name: "Reporting readonly", user: "report_ro", database: "bi" }],
  databaseLoginAssignments: { "bi-dwh1": "l1" },
  glossaryPath: null,
  askpassAutoFill: true,
  secretLockEnabled: true,
  secretLockMinutes: 5,
  secretLockPassword: false,
  appearance: "system",
  menuBarEnabled: true,
  showWindowAtLaunch: false,
  updateCheck: true,
  updatePopup: true,
  panel: { recent: 3, copyButton: true, lockKey: true, aiRunning: true, networkBanner: true, statusIcon: true, hotkey: "Alt+CommandOrControl+M" },
  ignoredRequirements: ["opencode"],
  monitorEnabled: true,
  monitorMcp: true,
  aiChanges: { connections: true, monitor: true, glossary: false },
  launchAtLogin: true,
  launchAtLoginApplied: true,
  mcpEnabled: true,
  aiAskMode: "once",
  fileCatalogMaxAgeHours: 24,
  fileReadMaxMb: 10,
  logMaxTransferMb: 200,
  logMaxSeconds: 300,
  logMaxRows: 200,
  logMaxAnswerKb: 256,
  logMaxGridRows: 50000,
  // on in the mock (off by default in the app) so the Activity tab shows the simulated session
  mcpLogEnabled: true,
  mcpLogDays: 7,
  queryHistory: true,
  queryHistoryDays: 30,
  // on in the mock (off by default in the app) so the list has rows
  glossaryGaps: true,
  glossaryGapDays: 30,
  mcpParallel: { enabled: true, overall: 4, perServer: 2, maxCalls: 16, waitSeconds: 60 },
  fileSummaries: null,
  reconnectOnNetworkChange: true,
  notifyTunnelDrop: true,
  autoReconnectTunnels: true,
  autoRemount: true,
  remountAttempts: 10,
  remountPauseSeconds: 10,
  keyRemovalWatch: true,
  keyRemovalDisconnect: true,
  keyRemovalLock: true,
  ui: {},
};

const tunnels = new Map<string, TunnelStatus>([
  ["shop-db1", { state: "connected" }],
  // a failure on screen (red, ✕ / Clear errors) and one that faded to a grey note after it was seen
  ["stats1", { state: "failed", message: "Connection closed by remote host – the jump host connection ended" }],
  ["webstats-db1", { state: "disconnected", note: "Last attempt failed at 09:12: Connection refused" }],
]);
const mounts = new Map<string, MountStatus>([
  ["reports-sftp1", { state: "mounted", waitingForKey: false, reconnecting: false }],
  // a lost connection waiting for its next automatic attempt (countdown in the row)
  ["partner-sftp1", { state: "busy", message: "Server not reachable – attempt 3 of 10", waitingForKey: false, reconnecting: true, retryAt: Math.floor(Date.now() / 1000) + 40 }],
]);
const sessions = new Map<string, SessionStatus>([
  ["ml-tracking1", { state: "ready", terminalReady: true, terminalRequested: true }],
]);
const uploads = new Map<string, UploadStatus>();
/** The panel's "Recent" rows (ADR 0071) – newest first, moved to the front when a module tunnel or mount comes up. */
const DAY = 86_400;
const recent: RecentUse[] = [
  { entry: "shop-db1+mysql", at: Math.floor(Date.now() / 1000) - 600 },
  { entry: "webstats-db1+mysql", at: Math.floor(Date.now() / 1000) - DAY - 3_000 },
  { entry: "stats1:mount", at: Math.floor(Date.now() / 1000) - 2 * DAY },
  { entry: "bi-dwh1+postgres", at: Math.floor(Date.now() / 1000) - 4 * DAY },
];
function noteRecent(entry: string) {
  const at = recent.findIndex((r) => r.entry === entry);
  if (at >= 0) recent.splice(at, 1);
  recent.unshift({ entry, at: Math.floor(Date.now() / 1000) });
  recent.splice(12);
}
/** `npm run dev` with `?locked` in the URL: a tunnel dropped while the saved values were locked (Attention). */
let waitingForUnlock: string[] =
  typeof window !== "undefined" && new URLSearchParams(window.location.search).has("locked") ? ["shop-replica1+mysql"] : [];
for (const id of waitingForUnlock) tunnels.set(id, { state: "failed", message: "Connection closed by remote host" });
/** `npm run dev` with `?dropped` in the URL: tunnels behind one jump host dropped together (Attention, Connect rows). */
const droppedTogether: string[] =
  typeof window !== "undefined" && new URLSearchParams(window.location.search).has("dropped") ? ["stats1", "webstats-db2", "bi-dwh1"] : [];
for (const id of droppedTogether) {
  tunnels.set(id, { state: "failed", message: `Connection to ${id}.example.com closed by remote host. – lost together with other tunnels through SalesJump` });
}
/** `npm run dev` with `?network` in the URL: a reconnect run after a network change (the panel's banner). */
let networkRun: NetworkRun | null =
  typeof window !== "undefined" && new URLSearchParams(window.location.search).has("network")
    ? { done: 2, failed: 0, total: 4, current: "reports-sftp1" }
    : null;
let touch: string | null = null;
let unlockedUntil: number | null = waitingForUnlock.length ? null : Date.now() + 3.5 * 60_000;
const logs = new Set<string>(["shop-db1/tunnel", "webstats-db2/tunnel", "reports-sftp1/mount"]);

// ---------------------------------------------------------------- events
const listeners = new Set<(e: EngineEvent) => void>();
function emit(e: EngineEvent) {
  for (const l of listeners) l(e);
}
export function mockListen(handler: (e: EngineEvent) => void): () => void {
  listeners.add(handler);
  return () => listeners.delete(handler);
}
const changed = () => emit({ kind: "stateChanged" });
const later = (ms: number, f: () => void) => window.setTimeout(f, ms);

// ---------------------------------------------------------------- derived
const defaultIdentity = () => settings.sshIdentities.find((i) => i.id === settings.defaultIdentity) ?? null;
const assignedIdentity = (id: string) => settings.sshIdentities.find((i) => i.id === settings.identityAssignments[id]) ?? null;
const defaultUser = () => defaultIdentity()?.user.trim() ?? "";
const userOf = (s: MockServer) => assignedIdentity(s.id)?.user ?? s.user ?? defaultUser();
/** Servers whose login uses an identity (mirrors `View::identity_usage`). */
function identityUsage(id: string) {
  return servers
    .filter((s) => {
      const assigned = assignedIdentity(s.id);
      if (assigned) return assigned.id === id;
      return settings.defaultIdentity === id && !s.user;
    })
    .map((s) => ({ id: s.id, name: s.id, group: s.group, assigned: !!assignedIdentity(s.id) }));
}
const forwardKey = (id: string, i: number) => (i === 0 ? id : `${id}#${i}`);
function portOf(s: MockServer, i: number): number | null {
  const o = settings.portOverrides[forwardKey(s.id, i)];
  if (o === 0) return null;
  return o ?? s.forwards[i]?.port ?? null;
}
function engineOf(f: MockForward): "mysql" | "postgresql" | null {
  if (/mysql|mariadb/.test(f.name) || f.target.endsWith("mysqld.sock") || f.target.endsWith(":3306")) return "mysql";
  if (/postgres|pgsql|^pg$/.test(f.name) || f.target.endsWith(":5432")) return "postgresql";
  return null;
}
function forwardViews(s: MockServer): ForwardView[] {
  const firstDatabase = s.forwards.findIndex((f) => engineOf(f) !== null);
  return s.forwards.map((f, index) => {
    const port = portOf(s, index);
    const engine = engineOf(f);
    // ADR 0031: the first database keeps the server id, further ones "<server>/<forward>"
    const source = engine ? (index === firstDatabase ? s.id : `${s.id}/${f.name}`) : null;
    const login = settings.databaseLogins.find((l) => l.id === settings.databaseLoginAssignments[source ?? s.id]);
    const user = login?.user ?? userOf(s);
    const db = login?.database || (engine === "postgresql" ? "postgres" : "");
    const copyItems =
      engine && port
        ? engine === "mysql"
          ? [
              { title: "mysql Command", value: `${settings.mysqlPath || "mysql"} --protocol=TCP -h 127.0.0.1 -P ${port} -u ${user}${db ? " " + db : ""}` },
              { title: "JDBC URL", value: `jdbc:mysql://127.0.0.1:${port}/${db}?user=${user}` },
              { title: "Connection URL", value: `mysql://${user}@127.0.0.1:${port}/${db}` },
            ]
          : [
              { title: "psql Command", value: `psql -h 127.0.0.1 -p ${port} -U ${user} -d ${db}` },
              { title: "JDBC URL", value: `jdbc:postgresql://127.0.0.1:${port}/${db}?user=${user}` },
              { title: "Connection URL", value: `postgresql://${user}@127.0.0.1:${port}/${db}` },
            ]
        : [];
    const web = f.name === "grafana" || f.name === "admin";
    const key = `${s.id}+${f.name}`;
    return {
      index, label: f.name, target: f.target, defaultPort: f.port, portText: port === null ? "" : String(port), engine, source, copyItems,
      kind: engine ? ("database" as const) : ("forward" as const), open: web ? `http://127.0.0.1:${f.port}/` : null,
      key, tunnel: tunnels.get(key) ?? tunnels.get(s.id) ?? { state: "disconnected" as const }, hasLog: logs.has(`${s.id}/tunnel`),
      off: moduleOff(s.id, f.name),
      loginIssue: source === "bi-dwh1/mysql-socket" && !login ? ("missing" as const) : null,
    };
  });
}
function mountPath(s: MockServer): string | null {
  if (!s.sftp) return null;
  const text = settings.mountOverrides[s.id] ?? "";
  const m = text || `${settings.mountBase}/${s.sftp.mount}`;
  return m.startsWith("/") || m.startsWith("~") ? m : `${settings.mountBase}/${m}`;
}
function blocker(): string | null {
  if (/\s/.test(defaultUser())) return "User: Spaces are not allowed";
  return null;
}
const browsers = new Map<string, MockBrowser>();
const alias = (r: BrowserRef) => (r.sftp ? `${r.server}-sftp` : r.server);

function fileModuleViews(s: MockServer): FileModuleView[] {
  const view = (key: string, named: boolean, mount: boolean, defaultPath: string, defaultAi: "auto" | "named" | "off"): FileModuleView => {
    const mine = settings.fileModuleSettings[`${s.id}/${key}`] ?? {};
    const identity = settings.sshIdentities.find((i) => i.id === mine.identity);
    return {
      key, named, mount, serverRef: named ? `${s.id}+${key}` : s.id, scp: false,
      browser: named ? (browsers.get(`${s.id}-files-${key}`)?.state.state ?? null) : null,
      defaultPath, identity: mine.identity ?? "", path: mine.path ?? null, ai: mine.ai ?? null, defaultAi,
      ownLogin: !!identity, user: identity?.user ?? userOf(s),
      off: moduleOff(s.id, mount ? ":mount" : named ? key : ":files"),
    };
  };
  return [
    view("files", false, false, "", "off"),
    ...(s.fileModules ?? []).map((m) => view(m.name, true, false, m.path, m.ai ?? "off")),
    ...(s.sftp ? [view("mount", false, true, s.sftp.path, "off")] : []),
  ];
}

const moduleOff = (server: string, key: string) => settings.disabledModules.includes(`${server}/${key}`);
/** Device keys of a mock connection's modules (like `ModuleKind::device_key`). */
const moduleKeys = (s: MockServer) => [
  ":terminal", ...s.forwards.map((f) => f.name), ":files", ...(s.fileModules ?? []).map((f) => f.name), ...(s.sftp ? [":mount"] : []),
  // the extra modules of the mock drafts (connections_drafts): grafana forward, tunnelled MCP server
  ...(s.id === "stats1" ? ["grafana"] : []), ...(s.id === "shop-db1" ? ["common"] : []),
];

/** AI sources of the mock connections (ADR 0066): several logs on stats1 (a fold row), files + a named files module
 *  on reports-sftp1 (a fold row), one log on shop-db1. */
const aiMock: { server: string; kind: "logs" | "files"; module: string; target: string }[] = [
  { server: "shop-db1", kind: "logs", module: "mysql-error", target: "/var/log/mysql/error.log" },
  { server: "stats1", kind: "logs", module: "access", target: "/var/log/nginx/access.log" },
  { server: "stats1", kind: "logs", module: "errors", target: "/var/log/nginx/error.log" },
  { server: "stats1", kind: "logs", module: "app", target: "/var/log/shop/app.json" },
  { server: "reports-sftp1", kind: "files", module: "files", target: "/mnt/reports" },
  { server: "reports-sftp1", kind: "files", module: "logs", target: "/var/log/reports" },
];
const aiId = (a: (typeof aiMock)[number]) =>
  a.kind === "logs" ? `log:${a.server}/${a.module}` : a.module === "files" ? `files:${a.server}` : `files:${a.server}/${a.module}`;
const aiStates = new Map<string, "busy" | "on">([["log:stats1/access", "on"]]);
function aiViews(server: string): AiSourceView[] {
  return aiMock
    .filter((a) => a.server === server)
    .map((a) => {
      const id = aiId(a);
      const state = aiStates.get(id) ?? "off";
      return {
        id, kind: a.kind, module: a.module, deviceKey: a.module === "files" || a.module === "mount" ? `:${a.module}` : a.module,
        target: a.target, state, message: state === "busy" ? "Logging in…" : null, entry: `${server}:ai:${a.kind}/${a.module}`,
      };
    });
}
function aiAccess(ids: string[]) {
  for (const id of ids) if (!aiStates.has(id)) aiStates.set(id, "busy");
  changed();
  ids.forEach((id, i) =>
    window.setTimeout(() => {
      if (aiStates.get(id) === "busy") aiStates.set(id, "on");
      changed();
    }, 700 * (i + 1)),
  );
}

function serverView(s: MockServer): ServerView {
  const fw = forwardViews(s);
  const sftpUser = s.sftp ? settings.sftpUserOverrides[s.id] ?? "" : "";
  return {
    id: s.id,
    displayName: s.id,
    group: s.group,
    host: s.host,
    proxy: s.proxy,
    forwards: fw,
    fileModules: fileModuleViews(s),
    canForward: s.forwards.length > 0,
    hasTunnel: fw.some((f) => f.portText !== ""),
    inConnect: settings.connectServers.includes(s.id),
    identity: assignedIdentity(s.id)?.id ?? null,
    sshUser: userOf(s) || "localuser",
    sftp: s.sftp
      ? {
          hostName: s.sftp.host ?? s.host,
          port: s.sftp.port ?? (s.sftp.host ? null : s.port),
          path: s.sftp.path,
          ownHost: !!s.sftp.host,
          auth: s.sftp.auth ?? s.auth ?? "key",
          user: sftpUser || s.sftp.user || userOf(s),
          defaultUser: s.sftp.user ?? userOf(s),
          mountText: settings.mountOverrides[s.id] ?? "",
          defaultMount: `${settings.mountBase}/${s.sftp.mount}`,
          mountPath: mountPath(s),
        }
      : null,
    tunnel: tunnels.get(s.id) ?? [...tunnels.entries()].find(([k]) => k.startsWith(`${s.id}+`))?.[1] ?? { state: "disconnected" },
    mount: mounts.get(s.id) ?? { state: "unmounted", waitingForKey: false, reconnecting: false },
    session: sessions.get(s.id) ?? { state: "idle", terminalReady: false, terminalRequested: false },
    browser: {
      ssh: browsers.get(s.id)?.state.state ?? null,
      sftp: browsers.get(`${s.id}-sftp`)?.state.state ?? null,
    },
    upload: uploads.get(s.id) ?? null,
    logs: { tunnel: logs.has(`${s.id}/tunnel`), mount: logs.has(`${s.id}/mount`) },
    knownHostConflicts:
      s.id === "reports-sftp1"
        ? [{ server: s.id, sftp: true, name: "[reports-sftp.example.com]:2221", known: ["SHA256:Zx9fQ0…"] }]
        : [],
    jumpHost: false,
    personal: false,
    // two teams in the mock, so the panel's team filter shows up
    teams: s.group === "research" ? [] : [s.group === "finance" ? "finance" : "sales"],
    moduleTeams: {},
    modulesOff: settings.disabledModules.filter((k) => k.startsWith(`${s.id}/`)).map((k) => k.slice(s.id.length + 1)),
    ai: aiViews(s.id),
    modules: {
      terminal: !moduleOff(s.id, ":terminal"),
      files: !moduleOff(s.id, ":files") || (!!s.sftp && !moduleOff(s.id, ":mount")),
      filesNote: null,
      mount: !!s.sftp && !moduleOff(s.id, ":mount"),
    },
  };
}

/** Connection map of the mock (like `molecp_core::topology::build`): FinanceJump (alias SalesJump) → servers;
 *  PartnerJump sits behind FinanceJump here so the map shows a chain of two jump hosts. */
function topology(): TopologyView {
  const sc = 3;
  const node = (n: Partial<TopologyNode> & Pick<TopologyNode, "key" | "kind" | "label">): TopologyNode => ({
    detail: "", parent: "@this", edge: "ssh", column: sc, group: "", server: null, port: null, ...n,
  });
  const nodes: TopologyNode[] = [
    node({ key: "@this", kind: "this", label: "This computer", parent: null, column: 0 }),
    node({ key: "FinanceJump", kind: "jump", label: "FinanceJump", detail: "jump.example.com:2222", column: 1, group: "Jump hosts", server: "FinanceJump" }),
    node({ key: "PartnerJump", kind: "jump", label: "PartnerJump", detail: "proxy.partner.example.net", parent: "FinanceJump", column: 2, group: "Jump hosts", server: "PartnerJump" }),
  ];
  const direct: TopologyNode[] = [];
  const order = [...new Set(servers.map((s) => s.group))];
  for (const group of order) {
    for (const s of servers.filter((x) => x.group === group)) {
      const via = s.id === "partner-sftp1" ? "PartnerJump" : s.proxy ? "FinanceJump" : "@this";
      nodes.push(node({ key: s.id, kind: "server", label: s.id, detail: `${s.host}:${s.port}`, parent: via, group, server: s.id }));
      s.forwards.forEach((f) => {
        const db = engineOf(f);
        nodes.push(node({
          key: `${s.id}+${f.name}`, kind: db ? "database" : "forward", label: f.name, detail: `→ ${f.target}${db ? ` · ${db}` : ""}`,
          parent: s.id, edge: "forward", column: sc + 1, group, server: s.id, port: f.port,
        }));
      });
      if (s.sftp) {
        let parent = s.id;
        if (s.sftp.host) {
          parent = `${s.id}-sftp`;
          nodes.push(node({
            key: parent, kind: "endpoint", label: parent, detail: `mount endpoint of ${s.id} · ${s.sftp.host}:${s.sftp.port ?? 22}`,
            parent: via, edge: "sftp", group, server: s.id,
          }));
        }
        nodes.push(node({ key: `${s.id}:mount`, kind: "mount", label: "mount", detail: `${s.sftp.path} → ${s.sftp.mount}`, parent, edge: "sftp", column: sc + 1, group, server: s.id }));
      }
    }
  }
  direct.push(node({ key: "team-mcp+common", kind: "mcp", label: "common", detail: "https://mcp.example.com/mcp", edge: "url", column: sc + 1, server: "team-mcp" }));
  direct.push(node({ key: "shared-docs+handbook", kind: "folder", label: "handbook", detail: "~/Documents/shop-handbook", edge: "local", column: sc + 1, server: "shared-docs" }));
  return { nodes: [...nodes, ...direct], serversColumn: sc };
}

function overview(): Overview {
  const remaining = unlockedUntil === null ? null : Math.max(0, (unlockedUntil - Date.now()) / 1000);
  if (remaining === 0 && settings.secretLockEnabled) unlockedUntil = null;
  const views = servers.map(serverView);
  return {
    user: defaultUser(),
    identities: settings.sshIdentities.map((i) => ({ id: i.id, title: i.name || i.user || "Identity", isDefault: i.id === settings.defaultIdentity })),
    loadError: null,
    hasServers: servers.length > 0,
    servers: views,
    localModulesOff: settings.disabledModules.reduce<Record<string, string[]>>((map, k) => {
      const slash = k.indexOf("/");
      const id = k.slice(0, slash);
      if (!servers.some((x) => x.id === id)) (map[id] ??= []).push(k.slice(slash + 1));
      return map;
    }, {}),
    groups: [...new Set(servers.map((s) => s.group))],
    favorites: structuredClone(settings.favoriteGroups),
    favoriteRuns: structuredClone([...favoriteRuns.values()]),
    connectionBlocker: blocker(),
    mountBlocker: blocker() ?? (settings.sshfsPath ? null : "sshfs not found – install FUSE-T + sshfs and set the path in Settings"),
    counts: {
      activeTunnels: views.filter((v) => v.tunnel.state === "connected" || v.tunnel.state === "connecting").length,
      mounted: views.filter((v) => v.mount.state === "mounted").length,
      terminalsReady: views.filter((v) => v.session.terminalReady).length,
      readyMasters: views.filter((v) => v.session.state === "ready").length,
      aiOpen: views.reduce((n, v) => n + v.ai.filter((a) => a.state === "on").length, 0),
    },
    lock: { enabled: settings.secretLockEnabled, minutes: settings.secretLockMinutes, locked: unlockedUntil === null, remainingSeconds: settings.secretLockEnabled && unlockedUntil ? remaining : null,
      withPassword: settings.secretLockPassword && unlockMode === "keychainOrPassword" },
    touch: touch ? { text: touch } : null,
    mcpEnabled: settings.mcpEnabled,
    activityEnabled: settings.mcpEnabled,
    terminalAppName: settings.terminalApp.split("/").pop()?.replace(".app", "") ?? "Terminal",
    securityKey: { present: true },
    networkRun,
    waitingForUnlock: unlockedUntil === null ? [...waitingForUnlock] : [],
    dropGroups: dropGroups(views),
    recent: structuredClone(recent),
    aiAskMode: settings.aiAskMode,
    aiGrants: settings.aiAskMode === "once" ? [] : structuredClone(aiGrants),
    aiBlocked: [...aiBlocked].map(([connection, since]) => ({ connection, since })),
  };
}

/** Like `drop_groups` of the app: only while every tunnel of the group is still down. */
function dropGroups(views: ServerView[]): DropGroup[] {
  const down = views.filter((v) => droppedTogether.includes(v.id)).flatMap((v) => v.forwards);
  if (!down.length || down.some((f) => f.tunnel.state !== "failed")) return [];
  return [{ title: "Connection through SalesJump lost", cause: "Cause unclear: jump host or network.", keys: down.map((f) => f.key) }];
}

// ---------------------------------------------------------------- actions
function find(id: string): MockServer {
  const s = servers.find((x) => x.id === id);
  if (!s) throw new Error(`Unknown server ${id}`);
  return s;
}

function connect(id: string) {
  const s = find(id.split("+")[0] ?? id);
  if (tunnels.get(id)?.state === "connecting" || tunnels.get(id)?.state === "connected") return;
  const jump = s.proxy;
  logs.add(`${id}/tunnel`);
  // one login at a time, like the app
  const another = "Waiting for another login…";
  if ([...tunnels.values()].some((t) => t.state === "connecting" && t.message !== another)) {
    const queued: TunnelStatus = { state: "connecting", message: another };
    tunnels.set(id, queued);
    changed();
    const next = () => {
      if (tunnels.get(id) !== queued) return; // cancelled
      tunnels.delete(id);
      connect(id);
    };
    later(700, next);
    return;
  }
  tunnels.set(id, { state: "connecting", message: "Waiting for the security key…" });
  changed();
  later(500, () => {
    tunnels.set(id, { state: "connecting", message: jump ? `1/2 Jump host ${jump}` : `Logging in to ${id}` });
    touch = jump ? `1/2 Jump host ${jump} – then ${id}` : `Login to ${id}`;
    emit({ kind: "touch", active: true, text: touch });
    changed();
  });
  later(1600, () => {
    if (tunnels.get(id)?.state !== "connecting") return;
    touch = null;
    emit({ kind: "touch", active: false, text: "" });
    tunnels.set(id, { state: "connecting", message: jump ? `2/2 ${id} (via ${jump})` : "Authenticated" });
    changed();
  });
  later(2600, () => {
    if (tunnels.get(id)?.state !== "connecting") return;
    if (id === "webstats-db2") {
      tunnels.set(id, { state: "failed", message: "Permission denied (publickey) – your account may not exist on this server yet." });
    } else {
      tunnels.set(id, { state: "connected" });
      for (const f of s.forwards) if (id === s.id || id === `${s.id}+${f.name}`) noteRecent(`${s.id}+${f.name}`);
      if (unlockedUntil === null) unlockedUntil = Date.now() + settings.secretLockMinutes * 60_000;
    }
    changed();
  });
}
function disconnect(id: string) {
  // one module of a connection that was connected as a whole: the engine has a tunnel per module (ADR 0033)
  const plus = id.lastIndexOf("+");
  const whole = plus > 0 ? tunnels.get(id.slice(0, plus)) : undefined;
  if (whole) {
    const server = id.slice(0, plus);
    tunnels.delete(server);
    for (const f of servers.find((s) => s.id === server)?.forwards ?? []) tunnels.set(`${server}+${f.name}`, whole);
  }
  tunnels.delete(id);
  changed();
}
function mount(id: string) {
  logs.add(`${id}/mount`);
  mounts.set(id, { state: "busy", message: "Mounting…", waitingForKey: false, reconnecting: false });
  changed();
  later(1800, () => {
    if (mounts.get(id)?.state !== "busy") return;
    mounts.set(id, { state: "mounted", waitingForKey: false, reconnecting: false });
    noteRecent(`${id}:mount`);
    changed();
  });
}
function unmount(id: string) {
  mounts.set(id, { state: "busy", message: "Unmounting…", waitingForKey: false, reconnecting: false });
  changed();
  later(600, () => {
    mounts.delete(id);
    changed();
  });
}
function terminal(id: string) {
  const current = sessions.get(id);
  if (current?.state === "ready") {
    sessions.set(id, { ...current, terminalReady: true, terminalRequested: true });
    changed();
    return;
  }
  sessions.set(id, { state: "connecting", message: "Logging in…", terminalReady: false, terminalRequested: true });
  changed();
  later(1500, () => {
    sessions.set(id, { state: "ready", terminalReady: true, terminalRequested: true });
    changed();
  });
}
// ---------------------------------------------------------------- module logins (ADR 0034 addendum 2026-12-15)
const mockLogins = new Map<string, NonNullable<ModuleLoginView["saved"]>>();

// ---------------------------------------------------------------- client certificates (ADR 0070)
const YEAR = 365 * 86_400;
const NOW = Math.floor(Date.UTC(2026, 11, 19) / 1000);
function certInfo(name: string, issuer: string, until: number, extra: Partial<CertInfo> = {}): CertInfo {
  const sha256 = Array.from(name + issuer).map((c) => c.charCodeAt(0).toString(16).padStart(2, "0")).join("").padEnd(64, "0").slice(0, 64);
  return { name, subject: `CN=${name}, O=Shop`, issuer, notBefore: NOW - YEAR, notAfter: until, sha256, clientAuth: true, ca: false, ...extra };
}
const validity = (until: number): CertStoreEntry["validity"] =>
  until < NOW ? { state: "expired" } : until - NOW < 30 * 86_400 ? { state: "expiring", days: Math.floor((until - NOW) / 86_400) } : { state: "valid" };
const storeEntry = (info: CertInfo, place: string, unusable: string | null = null): CertStoreEntry => ({
  info, validity: validity(info.notAfter), thumbprint: info.sha256.slice(0, 40), place, unusable,
});
const MOCK_IDENTITIES: CertStoreEntry[] = [
  storeEntry(certInfo("Max Mustermann", "Shop Internal CA", NOW + 2 * YEAR), "Keychain"),
  storeEntry(certInfo("max.mustermann@example.com", "Shop Partner CA", NOW + 21 * 86_400), "Keychain"),
  storeEntry(certInfo("Max Mustermann (Device)", "Shop Device CA", NOW + YEAR), "Secure Enclave", "This key can't leave the Keychain – MoleCP can't use it yet"),
  storeEntry(certInfo("Max Mustermann", "Shop Internal CA", NOW - 40 * 86_400), "Keychain", "Expired"),
];
const MOCK_CAS: CertStoreEntry[] = [
  storeEntry(certInfo("Shop Internal CA", "Shop Internal CA", NOW + 8 * YEAR, { ca: true }), "Keychain"),
  storeEntry(certInfo("Shop Test Root CA", "Shop Test Root CA", NOW + 15 * YEAR, { ca: true }), "Keychain"),
];
const mockCerts = new Map<string, CertState>();
function certStateOf(key: string): CertState {
  let st = mockCerts.get(key);
  if (!st) {
    st = { store: "keychain", files: true, certificate: null, ca: null };
    mockCerts.set(key, st);
  }
  return st;
}
function certChoose(key: string, part: string, source: string, id: string | null): CertState {
  const st = certStateOf(key);
  const fileView = (file: string, info: CertInfo | null, more: Partial<NonNullable<CertState["certificate"]>> = {}) => ({
    source: "file" as const, file, path: `~/certs/${file}`, keyPath: null, kind: "pkcs12" as const, info,
    validity: info ? validity(info.notAfter) : null, needsKey: false, needsPass: true, keepCopy: null, problem: null, ...more,
  });
  if (part === "certificate") {
    if (source === "none") st.certificate = null;
    else if (source === "file") st.certificate = fileView("max-mustermann.p12", certInfo("Max Mustermann", "Shop Internal CA", NOW + 2 * YEAR));
    else {
      const e = MOCK_IDENTITIES.find((x) => x.info.sha256 === id || x.thumbprint === id);
      st.certificate = e ? { source: source === "certStore" ? "certStore" : "keychain", file: null, path: null, keyPath: null, kind: null, info: e.info, validity: e.validity, needsKey: false, needsPass: false, keepCopy: false, problem: null } : null;
    }
  } else if (part === "key" && st.certificate) {
    st.certificate = { ...st.certificate, keyPath: source === "none" ? null : "~/certs/client.key", needsKey: source === "none" };
  } else if (part === "ca") {
    if (source === "none") st.ca = null;
    else if (source === "file") st.ca = { ...fileView("shop-ca.pem", MOCK_CAS[0]!.info), kind: "pem", needsPass: false };
    else {
      const e = MOCK_CAS.find((x) => x.info.sha256 === id);
      st.ca = e ? { source: "keychain", file: null, path: null, keyPath: null, kind: null, info: e.info, validity: e.validity, needsKey: false, needsPass: false, keepCopy: null, problem: null } : null;
    }
  }
  return st;
}
/** The drafts as last saved in the mock (null = the built-in ones). */
let savedDrafts: ConnectionDraft[] | null = null;
function moduleLoginView(a: Args): ModuleLoginView {
  const connection = str(a, "connection");
  const name = str(a, "module");
  const kind = str(a, "kind");
  const draft = (savedDrafts ?? drafts()).find((d) => d.originalName === connection);
  const m = draft?.modules.find((x) => x.type === kind && x.name === name);
  if (!draft || !m) throw new Error(`Save the connection first – ${connection} has no saved module “${name}”`);
  const key = `${draft.uid}/${name}`;
  const saved = mockLogins.get(key) ?? { secret: false, id: false, certPass: false, tokens: false };
  const auth = m.api.auth || "none";
  const browser = ["oauth", "oauth-code", "oidc", "oauth-device"].includes(auth);
  const needsId = auth === "aws-sigv4" || (["basic", "digest", "ntlm"].includes(auth) && !m.api.user);
  const ready = auth === "none" || auth === "negotiate" ? true : browser ? saved.tokens : saved.secret && (!needsId || saved.id);
  return {
    key, auth, browser, mtls: m.api.mtls, user: m.api.user, saved, ready,
    tunnelServer: m.tunnel ? connection : "", tunnelState: m.tunnel ? "connected" : "",
  };
}

// ---------------------------------------------------------------- connections editor (ADR 0033)
let draftSeq = 0;
const newId = () => `d${++draftSeq}`;
function mod(type: ModuleDraft["type"], extra: Partial<ModuleDraft> = {}): ModuleDraft {
  return {
    id: newId(), type, scope: "inherit", ownTeams: false, teams: [], unassigned: false, name: "", path: "", mount: "", engine: "mysql", localPort: "", target: "",
    dataTab: true, dataRules: "", reviewNewColumns: false, tls: "prefer", sqliteProcess: "auto", cacheHours: "", clickhouseHttp: false, ai: "auto", open: "", url: "", tunnel: false, endpoint: false, endpointHost: "",
    endpointPort: "", endpointVia: "", endpointUser: "", endpointKey: "", endpointAuth: "inherit", endpointHostKey: "", protocol: "sftp",
    hiddenFiles: false, summaries: "general", maxAge: "", maxFileSize: "",
    api: { spec: "", auth: "none", keyIn: "", keyName: "", user: "", tokenUrl: "", authorizationUrl: "", deviceUrl: "", discoveryUrl: "", clientId: "", callbackPort: "", scopes: "", region: "", service: "", mtls: false, exclude: "", include: "", excludeFields: "" },
    logs: { format: "json", rotated: true, pattern: "", columns: "", delimiter: "", database: "", table: "", timeField: "", maskIps: false, maxTransfer: "", maxTime: "", maxRows: "" },
    ...(type === "files" || type === "mount" ? { ai: "off" as const } : {}), ...extra,
  };
}
function emptyDraft(): ConnectionDraft {
  return {
    id: newId(), uid: "", originalName: null, aliasList: [], group: "", teams: [], scope: "team", host: "", port: "2222",
    via: "", cloud: "none", cloudRegion: "", cloudProfile: "", user: "", key: "", auth: "key", hostKey: "", jumpHost: false, forwardAgent: "unset", controlMaster: "",
    controlPath: "", controlPersist: "", modules: [],
    ssh: { addressFamily: "", compression: "unset", connectTimeout: "", keepalive: "", hostKeyAlgorithms: "", pubkeyAlgorithms: "", kexAlgorithms: "", ciphers: "" },
  };
}
function drafts(): ConnectionDraft[] {
  const jumps = jumpHosts.map((j, i) => ({
    ...emptyDraft(), uid: `J${i}`, originalName: j.names[0] ?? null, group: "Jump hosts", aliasList: [...j.names], host: j.host,
    port: String(j.port), jumpHost: true, forwardAgent: "yes" as const, controlMaster: "auto", controlPath: "/tmp/jp1-socket-%h:%p",
    controlPersist: "1h", teams: ["finance", "sales"], modules: [mod("terminal"), mod("files")],
  }));
  const rest: ConnectionDraft[] = [];
  servers.forEach((s, i) => {
    const modules = [mod("terminal")];
    for (const f of s.forwards) {
      modules.push(mod("database", { name: f.name, engine: f.name.includes("postgres") ? "postgresql" : "mysql", localPort: String(f.port), target: f.target, ai: s.aiNamed ? "named" : "auto" }));
    }
    // AI file access only where turned on (ADR 0037): the demo shares reports-sftp1's files
    modules.push(mod("files", { path: s.sftp && !s.sftp.host ? s.sftp.path : "", ...(s.id === "reports-sftp1" ? { ai: "auto" as const } : {}) }));
    for (const f of s.fileModules ?? []) modules.push(mod("files", { name: f.name, path: f.path, ai: f.ai ?? "off" }));
    if (s.sftp) {
      modules.push(mod("mount", {
        path: s.sftp.path, mount: s.sftp.mount, endpoint: !!s.sftp.host, endpointHost: s.sftp.host ?? "",
        endpointPort: s.sftp.port ? String(s.sftp.port) : "", endpointUser: s.sftp.user ?? "", endpointAuth: s.sftp.auth ?? "inherit",
      }));
    }
    if (s.id === "stats1") modules.push(mod("forward", { name: "grafana", localPort: "48300", target: "127.0.0.1:3000", open: "http://127.0.0.1:48300/", scope: "personal" }));
    // the tunnelled MCP server of the Data tab mock (MCP_KEY "C-SHOP/common")
    if (s.id === "shop-db1") modules.push(mod("mcp", { name: "common", url: "http://mcp.example.test:8080/mcp", localPort: "48980", tunnel: true, api: { ...mod("api").api, auth: "oauth" } }));
    rest.push({
      ...emptyDraft(), uid: s.id === "shop-db1" ? "C-SHOP" : `S${i}`, originalName: s.id, group: s.group, aliasList: [s.id], host: s.host, port: String(s.port),
      via: s.proxy ?? "", auth: s.auth ?? "key", hostKey: (s.hostKeys ?? []).join(", "), teams: [s.group], modules,
    });
  });
  rest.push({
    ...emptyDraft(), uid: "M1", originalName: "team-mcp", group: "sales", aliasList: ["team-mcp"], host: "", port: "", teams: ["sales"],
    modules: [mod("mcp", { name: "common", url: "https://mcp.example.com/mcp", api: { ...mod("api").api, auth: "oauth" } })],
  });
  // API module (ADR 0060): a public REST API with an API key, team exclusions
  rest.push({
    ...emptyDraft(), uid: "API1", originalName: "billing-api", group: "finance", aliasList: ["billing-api"], host: "", port: "", teams: ["finance"],
    modules: [mod("api", {
      name: "billing", url: "https://api.example.com/v2",
      api: { spec: "https://api.example.com/v2/openapi.yaml", auth: "api-key", keyIn: "header", keyName: "X-Api-Key", user: "", tokenUrl: "", authorizationUrl: "", deviceUrl: "", discoveryUrl: "", clientId: "", callbackPort: "", scopes: "", region: "", service: "", mtls: false, exclude: "DELETE /**\ntag:admin", include: "", excludeFields: "" },
    })],
  });
  // Log modules (ADR 0062): an nginx access log (Combined Log Format) and its error log
  rest.push({
    ...emptyDraft(), uid: "L1", originalName: "web1", group: "shop", aliasList: ["web1"], host: "web1.example.com", teams: ["sales"],
    modules: [
      mod("terminal"),
      mod("logs", {
        name: "access", path: "/var/log/nginx/access.log", ai: "auto",
        logs: { format: "pattern", rotated: true, pattern: '{remote_addr} - {remote_user} [{time_local:%d/%b/%Y:%H:%M:%S %z}] "{request}" {status} {body_bytes_sent} {http_referer:quoted} {http_user_agent:quoted}', columns: "", delimiter: "", database: "", table: "", timeField: "", maskIps: true, maxTransfer: "", maxTime: "", maxRows: "" },
      }),
      mod("logs", {
        name: "errors", path: "/var/log/nginx/error.log", ai: "named",
        logs: { format: "pattern", rotated: true, pattern: "{time:%Y/%m/%d %H:%M:%S} [{level}] {pid}#{tid}: {message}", columns: "", delimiter: "", database: "", table: "", timeField: "", maskIps: false, maxTransfer: "", maxTime: "", maxRows: "" },
      }),
    ],
  });
  // one server, two teams: billing is finance's, grafana is sales', reporting has no team yet, crm-admin is personal (ADR 0063, 0078)
  rest.push({
    ...emptyDraft(), uid: "T1", originalName: "shop-app1", group: "shop", aliasList: ["shop-app1"], host: "app1.shop.example.com", teams: ["finance", "sales"],
    modules: [
      mod("terminal"),
      mod("files"),
      mod("database", { name: "billing", engine: "postgresql", localPort: "48320", target: "127.0.0.1:5432", ownTeams: true, teams: ["finance"] }),
      mod("forward", { name: "grafana", localPort: "48300", target: "127.0.0.1:3000", open: "http://127.0.0.1:48300/", ownTeams: true, teams: ["sales"] }),
      mod("database", { name: "reporting", localPort: "33140", target: "127.0.0.1:3306", unassigned: true }),
      mod("forward", { name: "crm-admin", localPort: "48310", target: "127.0.0.1:8080", scope: "personal" }),
    ],
  });
  // AWS Session Manager + RDS PostgreSQL with a checked certificate (ADR 0047)
  rest.push({
    ...emptyDraft(), uid: "A1", originalName: "billing-aws", group: "finance", aliasList: ["billing-aws"], host: "i-0123456789abcdef0", port: "22",
    cloud: "awsSsm", cloudRegion: "eu-central-1", cloudProfile: "shop-finance", user: "ec2-user", teams: ["finance"],
    modules: [mod("terminal"), mod("database", { name: "billing", engine: "postgresql", localPort: "48543", target: "billing.c1a2b3.eu-central-1.rds.amazonaws.com:5432", tls: "verify" })],
  });
  rest.push({
    ...emptyDraft(), uid: "F1", originalName: "team-drive", group: "Local folders", aliasList: ["team-drive"], host: "", port: "", teams: ["sales"],
    modules: [mod("folder", { name: "shared", path: "~/Library/CloudStorage/Dropbox/Team", ai: "auto", summaries: "never" })],
  });
  return [...jumps, ...rest];
}
/** Like the backend: the saved drafts come back with new ids and their saved names. */
function storeDrafts(list: ConnectionDraft[]): DraftsPayload {
  savedDrafts = (JSON.parse(JSON.stringify(list)) as ConnectionDraft[]).map((d) => ({
    ...d, id: `${d.id}-s`, uid: d.uid || `N-${d.id}`, originalName: d.aliasList[0] ?? null, modules: d.modules.map((m) => ({ ...m, id: `${m.id}-s` })),
  }));
  return { ...draftsPayload(), drafts: JSON.parse(JSON.stringify(savedDrafts)) as ConnectionDraft[], savedNames: savedDrafts.map((d) => d.aliasList[0] ?? "") };
}
function draftsPayload(): DraftsPayload {
  const list = drafts();
  return {
    drafts: list,
    savedNames: list.map((d) => d.aliasList[0] ?? ""),
    storePath: "~/Library/Application Support/MoleCP/connections.yaml",
    teams: ["sales", "finance"],
  };
}
const aliasesOf = (d: ConnectionDraft) => d.aliasList.filter((a) => a.trim() !== "");
function validate(list: ConnectionDraft[]): Record<string, string[]> {
  const result: Record<string, string[]> = {};
  const jumpAliases = new Set(list.filter((d) => d.jumpHost).flatMap(aliasesOf));
  for (const d of list) {
    const p: string[] = [];
    if (aliasesOf(d).length === 0) p.push("Name is required");
    if (!d.host.trim() && d.modules.some((m) => m.type !== "mcp" && m.type !== "api" && m.type !== "folder" && !(m.type === "database" && m.engine === "sqlite"))) p.push("Host is required");
    if (d.host.trim() && d.modules.some((m) => m.type === "folder")) p.push("A local folder belongs to a connection without SSH (no host)");
    const bad = aliasesOf(d).find((a) => !/^[A-Za-z0-9._][A-Za-z0-9._-]*$/.test(a));
    if (bad) p.push(`Name “${bad}” may only contain letters, digits, “.”, “_” and “-” (not at the start)`);
    const others = new Set(list.filter((o) => o.id !== d.id).flatMap(aliasesOf));
    const dup = aliasesOf(d).find((a) => others.has(a));
    if (dup) p.push(`Name “${dup}” is used twice`);
    const ports: [string, string][] = [["Port", d.port]];
    d.modules.forEach((m, i) => ports.push([`Module ${i + 1}: local port`, m.localPort]));
    for (const [label, v] of ports) {
      const t = v.trim();
      if (t && !(/^\d+$/.test(t) && +t >= 1 && +t <= 65535)) p.push(`${label} must be 1–65535`);
    }
    d.modules.forEach((m) => {
      if ((m.type === "database" || m.type === "forward") && !m.target.trim()) p.push(`${m.type} “${m.name}” needs a target`);
      if (m.type === "forward" && m.open && !/^https?:\/\/[^\s@/]+/i.test(m.open)) p.push(`${aliasesOf(d)[0]}: forward “${m.name}” may only open http:// or https:// addresses`);
      if (m.type === "mcp" && !/^https?:\/\/[^\s@/]+/i.test(m.url)) p.push(`${aliasesOf(d)[0]}: MCP “${m.name}” needs an http:// or https:// URL`);
    });
    if (d.via.trim() && !jumpAliases.has(d.via.trim())) p.push(`Jump host “${d.via.trim()}” does not exist`);
    if (d.user.trim().includes(" ")) p.push("User must not contain spaces");
    d.modules.forEach((m) => {
      if (!m.ownTeams || m.unassigned || m.scope === "personal" || d.scope === "personal") return;
      const which = m.name ? `${m.type} “${m.name}”` : m.type;
      if (!m.teams.length) p.push(`${aliasesOf(d)[0]}: ${which}: choose at least one team, or “All teams” of the connection`);
      const stray = m.teams.find((t) => !d.teams.includes(t));
      if (stray) p.push(`${aliasesOf(d)[0]}: ${which} is for team “${stray}”, which the connection does not have – choose its teams or make it personal`);
    });
    if (p.length) result[d.id] = p;
  }
  return result;
}
const remoteServers: RemoteServerView[] = [
  {
    key: "M1/common", title: "team-mcp · common", connection: "team-mcp", url: "https://mcp.example.com/mcp", oauth: true,
    loggedIn: false, tunnelServer: "", tunnelState: "", writeAccess: false, fetched: "2026-11-24 09:12:00", pending: 2, counted: true, warning: null,
    tools: [
      { name: "list_tables", description: "Lists the tables of the warehouse", readOnlyHint: true, state: "confirmed", access: "read" },
      { name: "query", description: "Runs a read-only SQL query", readOnlyHint: true, state: "changed", access: "read" },
      { name: "refresh_cache", description: "Rebuilds the reporting cache", readOnlyHint: null, state: "new", access: "write" },
    ],
  },
];
/** The Data tab's mock MCP server (mock-data.ts, ADR 0036) as AI Assistants → Sources shows it – one review for both. */
function dataMcpView(): RemoteServerView {
  const tools = mcpMock.tools.map((t) => ({ name: t.name, description: t.description, readOnlyHint: true, state: t.state, access: t.access }));
  return {
    key: MCP_KEY, title: "shop-db1 · common", connection: "shop-db1", url: "http://mcp.example.test:8080/mcp", oauth: true,
    loggedIn: mcpMock.loggedIn, tunnelServer: "shop-db1", tunnelState: "connected", writeAccess: false, fetched: mcpMock.fetched,
    tools, pending: tools.filter((t) => t.state !== "confirmed").length, counted: true, warning: null,
  };
}
const apiOp = (id: string, method: string, path: string, summary: string, tags: string[], state: Partial<ApiOperationView> = {}): ApiOperationView => ({
  id, method, path, summary, tags, deprecated: false, choice: method === "GET" ? "read" : "write", pending: false, locked: false, excluded: null,
  offered: method === "GET" ? "read" : null, ...state,
});
const apiModules: ApiModuleView[] = [
  {
    key: "API1/billing", id: "billing-api/billing", title: "billing-api · billing", connection: "billing-api", baseUrl: "https://api.example.com/v2",
    specSource: "https://api.example.com/v2/openapi.yaml", specIsFile: false, auth: "api-key", mtls: false, ai: "auto", tunnelServer: "", tunnelState: "",
    writeAccess: false, loadedFrom: "https://api.example.com/v2/openapi.yaml", loaded: "2026-12-09 09:12:44", bytes: 48_211,
    sha256: "4b1e9d0c7a2f5e8b3c6d9a0f1e2d3c4b5a69788796a5b4c3d2e1f0a9b8c7d6e5", specTitle: "Shop Billing API", specVersion: "2.4.1", specFormat: "OpenAPI 3.1",
    operations: [
      apiOp("listInvoices", "GET", "/invoices", "List invoices", ["invoices"]),
      apiOp("getInvoice", "GET", "/invoices/{id}", "One invoice", ["invoices"]),
      apiOp("createRefund", "POST", "/invoices/{id}/refunds", "Refund an invoice", ["invoices"], { offered: null }),
      apiOp("listCustomers", "GET", "/customers", "List customers", ["customers"], { pending: true, excluded: "not reviewed yet", offered: null }),
      apiOp("deleteCustomer", "DELETE", "/customers/{id}", "Delete a customer", ["customers"], { choice: "excluded", locked: true, excluded: "team rule DELETE /**", offered: null }),
      apiOp("rotateKeys", "POST", "/admin/keys", "Rotate signing keys", ["admin"], { choice: "excluded", locked: true, excluded: "team rule tag:admin", offered: null }),
      apiOp("exportCustomers", "GET", "/customers/export", "Export all customers as CSV", ["customers"], { choice: "excluded", excluded: "your review", offered: null }),
    ],
    pending: 1, counted: true, unusedRules: [], secretSaved: true, idSaved: false, certPassSaved: false, loggedIn: false, warning: null,
  },
];
function apiUpdate(key: string, change: (m: ApiModuleView) => void): ApiModuleView {
  const m = apiModules.find((x) => x.key === key);
  if (!m) throw new Error(`Unknown API module ${key}`);
  change(m);
  return { ...m, operations: m.operations.map((o) => ({ ...o })) };
}
function remoteUpdate(key: string, change: (s: RemoteServerView) => void): RemoteServerView {
  if (key === MCP_KEY) {
    const view = dataMcpView();
    change(view);
    mcpMock.loggedIn = view.loggedIn;
    reviewMcpMock(view.tools.filter((t) => t.state === "confirmed").map((t) => ({ tool: t.name, access: t.access })));
    return dataMcpView();
  }
  if (key === HELPDESK_KEY) {
    const tools = helpdeskMock.tools.map((t) => ({ name: t.name, description: t.description, readOnlyHint: null, state: t.state, access: t.access }));
    const view: RemoteServerView = {
      key, title: "helpdesk · tickets", connection: "helpdesk", url: "https://helpdesk.example.com/mcp", oauth: false, loggedIn: true, tunnelServer: "", tunnelState: "",
      writeAccess: false, fetched: helpdeskMock.fetched, tools, pending: 0, counted: true, warning: null,
    };
    change(view);
    reviewMcpMock(view.tools.filter((t) => t.state === "confirmed").map((t) => ({ tool: t.name, access: t.access })), helpdeskMock);
    return view;
  }
  const s = remoteServers.find((x) => x.key === key);
  if (!s) throw new Error(`Unknown MCP server ${key}`);
  change(s);
  return s;
}
const MOCK_BIN = "/Applications/MoleCP.app/Contents/MacOS/molecp-cli";
function mockClients(): import("./api").McpClientRow[] {
  const row = (id: string, name: string, setup: "command" | "link" | "file", installed: boolean, status: "registered" | "outdated" | "missing", config: string, command: string | null = null) => ({
    id, name, setup, installed, status, command, config, message: null, pending: false,
    entry: `{\n  "mcpServers": {\n    "MoleCP": {\n      "command": "${MOCK_BIN}",\n      "args": ["--mcp"]\n    }\n  }\n}`,
    hint: id === "opencode" ? "OpenCode works with the model provider you choose there: whatever MoleCP answers (query results, file contents) is sent to that provider – choose one you are fine sharing this data with." : null,
    reportsTasks: id !== "claudeDesktop",
    taskNote: id === "codex" ? "Codex asks once whether you trust the new hook (also under /hooks) – until you do, access ends after 30 minutes." : null,
  });
  return [
    row("claudeCode", "Claude Code", "command", true, "registered", "~/.claude.json", `claude mcp add --scope user MoleCP -- '${MOCK_BIN}' --mcp; '${MOCK_BIN}' --agent-hook claude-code add`),
    row("claudeDesktop", "Claude Desktop", "file", true, "missing", "~/Library/Application Support/Claude/claude_desktop_config.json"),
    row("codex", "Codex", "command", true, "missing", "~/.codex/config.toml", `codex mcp add MoleCP -- '${MOCK_BIN}' --mcp; '${MOCK_BIN}' --agent-hook codex add`),
    row("vscode", "VS Code (GitHub Copilot)", "file", true, "missing", "~/Library/Application Support/Code/User/mcp.json"),
    row("copilotCli", "GitHub Copilot CLI", "file", false, "missing", "~/.copilot/mcp-config.json"),
    row("cursor", "Grok Build (Cursor)", "link", false, "missing", "~/.cursor/mcp.json"),
    row("antigravity", "Antigravity", "file", false, "missing", "~/.gemini/config/mcp_config.json"),
    row("geminiCli", "Gemini CLI", "file", false, "missing", "~/.gemini/settings.json"),
    row("windsurf", "Windsurf", "file", false, "missing", "~/.codeium/windsurf/mcp_config.json"),
    row("opencode", "OpenCode", "file", true, "missing", "~/.config/opencode/opencode.json"),
  ];
}

const importBlocks = [
  "- id: 7B1E-NEW\n  name: newsletter1\n  group: marketing\n  teams:\n    - marketing\n  host: newsletter1.example.com\n  via: SalesJump\n  modules:\n    - type: terminal\n    - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33301\n      target: /var/run/mysqld/mysqld.sock\n    - type: forward\n      name: admin\n      local-port: 48301\n      target: 127.0.0.1:8080\n      open: http://127.0.0.1:48301/\n",
  "- id: S4\n  name: stats1\n  group: sales\n  host: stats1.example.com\n  via: SalesJump\n  modules:\n    - type: forward\n      name: jupyter\n      scope: personal\n      local-port: 48888\n      target: 127.0.0.1:8888\n",
  "- id: X9\n  name: colleague-box\n  group: sales\n  host: box.example.com\n  modules:\n    - type: forward\n      name: notebook\n      scope: personal\n      local-port: 48777\n      target: 127.0.0.1:8888\n",
];
const testResults = new Map<string, LoginTestResult>();

// ---------------------------------------------------------------- file browser
const tree: Record<string, RemoteFile[]> = {};
const now = Math.floor(Date.now() / 1000);
function dir(path: string, files: [string, RemoteFile["kind"], number | null][]) {
  tree[path] = files.map(([name, kind, size], i) => ({
    name, kind, size: kind === "directory" ? null : size, modified: now - i * 86_400 * 3 - 3600 * i,
    permissions: kind === "directory" ? "drwxr-xr-x" : kind === "symlink" ? "lrwxrwxrwx" : "-rw-r--r--",
  }));
}
dir("/home/firstname.lastname", [
  [".bashrc", "file", 3771], [".ssh", "directory", null], ["exports", "directory", null], ["reports", "directory", null],
  ["notebooks", "directory", null], ["current", "symlink", 24], ["query-2026-11-20.sql", "file", 12_480],
  ["dump_stats_2026-11.sql.gz", "file", 1_843_220_311], ["README.md", "file", 2_031],
]);
dir("/home/firstname.lastname/exports", Array.from({ length: 400 }, (_, i) => [
  `export_${String(i + 1).padStart(4, "0")}.csv`, "file", 40_000 + i * 977] as [string, RemoteFile["kind"], number]));
dir("/home/firstname.lastname/reports", [["2026", "directory", null], ["monthly.xlsx", "file", 88_120]]);
dir("/home/firstname.lastname/notebooks", []);
dir("/home/firstname.lastname/.ssh", [["authorized_keys", "file", 742]]);
dir("/mnt/reports", [["incoming", "directory", null], ["archive", "directory", null], ["reports_2026-11-20.csv", "file", 4_102_333]]);
dir("/home", [["firstname.lastname", "directory", null]]);
dir("/", [["home", "directory", null], ["mnt", "directory", null], ["var", "directory", null]]);

class MockBrowser {
  state: BrowserState;
  history: string[] = [];
  constructor(r: BrowserRef) {
    const s = find(r.server);
    const sftp = r.sftp && s.sftp ? s.sftp : null;
    this.state = {
      state: "idle", message: null, serverId: s.id, user: sftp?.user ?? userOf(s), hostName: sftp?.host ?? s.host,
      startPath: sftp ? sftp.path : "", alreadyLoggedIn: sessions.get(s.id)?.state === "ready", path: "", entries: [],
      skippedNames: 0, loading: false, canGoBack: false, transfer: null, notice: null, copyTargets: [],
    };
  }
  list(path: string, record = true) {
    if (record && this.state.path) this.history.push(this.state.path);
    this.state.path = path;
    this.state.entries = tree[path] ?? [];
    this.state.canGoBack = this.history.length > 0;
  }
}
function browser(r: BrowserRef): MockBrowser {
  let b = browsers.get(alias(r));
  if (!b) {
    b = new MockBrowser(r);
    browsers.set(alias(r), b);
  }
  return b;
}
function bchanged(r: BrowserRef) {
  emit({ kind: "status", server: r.server });
}
function resolve(base: string, p: string): string {
  if (p === "~" || p === "") return "/home/firstname.lastname";
  const abs = p.startsWith("/") ? p : `${base}/${p}`;
  const parts: string[] = [];
  for (const part of abs.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") parts.pop();
    else parts.push(part);
  }
  return "/" + parts.join("/");
}
function transfer(r: BrowserRef, title: string, total: number, done: () => void) {
  const b = browser(r);
  let n = 0;
  b.state.transfer = { title, detail: "", fraction: 0 };
  const timer = window.setInterval(() => {
    n += 1;
    if (!b.state.transfer) {
      window.clearInterval(timer);
      b.state.notice = { text: "Cancelled", failed: true, revealable: false };
      bchanged(r);
      return;
    }
    b.state.transfer = { title, detail: `${Math.min(n, total)} of ${total} · ${(n * 3.2).toFixed(1)} MB`, fraction: Math.min(1, n / total) };
    if (n >= total) {
      window.clearInterval(timer);
      b.state.transfer = null;
      done();
    }
    bchanged(r);
  }, 250);
}

// ---------------------------------------------------------------- AI access (ADR 0076)
let aiGrants: AiGrantView[] = [
  { connection: "stats1", client: "Claude Code", titles: ["stats1"], closes: false, until: null },
  { connection: "shop-db1", client: "Claude Code", titles: ["shop-db1"], closes: true, until: null },
];
const aiBlocked = new Map<string, number>([["bi-dwh1", Math.floor(Date.now() / 1000) - 600]]);

/** Dialog 31: a third request joins 2.5 s after it opened. */
let joining = false;
function joinRequest() {
  const d = dialogs.get(31);
  if (d?.kind !== "accessRequests") return;
  d.items.push({ id: 3, kind: "mcp", title: "team-mcp · common", detail: "Remote MCP server, reached without a tunnel", open: false, warning: null, note: null, fresh: true });
  emit({ kind: "dialogChanged", id: 31 });
}

// ---------------------------------------------------------------- dialogs
const dialogs = new Map<number, Dialog>([
  [1, { id: 1, kind: "secret", secretKind: "pin", title: "Security key PIN", headline: "1/2 Jump host SalesJump",
    message: "Enter PIN for ED25519-SK key /Users/demo/.ssh/id_ed25519_sk:", canRemember: true, prefilled: false }],
  [2, { id: 2, kind: "hostKey", host: "[contracts-sftp.example.com]:2223",
    message: "The authenticity of host '[contracts-sftp.example.com]:2223 ([192.0.2.17]:2223)' can't be established.\nED25519 key fingerprint is SHA256:p1Rk2f7bJm0Qc3Xz9vYwT5nL8sA4dE6gH1jK2lM3nO4.\nThis key is not known by any other names.\nAre you sure you want to continue connecting?",
    fingerprint: "SHA256:p1Rk2f7bJm0Qc3Xz9vYwT5nL8sA4dE6gH1jK2lM3nO4" }],
  [3, { id: 3, kind: "touch", headline: "1/2 Jump host SalesJump – then stats1",
    text: "Confirm user presence for key ED25519-SK SHA256:qWv1Lm3Xp8Rt2Yz6Bc9Df4Gh7Jk0Mn5Pq8St1Vw4Xy7" }],
  [4, { id: 4, kind: "accessRequests", requester: "Claude Code", mode: "once", timed: false, items: [
    { id: 1, kind: "database", title: "stats1", detail: "sales · MySQL, read-only queries", open: false, warning: null, note: null, fresh: false }] }],
  [5, { id: 5, kind: "secret", secretKind: "password", title: "Password", headline: "partner-sftp1 (SFTP)",
    message: "(partner_upload@partner-sftp.example.com) Password:", canRemember: true, prefilled: true }],
  [6, { id: 6, kind: "code", title: "One-time code", headline: "ml-train1", message: "Verification code:\n\nOne-time codes are never saved." }],
  [7, { id: 7, kind: "hostKeyMismatch", host: "[reports-sftp.example.com]:2221",
    fingerprint: "SHA256:Zx9fQ0aaBbCcDdEeFfGgHhIiJjKkLlMmNnOoPpQqRr", expected: ["SHA256:4bT0q7mS7cE1nXyQhHq3f1r3cWb2nV9z8eTq0ZcYb1A"] }],
  [8, { id: 8, kind: "overwrite", name: "monthly.xlsx", location: "in /home/firstname.lastname/reports" }],
  [9, { id: 9, kind: "secret", secretKind: "passphrase", title: "Key passphrase", headline: null,
    message: "Enter passphrase for key '/Users/demo/.ssh/id_ed25519':", canRemember: true, prefilled: false }],
  [10, { id: 10, kind: "confirm", icon: "app", message: "Unlock the saved SSH passwords, key passphrase and PIN?" }],
  [11, { id: 11, kind: "mcpLogin", requester: "claude-code", server: "team-mcp · common" }],
  [12, { id: 12, kind: "accessRequests", requester: "Claude Code", mode: "close", timed: false, items: [
    { id: 1, kind: "database", title: "shop-db1", detail: "sales · MySQL, read-only queries", open: false, warning: null, note: null, fresh: false },
    { id: 2, kind: "database", title: "stats1", detail: "sales · PostgreSQL, read-only queries", open: true, warning: null, note: null, fresh: false },
    { id: 3, kind: "logs", title: "web1 · access", detail: "Server log, evaluated on the server", open: false, warning: null, note: "IP addresses are masked in the answers for this log.", fresh: false },
    { id: 4, kind: "database", title: "finance-db1", detail: "finance · MySQL, read-only queries", open: false, warning: "Not selected in Connect – you may not have access.", note: null, fresh: false }] }],
  [16, { id: 16, kind: "accessRequests", requester: "Claude Desktop", mode: "close", timed: true, items: [
    { id: 1, kind: "logs", title: "web1 · access", detail: "Server log, evaluated on the server", open: true, warning: null, note: "IP addresses are masked in the answers for this log.", fresh: false }] }],
  [31, { id: 31, kind: "accessRequests", requester: "Claude Code", mode: "task", timed: false, items: [
    { id: 1, kind: "database", title: "shop-db1", detail: "sales · MySQL, read-only queries", open: false, warning: null, note: null, fresh: false },
    { id: 2, kind: "files", title: "reports-sftp1 · files", detail: "Files over SFTP", open: false, warning: null, note: null, fresh: false }] }],
  [13, { id: 13, kind: "fileSummaries", requester: "Claude Code", source: "Local · Team Dropbox", first: true }],
  [14, { id: 14, kind: "unlockPassword", context: "Tunnel stats1 (2/2 via SalesJump)", wrong: false, keychain: true, confirmOnly: false }],
  [15, { id: 15, kind: "unlockPassword", context: "MCP query on bi-dwh1", wrong: true, keychain: false, confirmOnly: false }],
  [17, {
    id: 17, kind: "configChange", requester: "Claude Code", area: "connections", areaTitle: "Connections", noun: "connection",
    item: "shop-web2", change: "add", differences: 7,
    reason: "Adds the new web server from the deployment ticket so you can open its admin UI through the jump host.",
    risks: [
      "New host web2.shop.example.com:2222 – no host key pinned, the first login trusts the key the server shows",
      "Team connection (shop) – it goes into your next team export for shop",
    ],
    notes: [],
    fields: [
      { field: "name", before: null, after: "shop-web2", state: "added", words: [] },
      { field: "group", before: null, after: "shop", state: "added", words: [] },
      { field: "teams", before: null, after: "shop", state: "added", words: [] },
      { field: "host", before: null, after: "web2.shop.example.com", state: "added", words: [] },
      { field: "port", before: null, after: "2222", state: "added", words: [] },
      { field: "via", before: null, after: "ShopJump", state: "added", words: [] },
    ],
    itemsTitle: "Modules",
    items: [
      { kind: "terminal", label: "terminal", state: "added", detail: "", fields: [] },
      { kind: "forward", label: "admin", state: "added", detail: "localhost:48320 → 127.0.0.1:8080 · opens http://127.0.0.1:48320/", fields: [] },
    ],
    lines: [
      { state: "added", text: "- name: shop-web2" }, { state: "added", text: "  group: shop" }, { state: "added", text: "  teams:" },
      { state: "added", text: "    - shop" }, { state: "added", text: "  host: web2.shop.example.com" }, { state: "added", text: "  port: 2222" },
      { state: "added", text: "  via: ShopJump" }, { state: "added", text: "  modules:" }, { state: "added", text: "    - type: terminal" },
      { state: "added", text: "    - type: forward" }, { state: "added", text: "      name: admin" }, { state: "added", text: "      local-port: 48320" },
      { state: "added", text: "      target: 127.0.0.1:8080" }, { state: "added", text: "      open: http://127.0.0.1:48320/" },
    ],
    option: { label: "Use in Connect and the menu bar", value: true }, editor: true, waiting: 0, conflict: null,
  }],
  [18, {
    id: 18, kind: "configChange", requester: "Claude Code", area: "connections", areaTitle: "Connections", noun: "connection",
    item: "stats1", change: "extend", differences: 1, reason: "You asked for Grafana on stats1 – a forward module next to the database.",
    risks: [], notes: ["Local port 48300 is free on this computer"], fields: [], itemsTitle: "Modules",
    items: [
      { kind: "terminal", label: "terminal", state: "same", detail: "", fields: [] },
      { kind: "database", label: "mysql", state: "same", detail: "MySQL · localhost:33238", fields: [] },
      { kind: "forward", label: "grafana", state: "added", detail: "localhost:48300 → 127.0.0.1:3000", fields: [] },
    ],
    lines: [
      { state: "gap", count: 9 }, { state: "same", text: "      ai: auto" }, { state: "added", text: "    - type: forward" },
      { state: "added", text: "      name: grafana" }, { state: "added", text: "      local-port: 48300" }, { state: "added", text: "      target: 127.0.0.1:3000" },
    ],
    option: null, editor: true, waiting: 2, conflict: null,
  }],
  [19, {
    id: 19, kind: "configChange", requester: "Codex", area: "monitor", areaTitle: "Monitor", noun: "check", item: "Shop checkout",
    change: "change", differences: 2, reason: "The checkout moved to /checkout/v2 – the old page now redirects.",
    risks: ["The check sends its login to another address: shop.example.com/checkout/v2"], notes: [],
    fields: [
      { field: "url", before: "https://shop.example.com/checkout", after: "https://shop.example.com/checkout/v2", state: "changed",
        words: [{ state: "same", text: "https://shop.example.com/checkout" }, { state: "added", text: "/v2" }] },
    ],
    itemsTitle: "Rules",
    items: [
      { kind: "rule", label: "status 200", state: "same", detail: "failure", fields: [] },
      { kind: "rule", label: "text “Pay now”", state: "changed", detail: "warning", fields: [{ field: "text", before: "Checkout", after: "Pay now", state: "changed", words: [] }] },
    ],
    lines: [
      { state: "same", text: "name: Shop checkout" }, { state: "removed", text: "url: https://shop.example.com/checkout" },
      { state: "added", text: "url: https://shop.example.com/checkout/v2" }, { state: "gap", count: 4 },
      { state: "removed", text: "    text: Checkout" }, { state: "added", text: "    text: Pay now" },
    ],
    option: null, editor: false, waiting: 0, conflict: "“Shop checkout” was changed while this dialog was open. Applying would undo that change – decline, and let the assistant read it again.",
  }],
]);

// ---------------------------------------------------------------- export
function exportState(filter = ""): ExportState {
  const q = phraseQuery(filter);
  const list: ExportServer[] = servers
    .filter((s) => q.matches(s.id, s.host, s.group))
    .map((s) => ({ id: s.id, displayName: s.id, group: s.group, host: s.host, proxy: s.proxy,
      selected: settings.selectedServers.includes(s.id), forwards: forwardViews(s) }));
  const sel = servers.filter((s) => settings.selectedServers.includes(s.id));
  const lines = ["# Generated by MoleCP – do not edit, changes are overwritten", ""];
  for (const j of jumpHosts) {
    lines.push(`Host ${j.names.join(" ")}`, `    HostName ${j.host}`, `    Port ${j.port}`, ...(defaultUser() ? [`    User ${defaultUser()}`] : []),
      "    ForwardAgent yes", "    ControlMaster auto", "    ControlPath /tmp/jp1-socket-%h:%p", "    ControlPersist 1h", "");
  }
  for (const s of sel) {
    lines.push(`Host ${s.id}`, `    HostName ${s.host}`, `    Port ${s.port}`);
    if (userOf(s)) lines.push(`    User ${userOf(s)}`);
    if (s.proxy) lines.push(`    ProxyJump ${s.proxy}`);
    const identity = assignedIdentity(s.id) ?? defaultIdentity();
    if (identity?.auth === "key" && identity.key) lines.push(`    IdentityFile ${identity.key}`, "    IdentitiesOnly yes");
    s.forwards.forEach((f, i) => {
      const p = portOf(s, i);
      if (p) lines.push(`    LocalForward ${p} ${f.target}`);
    });
    lines.push("");
  }
  const same = sel.length === settings.connectServers.length && sel.every((s) => settings.connectServers.includes(s.id));
  return {
    servers: list, groups: [...new Set(list.map((s) => s.group))], preview: lines.join("\n"), errors: [],
    warnings: sel.length > 1 ? [] : [],
    target: "~/.ssh/conf.d/generated-servers.conf", includePresent: true, includeLine: "Include ~/.ssh/conf.d/*.conf",
    selectedCount: sel.length, connectSelectionDiffers: !same, canSave: true,
    summary: { user: defaultUser(), identityFile: defaultIdentity()?.key || "none", addKeysToAgent: !!defaultIdentity()?.addToAgent },
    loadError: null,
  };
}

// ---------------------------------------------------------------- settings / secrets
const savedSecrets = [
  { account: "PIN", label: "Security key PIN", kind: "pin" as const, usage: "all servers with ~/.ssh/id_ed25519_sk" },
  { account: "password partner_upload@partner-sftp.example.com", label: "Password partner_upload@partner-sftp.example.com", kind: "password" as const, usage: "partner-sftp1 (SFTP)" },
  { account: "database l1", label: "Database login Reporting readonly (report_ro)", kind: "database" as const, usage: "bi-dwh1" },
];
let secretsLoaded = false;
// a fixed demo key – the mock never has a real one
const MOCK_KEY = "MCPK1-ABCD-EFGH-IJKL-MNOP-QRST-UVWX-YZ23-4567-ABCD-EFGH-IJKL-MNOP-QRST-UVWX";
let vaultState: VaultInfo["state"] = "open";
// ADR 0059 – the mock keeps the mode and whether the password was typed; no password is stored
let unlockMode: UnlockMode = "keychain";
let passwordNeeded = false;
const MOCK_PASSWORD_MIN = 12;
function checkMockPassword(password: unknown): string {
  const p = String(password ?? "");
  if ([...p].length < MOCK_PASSWORD_MIN) throw new Error(`The unlock password needs at least ${MOCK_PASSWORD_MIN} characters.`);
  return p;
}
function secrets(): SecretsStatus {
  return {
    autoFill: settings.askpassAutoFill,
    vault: {
      state: savedSecrets.length || vaultState !== "open" ? vaultState : "empty",
      needsRecovery: ["missingKey", "wrongKey", "damaged"].includes(vaultState),
      problem: vaultState === "missingKey" ? "The master key of the secrets file is missing – enter it in Settings → Logins & Keychain (e.g. the copy in your password manager) or discard the saved values." : null,
      provider: null,
      file: "~/Library/Application Support/MoleCP/secrets.bin",
      mode: unlockMode,
      needsPassword: passwordNeeded,
    },
    hasSaved: savedSecrets.length > 0,
    entries: secretsLoaded ? savedSecrets : null,
    session: unlockedUntil ? [{ account: "PIN", label: "Security key PIN", kind: "pin" }] : [],
    lock: overview().lock,
  };
}
function settingsStatus(): SettingsStatus {
  return {
    userError: /\s/.test(defaultUser()) ? "Spaces are not allowed" : null,
    identities: settings.sshIdentities.map((i) => ({
      ...i,
      isDefault: i.id === settings.defaultIdentity,
      usedBy: identityUsage(i.id),
      keyWarning: i.auth === "key" && i.key.includes("missing") ? "File not found" : null,
      securityKey: i.auth === "key" && i.key.endsWith("_sk"),
    })),
    loginItemStatus: null,
    terminalApps: [
      { path: "/System/Applications/Utilities/Terminal.app", name: "Terminal" },
      { path: "/Applications/iTerm.app", name: "iTerm" },
      { path: "/Applications/Ghostty.app", name: "Ghostty" },
    ],
    terminalAppName: overview().terminalAppName,
    serversPath: "~/Library/Application Support/MoleCP/connections.yaml",
    hasSavedSecrets: savedSecrets.length > 0,
    securityKeyRequired: settings.sshIdentities.some((i) => i.auth === "key" && i.key.endsWith("_sk")),
    defaultSshfsOptions: "reconnect,modules=iconv,from_code=UTF-8,to_code=UTF-8-MAC,umask=0000",
    tools: {
      sshfs: { found: !!settings.sshfsPath, install: "brew tap macos-fuse-t/homebrew-cask && brew trust --cask macos-fuse-t/cask/fuse-t macos-fuse-t/cask/fuse-t-sshfs && brew install --cask macos-fuse-t/cask/fuse-t macos-fuse-t/cask/fuse-t-sshfs" },
      mysql: { found: !!settings.mysqlPath, install: "brew install mysql-client" },
      psql: { found: !!settings.psqlPath, install: "brew install libpq" },
      clickhouse: { found: !!settings.clickhousePath, install: "brew install --cask clickhouse" },
      sqlite: { found: true, install: "brew install sqlite" },
      mongosh: { found: true, install: "brew install mongosh" },
      redis: { found: true, install: "brew install redis" },
    },
    hasPostgresServers: true,
    hasMysqlServers: true,
    hasClickhouseServers: false,
    hasMongodbServers: false,
    hasRedisServers: false,
    hasLocalSqlite: false,
    hasMounts: servers.some((s) => !!s.sftp),
    catalog: { summary: "6 servers, 412 tables – updated today 09:41", running: 0 },
    glossary: { count: 23, path: "~/Library/Application Support/MoleCP/glossary.yaml" },
    mcp: {
      clients: mockClients(),
      name: "MoleCP",
      binary: "/Applications/MoleCP.app/Contents/MacOS/molecp-cli",
      manualEntry: '{\n  "mcpServers": {\n    "MoleCP": {\n      "args": [\n        "--mcp"\n      ],\n      "command": "/Applications/MoleCP.app/Contents/MacOS/molecp-cli"\n    }\n  }\n}',
    },
    requirementsMissing: requirements().some((r) => !r.installed && !r.ignored),
    reviews: mockReviews(),
  };
}
/** Sources reviews waiting – summed from the mock remote servers and API modules like the backend does. */
function mockReviews(): ReviewsWaiting {
  const remote = [...remoteServers, dataMcpView()].filter((r) => r.pending > 0);
  const apis = apiModules.filter((m) => m.pending > 0);
  return {
    remote: remote.reduce((n, r) => n + r.pending, 0),
    apis: apis.reduce((n, m) => n + m.pending, 0),
    data: mockRulesWaiting(),
    sources: [
      ...remote.map((r) => `${r.pending} tool${r.pending === 1 ? "" : "s"} (${r.title})`),
      ...apis.map((m) => `${m.pending} API operation${m.pending === 1 ? "" : "s"} (${m.title})`),
    ],
  };
}
function requirements(): Requirement[] {
  const ignored = settings.ignoredRequirements ?? [];
  return requirementList().map((r) => ({ ...r, ignored: !r.installed && ignored.includes(r.id) }));
}
function requirementList(): Omit<Requirement, "ignored">[] {
  return [
    { id: "brew", name: "Homebrew", feature: "installs the tools below", installed: true, command: null, detail: null, actionTitle: null, note: null },
    { id: "openssh", name: "OpenSSH (Homebrew)", feature: "tunnels, terminal and mounts with a security key", installed: true, command: "brew install openssh", detail: null, actionTitle: null, note: null },
    { id: "sshfs", name: "sshfs + FUSE-T", feature: "SFTP mounts in Finder (the file browser works without)", installed: true, command: "brew tap macos-fuse-t/homebrew-cask && brew trust --cask macos-fuse-t/cask/fuse-t macos-fuse-t/cask/fuse-t-sshfs && brew install --cask macos-fuse-t/cask/fuse-t macos-fuse-t/cask/fuse-t-sshfs", detail: null, actionTitle: null, note: null },
    { id: "mysql", name: "MySQL client", feature: "Data tab and MCP: MySQL queries", installed: true, command: "brew install mysql-client", detail: null, actionTitle: null, note: null },
    { id: "psql", name: "PostgreSQL client", feature: "Data tab and MCP: PostgreSQL queries", installed: !!settings.psqlPath, command: "brew install libpq", detail: null, actionTitle: null, note: null },
    { id: "claudeCode", name: "MCP in Claude Code", feature: "Claude Code: access to this app", installed: true, command: mockClients()[0]?.command ?? null, detail: null, actionTitle: null, note: null },
    { id: "claudeDesktop", name: "MCP in Claude Desktop", feature: "Claude chat app: access to this app", installed: false, command: null, detail: null, actionTitle: "Add to Claude Desktop", note: null },
    { id: "opencode", name: "MCP in OpenCode", feature: "OpenCode: access to this app", installed: false, command: null, detail: null, actionTitle: "Add to OpenCode", note: mockClients().find((c) => c.id === "opencode")?.hint ?? null },
  ];
}

// ---------------------------------------------------------------- dispatcher
type Args = Record<string, unknown>;
const str = (a: Args, k: string) => String(a[k] ?? "");
const ref = (a: Args): BrowserRef => ({ server: str(a, "server"), sftp: !!a["sftp"] });

function openWindow(hash: string) {
  window.open(`${location.pathname}${hash}`, "_blank", "width=900,height=620");
}

/** Update check (ADR 0057) in the mock: up to date at first, "Check Now" finds 0.14.0 (and 0.13.1 in the notes). */
const MOCK_UPDATE: UpdateAvailable = {
  version: "0.14.0",
  fileName: "MoleCP_0.14.0_macos_universal.dmg",
  platform: "macOS",
  installHint:
    "Quit MoleCP, open the disk image and drag MoleCP onto Applications (replace). The app is not notarized: run the command below once in Terminal, or allow it in System Settings → Privacy & Security → Open Anyway.",
  quarantineCommand: "xattr -dr com.apple.quarantine /Applications/MoleCP.app",
  // invented notes in the shape Rust sends (molecp_core::update::note_blocks)
  notes: [
    {
      version: "0.14.0",
      published: "2026-12-08",
      blocks: [
        { kind: "item", depth: 0, spans: [{ kind: "bold", text: "What's new window" }, { kind: "text", text: ": new versions are shown once at app start, with these notes." }] },
        { kind: "item", depth: 0, spans: [{ kind: "bold", text: "Monitor – groups" }, { kind: "text", text: ": checks can be grouped and paused together." }] },
        { kind: "item", depth: 1, spans: [{ kind: "text", text: "Pause a whole group from its header." }] },
        { kind: "item", depth: 0, spans: [{ kind: "text", text: "Data tab: " }, { kind: "code", text: "Ctrl+Enter" }, { kind: "text", text: " runs the statement under the cursor." }] },
        { kind: "item", depth: 0, spans: [{ kind: "text", text: "Fixed: the panel kept an old tunnel state after the network changed." }] },
      ],
    },
    {
      version: "0.13.1",
      published: "2026-12-02",
      blocks: [
        { kind: "heading", depth: 0, spans: [{ kind: "text", text: "Build 2026-12-02" }] },
        { kind: "item", depth: 0, spans: [{ kind: "bold", text: "Less memory over long runs" }, { kind: "text", text: ": closing the main window now ends it instead of hiding it." }] },
        { kind: "item", depth: 0, spans: [{ kind: "text", text: "Choose your SSH identity in the connection's Login." }] },
      ],
    },
  ],
};
// the What's new window (#/update) of the mock opens with the newer release – its own page has no "Check Now"
let updateView: UpdateView = {
  // `/?noupdates#/settings`: a build made with MOLECP_UPDATE_CHECK=off
  offInBuild: typeof window !== "undefined" && new URLSearchParams(window.location.search).has("noupdates"),
  current: "0.13.0",
  checking: false,
  checkedAt: "2026-12-08 09:12:00",
  error: null,
  available: /^#\/(update|panel)/.test(location.hash) ? MOCK_UPDATE : null,
};
const mockUpdate = (): UpdateView => (settings.updateCheck ? updateView : { ...updateView, checkedAt: null, available: null });

const handlers: Record<string, (a: Args) => unknown> = {
  app_info: () => ({ version: "Beta", os: navigator.platform.toLowerCase().includes("linux") ? "linux" : "macos", buildTime: "2026-11-21 13:03 UTC", appearance: settings.appearance }),
  activity_window_open: () => openWindow("#/activity"),
  page_window_open: (a) => openWindow(`#/page/${str(a, "page")}`),
  open_main_window: (a) => {
    const query = a["tab"] ? `?tab=${str(a, "tab")}${a["section"] ? `&section=${str(a, "section")}` : ""}` : "";
    if (location.hash === "" || location.hash === "#/" || location.hash.startsWith("#/?")) location.hash = `#/${query}`;
    else openWindow(`#/${query}`);
  },
  open_setup: () => {
    window.open(`${window.location.pathname}#/setup`, "_blank");
  },
  open_settings: (a) => openWindow(`#/settings${a["tab"] ? "/" + str(a, "tab") : ""}`),
  mount_folder_open: () => console.info("[mock] open mount folder"),
  choose_database_file: () => "~/data/notes.db",
  choose_folder: (a) => (a["purpose"] === "mount" ? "~/MoleCP/shop" : "~/Dropbox/Shared"),
  database_test: () => "Works – 3 tables and views (read on the server)",
  open_host_key_pin: (a) => {
    const host = str(a, "host");
    const owner = a["server"]
      ? { id: str(a, "server"), sftp: !!a["sftp"] }
      : servers.flatMap((s) => [
          ...(s.host === host ? [{ id: s.id, sftp: false }] : []),
          ...(s.sftp?.host === host ? [{ id: s.id, sftp: true }] : []),
        ])[0];
    if (!owner) throw new Error(`No connection pins the host key of ${host}`);
    openWindow(`#/?tab=connections&connection=${encodeURIComponent(owner.id)}&focus=${owner.sftp ? "endpointHostKey" : "hostKey"}&n=${Date.now()}`);
  },
  open_browser: (a) => openWindow(`#/browser/${str(a, "server")}${a["sftp"] ? "/sftp" : ""}`),
  quit_app: () => console.info("[mock] quit"),
  panel_set_height: () => undefined,
  copy_text: (a) => navigator.clipboard?.writeText(str(a, "text")).catch(() => undefined),
  diagnostics_copy: () => "Copied – paste it into your support request",
  open_project_page: () => window.open("https://github.com/MoleCP/MoleCP", "_blank"),
  update_state: () => mockUpdate(),
  update_check_now: () => {
    updateView = { ...updateView, checking: true };
    mockEmit("app-update", updateView);
    setTimeout(() => {
      // the mock starts up to date; "Check Now" finds a newer release so the hint can be tried
      updateView = { ...updateView, checking: false, checkedAt: "2026-12-08 10:42:00", error: null, available: MOCK_UPDATE };
      mockEmit("app-update", updateView);
    }, 800);
  },
  open_update_window: () => openWindow("#/update"),
  update_popup_get: () => settings.updatePopup,
  update_popup_set: (a) => {
    settings.updatePopup = a["on"] === true;
  },
  open_update: (a) =>
    window.open(
      str(a, "target") === "download"
        ? "https://github.com/MoleCP/MoleCP/releases/download/v0.14.0/MoleCP_0.14.0_macos_universal.dmg"
        : "https://github.com/MoleCP/MoleCP/releases/tag/v0.14.0",
      "_blank",
    ),

  overview: () => overview(),
  connect_topology: () => topology(),
  tunnel_connect: (a) => connect(str(a, "server")),
  tunnel_disconnect: (a) => disconnect(str(a, "server")),
  tunnels_connect: (a) => (a["servers"] as string[]).forEach(connect),
  network_run_stop: () => {
    networkRun = null;
    changed();
  },
  tunnels_disconnect_all: () => {
    tunnels.clear();
    changed();
  },
  ai_access: (a) => aiAccess(a["ids"] as string[]),
  ai_end_access: (a) => {
    (a["ids"] as string[]).forEach((id) => aiStates.delete(id));
    changed();
  },
  ai_end_connection: (a) => {
    aiGrants = aiGrants.filter((g) => g.connection !== str(a, "connection"));
    changed();
  },
  ai_ask_again: () => undefined,
  ai_block: (a) => {
    if (a["blocked"]) aiBlocked.set(str(a, "connection"), Math.floor(Date.now() / 1000));
    else aiBlocked.delete(str(a, "connection"));
    aiGrants = aiGrants.filter((g) => !aiBlocked.has(g.connection));
    changed();
  },
  ai_end_all: () => {
    aiGrants = [];
    aiStates.clear();
    changed();
  },
  end_everything: () => {
    tunnels.clear();
    [...mounts.keys()].forEach(unmount);
    sessions.clear();
    aiStates.clear();
    changed();
  },
  lock_and_disconnect: () => {
    unlockedUntil = null;
    waitingForUnlock = [];
    tunnels.clear();
    [...mounts.keys()].forEach(unmount);
    sessions.clear();
    aiStates.clear();
    changed();
  },
  unlock_and_reconnect: () => {
    unlockedUntil = Date.now() + settings.secretLockMinutes * 60_000;
    waitingForUnlock.forEach((id) => {
      tunnels.delete(id);
      connect(id);
    });
    waitingForUnlock = [];
    changed();
  },
  terminal_open: (a) => terminal(str(a, "server")),
  terminal_close: (a) => {
    sessions.delete(str(a, "server"));
    changed();
  },
  terminals_close_all: () => {
    sessions.clear();
    changed();
  },
  mount: (a) => mount(str(a, "server")),
  unmount: (a) => unmount(str(a, "server")),
  unmount_all: () => [...mounts.keys()].forEach(unmount),
  failures_seen: () => undefined,
  failures_dismiss: (a) => {
    const server = a["server"] ? str(a, "server") : null;
    const ours = (id: string) => !server || id === server || id.startsWith(`${server}+`);
    for (const [id, t] of [...tunnels]) if (ours(id) && (t.state === "failed" || t.note)) tunnels.delete(id);
    for (const [id, m] of [...mounts]) if (ours(id) && (m.state === "failed" || m.note)) mounts.set(id, { state: "unmounted", waitingForKey: false, reconnecting: false });
    changed();
  },
  mount_open_folder: (a) => console.info("[mock] open folder", a["server"]),
  upload_choose: (a) => handlers["upload_paths"]?.({ server: a["server"], paths: ["/Users/demo/Desktop/report.pdf"] }),
  upload_paths: (a) => {
    const id = str(a, "server");
    const n = (a["paths"] as string[]).length;
    uploads.set(id, { state: "uploading", message: `Uploading ${n} item${n === 1 ? "" : "s"}…` });
    changed();
    later(1500, () => {
      uploads.set(id, { state: "done", message: `Uploaded ${n} item${n === 1 ? "" : "s"} to ${find(id).sftp?.path}` });
      changed();
    });
  },
  activate_first_search_result: (a) => {
    const query = wordsQuery(str(a, "query"));
    const s = query.empty ? undefined : servers.find((x) => query.matches(x.id, x.host, x.group));
    if (!s) return;
    if (s.forwards.length) (tunnels.has(s.id) ? disconnect : connect)(s.id);
    else if (s.sftp) (mounts.get(s.id)?.state === "mounted" ? unmount : mount)(s.id);
  },
  set_port: (a) => {
    const s = find(str(a, "server"));
    const i = Number(a["index"]);
    const t = str(a, "text").trim();
    const key = forwardKey(s.id, i);
    if (t === "") settings.portOverrides[key] = 0;
    else if (Number(t) === s.forwards[i]?.port) delete settings.portOverrides[key];
    else settings.portOverrides[key] = Number(t);
    changed();
  },
  reset_port: (a) => {
    delete settings.portOverrides[forwardKey(str(a, "server"), Number(a["index"]))];
    changed();
  },
  set_sftp_user: (a) => {
    const t = str(a, "text").trim();
    if (t) settings.sftpUserOverrides[str(a, "server")] = t;
    else delete settings.sftpUserOverrides[str(a, "server")];
    changed();
  },
  set_identity: (a) => {
    const identity = a["identity"];
    if (typeof identity === "string") settings.identityAssignments[str(a, "server")] = identity;
    else delete settings.identityAssignments[str(a, "server")];
    changed();
  },
  set_file_module_settings: (a) => {
    const key = `${str(a, "server")}/${str(a, "module")}`;
    const [identity, path, ai] = [str(a, "identity").trim(), str(a, "path").trim(), str(a, "ai").trim()];
    if (!identity && !path && !ai) delete settings.fileModuleSettings[key];
    else
      settings.fileModuleSettings[key] = {
        ...(identity ? { identity } : {}),
        ...(path ? { path } : {}),
        ...(ai ? { ai: ai as "auto" | "named" | "off" } : {}),
      };
    changed();
  },
  set_mount_text: (a) => {
    const t = str(a, "text").trim();
    if (t) settings.mountOverrides[str(a, "server")] = t;
    else delete settings.mountOverrides[str(a, "server")];
    changed();
  },
  reset_sftp: (a) => {
    delete settings.sftpUserOverrides[str(a, "server")];
    delete settings.mountOverrides[str(a, "server")];
    changed();
  },
  set_connect: (a) => {
    const ids = a["servers"] as string[];
    const set = new Set(settings.connectServers);
    ids.forEach((id) => (a["on"] ? set.add(id) : set.delete(id)));
    settings.connectServers = [...set];
    settings.disabledModules = settings.disabledModules.filter((k) => !ids.some((id) => k.startsWith(`${id}/`)));
    changed();
  },
  // Settings::set_module (ADR 0053)
  set_module: (a) => {
    // a connection without host (ADR 0053 addendum): switched per module, no Connect selection
    if (!servers.some((x) => x.id === str(a, "server"))) {
      const entry = `${str(a, "server")}/${str(a, "module")}`;
      settings.disabledModules = settings.disabledModules.filter((k) => k !== entry);
      if (!a["on"]) settings.disabledModules.push(entry);
      changed();
      return;
    }
    const s = find(str(a, "server"));
    const key = str(a, "module");
    const on = !!a["on"];
    const all = moduleKeys(s);
    const entry = (k: string) => `${s.id}/${k}`;
    const clear = () => (settings.disabledModules = settings.disabledModules.filter((k) => !k.startsWith(`${s.id}/`)));
    if (!settings.connectServers.includes(s.id)) {
      if (!on) return;
      settings.connectServers = [...settings.connectServers, s.id];
      clear();
      settings.disabledModules.push(...all.filter((k) => k !== key).map(entry));
    } else {
      settings.disabledModules = settings.disabledModules.filter((k) => k !== entry(key));
      if (!on) settings.disabledModules.push(entry(key));
      if (all.every((k) => moduleOff(s.id, k))) {
        settings.connectServers = settings.connectServers.filter((id) => id !== s.id);
        clear();
      }
    }
    changed();
  },
  log_read: (a) => ({
    title: `${a["channel"] === "mount" ? "SFTP" : "SSH"} log – ${str(a, "server")}`,
    text: `=== Connect ${new Date().toLocaleString()} ===\nOpenSSH_10.2p1, OpenSSL 3.6.0 1 Oct 2025\ndebug1: Reading configuration data /Users/demo/Library/Caches/MoleCP/connections.conf\ndebug1: Executing proxy command: exec /opt/homebrew/bin/ssh -F /Users/demo/Library/Caches/MoleCP/connections.conf -W '[${find(str(a, "server")).host}]:2222' ${find(str(a, "server")).proxy ?? "-"}\ndebug1: Authenticating to ${find(str(a, "server")).host}:2222 as 'firstname.lastname'\ndebug1: Server host key: ssh-ed25519 SHA256:8uJm2Q0sLx5yVt7Rk1Pz3Nw9Cb4Gf6Hd2Ea0Is8Ko1\ndebug1: Next authentication method: publickey\ndebug1: Offering public key: /Users/demo/.ssh/id_ed25519_sk ED25519-SK SHA256:qWv1… explicit authenticator\ndebug1: Server accepts key: /Users/demo/.ssh/id_ed25519_sk ED25519-SK\nConfirm user presence for key ED25519-SK SHA256:qWv1…\nUser presence confirmed\nAuthenticated to ${find(str(a, "server")).host} (via proxy) using "publickey".\ndebug1: Local connections to LOCALHOST:${find(str(a, "server")).forwards[0]?.port ?? 0} forwarded to remote address ${find(str(a, "server")).forwards[0]?.target ?? "-"}\n`,
  }),
  lock_now: () => {
    unlockedUntil = null;
    changed();
  },
  known_hosts_remove: () => changed(),

  ...favoriteHandlers({
    groups: () => settings.favoriteGroups,
    setGroups: (groups) => (settings.favoriteGroups = groups),
    views: () => overview().servers.map(connectView),
    start: (m) => {
      if (m.entry.includes(":ai:")) aiAccess(overview().servers.flatMap((s) => s.ai).filter((a) => a.entry === m.entry).map((a) => a.id));
      else if (m.window === "terminal") terminal(m.server);
      else if (m.window === "folder") mount(m.server);
      else if (m.window !== "files") connect(m.entry);
    },
    stop: (m) => {
      if (m.entry.includes(":ai:")) overview().servers.flatMap((s) => s.ai).filter((a) => a.entry === m.entry).forEach((a) => aiStates.delete(a.id));
      else if (m.window === "terminal") sessions.delete(m.server);
      else if (m.window === "folder") unmount(m.server);
      else if (m.window !== "files") disconnect(m.entry);
      changed();
    },
    open: (m) => console.info("[mock] open window", m.window, m.entry),
    changed,
  }),

  connections_drafts: () => draftsPayload(),
  connections_validate: (a) => validate(a["drafts"] as ConnectionDraft[]),
  connections_save: (a) => {
    keepVersion(savedDrafts ?? drafts(), a["imported"] === true ? "import" : "edited");
    return storeDrafts(a["drafts"] as ConnectionDraft[]);
  },
  ...mergeHandlers(() => savedDrafts ?? drafts(), (list) => {
    keepVersion(savedDrafts ?? drafts(), "merge");
    return storeDrafts(list);
  }),
  ...versionHandlers(() => savedDrafts ?? drafts(), storeDrafts),
  connections_import_pick: () => ({ state: "picked", fileName: "connections_personal_sales.yaml", scope: "personal", team: "sales", blocks: importBlocks }),
  connections_import_review: (a) => {
    const blocks = a["blocks"] as string[];
    return blocks.map((b, index) => {
      if (!b.trimStart().startsWith("- id:")) return { index, name: `Connection ${index + 1}`, action: "invalid", local: null, changes: [], risks: [], problems: ["Not a connection block"], kept: [], sameServer: null, undoesMerge: null };
      const name = /name: (\S+)/.exec(b)?.[1] ?? "?";
      if (index === 1) return { index, name, action: "update", local: name, changes: ["adds forward “jupyter”"], risks: [], problems: [], kept: ["forward “grafana” (sales)"], sameServer: null, undoesMerge: null };
      if (index === 2) return { index, name, action: "missingParent", local: null, changes: [], risks: ["No host key pinned – the first login trusts the key the server shows"], problems: [], kept: [], sameServer: null, undoesMerge: null };
      return { index, name, action: "new", local: null, changes: [], risks: ["No host key pinned – the first login trusts the key the server shows", "Logs in through the jump host “SalesJump”", "“admin” opens http://127.0.0.1:48301/"], problems: [], kept: [], sameServer: "Same server as your “shop-db1”, with another login", undoesMerge: null };
    });
  },
  connections_proposal_take: () => null,
  connections_import_apply: (a) => {
    const list = a["drafts"] as ConnectionDraft[];
    const decisions = a["decisions"] as string[];
    const added = [...list];
    if (decisions[0] !== "skip") added.push({ ...emptyDraft(), aliasList: ["newsletter1"], group: "marketing", teams: ["marketing"], host: "newsletter1.example.com", via: "SalesJump", modules: [mod("terminal"), mod("database", { name: "mysql", localPort: "33301", target: "/var/run/mysqld/mysqld.sock" })] });
    if (decisions[2] === "takeOver") added.push({ ...emptyDraft(), scope: "personal", aliasList: ["colleague-box"], group: "sales", host: "box.example.com", modules: [mod("forward", { name: "notebook", localPort: "48777", target: "127.0.0.1:8888" })] });
    return added;
  },
  // copies, like the app's JSON answers – views must not share objects the mock changes later
  ...rulesCommands,
  api_modules: () => structuredClone(apiModules),
  api_operation_text: (a) =>
    `Operation ${str(a, "operation")} of billing-api/billing\n\nParameters:\n- id (path, string, required) – invoice number\n\nAnswer 200 (application/json):\n{ "id": string, "customer": string, "amount": number, "status": "open" | "paid" | "refunded" }`,
  api_load: (a) => apiUpdate(str(a, "key"), (m) => Object.assign(m, { loaded: "2026-12-10 14:20:00", loadedFrom: m.specSource })),
  api_upload: (a) => apiUpdate(str(a, "key"), (m) => Object.assign(m, { loaded: "2026-12-10 14:21:00", loadedFrom: "file billing-openapi.yaml" })),
  api_remove_spec: (a) => apiUpdate(str(a, "key"), (m) => Object.assign(m, { loaded: "", loadedFrom: "", operations: [], pending: 0 })),
  api_review: (a) =>
    apiUpdate(str(a, "key"), (m) => {
      for (const d of a["decisions"] as { operation: string; access: ApiAccess }[]) {
        const o = m.operations.find((x) => x.id === d.operation);
        if (o) Object.assign(o, { choice: d.access, pending: false, excluded: d.access === "excluded" ? "your review" : null, offered: d.access === "excluded" || (d.access === "write" && !m.writeAccess) ? null : d.access });
      }
      m.pending = m.operations.filter((o) => o.pending).length;
    }),
  api_write_access: (a) => apiUpdate(str(a, "key"), (m) => (m.writeAccess = a["on"] === true)),
  api_save_login: (a) => apiUpdate(str(a, "key"), (m) => (m.secretSaved = a["clear"] === true ? false : m.secretSaved || !!a["secret"])),
  api_login: (a) => apiUpdate(str(a, "key"), (m) => (m.loggedIn = true)),
  module_login: (a) => moduleLoginView(a),
  module_login_save: (a) => {
    const v = moduleLoginView(a);
    const saved = a["clear"] === true ? { secret: false, id: false, certPass: false, tokens: false } : { ...v.saved!, secret: v.saved!.secret || !!a["secret"], id: v.saved!.id || !!a["id"], certPass: v.saved!.certPass || !!a["certPass"] };
    mockLogins.set(v.key, saved);
    return moduleLoginView(a);
  },
  module_login_cancel: () => false,
  module_login_browser: (a) => {
    const v = moduleLoginView(a);
    mockLogins.set(v.key, { ...v.saved!, tokens: true });
    return moduleLoginView(a);
  },
  module_login_test: (a): ModuleLoginTest => {
    const v = moduleLoginView(a);
    if (v.tunnelServer && v.tunnelState !== "connected") return { outcome: "failed", text: `${v.tunnelServer}: the tunnel is not connected – connect it in Connect first` };
    if (v.ready === false) return { outcome: "failed", text: v.browser ? "Not logged in – click Log in first" : "No value saved – enter it and click Save first" };
    return str(a, "kind") === "mcp" ? { outcome: "ok", text: "Login accepted – the server offers 4 tools" } : { outcome: "ok", text: "Login accepted – GET /openapi.json answered HTTP 200" };
  },
  cert_state: (a) => certStateOf(str(a, "key")),
  cert_choose: (a) => certChoose(str(a, "key"), str(a, "part"), str(a, "source"), typeof a["id"] === "string" ? a["id"] : null),
  cert_keep_copy: (a) => {
    const st = certStateOf(str(a, "key"));
    if (st.certificate) st.certificate.keepCopy = a["keep"] === true;
    return st;
  },
  cert_store_list: (a) => (str(a, "part") === "ca" ? MOCK_CAS : MOCK_IDENTITIES),
  remote_mcp_list: () => structuredClone([...remoteServers, dataMcpView()]),
  // like the app: the login fetches the tools right away
  remote_mcp_login: (a) =>
    remoteUpdate(str(a, "key"), (s) => {
      s.loggedIn = true;
      s.fetched = "2026-11-24 22:40:00";
    }),
  remote_mcp_logout: (a) => remoteUpdate(str(a, "key"), (s) => (s.loggedIn = false)),
  remote_mcp_refresh: (a) => remoteUpdate(str(a, "key"), (s) => (s.fetched = "2026-11-24 22:40:00")),
  remote_mcp_review: (a) =>
    remoteUpdate(str(a, "key"), (s) => {
      for (const d of a["decisions"] as { tool: string; access: "read" | "write" | "excluded" }[]) {
        const t = s.tools.find((x) => x.name === d.tool);
        if (t) Object.assign(t, { access: d.access, state: "confirmed" });
      }
      s.pending = s.tools.filter((t) => t.state !== "confirmed").length;
    }),
  remote_mcp_write_access: (a) => remoteUpdate(str(a, "key"), (s) => (s.writeAccess = a["on"] === true)),
  connections_export: (a) => `~/Desktop/connections_${str(a, "scope")}${str(a, "suffix") ? `_${str(a, "suffix")}` : ""}.yaml`,
  choose_key_file: () => "~/.ssh/id_ed25519_sk",
  list_ssh_keys: () => ["~/.ssh/id_ed25519_sk", "~/.ssh/id_ed25519", "~/.ssh/id_rsa"],
  ssh_config_read: () => ({
    candidates: [
      { alias: "web-old", host: "web-old.example.com", port: 2222, user: "deploy", key: "~/.ssh/id_ed25519", via: null, forwardAgent: null, forwards: [[48300, "127.0.0.1:3000"]], ssh: { addressFamily: "inet", compression: null, connectTimeout: null, keepalive: 30, hostKeyAlgorithms: ["ssh-rsa"], pubkeyAlgorithms: [], kexAlgorithms: [], ciphers: [] }, notTaken: ["sendenv"], notes: [], file: "~/.ssh/config", line: 4, looksLikeGit: false, exists: false },
      { alias: "backup1", host: "192.0.2.40", port: null, user: null, key: null, via: "web-old", forwardAgent: null, forwards: [], ssh: { addressFamily: null, compression: null, connectTimeout: null, keepalive: null, hostKeyAlgorithms: [], pubkeyAlgorithms: [], kexAlgorithms: [], ciphers: [] }, notTaken: ["proxycommand"], notes: [], file: "~/.ssh/conf.d/work.conf", line: 1, looksLikeGit: false, exists: false },
      { alias: "far-away", host: "far.example.com", port: null, user: null, key: null, via: null, forwardAgent: null, forwards: [], ssh: { addressFamily: null, compression: null, connectTimeout: null, keepalive: null, hostKeyAlgorithms: [], pubkeyAlgorithms: [], kexAlgorithms: [], ciphers: [] }, notTaken: [], notes: ["ProxyJump “a,b” is not taken over – only the name of one host (add it as a jump host)"], file: "~/.ssh/conf.d/work.conf", line: 6, looksLikeGit: false, exists: false },
      { alias: "github.com", host: "github.com", port: null, user: "git", key: "~/.ssh/id_ed25519", via: null, forwardAgent: null, forwards: [], ssh: { addressFamily: null, compression: null, connectTimeout: null, keepalive: null, hostKeyAlgorithms: [], pubkeyAlgorithms: [], kexAlgorithms: [], ciphers: [] }, notTaken: [], notes: [], file: "~/.ssh/config", line: 12, looksLikeGit: true, exists: false },
    ],
    files: ["~/.ssh/config", "~/.ssh/conf.d/work.conf"],
    matchBlocks: 1,
    problems: [],
  }),
  ssh_config_blocks: (a) => {
    const cands = (a["candidates"] ?? []) as { alias: string; host: string; via: string | null }[];
    const choices = (a["choices"] ?? []) as { alias: string; scope: string; teams: string[]; group: string }[];
    return choices.map((ch) => {
      const c = cands.find((x) => x.alias === ch.alias);
      const teams = ch.scope === "team" && ch.teams.length ? `  teams:\n${ch.teams.map((t) => `    - ${t}\n`).join("")}` : "";
      const scope = ch.scope === "personal" ? "  scope: personal\n" : "";
      return `- id: ""\n  name: ${ch.alias}\n  group: ${ch.group || "Imported"}\n${teams}${scope}  host: ${c?.host ?? ch.alias}\n${c?.via ? `  via: ${c.via}\n` : ""}  modules:\n    - type: terminal\n    - type: files\n`;
    });
  },
  login_test_start: (a) => {
    const d = a["draft"] as ConnectionDraft;
    testResults.set(d.id, { running: "Logging in with ssh…", steps: [], hostKey: null, sftpHostKey: null, pinned: [], sftpPinned: [] });
    emit({ kind: "status", server: `test:${d.id}` });
    later(1800, () => {
      testResults.set(d.id, {
        running: null,
        steps: [{ text: `ssh: logged in to ${d.host} as ${d.user || defaultUser() || "localuser"}`, ok: true },
          ...(d.modules.some((m) => m.type === "mount") ? [{ text: `sftp: cd ${d.modules.find((m) => m.type === "mount")?.path || "/"} failed – No such file or directory`, ok: false }] : [])],
        hostKey: "SHA256:8uJm2Q0sLx5yVt7Rk1Pz3Nw9Cb4Gf6Hd2Ea0Is8Ko1",
        sftpHostKey: null,
        pinned: d.hostKey ? ["SHA256:4bT0q7mS7cE1nXyQhHq3f1r3cWb2nV9z8eTq0ZcYb1A"] : [], sftpPinned: [],
      });
      emit({ kind: "status", server: `test:${d.id}` });
    });
  },
  login_test_result: (a) => testResults.get(str(a, "draftId")) ??
    { running: null, steps: [], hostKey: null, sftpHostKey: null, pinned: [], sftpPinned: [] },

  database_login_save: (a) => {
    const input = a["login"] as DatabaseLogin & { id: string | null };
    const login: DatabaseLogin = { ...input, id: input.id ?? `l${Date.now()}` };
    settings.databaseLogins = [...settings.databaseLogins.filter((l) => l.id !== login.id), login];
    if (a["assignTo"]) {
      settings.databaseLoginAssignments[str(a, "assignTo")] = login.id;
      mockLoginSources.add(str(a, "assignTo"));
    }
    changed();
    return login;
  },
  database_login_test: (a) =>
    a["password"] === "wrong"
      ? { outcome: "rejected", text: "ERROR 1045 (28000): Access denied for user 'reader'@'localhost' (using password: YES)" }
      : { outcome: "ok", text: "The database accepted the login." },
  open_database_login: (a) => {
    const [connection = "", module = "mysql"] = str(a, "source").split("/");
    window.location.hash = `#/?tab=connections&connection=${connection}&focus=login&module=${module}&n=${Date.now()}`;
  },
  database_login_delete: (a) => {
    settings.databaseLogins = settings.databaseLogins.filter((l) => l.id !== a["id"]);
    for (const [k, v] of Object.entries(settings.databaseLoginAssignments)) if (v === a["id"]) delete settings.databaseLoginAssignments[k];
    changed();
  },
  database_login_assign: (a) => {
    if (a["login"]) mockLoginSources.add(str(a, "server"));
    else mockLoginSources.delete(str(a, "server"));
    if (a["login"]) settings.databaseLoginAssignments[str(a, "server")] = str(a, "login");
    else delete settings.databaseLoginAssignments[str(a, "server")];
    changed();
  },

  export_state: (a) => exportState(a["filter"] ? str(a, "filter") : ""),
  set_export_selection: (a) => {
    const set = new Set(settings.selectedServers);
    (a["servers"] as string[]).forEach((id) => (a["on"] ? set.add(id) : set.delete(id)));
    settings.selectedServers = [...set];
    changed();
  },
  export_use_connect_servers: () => {
    settings.selectedServers = [...settings.connectServers];
    changed();
  },
  export_save: () => `Wrote ${settings.selectedServers.length} server(s) to ~/.ssh/conf.d/generated-servers.conf.`,

  settings_get: () => structuredClone(settings),
  settings_patch: (a) => {
    const patch = a["patch"] as Partial<Settings>;
    const ui = patch.ui ? { ...settings.ui, ...patch.ui } : settings.ui;
    Object.assign(settings, patch, { ui });
    mockGapSettings(settings.glossaryGaps, settings.glossaryGapDays);
    changed();
    return structuredClone(settings);
  },
  settings_status: () => settingsStatus(),
  settings_choose_path: (a) => {
    const field = str(a, "field");
    const values: Record<string, string> = {
      sshfsPath: "/usr/local/bin/sshfs", mysqlPath: "/opt/homebrew/bin/mysql",
      psqlPath: "/opt/homebrew/opt/libpq/bin/psql", terminalApp: "/Applications/iTerm.app", mountBase: "/Users/demo/mnt",
    };
    Object.assign(settings, { [field]: values[field] ?? "" });
    changed();
    return structuredClone(settings);
  },
  open_login_items: () => undefined,
  catalog_update_all: () => undefined,
  mcp_setup: () => undefined,
  requirements: () => requirements(),
  requirement_action: () => undefined,
  requirement_terminal: () => undefined,
  pin_retries: () => ({ checking: false, devices: [{ name: "YubiKey 5C NFC", retries: 8 }], max: 8, error: null, blocker: null }),
  pin_retries_check: () => ({ checking: false, devices: [{ name: "YubiKey 5C NFC", retries: 8 }], max: 8, error: null, blocker: null }),

  secrets_status: () => secrets(),
  secrets_show_entries: () => {
    secretsLoaded = true;
    return secrets();
  },
  secret_remove: (a) => {
    const i = savedSecrets.findIndex((s) => s.account === a["account"]);
    if (i >= 0) savedSecrets.splice(i, 1);
    return secrets();
  },
  secrets_remove_all: () => {
    savedSecrets.splice(0);
    return secrets();
  },
  secrets_master_key: () => ({ key: MOCK_KEY }),
  secrets_recover: (a) => {
    if (String(a["key"]).replace(/[\s-]/g, "").toUpperCase() !== MOCK_KEY.replace(/-/g, "")) {
      throw new Error("The master key does not belong to the secrets file – enter the right key or discard the saved values.");
    }
    vaultState = "open";
    return secrets();
  },
  secrets_discard: () => {
    savedSecrets.splice(0);
    vaultState = "open";
    return secrets();
  },
  secrets_set_password: (a) => {
    checkMockPassword(a["password"]);
    const mode = a["mode"] === "password" ? "password" : "keychainOrPassword";
    unlockMode = mode;
    passwordNeeded = false;
    return secrets();
  },
  secrets_set_mode: (a) => {
    const mode = String(a["mode"]) as UnlockMode;
    if (!["keychain", "keychainOrPassword", "password"].includes(mode)) throw new Error("Unknown unlock mode.");
    if (unlockMode === "keychain" && mode !== "keychain") throw new Error("Set an unlock password first.");
    if (mode === "password" && !a["current"]) throw new Error("Type your unlock password to confirm.");
    unlockMode = mode;
    return secrets();
  },
  secrets_unlock: () => {
    passwordNeeded = false;
    unlockedUntil = Date.now() + settings.secretLockMinutes * 60_000;
    changed();
    return secrets();
  },

  browser_state: (a) => {
    const b = browser(ref(a));
    b.state.copyTargets = [...browsers.entries()]
      .filter(([k, x]) => k !== alias(ref(a)) && x.state.state === "ready")
      .map(([k, x]) => ({ server: x.state.serverId, sftp: k.endsWith("-sftp"), label: `${x.state.serverId} – ${x.state.path}` }));
    return structuredClone(b.state);
  },
  browser_connect: (a) => {
    const r = ref(a);
    const b = browser(r);
    b.state.state = "connecting";
    b.state.message = "Waiting for the security key…";
    bchanged(r);
    later(1200, () => {
      b.state.state = "ready";
      b.state.message = null;
      b.list(b.state.startPath || "/home/firstname.lastname", false);
      bchanged(r);
      changed();
    });
  },
  browser_disconnect: (a) => {
    const b = browser(ref(a));
    b.state.state = "disconnected";
    b.state.message = "Disconnected.";
    bchanged(ref(a));
  },
  browser_navigate: (a) => {
    const b = browser(ref(a));
    const target = resolve(b.state.path, str(a, "path"));
    if (!tree[target]) {
      b.state.notice = { text: `${target}: No such file or directory`, failed: true, revealable: false };
    } else b.list(target);
    bchanged(ref(a));
  },
  browser_up: (a) => {
    const b = browser(ref(a));
    b.list(resolve(b.state.path, ".."));
    bchanged(ref(a));
  },
  browser_back: (a) => {
    const b = browser(ref(a));
    const prev = b.history.pop();
    if (prev) b.list(prev, false);
    bchanged(ref(a));
  },
  browser_refresh: (a) => {
    const b = browser(ref(a));
    b.list(b.state.path, false);
    bchanged(ref(a));
  },
  browser_open: (a) => {
    const b = browser(ref(a));
    const e = b.state.entries.find((x) => x.name === a["name"]);
    if (e?.kind === "directory") handlers["browser_navigate"]?.({ ...a, path: e.name });
    else transfer(ref(a), `Opening ${str(a, "name")}`, 4, () => undefined);
  },
  browser_upload_choose: (a) => handlers["browser_upload_paths"]?.({ ...a, paths: ["/Users/demo/Desktop/report.pdf"] }),
  browser_upload_paths: (a) => {
    const r = ref(a);
    const b = browser(r);
    const names = (a["paths"] as string[]).map((p) => p.split("/").pop() ?? p);
    transfer(r, `Uploading ${names.length} item${names.length === 1 ? "" : "s"}`, 8, () => {
      const target = a["directory"] ? resolve(b.state.path, str(a, "directory")) : b.state.path;
      const list = (tree[target] ??= []);
      for (const n of names) {
        if (!list.some((x) => x.name === n)) list.push({ name: n, kind: "file", size: 123_456, modified: Math.floor(Date.now() / 1000), permissions: "-rw-r--r--" });
      }
      b.list(b.state.path, false);
      b.state.notice = { text: `Uploaded ${names.join(", ")}`, failed: false, revealable: false };
    });
  },
  browser_download: (a) => {
    const r = ref(a);
    const names = a["names"] as string[];
    transfer(r, `Downloading ${names.length} item${names.length === 1 ? "" : "s"}`, 10, () => {
      browser(r).state.notice = { text: `Downloaded ${names.join(", ")} to ~/Downloads`, failed: false, revealable: true };
    });
  },
  browser_rename: (a) => {
    const b = browser(ref(a));
    const to = str(a, "to");
    if (!to || to.includes("/") || to === "." || to === "..") throw "Invalid name – no “/”, line breaks, “.” or “..”";
    const e = tree[b.state.path]?.find((x) => x.name === a["from"]);
    if (e) e.name = to;
    b.list(b.state.path, false);
    bchanged(ref(a));
  },
  browser_mkdir: (a) => {
    const b = browser(ref(a));
    const name = str(a, "name");
    if (!name || name.includes("/") || name === "." || name === "..") throw "Invalid name – no “/”, line breaks, “.” or “..”";
    (tree[b.state.path] ??= []).push({ name, kind: "directory", size: null, modified: Math.floor(Date.now() / 1000), permissions: "drwxr-xr-x" });
    tree[resolve(b.state.path, name)] = [];
    b.list(b.state.path, false);
    bchanged(ref(a));
  },
  browser_delete: (a) => {
    const b = browser(ref(a));
    const names = a["names"] as string[];
    tree[b.state.path] = (tree[b.state.path] ?? []).filter((x) => !names.includes(x.name));
    b.list(b.state.path, false);
    b.state.notice = { text: `Deleted ${names.length} item${names.length === 1 ? "" : "s"}`, failed: false, revealable: false };
    bchanged(ref(a));
  },
  browser_copy_to: (a) => transfer(ref(a), "Copying", 6, () => undefined),
  browser_cancel: (a) => {
    browser(ref(a)).state.transfer = null;
    bchanged(ref(a));
  },
  browser_dismiss_message: (a) => {
    browser(ref(a)).state.notice = null;
    bchanged(ref(a));
  },
  browser_reveal: () => undefined,
  browser_drag_begin: () => undefined,
  browser_drag_end: () => undefined,
  browser_drag_drop: () => undefined,
  browser_set_selection: () => undefined,

  dialog_get: (a) => {
    const id = Number(a["id"]);
    if (id === 31 && !joining) {
      joining = true;
      later(2500, joinRequest);
    }
    return structuredClone(dialogs.get(id)) ?? null;
  },
  dialog_answer: (a) => {
    console.info("[mock] dialog answer", a["id"], (a["answer"] as { kind: string }).kind, "items" in (a["answer"] as object) ? JSON.stringify(a["answer"]) : "");
    dialogs.delete(Number(a["id"]));
  },
};

const mcpLog = mcpLogHandlers(() => settings);

export async function mockCall<T>(cmd: string, args: Args): Promise<T> {
  await new Promise((r) => setTimeout(r, 15));
  const h = handlers[cmd] ?? fileHandlers[cmd] ?? logHandlers[cmd] ?? monitorHandlers[cmd] ?? mcpLog[cmd] ?? resetHandlers[cmd];
  if (!h) throw new Error(`[mock] unknown command ${cmd}`);
  return h(args) as T;
}

// Lock countdown and occasional drop notification demo.
window.setInterval(() => {
  if (settings.secretLockEnabled && unlockedUntil !== null && Date.now() > unlockedUntil) {
    unlockedUntil = null;
    changed();
  }
}, 1000);
