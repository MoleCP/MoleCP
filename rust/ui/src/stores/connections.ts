// Connections (ADR 0033): drafts of connections.yaml (text fields, no secrets). Rust validates
// (connections_validate), merges imports, renders and writes; this store only edits and keeps the selection.
import { defineStore } from "pinia";
import { computed, ref, watch } from "vue";
import { api, type ApiAuthKind, type ApiDraft, type LogDraft, type ConnectionDraft, type DuplicatePair, type FileScope, type MergeChoices, type ModuleDraft, type ModuleType, type SshDraft, type VersionReason } from "../lib/api";
import type { IconName } from "../components/ui/Icon.vue";
import { useOverview } from "./overview";
import { useSettings } from "./settings";

let seq = 0;
export const draftId = () => `draft-${Date.now().toString(36)}-${++seq}`;

export const aliases = (d: ConnectionDraft) => d.aliasList.map((a) => a.trim()).filter((a) => a !== "");
export const titleOf = (d: ConnectionDraft) => aliases(d)[0] ?? "(unnamed)";
export const keyList = (text: string) => text.split(",").map((s) => s.trim()).filter(Boolean);
export const moduleScope = (d: ConnectionDraft, m: ModuleDraft) => (m.scope === "inherit" ? d.scope : m.scope);
/** Teams of a module after inheritance (ADR 0063): its own (`ownTeams`), else all of the connection's – none while nobody
 *  chose them (`unassigned`, ADR 0078). */
export const moduleTeams = (d: ConnectionDraft, m: ModuleDraft): string[] => (m.unassigned ? [] : m.ownTeams ? m.teams : d.teams);
/** Is the module part of `team`'s export? Team modules whose (inherited) teams name it. */
export const moduleForTeam = (d: ConnectionDraft, m: ModuleDraft, team: string) =>
  moduleScope(d, m) === "team" && moduleTeams(d, m).includes(team);
/** A team module nobody chose teams for yet (ADR 0078) – in no single team's export. */
export const unassigned = (d: ConnectionDraft, m: ModuleDraft) => m.unassigned && moduleScope(d, m) === "team";
/** Teams side by side in the team matrix; further ones are picked from its team list. */
export const MAX_TEAM_COLUMNS = 4;
/** "All teams" on – or off: the same teams spelled out, so it no longer grows with the connection. */
export function setAllTeams(d: ConnectionDraft, m: ModuleDraft, on: boolean) {
  m.unassigned = !on && !d.teams.length;
  m.ownTeams = !on && d.teams.length > 0;
  m.teams = on ? [] : [...d.teams];
}
/** One team on or off. Without the last team the module is unassigned – never for all teams again (ADR 0063, 0078). */
export function setModuleTeam(d: ConnectionDraft, m: ModuleDraft, team: string, on: boolean) {
  const now = moduleTeams(d, m);
  if (on === now.includes(team)) return;
  const order = [...d.teams, ...now.filter((t) => !d.teams.includes(t))];
  const next = order.filter((t) => (t === team ? on : now.includes(t)));
  m.unassigned = next.length === 0;
  m.ownTeams = next.length > 0;
  m.teams = next;
}
export function copyTeams(from: ModuleDraft, to: ModuleDraft) {
  Object.assign(to, { unassigned: from.unassigned, ownTeams: from.ownTeams, teams: [...from.teams] });
}
export const hasPersonal = (d: ConnectionDraft) => d.scope === "personal" || d.modules.some((m) => moduleScope(d, m) === "personal");

/** One icon per module type – the same in the list, Connect, the panel and the Data tab (rules/00). */
export const MODULE_INFO: Record<ModuleType, { icon: IconName; title: string; hint: string }> = {
  terminal: { icon: "terminal", title: "Terminal", hint: "Interactive shell (ssh) in your terminal app" },
  files: { icon: "folder", title: "Files", hint: "SFTP file browser" },
  mount: { icon: "drive", title: "Mount", hint: "Mount a remote folder as a local folder (sshfs)" },
  database: { icon: "database", title: "Database", hint: "MySQL / PostgreSQL through a tunnel – Data tab and AI assistants" },
  forward: { icon: "transfer", title: "Port forward", hint: "Any port through the tunnel, optionally with a web address to open" },
  mcp: { icon: "sparkles", title: "MCP server", hint: "Remote MCP server for AI assistants (through MoleCP)" },
  folder: { icon: "folderLocal", title: "Local folder", hint: "A folder on this computer for AI assistants (e.g. Dropbox)" },
  api: { icon: "braces", title: "API", hint: "REST API from an OpenAPI / Swagger description for AI assistants" },
  logs: { icon: "log", title: "Logs", hint: "A server log (nginx, JSON, csv, syslog, …) or a log table – evaluated on the server, Data tab and AI assistants" },
};

/** Login kinds of an API module with their labels (ADR 0060). */
export const API_AUTH: { value: ApiAuthKind; label: string }[] = [
  { value: "none", label: "none (public)" },
  { value: "api-key", label: "API key" },
  { value: "bearer", label: "Bearer token" },
  { value: "basic", label: "Basic (user + password)" },
  { value: "digest", label: "Digest" },
  { value: "ntlm", label: "NTLM" },
  { value: "negotiate", label: "Kerberos (Negotiate)" },
  { value: "oauth-client", label: "OAuth client credentials" },
  { value: "oauth-code", label: "OAuth login in the browser" },
  { value: "oauth-device", label: "OAuth device code" },
  { value: "oidc", label: "OpenID Connect" },
  { value: "aws-sigv4", label: "AWS Signature V4" },
  { value: "oauth", label: "OAuth of the MCP server" },
];
/** Login kinds a module type offers – the MCP server's own OAuth only for MCP modules (`HttpAuth::offered`). */
export const authOptions = (mcp: boolean) => API_AUTH.filter((a) => mcp || a.value !== "oauth");
export const authLabel = (auth: string) => API_AUTH.find((a) => a.value === (auth || "none"))?.label ?? auth;

export function emptyApi(): ApiDraft {
  return {
    spec: "", auth: "none", keyIn: "", keyName: "", user: "", tokenUrl: "", authorizationUrl: "", deviceUrl: "",
    discoveryUrl: "", clientId: "", callbackPort: "", scopes: "", region: "", service: "", mtls: false, exclude: "", include: "",
    excludeFields: "",
  };
}

export function emptyLogs(): LogDraft {
  return {
    format: "json", rotated: true, pattern: "", columns: "", delimiter: "", database: "", table: "", timeField: "",
    maskIps: false, maxTransfer: "", maxTime: "", maxRows: "",
  };
}

/** AI file access of a files / mount / folder module in one line (list tooltip, overview tile). */
export function fileAiText(m: ModuleDraft): string {
  if (m.ai === "off") return "AI file access: off";
  const parts = [`AI file access: ${m.ai === "named" ? "only when named" : "automatic"}`];
  if (m.hiddenFiles) parts.push("hidden files too");
  if (m.summaries !== "general") parts.push(`summaries: ${m.summaries === "session" ? "ask each session" : m.summaries}`);
  if (m.maxAge.trim()) parts.push(`metadata ${m.maxAge.trim()} h`);
  if (m.maxFileSize.trim()) parts.push(`files up to ${m.maxFileSize.trim()} MB`);
  return parts.join(" · ");
}

/** Key of a module in this device's switches (ADR 0053, Rust `ModuleKind::device_key`): the name of a named module,
 *  ":terminal", ":files" or ":mount" for the single ones. */
export function deviceKey(m: ModuleDraft): string {
  const name = m.name.trim();
  if (name && m.type !== "terminal" && m.type !== "mount") return name;
  return `:${m.type}`;
}

/** Short description lines of a module (list tooltip, overview tiles). */
export function moduleSummary(d: ConnectionDraft, m: ModuleDraft): string[] {
  const lines: string[] = [];
  if (m.type === "database") {
    lines.push(`${m.engine === "postgresql" ? "PostgreSQL" : m.engine === "mariadb" ? "MariaDB" : m.engine === "clickhouse" ? "ClickHouse" : m.engine === "mongodb" ? "MongoDB" : m.engine === "redis" ? "Redis" : m.engine === "elasticsearch" ? "Elasticsearch" : "MySQL"} · local ${m.localPort || "–"} → ${m.target || "–"}`);
    lines.push(`Data tab: ${m.dataTab ? "yes" : "no"} · AI: ${m.ai === "auto" ? "automatic" : m.ai === "named" ? "only when named" : "off"}`);
    const rules = m.dataRules.split("\n").filter((l) => l.trim()).length;
    if (rules || m.reviewNewColumns) lines.push(`AI assistants: ${rules} table(s) / column(s) excluded${m.reviewNewColumns ? ", new ones wait" : ""}`);
    if (m.engine === "elasticsearch") lines.push(m.tls === "prefer" ? "HTTP without encryption behind the tunnel" : "HTTPS");
    else if (m.tls !== "prefer") lines.push(m.tls === "verify" ? "TLS required, certificate checked" : "TLS required");
  }
  if (m.type === "forward") {
    lines.push(`local ${m.localPort || "–"} → ${m.target || "–"}`);
    if (m.open) lines.push(`Open: ${m.open}`);
  }
  if (m.type === "mcp") {
    lines.push(m.url || "–");
    lines.push(`${m.tunnel ? `through the tunnel, local ${m.localPort || "–"}` : "direct"} · login: ${authLabel(m.api.auth)}${m.api.mtls ? " + client certificate" : ""}`);
  }
  if (m.type === "api") {
    lines.push(m.url || "–");
    lines.push(`${m.tunnel ? `through the tunnel, local ${m.localPort || "–"}` : "direct"} · login: ${API_AUTH.find((a) => a.value === (m.api.auth || "none"))?.label ?? m.api.auth}${m.api.mtls ? " + client certificate" : ""}`);
    const rules = m.api.exclude.split("\n").filter((l) => l.trim()).length;
    if (rules) lines.push(`${rules} excluded by the team`);
    const fields = m.api.excludeFields.split("\n").filter((l) => l.trim()).length;
    if (fields) lines.push(`${fields} field(s) left out of answers`);
  }
  if (m.type === "logs") {
    lines.push(m.logs.format === "table" ? `table ${m.logs.database ? `${m.logs.database}/` : ""}${m.logs.table || "–"}` : `${m.logs.format || "json"} · ${m.path || "–"}${m.logs.rotated ? " + rotated" : ""}`);
    const limits = [m.logs.maxTransfer && `${m.logs.maxTransfer} MB`, m.logs.maxTime && `${m.logs.maxTime} s`, m.logs.maxRows && `${m.logs.maxRows} rows`].filter(Boolean);
    lines.push(`AI: ${m.ai === "auto" ? "automatic" : m.ai === "named" ? "only when named" : "off"}${m.logs.maskIps ? " · IP addresses masked" : ""}${limits.length ? ` · limits ${limits.join(", ")}` : ""}`);
  }
  if (m.type === "mount") {
    lines.push(`${m.path || "/"} → ${m.mount || "(name of the folder)"}`);
    if (m.endpoint) lines.push(`on ${m.endpointHost || "–"}${m.endpointPort ? `:${m.endpointPort}` : ""}${m.endpointVia ? ` via ${m.endpointVia}` : ""}${m.endpointUser ? ` as ${m.endpointUser}` : ""}`);
  }
  if (m.type === "files") lines.push(`${m.path ? `starts in ${m.path}` : "starts in the login folder"}${m.protocol === "scp" ? " · SCP only" : ""}`);
  if (m.type === "folder") lines.push(m.path || "–");
  if (m.type === "files" || m.type === "mount" || m.type === "folder") lines.push(fileAiText(m));
  if (m.type === "terminal") lines.push("ssh in your terminal app");
  if (moduleScope(d, m) === "personal") lines.push("Personal – not in team exports");
  return lines;
}

export function emptyModule(type: ModuleType, d?: ConnectionDraft): ModuleDraft {
  const m: ModuleDraft = {
    id: draftId(), type, scope: "inherit", ownTeams: false, teams: [],
    // several teams: the module waits for a choice instead of going to all of them (ADR 0078)
    unassigned: d?.scope === "team" && d.teams.length > 1, name: "", path: "", mount: "", engine: "mysql", localPort: "", target: "",
    dataTab: true, dataRules: "", reviewNewColumns: false, tls: "prefer", sqliteProcess: "auto", cacheHours: "", clickhouseHttp: false, ai: "auto", protocol: "sftp", hiddenFiles: false, summaries: "general", maxAge: "", maxFileSize: "", open: "", url: "", tunnel: false, endpoint: false, endpointHost: "",
    endpointPort: "", endpointVia: "", endpointUser: "", endpointKey: "", endpointAuth: "inherit", endpointHostKey: "",
    api: emptyApi(),
    logs: emptyLogs(),
  };
  const used = new Set((d?.modules ?? []).map((x) => x.name));
  const unique = (base: string) => {
    let name = base;
    for (let i = 2; used.has(name); i++) name = `${base}${i}`;
    return name;
  };
  if (type === "database") Object.assign(m, { name: unique("mysql"), target: "/var/run/mysqld/mysqld.sock" });
  if (type === "forward") m.name = unique("web");
  if (type === "mcp") Object.assign(m, { name: unique("mcp"), auth: "oauth" });
  if (type === "mount") m.path = "/";
  if (type === "api") Object.assign(m, { name: unique("api"), url: "https://" });
  // a log may hold personal data (IP addresses, user names): used only when named until the user decides otherwise
  if (type === "logs") Object.assign(m, { name: unique("log"), ai: "named" });
  // not every server is a file source for AI assistants – the user turns it on per module (ADR 0037)
  if (type === "files" || type === "mount") m.ai = "off";
  if (type === "folder") Object.assign(m, { name: unique("folder"), path: "~/" });
  return m;
}

export function emptyConnection(): ConnectionDraft {
  return {
    id: draftId(), uid: "", originalName: null, aliasList: [""], group: "", teams: [], scope: "team", host: "", port: "22",
    via: "", cloud: "none", cloudRegion: "", cloudProfile: "", user: "", key: "", auth: "key", hostKey: "", jumpHost: false, forwardAgent: "unset", controlMaster: "",
    controlPath: "", controlPersist: "", ssh: emptySsh(), modules: [],
  };
}

/** No `ssh:` options set (ADR 0056). */
export function emptySsh(): SshDraft {
  return { addressFamily: "", compression: "unset", connectTimeout: "", keepalive: "", hostKeyAlgorithms: "", pubkeyAlgorithms: "", kexAlgorithms: "", ciphers: "" };
}

/** Icon of a connection without SSH (no host): local folder, API only (ADR 0060), else MCP server. */
export function hostlessIcon(d: ConnectionDraft): IconName {
  if (d.modules.some((m) => m.type === "folder")) return "folderLocal";
  return d.modules.length && d.modules.every((m) => m.type === "api") ? "braces" : "sparkles";
}

/** Wizard presets (step 1): what is preselected – everything stays editable afterwards. */
export type Preset = "server" | "jump" | "database" | "sftp" | "mcp" | "api" | "folder";
export const PRESETS: { id: Preset; icon: IconName; title: string; hint: string }[] = [
  { id: "server", icon: "server", title: "Server", hint: "SSH login, add modules" },
  { id: "jump", icon: "branch", title: "Jump host", hint: "Gateway for other connections" },
  { id: "database", icon: "database", title: "Database", hint: "MySQL / PostgreSQL via SSH" },
  { id: "sftp", icon: "folder", title: "SFTP account", hint: "Browse files – mount optional" },
  { id: "mcp", icon: "sparkles", title: "MCP server", hint: "For AI assistants" },
  { id: "api", icon: "braces", title: "API", hint: "REST API (OpenAPI / Swagger) for AI assistants" },
  { id: "folder", icon: "folderLocal", title: "Local folder", hint: "Files for AI assistants" },
];
export function fromPreset(p: Preset): ConnectionDraft {
  const d = emptyConnection();
  if (p === "server") d.modules.push(emptyModule("terminal"));
  if (p === "jump") {
    Object.assign(d, { jumpHost: true, controlMaster: "auto", controlPath: "/tmp/jp-socket-%h:%p", controlPersist: "1h" });
    d.modules.push(emptyModule("terminal"), emptyModule("files"));
  }
  if (p === "database") d.modules.push(emptyModule("database"));
  // files only: browsing and AI file access need no mount (sshfs/FUSE) – "Add module" adds one when wanted
  if (p === "sftp") d.modules.push(emptyModule("files"));
  if (p === "mcp") {
    d.port = "";
    d.modules.push({ ...emptyModule("mcp"), url: "https://" });
  }
  // ADR 0060: reached directly by its base URL, or through a tunnel when a host is entered
  if (p === "api") {
    d.port = "";
    d.modules.push(emptyModule("api"));
  }
  if (p === "folder") {
    d.port = "";
    d.modules.push(emptyModule("folder"));
  }
  return d;
}

export const useConnections = defineStore("connections", () => {
  const drafts = ref<ConnectionDraft[]>([]);
  const savedNames = ref<string[]>([]);
  const storePath = ref("");
  const teams = ref<string[]>([]);
  const selectedId = ref<string | null>(null);
  const dirty = ref(false);
  const problems = ref<Record<string, string[]>>({});
  const loaded = ref(false);
  const busy = ref(false);
  const message = ref<{ title: string; text: string } | null>(null);
  const teamFilter = ref<string>("");

  /** The drafts hold an import: the version kept by the next save says so (ADR 0082). */
  let importPending = false;
  /** A change worth an "Undo…" next to the Save button (the last import, AI proposal or restore) – cleared by the next edit
   *  that is saved. */
  const undoable = ref<VersionReason | null>(null);

  function applyPayload(p: { drafts: ConnectionDraft[]; savedNames: string[]; storePath: string; teams: string[] }) {
    drafts.value = p.drafts;
    savedNames.value = p.savedNames;
    storePath.value = p.storePath;
    teams.value = p.teams;
    dirty.value = false;
    importPending = false;
    loaded.value = true;
  }

  /** Host key field to mark (a refused host key or a known_hosts conflict led here – ADR 0050); cleared on edit. */
  const hostKeyMark = ref<{ connection: string; field: "hostKey" | "endpointHostKey" } | null>(null);
  function markHostKey(connection: string, field: "hostKey" | "endpointHostKey") {
    hostKeyMark.value = { connection, field };
  }

  /** "Compare in Versions…" of the Activity page: the Connections page opens the versions once it shows. */
  const versionsWanted = ref(false);

  /** Database module whose login to show (a denied login led here – ADR 0077); cleared once a login is chosen. */
  const loginMark = ref<{ connection: string; module: string } | null>(null);

  /** Connection to select once the drafts are loaded (opened from another tab before Connections). */
  let wantedName: string | null = null;
  /** Selects a saved connection by name – right away, or when the drafts load. */
  function show(name: string) {
    const found = drafts.value.find((d) => d.originalName === name);
    if (found) selectedId.value = found.id;
    else wantedName = name;
  }

  async function reset() {
    const keep = selected.value?.originalName ?? null;
    applyPayload(await api.connectionsDrafts());
    // keep the selected connection (drafts get new ids)
    const wanted = wantedName ?? keep;
    wantedName = null;
    const byName = wanted !== null ? drafts.value.find((d) => d.originalName === wanted)?.id : undefined;
    selectedId.value = byName ?? drafts.value.find((d) => !d.jumpHost)?.id ?? drafts.value[0]?.id ?? null;
    await validate();
  }

  let validateTimer: number | undefined;
  async function validate() {
    const checked = drafts.value;
    try {
      problems.value = await api.connectionsValidate(checked);
    } catch {
      /* keep the previous problems */
    }
    try {
      duplicates.value = await api.connectionsDuplicates(checked);
    } catch {
      /* a hint only */
    }
  }

  // connections to the same server (ADR 0086)
  const duplicates = ref<DuplicatePair[]>([]);
  /** Pairs worth a hint: the same login too, and not accepted by the user. */
  const openDuplicates = computed(() => duplicates.value.filter((p) => p.sameLogin && !p.intended));
  const pairsOf = (id: string) =>
    duplicates.value.flatMap((p) => {
      const other = p.a === id ? p.b : p.b === id ? p.a : null;
      const draft = other === null ? undefined : drafts.value.find((d) => d.id === other);
      return draft ? [{ ...p, draft }] : [];
    });
  /** "It's Intended" / "Show Hint Again" – kept on this computer by the ids of the saved connections. */
  async function setIntended(d: ConnectionDraft, other: ConnectionDraft, on: boolean) {
    try {
      await api.connectionsDuplicateIntended(d.uid, other.uid, on);
      await validate();
    } catch (e) {
      message.value = { title: "Not remembered", text: String(e) };
    }
  }
  /** The merge dialog: connection ids (`other` null = the user chooses it). */
  const merging = ref<{ keep: string; other: string | null } | null>(null);
  /** Merging works on the saved connections: edits are saved first, with problems the user fixes them first. */
  async function openMerge(d: ConnectionDraft, other: ConnectionDraft | null) {
    if (!(await saveIfValid())) {
      message.value = { title: "Save first", text: "There are unsaved changes with problems. Fix them and click Save – or Revert – then merge the connections." };
      return;
    }
    // a save gives new connections their id
    const uid = (x: ConnectionDraft) => drafts.value.find((n) => n.id === x.id)?.uid ?? "";
    const keep = uid(d);
    if (keep) merging.value = { keep, other: other ? uid(other) || null : null };
  }
  /** Throws the reason when nothing was merged. */
  async function merge(keep: string, other: string, choices: MergeChoices) {
    busy.value = true;
    try {
      applyPayload(await api.connectionsMerge(keep, other, choices));
      undoable.value = "merge";
      selectedId.value = drafts.value.find((d) => d.uid === keep)?.id ?? drafts.value[0]?.id ?? null;
      await validate();
      void useOverview().refresh();
    } finally {
      busy.value = false;
    }
  }
  watch(
    drafts,
    () => {
      window.clearTimeout(validateTimer);
      validateTimer = window.setTimeout(() => void validate(), 200);
    },
    { deep: true },
  );

  const selected = computed(() => drafts.value.find((d) => d.id === selectedId.value) ?? null);
  const jumpAliases = computed(() => drafts.value.filter((d) => d.jumpHost).flatMap(aliases));
  const allTeams = computed(() => [...new Set([...teams.value, ...drafts.value.flatMap((d) => d.teams)])].sort());
  const unassignedCount = computed(() => drafts.value.reduce((n, d) => n + d.modules.filter((m) => unassigned(d, m)).length, 0));
  const problemList = computed(() =>
    drafts.value.filter((d) => (problems.value[d.id] ?? []).length > 0).map((d) => ({ draft: d, problems: problems.value[d.id] ?? [] })),
  );

  function touch() {
    dirty.value = true;
  }

  /** Saved name of a draft (personal settings are keyed by it), null for new drafts. */
  function savedId(d: ConnectionDraft): string | null {
    return d.originalName !== null && savedNames.value.includes(d.originalName) ? d.originalName : null;
  }

  // groups – extra empty groups live in the settings (`extraCategories`)
  const settingsStore = useSettings();
  const extraGroups = computed(() => settingsStore.settings?.extraCategories ?? []);
  const allGroups = computed(() => {
    const seen: string[] = [];
    for (const d of drafts.value) if (d.group && !seen.includes(d.group)) seen.push(d.group);
    for (const e of extraGroups.value) if (!seen.includes(e)) seen.push(e);
    return seen;
  });
  const connectionsIn = (group: string) => drafts.value.filter((d) => d.group === group).map(titleOf);
  function addGroup(name: string): string | null {
    const t = name.trim();
    if (!t || allGroups.value.includes(t)) return null;
    void settingsStore.patch({ extraCategories: [...extraGroups.value, t] });
    return t;
  }
  function renameGroup(old: string, name: string) {
    const t = name.trim();
    if (!t || t === old) return;
    let changed = false;
    for (const d of drafts.value) if (d.group === old) ((d.group = t), (changed = true));
    if (changed) touch();
    const extra = [...new Set(extraGroups.value.map((e) => (e === old ? t : e)))];
    void settingsStore.patch({ extraCategories: extra });
  }
  function removeGroup(name: string) {
    if (connectionsIn(name).length) return;
    void settingsStore.patch({ extraCategories: extraGroups.value.filter((e) => e !== name) });
  }

  /** Renames a team on every connection and module (written on Save). Returns why not – `null` = done. An existing name is
   *  refused: joining two teams would hand each one the other's modules. */
  function renameTeam(old: string, name: string): string | null {
    const t = name.trim();
    if (!t || t === old) return null;
    if (allTeams.value.includes(t)) return `Team “${t}” exists already.`;
    if (!/^[A-Za-z0-9._][A-Za-z0-9._-]*$/.test(t)) return "Team names may only contain letters, digits, “.”, “_” and “-” (not at the start).";
    const swap = (list: string[]) => list.map((x) => (x === old ? t : x));
    for (const d of drafts.value) {
      d.teams = swap(d.teams);
      for (const m of d.modules) m.teams = swap(m.teams);
    }
    teams.value = swap(teams.value);
    if (teamFilter.value === old) teamFilter.value = t;
    touch();
    return null;
  }

  // jump host usage
  const usagesOfAlias = (alias: string) => drafts.value.filter((d) => d.via.trim() === alias).map(titleOf);
  const usagesOf = (d: ConnectionDraft) => aliases(d).flatMap(usagesOfAlias);

  // list operations
  function add(d: ConnectionDraft) {
    if (!d.group) {
      const current = selected.value;
      d.group = d.jumpHost ? "Jump hosts" : current && !current.jumpHost ? current.group : allGroups.value[0] ?? "";
    }
    drafts.value.push(d);
    selectedId.value = d.id;
    touch();
  }
  function duplicate() {
    const current = selected.value;
    if (!current) return;
    const copy: ConnectionDraft = JSON.parse(JSON.stringify(current));
    copy.id = draftId();
    copy.uid = "";
    copy.originalName = null;
    copy.aliasList = aliases(current).map((a, i) => (i === 0 ? `${a}-copy` : a)).slice(0, 1);
    copy.modules = copy.modules.map((m) => ({ ...m, id: draftId(), localPort: "" }));
    drafts.value.splice(drafts.value.indexOf(current) + 1, 0, copy);
    selectedId.value = copy.id;
    touch();
  }
  /** Drag and drop in the list: the draft `id` goes right before / after `target` (the file keeps this order – it
   *  is also the order of the Connect page and the menu bar). Saved with the other changes. */
  function moveDraft(id: string, target: string, after: boolean) {
    if (id === target) return;
    const from = drafts.value.findIndex((d) => d.id === id);
    if (from < 0) return;
    const [item] = drafts.value.splice(from, 1);
    const at = drafts.value.findIndex((d) => d.id === target);
    if (!item || at < 0) {
      if (item) drafts.value.splice(from, 0, item);
      return;
    }
    drafts.value.splice(after ? at + 1 : at, 0, item);
    touch();
  }
  function remove() {
    const current = selected.value;
    if (!current || usagesOf(current).length) return;
    const i = drafts.value.indexOf(current);
    drafts.value.splice(i, 1);
    selectedId.value = drafts.value[Math.min(i, drafts.value.length - 1)]?.id ?? null;
    touch();
  }

  /** Identity chosen in the Login section of a connection that is not saved yet (draft id → identity id, ADR 0030):
   *  a device setting keyed by the saved name, so it is assigned right after the save. */
  const pendingIdentities = ref<Record<string, string>>({});
  function setPendingIdentity(draftId: string, identity: string | null) {
    const next = { ...pendingIdentities.value };
    if (identity) next[draftId] = identity;
    else delete next[draftId];
    pendingIdentities.value = next;
  }

  async function save() {
    if (problemList.value.length || busy.value) return;
    busy.value = true;
    try {
      const keep = selected.value ? aliases(selected.value)[0] : null;
      const assign = drafts.value.flatMap((d) => {
        const identity = pendingIdentities.value[d.id];
        const name = aliases(d)[0];
        return identity && name ? [{ name, identity }] : [];
      });
      const before = drafts.value;
      const imported = importPending;
      applyPayload(await api.connectionsSave(drafts.value, imported));
      undoable.value = imported ? "import" : null;
      keepDraftIds(before);
      pendingIdentities.value = {};
      for (const a of assign) {
        await api.setIdentity(a.name, a.identity).catch((e) => {
          message.value = { title: `Could not set the identity of ${a.name}`, text: String(e) };
        });
      }
      selectedId.value = drafts.value.find((d) => d.originalName === keep)?.id ?? drafts.value[0]?.id ?? null;
      void useOverview().refresh();
    } catch (e) {
      message.value = { title: "Could not save connections", text: String(e) };
    } finally {
      busy.value = false;
    }
  }

  /** The saved drafts come with new ids: give each connection (and its modules, when they line up) the id it had, so
   *  the open form and module editors stay open after a save from inside them (Done, a login change – user
   *  2026-12-22). */
  function keepDraftIds(before: ConnectionDraft[]) {
    for (const n of drafts.value) {
      const old = before.find((o) => aliases(o)[0] === n.originalName);
      if (!old) continue;
      n.id = old.id;
      if (old.modules.length === n.modules.length && old.modules.every((m, i) => m.type === n.modules[i]?.type))
        n.modules.forEach((m, i) => (m.id = old.modules[i]?.id ?? m.id));
    }
  }

  /** Saves right away when every draft is valid – a module's Done and a login change apply without the Save button
   *  (user, 2026-12-22: having to click Save there was unintuitive). With problems nothing is saved; they stay marked
   *  and Save stays the way. `false` = not saved. */
  async function saveIfValid(): Promise<boolean> {
    if (!dirty.value || busy.value) return !dirty.value;
    await validate();
    if (problemList.value.length) return false;
    await save();
    return !dirty.value;
  }

  // sharing
  async function exportFile(ids: string[], scope: FileScope, suffix: string, team: string | null): Promise<string | null> {
    try {
      return await api.connectionsExport(ids, scope, suffix, team);
    } catch (e) {
      message.value = { title: "Export failed", text: String(e) };
      return null;
    }
  }

  /** A connection an AI assistant proposed and the user opened in the editor (ADR 0065, "Open in Editor…"): merged
   *  into the drafts as an unsaved change – the user reviews it and saves (or reverts) like any edit. */
  async function takeProposal() {
    if (!loaded.value) await reset();
    let taken: Awaited<ReturnType<typeof api.connectionsProposalTake>> = null;
    try {
      taken = await api.connectionsProposalTake(drafts.value);
    } catch (e) {
      message.value = { title: "Proposal not opened", text: String(e) };
    }
    if (!taken) return;
    drafts.value = taken.drafts;
    selectedId.value = taken.selected;
    touch();
    await validate();
    message.value = {
      title: "Proposal opened",
      text: `“${taken.name}” as proposed by the AI assistant is open as an unsaved change. Review and adjust it, then click Save – or Revert to drop it.`,
    };
  }

  /** Restores an earlier version (ADR 0082): saved like an edit. Unsaved drafts are replaced – the dialog asks first. */
  let restoring = false;
  async function restoreVersion(id: string) {
    restoring = true;
    busy.value = true;
    try {
      const keep = selected.value?.originalName ?? null;
      applyPayload(await api.connectionsVersionRestore(id));
      pendingIdentities.value = {};
      undoable.value = "restore";
      selectedId.value = drafts.value.find((d) => d.originalName === keep)?.id ?? drafts.value[0]?.id ?? null;
      await validate();
      void useOverview().refresh();
    } finally {
      restoring = false;
      busy.value = false;
    }
  }

  /** connections.yaml changed outside the editor (an applied AI proposal, ADR 0065; a version restored in another
   *  window, ADR 0082): reload – or warn while the user has unsaved edits, which would undo that change when saved. */
  function savedElsewhere(reason: VersionReason) {
    // the own restore: its answer brings the drafts
    if (!loaded.value || restoring || (reason === "merge" && busy.value)) return;
    undoable.value = reason;
    if (!dirty.value) {
      void reset();
      return;
    }
    message.value = {
      title: "Connections changed",
      text: `${reason === "restore" ? "An earlier version of the connections was restored" : reason === "merge" ? "Two connections were merged" : reason === "undo" ? "A change by an AI assistant was undone or applied again" : "An AI assistant's proposal was applied"} while you were editing. Saving your edits now would undo it – click Revert to load the saved connections, then edit again.`,
    };
  }

  /** Merged drafts from the import dialog – saved right away when valid. */
  async function applyImport(merged: ConnectionDraft[]) {
    drafts.value = merged;
    importPending = true;
    selectedId.value = selected.value?.id ?? drafts.value.find((d) => !d.jumpHost)?.id ?? drafts.value[0]?.id ?? null;
    touch();
    await validate();
    if (!problemList.value.length) await save();
    else message.value = { title: "Import not saved yet", text: "Some connections have problems (marked in the list). Fix them, then click Save." };
  }

  /** Pins a host key the login test saw – of the connection, or (`mount`) of the mount's own host. */
  function pin(d: ConnectionDraft, fingerprint: string, mount = false) {
    const m = mount ? d.modules.find((x) => x.type === "mount" && x.endpoint) : undefined;
    const list = keyList(m ? m.endpointHostKey : d.hostKey);
    if (!list.includes(fingerprint)) list.push(fingerprint);
    if (m) m.endpointHostKey = list.join(", ");
    else d.hostKey = list.join(", ");
    touch();
  }

  return {
    drafts, savedNames, storePath, selectedId, selected, dirty, problems, problemList, loaded, busy, message, moveDraft,
    hostKeyMark, markHostKey, loginMark, versionsWanted,
    jumpAliases, allGroups, allTeams, teamFilter, unassignedCount, renameTeam,
    duplicates, openDuplicates, pairsOf, setIntended, merging, openMerge, merge,
    reset, show, validate, touch, saveIfValid, savedId, pendingIdentities, setPendingIdentity, connectionsIn, addGroup, renameGroup, removeGroup, usagesOfAlias, usagesOf, add,
    duplicate, remove, save, exportFile, applyImport, takeProposal, savedElsewhere, restoreVersion, undoable, pin,
  };
});
