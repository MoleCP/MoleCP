// Typed wrappers around the Tauri commands – the only way the UI talks to the engine (25-rust.md → Tauri rules:
// the frontend never starts processes, reads files or sees secrets; it calls these commands and listens to events).
//
// ─── COMMAND CONTRACT ────────────────────────────────────────────────────────────────────────────────────────────
// Command names are snake_case, argument and result fields camelCase (serde rename_all = "camelCase").
// `server` = server id (first alias). `sftp` selects the SFTP endpoint (`<id>-sftp`) instead of the server's own login.
// Errors: commands reject with a string (user-facing: cause + next step). Saved secrets are NEVER returned.
//
// App / windows
//   app_info                                         → AppInfo (version, os, build time, appearance)
//   event "appearance" "system"|"light"|"dark"       → recolor the window (Settings → General → Appearance)
//   open_main_window      { tab?: MainPage, section?: SourcesSection } → void (hides the panel, shows + focuses main window)
//   open_settings         { tab?: SettingsTab } → void (window "settings", loads #/settings/<tab>)
//   mount_folder_open                                → void   (mount folder in the Finder / file manager)
//   open_host_key_pin     { host? | server?, sftp? }  → void (Connections, host key field marked – ADR 0050)
//   open_browser          { server, sftp }           → void   (window "browser-<alias>", loads #/browser/<id>[/sftp];
//                                                              server "<id>+<name>" = a named files module, ADR 0048)
//   set_file_module_settings { server, module, identity, path, ai } → void (your settings of a files / mount module)
//   quit_app                                         → void
//   panel_set_height      { height }                 → void   (panel window sizes to its content, ADR 0012)
//   copy_text             { text }                   → void   (system clipboard)
//   diagnostics_copy                                 → string (status text, e.g. "Copied – paste it into your support request")
//
// Overview (Connect tab, panel) – full state; refetch on `stateChanged` / `status` events
//   overview                                         → Overview
//   connect_topology                                 → TopologyView (connection map; status joined from overview)
//   tunnel_connect        { server }                 → void
//   tunnel_disconnect     { server }                 → void
//   tunnels_connect       { servers: string[] }      → void   ("Connect all" of a group)
//   tunnels_disconnect_all                           → void
//   network_run_stop                                 → void   (ADR 0071: what still comes back after a network change stops)
//   group_connect         { group, rest? }           → void   (starts a favorite top to bottom and opens its windows –
//                                                              ADR 0074; rest = only the windows of what was not up)
//   group_cancel          { group }                  → void   (stops the logins still to come)
//   group_show            { group, entry? }          → void   (opens / focuses the windows of what is up)
//   group_switch          { group, entry, on }       → void   (connects / ends one member)
//   group_disconnect      { group }                  → void
//   ai_access             { ids: string[] }          → void   (AI access of log / file sources, one after another – ADR 0066)
//   ai_end_access         { ids: string[] }          → void
//   ai_end_connection     { connection }             → void   (an assistant's access for its task – ADR 0076)
//   ai_ask_again          { connection }             → void   (refusals of a connection are forgotten – ADR 0087)
//   ai_block              { connection, blocked }    → void   (this device only)
//   ai_end_all                                       → void   (every log / file source AI assistants can read now)
//   terminal_open         { server }                 → void   (log in via the app, then open the terminal app)
//   terminal_close        { server }                 → void   (close the terminal connection, keep mounts)
//   terminals_close_all                              → void
//   mount                 { server }                 → void
//   unmount               { server }                 → void   (also cancels a mount waiting for the key)
//   unmount_all                                      → void
//   mount_open_folder     { server }                 → void   (Finder / file manager)
//   upload_choose         { server }                 → void   (native open panel in Rust, then upload to sftp.path)
//   upload_paths          { server, paths: string[] } → void  (paths from the OS drag & drop event)
//   activate_first_search_result { query }           → void   (panel: Return switches the first match)
//   set_port              { server, index, text }    → void   (personal local port; "" = forward off)
//   reset_port            { server, index }          → void
//   set_sftp_user         { server, text }           → void   ("" = default)
//   set_identity          { server, identity }       → void   (null = connection login / default identity)
//   set_mount_text        { server, text }           → void   ("" = default)
//   reset_sftp            { server }                 → void
//   set_connect           { servers: string[], on }  → void   (Connect selection, ADR 0021; clears module switches)
//   set_module            { server, module, on }     → void   (module switch on this device, ADR 0053;
//                                                               module = deviceKey – name, ":terminal", ":files", ":mount")
//   log_read              { server, channel: LogChannel } → LogText
//   lock_now                                         → void   (forget in-memory secrets)
//   known_hosts_remove    { server, sftp, name }     → void   (ssh-keygen -R, ADR 0023)
//
// Favorites
//   favorite_create       { name, server? }          → FavoriteGroup
//   favorite_rename       { group, name }            → void
//   favorite_delete       { group }                  → void
//   favorite_order        { groups }                 → void   (every group id once, drag and drop on the Connect page)
//   favorite_put          { group, entry, open?, index? } → FavoriteGroup (adds an entry, or changes window / place)
//   favorite_remove       { group, entry }           → FavoriteGroup
//   favorite_entries_order { group, entries }        → FavoriteGroup (every entry once)
//   favorite_windows      { group, windows }         → FavoriteGroup
//   favorite_duplicate    { group }                  → FavoriteGroup
//
// Connections (connections.yaml editor – drafts live in the UI, Rust validates/renders/writes)
//   connections_drafts                                       → DraftsPayload
//   connections_validate  { drafts: ConnectionDraft[] }      → Record<draftId, string[]>  (problems that block saving)
//   connections_save      { drafts: ConnectionDraft[], imported } → DraftsPayload  (writes connections.yaml, applies renames;
//                         imported = the drafts hold an import – names the version kept, ADR 0082)
//   connections_duplicates { drafts }                        → DuplicatePair[]  (drafts to the same server, ADR 0086)
//   connections_duplicate_intended { a, b, on }              → void  (saved connections by uid; on this computer only)
//   connections_merge_preview { keep, other, choices }       → MergePreview  (saved connections by uid; changes nothing)
//   connections_merge     { keep, other, choices }           → DraftsPayload  (closes `other`, saves, settings follow)
//   connections_versions                                     → ConnectionVersions  (states before each change, newest first)
//   connections_version_diff    { id }                       → VersionComparison  (what restoring it would change now)
//   connections_version_restore { id }                       → DraftsPayload  (saved like an edit, undoable the same way)
//   connections_import_pick                                  → ImportPick  (native open panel; either format, checked)
//   connections_import_review { drafts, scope, team, blocks } → ReviewEntry[]  (what importing the blocks would do)
//   connections_import_apply  { drafts, scope, team, blocks, decisions } → ConnectionDraft[]  (merged; saved by the UI)
//   connections_export    { ids, scope, suffix, team }       → string | null  (saved connections; native save panel;
//                         team = only that team's modules in a team export – ADR 0063)
//   choose_key_file                                  → string | null  (native panel in ~/.ssh, "~/…" path)
//   ssh_config_read                                  → SshConfigRead  (~/.ssh/config + includes – only on the user's click, ADR 0055)
//   ssh_config_blocks     { candidates, choices }    → string[]  (connection blocks for the import review)
//   list_ssh_keys                                    → string[]  ("~/.ssh/<name>" with a .pub next to it – only on the user's click, ADR 0055)
//   login_test_start      { draft: ConnectionDraft, drafts: ConnectionDraft[] } → void   (progress: Status{server:"login-test:<draftId>"})
//   login_test_result     { draftId }                → LoginTestResult
//
// Database logins (personal, password only in the secret store)
//   database_login_test   { server, login: DatabaseLoginInput, password: string | null } → DatabaseLoginTest
//   open_database_login   { source }                 → void   (main window, Connections → the module → Your settings)
//   database_login_save   { login: DatabaseLoginInput, password: string | null, assignTo?: string } → DatabaseLogin
//                         (password null = unchanged; sent to Rust once, never returned)
//   database_login_delete { id }                     → void
//   database_login_assign { server, login: string | null } → void   (null = SSH user)
//
// File sources for AI assistants (ADR 0037, AI Assistants → Sources → File Sources) – metadata only, file content never reaches the UI
//   file_sources                                     → FileSourcesView
//   file_source_access    { id }                     → string   (login + metadata refresh when older than the limit)
//   file_source_end_access { id }                    → FileSourcesView
//   file_source_refresh   { id, checksums }          → string   (forced; checksums = "Index with checksums")
//   file_source_clear     { id }                     → FileSourcesView
//   file_source_clear_summaries { id }               → FileSourcesView
//   file_source_entries   { id, filter, summaries }  → FileEntryView[]  (≤ 500)
//   choose_folder                                    → string | null  (native folder panel, "~/…" – folder module)
//   General settings: settings_patch { fileCatalogMaxAgeHours, fileReadMaxMb, fileSummaries } (AI Assistants → Access); modules override them
//   catalog_clear_all                                → void   (database catalogs, MCP table lists, file catalogs)
//   event "files-changed" {}                         → reload (access, walk, summaries changed)
//
// MCP activity log (ADR 0040, the Activity tab) – requests and outcome of AI assistant tool calls, never answers
//   mcp_log_state                                    → McpLogState  (settings, live entries, day files)
//   mcp_log_day           { day, filter?, before?, limit? } → McpLogEntry[]  (finished entries of a day the filter shows, newest first, ≤ 1000)
//   mcp_log_overview      { day }                    → ActivityOverview  (a day at a glance – ADR 0087)
//   mcp_log_change        { id, day? }               → ActivityChange  (an applied proposal: before / after, can it be undone)
//   mcp_log_undo          { id, day?, again }        → ActivityChange  (undo / apply again – saved like an edit, a version is kept)
//   mcp_log_delete                                   → McpLogState  (every day file + finished entries in memory)
//   mcp_log_open_folder                              → void
//   activity_window_open                             → void   (the activity in its own window, #/activity)
//   page_window_open      { page }                   → void   (a sidebar page in its own window, #/page/<page>; not data/activity)
//   Settings: settings_patch { mcpLogEnabled, mcpLogDays }
//   event "mcp-log" { entries: McpLogEntry[] }       → changed entries (started / details / finished), ≤ 10/s
//
// Update check (ADR 0057, Settings → General → Version, panel header)
//   update_state                                     → UpdateView | null
//   update_check_now                                 → void   (result as event "app-update")
//   open_update           { target: "download" | "release" } → void   (URL from Rust's state, opens the browser)
//   open_update_window                               → void   (the What's new window, focused)
//   update_popup_get                                 → boolean (setting updatePopup)
//   update_popup_set      { on }                     → void   (setting updatePopup – the What's new window may not
//                                                              call settings_patch)
//   Settings: settings_patch { updateCheck, updatePopup }
//   event "app-update" UpdateView                    → checking / result / error changed
//
// Monitor (ADR 0058, Monitor tab; Settings → General → Monitor, AI Assistants → Access → Monitor)
//   monitor_state                                    → MonitorView
//   monitor_draft         { id: string | null }      → CheckDraft   (null = a new check's form)
//   monitor_dependencies                             → DependencyOption[]   (modules a check can depend on)
//   monitor_save          { draft, secret: string | null } → string (id; secret null keeps the saved value)
//   monitor_test          { draft, secret }          → MonitorTestResult (runs once, nothing saved)
//   monitor_delete        { id }                     → void   (also its saved login value)
//   monitor_order         { ids }                    → void   (every check id once, drag and drop on the Monitor page)
//   monitor_set_active / monitor_set_notify { id, active | enabled } → void
//   monitor_set_mcp       { id, access: "off" | "status" | "content" } → void
//   monitor_mute          { id, minutes: number | null } → void
//   monitor_check_now     { id: string | null }      → void   (null = every active check)
//   monitor_message_text  { id, seq }                → string | null (page text of a message's last time, lines kept;
//                                                       null = no answer or dropped to save memory)
//   monitor_open_page     { id }                     → void   (the check's URL in the browser – from Rust, {port} resolved)
//   monitor_export        { ids }                    → string | null (saved path; null = cancelled)
//   monitor_import_pick                              → MonitorImportReview | null
//   monitor_import_apply  { ids }                    → number (new checks start paused)
//   monitor_folder_save   { folder: MonitorFolderView } → string (id; id "" = a new folder, added last)
//   monitor_folder_delete { id }                     → void   (its checks stay, without a folder)
//   monitor_folder_order  { ids }                    → void   (every folder id once)
//   monitor_move          { ids, folder: string | null } → void (checks into a folder, after its others; null = none)
//   monitor_folder_set_active { id, active }         → void   (pause / resume every check of the folder)
//   monitor_folder_mute   { id, minutes: number | null } → void
//   monitor_folder_check_now { id }                  → void   (the folder's active checks)
//   event "monitor" MonitorView                      → a check ran / changed
//
// Reset (ADR 0039, Settings → General → Reset)
//   reset_preview         { level: "cache" | "all" } → ResetPreview  (what exists now, with sizes)
//   reset_run             { level }                  → ResetResult   ("all": ends every connection first, freezes the
//                                                      settings and quits the app ~1.5 s later when nothing failed)
//   reset_quit                                       → void   (after an "all" reset that reported errors)
//
// SSH export (Servers → SSH Export)
//   export_state          { filter? }                → ExportState
//   set_export_selection  { servers: string[], on }  → void
//   export_use_connect_servers                       → void
//   export_save                                      → string  (message for the "Saved" alert)
//
// Settings (field names = engine settings.rs; UI-only state in `ui`)
//   settings_get                                     → Settings
//   settings_patch        { patch: Partial<Settings> } → Settings  (applied immediately; `ui` keys are merged)
//   settings_status                                  → SettingsStatus  (derived: errors, tool paths found, MCP setup)
//   settings_choose_path  { field: PathField }       → Settings  (native panel, sets the field)
//   open_login_items                                 → void   (macOS System Settings → Login Items)
//   catalog_update_all                               → void
//   mcp_setup             { client: McpClientRow.id }  → void  (copies the command / opens the link / adds the entry)
//   requirements                                     → Requirement[]
//   requirement_action    { id }                     → void
//   requirement_terminal  {}                         → void   (empty terminal window with the login shell)
//   pin_retries                                      → PinRetries
//   pin_retries_check                                → PinRetries  (fido2-token -I, only while no login runs)
//
// Secrets (Keychain / Secret Service) – names only, never values
//   secrets_status                                   → SecretsStatus  (entries null until read in this app run)
//   secrets_show_entries                             → SecretsStatus  (may trigger the keychain prompt)
//   secret_remove         { account }                → SecretsStatus
//   secrets_remove_all                               → SecretsStatus
//   secrets_master_key                               → { key }  (ADR 0043: after Touch ID / confirmation – the only
//                                                                secret the UI ever receives; never stored or logged)
//   secrets_recover       { key }                    → SecretsStatus  (key must open the existing secrets file)
//   secrets_discard                                  → SecretsStatus  (only while the file cannot be read)
//   secrets_set_password  { password, mode, current } → SecretsStatus  (ADR 0059: sets / changes the unlock password;
//                                                                mode keychainOrPassword | password; current = old
//                                                                password when one is set, else owner check)
//   secrets_set_mode      { mode, current }          → SecretsStatus  (keychain removes the password slot)
//   secrets_unlock                                   → SecretsStatus  (asks the unlock password in its dialog)
//
// File browser (window #/browser/<id>[/sftp]) – every command takes { server, sftp }
//   browser_state                                    → BrowserState
//   browser_connect / browser_disconnect             → void
//   browser_navigate      { path }                   → void   (absolute, "~", or relative to the current folder)
//   browser_up / browser_back / browser_refresh      → void
//   browser_open          { name }                   → void   (folder: navigate; file: download to temp + open)
//   browser_upload_choose { directory? }             → void   (native panel)
//   browser_upload_paths  { paths, directory? }      → void   (OS drop; directory = folder row it was dropped on)
//   browser_download      { names }                  → void   (native folder panel)
//   browser_rename        { from, to }               → void   (Rust checks SFTPPath.isSafeName)
//   browser_mkdir         { name }                   → void
//   browser_delete        { names }                  → void   (the UI confirms first)
//   browser_copy_to       { names, target: BrowserRef } → void (server to server via temp folder)
//   browser_cancel                                   → void   (cancel queue)
//   browser_dismiss_message                          → void
//   browser_reveal                                   → void   (show the last download in Finder / file manager)
//   browser_drag_begin    { names }                  → void   (in-app drag starts – nothing is downloaded)
//   browser_drag_end                                 → void   (source's dragend: forget an undropped drag)
//   browser_drag_drop     { directory? }             → void   (drop without paths here: copy the drag from the other browser)
//   browser_set_selection { names }                  → void   (so the copy targets / panel can show counts)
//
// Dialogs (window #/dialog/<id>; askpass, touch notice, host key, MCP approval, overwrite)
//   dialog_get            { id }                     → Dialog | null  (null = answered/expired → close window)
//   dialog_answer         { id, answer: DialogAnswer } → void
//
// Events: Tauri event "engine", payload EngineEvent (engine/src/events.rs, serde tag "kind", camelCase):
//   stateChanged | status{server} | log{server,channel} | touch{active,text} | alert{title,message} | dialog{id}
//   | progress{id,done,total}
// ──────────────────────────────────────────────────────────────────────────────────────────────────────────────────

import type { SavedDataTabs } from "./api-data";
import { call, listenEngine } from "./backend";

// ---------- App ----------
export type Os = "macos" | "linux" | "windows";
/** Settings → General → Appearance: light/dark windows; system = follow the OS (default). */
export type Appearance = "system" | "light" | "dark";
/** Pages of the main window's sidebar (ADR 0061) – the ids `open_main_window` accepts. */
export type MainPage =
  | "connect"
  | "data"
  | "monitor"
  | "activity"
  | "glossary"
  | "catalog"
  | "sources"
  | "access"
  | "connections"
  | "export"
  | "requirements";
/** Sources page (AI Assistants): remote MCP servers, APIs, file sources. */
/** "review" = everything waiting for the user's review across remote servers and APIs (To Review). */
export type SourcesSection = "review" | "remote" | "apis" | "files" | "logs";
/** Settings window (ADR 0061): app behavior only. */
export type SettingsTab = "general" | "logins" | "network" | "tools";

/** Update check (ADR 0057): newer regular GitHub release than this build. Links stay in Rust (`open_update`). */
export interface UpdateView {
  /** Built without the update check (MOLECP_UPDATE_CHECK=off, ADR 0057 addendum): only a note in Settings */
  offInBuild: boolean;
  /** This build's package version ("0.13.0") */
  current: string;
  checking: boolean;
  /** Local time of the last successful check */
  checkedAt: string | null;
  error: string | null;
  available: UpdateAvailable | null;
}
export interface UpdateAvailable {
  version: string;
  /** The file for this computer – null: the release has none, only the release page is offered */
  fileName: string | null;
  /** "macOS", "Linux (AppImage, x86_64)" … */
  platform: string | null;
  installHint: string | null;
  /** macOS: Terminal command that takes the new copy out of quarantine – shown to copy, never run by the app */
  quarantineCommand: string | null;
  /** Release notes of every newer release, newest first – plain blocks, rendered as text (never HTML) */
  notes: ReleaseNotes[];
}
export interface ReleaseNotes {
  version: string;
  /** "2026-12-18" */
  published: string | null;
  blocks: NoteBlock[];
}
export interface NoteBlock {
  kind: "heading" | "item" | "paragraph";
  /** List items: 0 = top level */
  depth: number;
  spans: NoteSpan[];
}
export interface NoteSpan {
  kind: "text" | "bold" | "code";
  text: string;
}

export interface AppInfo {
  version: string;
  os: Os | string;
  /** Build time for Settings → Version ("7.0 (2026-11-21 14:03)"), may be empty in dev builds. */
  buildTime?: string;
  appearance?: Appearance;
}

// ---------- Connection map (plan 2026-12-connection-map.md; molecp_core::topology) ----------
export type TopologyKind = "this" | "cloud" | "jump" | "server" | "endpoint" | "database" | "forward" | "mcp" | "mount" | "folder";
export type TopologyEdge = "ssh" | "cloud" | "sftp" | "forward" | "url" | "local";
/** One node of the map – a tree: every node has one parent (null only for "@this"). */
export interface TopologyNode {
  /** Connection name, tunnel key `<server>+<module>`, `<server>:mount`, `<server>-sftp`, `@cloud:…`, `@this`. */
  key: string;
  kind: TopologyKind;
  label: string;
  /** Host, `→ target`, URL or path. */
  detail: string;
  parent: string | null;
  edge: TopologyEdge;
  /** Hop depth; servers in `serversColumn`, targets in the column after it. */
  column: number;
  group: string;
  /** Server id (overview) the node belongs to. */
  server: string | null;
  /** Local port of a forward. */
  port: number | null;
}
export interface TopologyView {
  nodes: TopologyNode[];
  serversColumn: number;
}

/** Several tunnels that dropped together (`molecp_engine::drops`). */
export interface DropGroup {
  /** "Connection through FinanceJump lost" */
  title: string;
  /** The cause as far as it is known. */
  cause: string;
  /** Tunnel keys `<server>+<module>`. */
  keys: string[];
}

// ---------- Overview ----------
export interface TunnelStatus {
  state: "disconnected" | "connecting" | "connected" | "failed";
  /** Progress ("2/2 stats1 (via SalesJump)") or failure text. */
  message?: string;
  /** Grey note of a faded failure while disconnected ("Last attempt failed at 14:32: …"). */
  note?: string | null;
}
export interface MountStatus {
  state: "unmounted" | "busy" | "mounted" | "failed";
  message?: string;
  /** Waiting for the security key to be plugged in (button shows "Cancel"). */
  waitingForKey: boolean;
  /** Being mounted again after a lost connection (button shows "Cancel"). */
  reconnecting: boolean;
  /** Unix seconds of the next automatic attempt while the remount waits – shown as a countdown after `message`. */
  retryAt?: number | null;
  /** Grey note of a faded failure while unmounted. */
  note?: string | null;
}
export interface SessionStatus {
  state: "idle" | "connecting" | "ready" | "failed";
  message?: string;
  /** Grey note of a faded failure. */
  note?: string | null;
  /** A terminal uses the master (button green). */
  terminalReady: boolean;
  /** A terminal asked for this login or failed (status text "Terminal: …" is shown only then). */
  terminalRequested: boolean;
}
export type BrowserConnState = "idle" | "connecting" | "ready" | "disconnected";
export interface UploadStatus {
  state: "uploading" | "done" | "failed";
  message: string;
}
export interface KnownHostConflict {
  server: string;
  sftp: boolean;
  /** Host name as in known_hosts ("[host]:port"). */
  name: string;
  /** Fingerprints known_hosts has for it. */
  known: string[];
}
/** SQL dialect the UI works with – MariaDB is "mysql" here (ADR 0051). */
export type DatabaseEngine = "mysql" | "postgresql" | "clickhouse" | "sqlite" | "mongodb" | "redis" | "elasticsearch";
/** Engine as connections.yaml names it (the editor): MariaDB has its own name. */
export type DraftEngine = DatabaseEngine | "mariadb";
export interface CopyItem {
  title: string;
  value: string;
}
export interface ForwardView {
  index: number;
  label: string;
  target: string;
  /** Port from connections.yaml. */
  defaultPort: number | null;
  /** Current personal value ("" = forward off). */
  portText: string;
  engine: DatabaseEngine | null;
  /** Database source id (ADR 0031: server id for the first database, "<server>/<forward>" for further ones). */
  source: string | null;
  /** Client command / JDBC / URL (no password); empty without a local port. */
  copyItems: CopyItem[];
  /** Module the forward comes from (ADR 0033). */
  kind: "database" | "forward" | "mcp";
  /** forward: http/https address of "Open". */
  open: string | null;
  /** Own tunnel of the module (ADR 0033): key `<server>+<module>`, state, log available. */
  key: string;
  tunnel: TunnelStatus;
  hasLog: boolean;
  /** Switched off on this device (ADR 0053): not in Connect / the menu bar, no tunnel. */
  off: boolean;
  /** The database denied the login when its tables were read (ADR 0077). */
  loginIssue: "missing" | "password" | "rejected" | null;
}
export interface SftpView {
  hostName: string;
  port: number | null;
  path: string;
  /** `sftp.host` set (own endpoint – own known_hosts conflicts). */
  ownHost: boolean;
  auth: "key" | "password";
  user: string;
  defaultUser: string;
  mountText: string;
  defaultMount: string;
  /** Resolved mount point, null if invalid. */
  mountPath: string | null;
}
/** A files or mount module with your settings for it (ADR 0048). */
export interface FileModuleView {
  /** "files" (the unnamed files module), a files module's name, or "mount". */
  key: string;
  /** Named files module – its own browser button. */
  named: boolean;
  mount: boolean;
  /** What open_browser / the browser commands take as `server` ("<id>+<name>" for a named module). */
  serverRef: string;
  scp: boolean;
  browser: BrowserConnState | null;
  defaultPath: string;
  /** Your settings: identity id ("" = the connection's login), path, AI access. */
  identity: string;
  path: string | null;
  ai: "auto" | "named" | "off" | null;
  defaultAi: "auto" | "named" | "off";
  /** Logs in through its own alias (your login differs from the connection's). */
  ownLogin: boolean;
  user: string;
  /** Switched off on this device (ADR 0053): no button in Connect / the menu bar. */
  off: boolean;
}
export interface ServerView {
  id: string;
  displayName: string;
  group: string;
  host: string;
  proxy: string | null;
  forwards: ForwardView[];
  /** Files and mount modules with your settings (ADR 0048). */
  fileModules: FileModuleView[];
  /** Has forwards at all. */
  canForward: boolean;
  /** At least one forward with a valid local port. */
  hasTunnel: boolean;
  inConnect: boolean;
  /** Identity assigned in the personal settings; null = connection login / default identity. */
  identity: string | null;
  /** User name the login sends (local user name when none is configured). */
  sshUser: string;
  sftp: SftpView | null;
  tunnel: TunnelStatus;
  mount: MountStatus;
  session: SessionStatus;
  browser: { ssh: BrowserConnState | null; sftp: BrowserConnState | null };
  upload: UploadStatus | null;
  logs: { tunnel: boolean; mount: boolean };
  knownHostConflicts: KnownHostConflict[];
  /** Offered as jump host (ADR 0033). */
  jumpHost: boolean;
  /** Personal connection (not in team exports). */
  personal: boolean;
  /** Team tags (ADR 0033) – the panel's team filter. */
  teams: string[];
  /** Modules with own teams (ADR 0063): device key → teams; the others are for every team of the connection. */
  moduleTeams: Record<string, string[]>;
  /** Device keys of the modules switched off on this device (ADR 0053) – `deviceKey` in stores/connections. */
  modulesOff: string[];
  /** Log and file sources AI assistants may read, with their access (ADR 0066) – module rows in Connect and the panel. */
  ai: AiSourceView[];
  /** Buttons of the row: one per module (switched-off modules left out). */
  /** filesNote: why a files module has no browser (protocol scp – no SFTP); shown on a disabled button. */
  modules: { terminal: boolean; files: boolean; filesNote: string | null; mount: boolean };
}
/** A log or file source as a module row (ADR 0066): access like a tunnel – off, busy (logging in), on. */
export interface AiSourceView {
  /** `log:<connection>/<module>`, `files:<connection>[/<name>|/mount]`. */
  id: string;
  kind: "logs" | "files";
  /** Log module name / file module key (`files`, `mount`, a name). */
  module: string;
  /** Device key of the module (ADR 0053 / 0063). */
  deviceKey: string;
  /** The log file / the remote start folder ("" = login folder). */
  target: string;
  state: "off" | "busy" | "on";
  message: string | null;
  /** Favorite member entry `<connection>:ai:<kind>/<module>`. */
  entry: string;
}
export interface FavoriteGroup {
  id: string;
  name: string;
  /** Member entries in the order they start (`lib/favorites.ts`). */
  serverIDs: string[];
  /** Entries whose window opens after connecting (ADR 0074) – terminal / file browser entries always open theirs. */
  open: string[];
  openWindows: OpenWindows;
}
/** When a favorite opens its windows: all at the end, each as soon as it connects, only by click. */
export type OpenWindows = "together" | "each" | "manual";
/** A favorite that is starting: these entries wait for their turn. */
export interface FavoriteRun {
  group: string;
  waiting: string[];
}
export interface TouchNotice {
  /** "Touch your security key" or the hop text ("1/2 Jump host SalesJump – then stats1"). */
  text: string;
}
export interface LockState {
  enabled: boolean;
  minutes: number;
  /** Saved values need the unlock – also with the timeout lock off, after “Lock”. */
  locked: boolean;
  /** Seconds until the unlocked secrets are forgotten; null = locked, or the timeout lock is off. */
  remainingSeconds: number | null;
  /** ADR 0059: unlocking after the lock asks the unlock password (mode keychainOrPassword). */
  withPassword?: boolean;
}
export interface Overview {
  /** Default user (default identity) – may be "". */
  user: string;
  identities: { id: string; title: string; isDefault: boolean }[];
  loadError: string | null;
  /** Servers exist in connections.yaml at all (else "No connections yet"). */
  hasServers: boolean;
  /** All non-jump servers in yaml order (UI groups/filters them). */
  servers: ServerView[];
  /** Connections without host → device keys of their modules switched off on this device (ADR 0053 addendum). */
  localModulesOff: Record<string, string[]>;
  /** Group order (yaml order of first appearance). */
  groups: string[];
  favorites: FavoriteGroup[];
  favoriteRuns: FavoriteRun[];
  connectionBlocker: string | null;
  mountBlocker: string | null;
  counts: { activeTunnels: number; mounted: number; terminalsReady: number; readyMasters: number; aiOpen: number };
  lock: LockState;
  touch: TouchNotice | null;
  mcpEnabled: boolean;
  /** MCP access on – the live activity needs no log files (ADR 0040 addendum 2026-11-30) */
  activityEnabled: boolean;
  terminalAppName: string;
  /** A connection ticked for Connect logs in with a security key: is one plugged in? null = none needs one (ADR 0071). */
  securityKey: { present: boolean } | null;
  /** Connections coming back after a network change (ADR 0071) – the panel's banner; null = none (any more). */
  networkRun: NetworkRun | null;
  /** Module tunnels (`<server>+<module>`) / mounts (`<server>:mount`) that came up, newest first (ADR 0071). */
  recent: RecentUse[];
  /** Module tunnels that dropped while the saved values are locked and come back after the unlock (`unlockAndReconnect`). */
  waitingForUnlock: string[];
  /** Tunnels that dropped together and are all still down – one Attention row for all (ADR 0020 addendum 3). */
  dropGroups: DropGroup[];
  /** How often AI assistants ask (ADR 0076). */
  aiAskMode: AskMode;
  /** Access AI assistants have for a task (empty with "Ask once"). */
  aiGrants: AiGrantView[];
  /** Connections blocked for AI assistants on this computer. */
  aiBlocked: { connection: string; since: number }[];
}
export interface AiGrantView {
  connection: string;
  client: string;
  titles: string[];
  /** Something the assistant opened is closed with the end of its access. */
  closes: boolean;
  /** Unix seconds – assistants that do not report the end of a task. */
  until: number | null;
}
export interface NetworkRun {
  done: number;
  failed: number;
  total: number;
  /** Tunnel key or server id coming up right now. */
  current: string | null;
}
export interface RecentUse {
  entry: string;
  /** Unix seconds */
  at: number;
}
/** Settings → General → Menu bar panel (ADR 0071). */
export interface PanelSettings {
  /** "Recent" rows (0 = none, at most 5). */
  recent: number;
  copyButton: boolean;
  lockKey: boolean;
  aiRunning: boolean;
  networkBanner: boolean;
  /** The menu bar / tray icon also shows Monitor outages and a dropped tunnel that waits for the unlock. */
  statusIcon: boolean;
  /** Global shortcut (Tauri accelerator, e.g. "Alt+CommandOrControl+M"); "" = none. */
  hotkey: string;
}
export type LogChannel = "tunnel" | "mount" | "session" | "browse";
export interface LogText {
  title: string;
  text: string;
}

// ---------- Servers editor ----------
export type ModuleType = "terminal" | "files" | "mount" | "database" | "forward" | "mcp" | "folder" | "api" | "logs";
/** Login of an API module (ADR 0060) – Rust `HttpAuth::as_str`. */
export type ApiAuthKind =
  | "none" | "api-key" | "bearer" | "basic" | "digest" | "ntlm" | "negotiate"
  | "oauth-client" | "oauth-code" | "oauth-device" | "oidc" | "aws-sigv4"
  /** MCP modules only: the server's own OAuth (discovery + dynamic client registration). */
  | "oauth";
/** API module fields (ADR 0060); base URL, tunnel and local port are the draft's `url`, `tunnel`, `localPort`. */
export interface ApiDraft {
  /** URL, path on the API (/openapi.json) or "file". */
  spec: string;
  auth: ApiAuthKind | "";
  keyIn: "" | "header" | "query" | "cookie";
  keyName: string;
  user: string;
  tokenUrl: string;
  authorizationUrl: string;
  deviceUrl: string;
  discoveryUrl: string;
  clientId: string;
  /** Browser logins: the fixed port of the redirect URI http://localhost:<port>/callback ("" = any free port). */
  callbackPort: string;
  /** Separated by spaces or commas. */
  scopes: string;
  region: string;
  service: string;
  mtls: boolean;
  /** Team rules, one per line. */
  exclude: string;
  include: string;
  /** Fields left out of answers for AI assistants (ADR 0083), one per line. */
  excludeFields: string;
}
/** Log module fields (ADR 0062); name, file path and AI access are the draft's `name`, `path`, `ai`. Empty = not set. */
export interface LogDraft {
  format: "json" | "logfmt" | "csv" | "pattern" | "text" | "table" | "";
  /** Rotated files (access.log.1, .2.gz) too. */
  rotated: boolean;
  pattern: string;
  /** csv column names, separated by commas ("" = the file's first line). */
  columns: string;
  delimiter: "comma" | "semicolon" | "tab" | "pipe" | "";
  /** table: the database module and the table. */
  database: string;
  table: string;
  timeField: string;
  maskIps: boolean;
  /** Overrides of the general limits, whole numbers ("" = AI Assistants → Access). */
  maxTransfer: string;
  maxTime: string;
  maxRows: string;
}
/** A preset of the log module form – fills the generic settings (`log_presets`). */
export interface LogPresetView {
  id: string;
  label: string;
  format: Exclude<LogDraft["format"], "">;
  pattern: string;
  columns: string;
  delimiter: Exclude<LogDraft["delimiter"], "">;
  timeField: string;
  table: string;
  path: string;
  note: string;
}
/** A file "Detect Logs…" found, with the preset that fits its lines (null = none fits, or not readable). */
export interface LogDetected {
  path: string;
  size: number | null;
  modified: number | null;
  preset: string | null;
  label: string | null;
  percent: number;
  error: string | null;
  /** Rotated copies next to it (`.1`, `.2.gz`, …) */
  rotated: number;
}
/** A condition of a log request – the `conditions` of search_logs / aggregate_logs. */
export interface LogCondition {
  field: string;
  op: "=" | "!=" | "contains" | "not contains" | "prefix" | "<" | "<=" | ">" | ">=" | "in" | "cidr";
  value: unknown;
}
/** Arguments of a Data tab log request (the same as the MCP tools take). */
export interface LogRunArgs {
  conditions?: LogCondition[];
  from?: string;
  to?: string;
  text?: string;
  limit?: number;
  group_by?: string[];
  bucket?: "minute" | "hour" | "day";
  metric?: "count" | "sum" | "avg" | "min" | "max";
  metric_field?: string;
  top?: number;
  /** Live view: seconds between two reads of the file (1–30). */
  interval?: number;
}
export interface LogOutcome {
  scanned: number;
  parsed: number;
  unparsed: number;
  matched: number;
  first: number | null;
  last: number | null;
  rows: { t: number | null; r: Record<string, unknown> }[];
  groups: { k: unknown[]; n: number; v: number | null }[];
  other: number;
  capped: boolean;
  samples: string[];
}
export interface LogRunView {
  mode: "full" | "reduced" | "minimal" | "";
  files: string[];
  transferred: number;
  limitsReached: string[];
  partial: boolean;
  columns: string[];
  outcome: LogOutcome;
}
/** One line of a live view: sequence number (counts every matching line since Start), time, fields. */
export interface LogLiveRow {
  seq: number;
  t: number | null;
  r: Record<string, unknown>;
}
/** A live view of a log in the Data tab (ADR 0062 addendum): rows after the asked sequence number and the counts. */
export interface LogLivePoll {
  running: boolean;
  error: string | null;
  note: string | null;
  rows: LogLiveRow[];
  last: number;
  gap: boolean;
  lines: number;
  matched: number;
  unparsed: number;
  transferred: number;
  skipped: number;
  rotations: number;
  mode: "full" | "reduced" | "minimal";
  interval: number;
  /** The file followed – for a wildcard path the newest file it matched at the start. */
  file: string;
}
export interface LogDataState {
  connected: boolean;
  mode: "full" | "reduced" | "minimal" | null;
  source: LogSourceView;
}
/** The editor's preview of a log module: the newest lines and what the form's settings read from them. */
export interface LogPreview {
  mode: "full" | "reduced" | "minimal";
  timeField: string | null;
  parsedPercent: number;
  fields: LogFieldInfo[];
  lines: { line: string; fields: Record<string, unknown> | null; time: string | null }[];
}
export type ConnectionScope = "team" | "personal";
export type FileScope = "team" | "personal" | "complete";
/** One module of a connection – one flat shape for every type (the form shows the fields of `type`). */
export interface ModuleDraft {
  id: string;
  type: ModuleType;
  scope: "inherit" | ConnectionScope;
  /** Teams of the module (ADR 0063): false = all teams of the connection, true = only `teams`. */
  ownTeams: boolean;
  teams: string[];
  /** Nobody chose its teams yet (ADR 0078): in no single team's export. */
  unassigned: boolean;
  name: string;
  path: string;
  mount: string;
  engine: DraftEngine;
  localPort: string;
  target: string;
  dataTab: boolean;
  /** Tables / columns AI assistants never read (ADR 0083), one `schema.table[.column]` per line. */
  dataRules: string;
  /** `new-columns: review` */
  reviewNewColumns: boolean;
  /** database, SQLite (ADR 0052): read a copy on this computer instead of sqlite3 on the server. */
  sqliteProcess: "auto" | "server" | "local";
  /** SQLite: cache hours of the local copy, whole number ("" = 24). */
  cacheHours: string;
  /** ClickHouse: `protocol: http` – curl and the HTTP port (8123) instead of clickhouse-client (no Windows build). */
  clickhouseHttp: boolean;
  /** database: TLS of the client connection through the tunnel (ADR 0047) – verify: PostgreSQL, host:port target. */
  tls: "prefer" | "require" | "verify";
  /** database: use by AI assistants (MCP); files, mount, folder: AI file access (off = not a file source). */
  ai: "auto" | "named" | "off";
  /** files: scp = server without SFTP subsystem – AI file access uses scp (ADR 0037). */
  protocol: "sftp" | "scp";
  /** files, mount, folder: hidden files (".*") shared with AI assistants. */
  hiddenFiles: boolean;
  /** files, mount, folder: summaries policy – general = AI Assistants → Access. */
  summaries: "general" | "never" | "session" | "always";
  /** files, mount, folder: metadata age in hours ("" = AI Assistants → Access). */
  maxAge: string;
  /** files, mount, folder: largest file read_file hands to an assistant, MB 1–100 ("" = AI Assistants → Access). */
  maxFileSize: string;
  /** forward: http/https URL for "Open". */
  open: string;
  /** mcp: endpoint URL. */
  url: string;
  /** mcp: through a tunnel of the connection (localPort) instead of directly. */
  tunnel: boolean;
  /** mount: on another host (SFTP endpoint) – the endpoint* fields; empty = like the connection. */
  endpoint: boolean;
  endpointHost: string;
  endpointPort: string;
  endpointVia: string;
  endpointUser: string;
  endpointKey: string;
  endpointAuth: "inherit" | "key" | "password";
  /** Pinned host keys of the mount host, comma separated. */
  endpointHostKey: string;
  /** api: the API module's fields (ADR 0060); mcp: its login fields (ADR 0034 addendum 2026-12-15). */
  api: ApiDraft;
  /** logs: the log module's fields (ADR 0062). */
  logs: LogDraft;
}
export type LoginModuleKind = "api" | "mcp";
/** The login of a saved API / MCP module on this device – names of saved values only, never values. */
export interface ModuleLoginView {
  /** Matches `api-device-code` events. */
  key: string;
  auth: ApiAuthKind;
  /** The file's user name ("" = this device saves its own – basic / digest / NTLM). */
  user: string;
  /** The login runs in the browser / with a device code. */
  browser: boolean;
  mtls: boolean;
  /** null = the saved values stay locked. */
  saved: { secret: boolean; id: boolean; certPass: boolean; tokens: boolean } | null;
  /** Everything the kind needs is saved; null = cannot tell (locked). */
  ready: boolean | null;
  /** Server id of the tunnel ("" = direct). */
  tunnelServer: string;
  tunnelState: string;
}
export interface ModuleLoginTest {
  outcome: "ok" | "reached" | "refused" | "failed";
  text: string;
}
/** Editable copy of a connection (connections.yaml, ADR 0033), all fields as text. */
export interface ConnectionDraft {
  id: string;
  /** Stable connection id ("" = new, assigned on save). */
  uid: string;
  /** Name before editing (null = new) – carries selection/favorites over a rename. */
  originalName: string | null;
  /** ssh host aliases; the first is the name. */
  aliasList: string[];
  group: string;
  teams: string[];
  scope: ConnectionScope;
  host: string;
  port: string;
  via: string;
  /** Reached through a cloud session service instead of a network route (ADR 0047); host = the instance id. */
  cloud: "none" | "awsSsm";
  cloudRegion: string;
  cloudProfile: string;
  user: string;
  key: string;
  auth: "key" | "password";
  /** Pinned host keys, comma separated. */
  hostKey: string;
  jumpHost: boolean;
  forwardAgent: "unset" | "yes" | "no";
  controlMaster: string;
  controlPath: string;
  controlPersist: string;
  /** `ssh:` options (ADR 0056); empty text = not set. */
  ssh: SshDraft;
  modules: ModuleDraft[];
}
/** `ssh:` options of a connection as editor fields (ADR 0056). Algorithm names comma separated – always added to
 *  ssh's defaults, never replacing them. */
export interface SshDraft {
  addressFamily: "" | "any" | "inet" | "inet6";
  compression: "unset" | "yes" | "no";
  connectTimeout: string;
  keepalive: string;
  hostKeyAlgorithms: string;
  pubkeyAlgorithms: string;
  kexAlgorithms: string;
  ciphers: string;
}
/** `ssh:` options taken over from ~/.ssh/config (ADR 0056). */
export interface SshOptionsView {
  addressFamily: string | null;
  compression: boolean | null;
  connectTimeout: number | null;
  keepalive: number | null;
  hostKeyAlgorithms: string[];
  pubkeyAlgorithms: string[];
  kexAlgorithms: string[];
  ciphers: string[];
}
export interface DraftsPayload {
  drafts: ConnectionDraft[];
  /** Names of saved connections (personal settings are keyed by them). */
  savedNames: string[];
  /** "~/Library/…/connections.yaml". */
  storePath: string;
  /** Team tags in use. */
  teams: string[];
}
/** The change that replaced a version of connections.yaml (ADR 0082). */
export type VersionReason = "edited" | "import" | "ai" | "merge" | "restore" | "undo" | "ids";
/** Data rules for AI assistants of one database (ADR 0083, `data_rules`). */
export interface DataRulesView {
  source: string;
  title: string;
  engine: string;
  /** The connection's `new-columns: review` */
  reviewNew: boolean;
  rules: DataRuleView[];
  /** `schema.table` / `schema.table.column` as in the catalog → index in `rules` */
  excluded: Record<string, number>;
  pending: DataRulesPending[];
  /** Open columns whose name looks like personal data */
  suggestions: WaitingColumn[];
  /** Rules or state unreadable: assistants get nothing from this database */
  problem: string | null;
}
export interface DataRuleView {
  text: string;
  /** In the connection; false = only on this computer */
  team: boolean;
  matches: number;
  column: boolean;
}
export interface WaitingColumn {
  /** schema.table.column */
  name: string;
  kind: string;
  /** Resembles what disappeared */
  similar: boolean;
}
export interface DataRulesPending {
  /** PostgreSQL: the database */
  database: string | null;
  lost: string[];
  waiting: WaitingColumn[];
  /** Rules that name nothing in this database – all of it waits */
  unmatched: string[];
  /** Unix seconds */
  lastSeen: number;
  revision: string;
}

export interface VersionChange {
  name: string;
  renamedFrom: string | null;
  /** What AI assistants could read after it */
  risks: string[];
  state: "added" | "removed" | "changed";
  /** "host", "adds Forward “grafana”"; empty for a changed one = only the order of its modules */
  labels: string[];
  /** empty in the list of versions */
  lines: DiffLine[];
}
export interface VersionComparison {
  changes: VersionChange[];
  /** the order of the connections differs */
  reordered: boolean;
}
export interface ConnectionVersion {
  id: string;
  /** unix seconds of the change that replaced this state */
  time: number;
  reason: VersionReason;
  /** connections in this state; null = unreadable */
  connections: number | null;
  /** why it cannot be read (not restorable) */
  problem: string | null;
  /** what that change did; null when one of the two states is unreadable */
  change: VersionComparison | null;
}
export interface ConnectionVersions {
  versions: ConnectionVersion[];
  keep: number;
  folder: string;
}
export type ImportPick =
  | { state: "cancelled" }
  | { state: "picked"; fileName: string; scope: FileScope; team: string | null; blocks: string[] };
export interface ReviewEntry {
  index: number;
  name: string;
  /** `merged`: its name is a further name of `local` – the two were merged here (ADR 0086). */
  action: "new" | "update" | "unchanged" | "missingParent" | "merged" | "invalid";
  local: string | null;
  changes: string[];
  risks: string[];
  problems: string[];
  /** Local modules of other teams the file leaves alone (ADR 0063), e.g. `forward “grafana” (sales)`. */
  kept: string[];
  /** "Same server as your “x”" (ADR 0086). */
  sameServer: string | null;
  /** The other connection of a merge the file still holds – importing this one takes the merged modules away. */
  undoesMerge: string | null;
}
/** Two drafts that lead to the same server (host, port, route – ADR 0086). `a` / `b`: draft ids. */
export interface DuplicatePair {
  a: string;
  b: string;
  sameLogin: boolean;
  /** "It's Intended" on this computer. */
  intended: boolean;
}
export type MergeSide = "kept" | "other";
/** Answers for values that differ; `login` null = not answered yet. */
export interface MergeChoices {
  address: MergeSide;
  login: MergeSide | null;
  group: MergeSide;
  hostKey: MergeSide;
  mount: MergeSide;
  /** Index of a module in the other connection → its new name. */
  names: Record<number, string>;
}
export interface MergeSideInfo {
  name: string;
  address: string;
  login: string;
  group: string;
  hostKeys: string[];
  mount: string | null;
  modules: number;
}
export interface MergeRow {
  type: ModuleType;
  name: string;
  detail: string;
  localPort: number | null;
  teams: string[];
  personal: boolean;
  fate: "kept" | "both" | "added" | "renamed" | "dropped";
  droppedPort: number | null;
  index: number | null;
  from: string | null;
}
export interface MergePreview {
  kept: MergeSideInfo;
  other: MergeSideInfo;
  addressDiffers: boolean;
  loginDiffers: boolean;
  groupDiffers: boolean;
  hostKeyDiffers: boolean;
  mountDiffers: boolean;
  becomesTeam: boolean;
  notTaken: string[];
  rows: MergeRow[];
  moves: { favorites: string[]; databaseLogins: number; queries: number };
  open: { tunnels: number; mount: boolean; logins: number };
  glossaryTerms: number;
  problem: string | null;
}
export type ImportDecision = "import" | "skip" | "takeOver";
/** A host of ~/.ssh/config the user may import (ADR 0055 – read only on the user's click). */
export interface SshConfigCandidate {
  alias: string;
  host: string;
  port: number | null;
  user: string | null;
  key: string | null;
  via: string | null;
  forwardAgent: boolean | null;
  /** [local port, "host:port"] */
  forwards: [number, string][];
  /** Options taken over into the connection's `ssh:` block. */
  ssh: SshOptionsView;
  /** Keywords not taken over (ProxyCommand, LocalCommand, …), lower case. */
  notTaken: string[];
  notes: string[];
  file: string;
  line: number;
  looksLikeGit: boolean;
  /** A connection with this name exists already (the review would replace it). */
  exists: boolean;
}
export interface SshConfigRead {
  candidates: SshConfigCandidate[];
  files: string[];
  matchBlocks: number;
  problems: string[];
}
export interface SshConfigChoice {
  alias: string;
  scope: "team" | "personal";
  teams: string[];
  group: string;
}
/** Remote MCP servers (ADR 0034) – MCP tab. Tokens never reach the UI ("loggedIn" only). */
export type ToolAccess = "read" | "write" | "excluded";
export interface RemoteToolView {
  name: string;
  description: string;
  readOnlyHint: boolean | null;
  /** new = never reviewed (access = suggestion), changed = changed since the review (excluded meanwhile). */
  state: "new" | "changed" | "confirmed";
  access: ToolAccess;
}
export interface RemoteServerView {
  key: string;
  title: string;
  connection: string;
  url: string;
  oauth: boolean;
  loggedIn: boolean;
  /** Connection of the tunnel ("" = reached directly). */
  tunnelServer: string;
  tunnelState: "" | "connected" | "connecting" | "disconnected" | "failed";
  writeAccess: boolean;
  fetched: string;
  tools: RemoteToolView[];
  pending: number;
  /** Its waiting tools count for the sidebar badge and Sources → To Review (the source is in use). */
  counted: boolean;
  /** Not encrypted: http:// to another machine without a tunnel (ADR 0046); null = fine. */
  warning: string | null;
}
/** API modules (ADR 0060) – AI Assistants → Sources → APIs. Login values never reach the UI ("saved" only). */
export type ApiAccess = "read" | "write" | "excluded";
export interface ApiOperationView {
  id: string;
  method: string;
  path: string;
  summary: string;
  tags: string[];
  deprecated: boolean;
  /** The decision, or the proposal while pending. */
  choice: ApiAccess;
  pending: boolean;
  /** Excluded by the connections file – the review cannot change it. */
  locked: boolean;
  /** Why it is excluded – null when AI assistants may use it. */
  excluded: string | null;
  offered: "read" | "write" | null;
}
export interface ApiModuleView {
  key: string;
  id: string;
  title: string;
  connection: string;
  baseUrl: string;
  specSource: string;
  specIsFile: boolean;
  auth: ApiAuthKind;
  mtls: boolean;
  ai: "auto" | "named" | "off";
  tunnelServer: string;
  tunnelState: "" | "connected" | "connecting" | "disconnected" | "failed";
  writeAccess: boolean;
  loadedFrom: string;
  loaded: string;
  bytes: number;
  sha256: string;
  specTitle: string;
  specVersion: string;
  specFormat: string;
  operations: ApiOperationView[];
  pending: number;
  /** Its waiting operations count for the sidebar badge and Sources → To Review (AI access on, in use). */
  counted: boolean;
  unusedRules: string[];
  /** null = the saved values are locked. */
  secretSaved: boolean | null;
  idSaved: boolean | null;
  certPassSaved: boolean | null;
  loggedIn: boolean | null;
  warning: string | null;
}
/** Client certificates (ADR 0070). */
export type CertOwner = "api" | "mcp" | "monitor";
export type CertPart = "certificate" | "key" | "ca";
export type CertSource = "file" | "keychain" | "certStore" | "none";
export interface CertInfo {
  name: string;
  subject: string;
  issuer: string;
  /** Unix seconds. */
  notBefore: number;
  notAfter: number;
  sha256: string;
  clientAuth: boolean;
  ca: boolean;
}
export type CertValidity = { state: "valid" } | { state: "expiring"; days: number } | { state: "expired" } | { state: "notYetValid" };
export interface CertView {
  source: "file" | "keychain" | "certStore";
  file: string | null;
  path: string | null;
  keyPath: string | null;
  kind: "pkcs12" | "pem" | "der" | null;
  info: CertInfo | null;
  validity: CertValidity | null;
  needsKey: boolean;
  needsPass: boolean;
  /** null = locked, cannot tell. */
  keepCopy: boolean | null;
  problem: string | null;
}
export interface CertState {
  store: "keychain" | "certStore" | null;
  /** A client certificate may come from a file (false on Windows: its curl can't use one – the store instead). */
  files: boolean;
  certificate: CertView | null;
  ca: CertView | null;
}
export interface CertStoreEntry {
  info: CertInfo;
  validity: CertValidity;
  thumbprint: string;
  place: string;
  unusable: string | null;
}
export type SummaryConsent = "ask" | "always" | "session" | "never";
export interface FileSourceView {
  /** files:<connection>, files:<connection>/mount, local:<name> */
  id: string;
  title: string;
  kind: "sftp" | "scp" | "local";
  /** Connection of a remote source ("" = local folder). */
  connection: string;
  ai: "auto" | "named" | "off";
  connect: boolean;
  start: string;
  accessed: boolean;
  since: string | null;
  busy: string | null;
  /** ISO time of the stored metadata ("" = none). */
  updated: string;
  root: string;
  entries: number;
  files: number;
  hashed: number;
  summaries: number;
  limit: string | null;
  /** Module options: hidden files shared, summaries (null = general setting), metadata age and read limit in MB
   *  (null = general setting) */
  hidden: boolean;
  summaryPolicy: "never" | "session" | "always" | null;
  maxAgeHours: number | null;
  maxFileSizeMb: number | null;
}
export interface FileSourcesView {
  sources: FileSourceView[];
}
/** One field of a log module's stored structure (ADR 0062) – names, kinds and shares only, never values. */
export interface LogFieldInfo {
  name: string;
  kind: "number" | "text" | "ip" | "time" | "bool" | "list" | "object";
  /** Share of the sampled records that have it (0–100). */
  percent: number;
}
export interface LogFileInfo {
  path: string;
  size: number;
  compressed: boolean;
  /** Unix ms of the first / last line (current file only). */
  first: number | null;
  last: number | null;
}
export interface LogCatalog {
  format: string;
  fields: LogFieldInfo[];
  timeField: string | null;
  timeLayout: string | null;
  files: LogFileInfo[];
  mode: string;
  sampledLines: number;
  parsedPercent: number;
  updated: number;
}
export interface LogSourceView {
  /** log:<connection>/<module> */
  id: string;
  title: string;
  connection: string;
  module: string;
  format: "json" | "logfmt" | "csv" | "pattern" | "text" | "table";
  /** The log file ("" for a table log). */
  path: string;
  /** database/table of a table log ("" otherwise). */
  table: string;
  ai: "auto" | "named" | "off";
  maskIps: boolean;
  connect: boolean;
  accessed: boolean;
  /** While accessed: full (jq on the server), reduced (grep + gzip), minimal (SFTP only). */
  mode: "full" | "reduced" | "minimal" | null;
  maxTransferMb: number;
  maxSeconds: number;
  maxRows: number;
  /** ISO time of the stored structure ("" = none). */
  updated: string;
  catalog: LogCatalog | null;
}
/** What a logged MCP call works on – the flow view groups its targets by it. */
/** logs: server log tools (ADR 0062); batch: run_parallel / run_parallel_result (ADR 0068) – its parts are entries of their own. */
export type McpLogKind = "catalog" | "database" | "files" | "remote" | "monitor" | "api" | "config" | "logs" | "batch" | "other";
/** excluded: the request went to an excluded API operation or remote tool and was refused (ADR 0060). */
export type McpLogStatus = "running" | "ok" | "error" | "denied" | "rejected" | "excluded" | "unfinished" | "cancelled";
/** One AI assistant tool call (ADR 0040): request and outcome, never the answer. */
export interface McpLogEntry {
  id: string;
  /** Start, Unix ms */
  time: number;
  client: string;
  /** Process id of the MCP process (one per client session) */
  session: number;
  tool: string;
  kind: McpLogKind;
  target?: string;
  /** SQL as sent, search words, path, remote arguments (capped) */
  request?: string;
  /** database, approval, size, sha256, tool, write, user */
  details?: Record<string, string>;
  /** A denial / rejection can be set while the call still runs – running = no `ms` yet (and not unfinished) */
  status: McpLogStatus;
  ms?: number;
  /** Bytes of the answer the client received (its content is not recorded) */
  bytes?: number;
  /** Error text of a failed call (without the team rules, capped) */
  error?: string;
  /** Batch of parallel calls (ADR 0068): the run_parallel call and its parts carry the same id (per session) */
  batch?: string;
  /** Number of the part in its batch (1…); absent for the run_parallel call itself */
  part?: number;
  /** Time the call waited for a free place (limits of parallel calls) – part of `ms` */
  waitedMs?: number;
  /** The user's task (Unix ms of the hook's report – ADR 0076, 0087); absent = the client reported none */
  task?: number;
  /** Connection of the target – what "End AI Access" and "Block" act on */
  connection?: string;
  /** An applied configuration change (shown by `mcp_log_change`) */
  change?: { area: string; item: string; before: string; after: string };
}
/** `mcp_log::Filter` in Rust; absent = everything */
export interface ActivityDayFilter {
  text?: string;
  chip?: "problems" | "running" | "writes" | "changes" | null;
  clients?: string[];
  targets?: string[];
  /** Start time from / before (Unix ms) */
  from?: number | null;
  to?: number | null;
  request?: string | null;
}
export interface ActivityOverview {
  calls: number;
  problems: number;
  writes: number;
  changes: number;
  /** By local hour, 0–23 */
  hours: { ok: number; problems: number }[];
  /** `name` = target key (`<kind>:<target>`) */
  targets: { name: string; count: number }[];
  /** Bytes of the answers per assistant */
  clients: { name: string; count: number }[];
  slowest: McpLogEntry[];
  repeated: { client: string; tool: string; target: string; request: string; count: number; spanMs: number } | null;
}
export interface ActivityChange {
  area: "connections" | "monitor" | "glossary";
  kind: "add" | "extend" | "change";
  fields: DiffField[];
  items: ConfigChange["items"];
  lines: DiffLine[];
  /** applied = can be undone; changed = the same place was edited since; fixed = no undo for this area */
  state: "applied" | "undone" | "changed" | "gone" | "fixed";
  /** What was changed since (labels) */
  since: string[];
  /** Name of the connection as it is now */
  connection: string | null;
}
export type ResetLevel = "cache" | "all";
export interface ResetPreview {
  level: ResetLevel;
  steps: { title: string; detail: string; bytes: number }[];
  /** What the user does in a terminal (Claude Code's own MCP list) */
  manual: { title: string; command: string }[];
  /** How to remove the app itself afterwards */
  uninstall: { text: string; command: string | null; path: string | null };
}
export interface ResetResult {
  outcomes: { title: string; error: string | null }[];
  /** "all" without errors: the app quits by itself */
  quitting: boolean;
}
export interface McpLogState {
  enabled: boolean;
  mcpEnabled: boolean;
  days: number;
  /** Running calls and the last entries, oldest first */
  recent: McpLogEntry[];
  /** Day files, newest first */
  files: { day: string; bytes: number }[];
  folder: string;
}
export interface FileEntryView {
  path: string;
  kind: "file" | "dir" | "link" | "other";
  size: number | null;
  modified: string | null;
  sha256: string | null;
  summaryState: "none" | "current" | "stale";
  summary: string | null;
  summaryBy: string | null;
  summaryWritten: string | null;
}
export interface LoginTestStep {
  text: string;
  ok: boolean;
}
export interface LoginTestResult {
  running: string | null;
  steps: LoginTestStep[];
  /** SHA256 fingerprint the server showed. */
  hostKey: string | null;
  sftpHostKey: string | null;
  /** Fingerprints of the draft's pinned keys (so the UI can say "pinned" / "Pin (differs!)"). */
  pinned: string[];
  sftpPinned: string[];
}

// ---------- Database logins ----------
export interface DatabaseLogin {
  id: string;
  name: string;
  user: string;
  database: string;
}
export interface DatabaseLoginTest {
  outcome: "ok" | "rejected" | "failed";
  text: string;
}
export interface DatabaseLoginInput {
  id: string | null;
  name: string;
  user: string;
  database: string;
}

// ---------- SSH export ----------
export interface ExportServer {
  id: string;
  displayName: string;
  group: string;
  host: string;
  proxy: string | null;
  selected: boolean;
  forwards: ForwardView[];
}
export interface ExportState {
  servers: ExportServer[];
  groups: string[];
  preview: string;
  errors: string[];
  warnings: string[];
  /** "~/.ssh/conf.d/generated-servers.conf" */
  target: string;
  includePresent: boolean;
  includeLine: string;
  selectedCount: number;
  connectSelectionDiffers: boolean;
  canSave: boolean;
  summary: { user: string; identityFile: string; addKeysToAgent: boolean };
  loadError: string | null;
}

// ---------- Settings ----------
/** A personal SSH login (ADR 0030): user (optional) + key file or password. */
export interface SshIdentity {
  id: string;
  name: string;
  /** "" = no User line (ssh uses the local user name). */
  user: string;
  auth: "key" | "password";
  /** Key file for auth "key"; "" = ssh's default keys. */
  key: string;
  /** AddKeysToAgent yes in the exported SSH config (ADR 0049); absent = off. */
  addToAgent?: boolean;
}
export interface Settings {
  sshIdentities: SshIdentity[];
  /** Id of the default identity ("" = none). */
  defaultIdentity: string;
  /** Server id → identity id (personal settings in Connections). */
  identityAssignments: Record<string, string>;
  selectedServers: string[];
  connectServers: string[];
  /** Modules switched off on this device (ADR 0053): "<server>/<deviceKey>" – while an SSH connection is in Connect;
   *  modules of connections without host have no Connect parent (addendum 2026-12-15). */
  disabledModules: string[];
  portOverrides: Record<string, number>;
  mountOverrides: Record<string, string>;
  sftpUserOverrides: Record<string, string>;
  /** Your settings of files / mount modules (ADR 0048), key "<server>/<module>". */
  fileModuleSettings: Record<string, { identity?: string; path?: string; ai?: "auto" | "named" | "off" }>;
  /** SQLite databases (source ids) whose copy is cached without encryption on this device (ADR 0052). */
  sqliteCachePlain: string[];
  mountBase: string;
  sshfsPath: string;
  sshfsOptions: string;
  mysqlPath: string;
  psqlPath: string;
  clickhousePath: string;
  sqlitePath: string;
  /** mongosh / redis-cli (ADR 0054); empty = detected. */
  mongoshPath: string;
  redisCliPath: string;
  terminalApp: string;
  favoriteGroups: FavoriteGroup[];
  extraCategories: string[];
  databaseLogins: DatabaseLogin[];
  databaseLoginAssignments: Record<string, string>;
  glossaryPath: string | null;
  askpassAutoFill: boolean;
  secretLockEnabled: boolean;
  secretLockMinutes: number;
  /** ADR 0059: in mode keychainOrPassword, unlock after the lock with the unlock password. */
  secretLockPassword: boolean;
  appearance: Appearance;
  menuBarEnabled: boolean;
  showWindowAtLaunch: boolean;
  /** Update check (ADR 0057): GitHub at launch and once a day – default on */
  updateCheck: boolean;
  /** What's new window at app start, once per version (ADR 0057 addendum) – default on */
  updatePopup: boolean;
  /** Menu bar panel parts and its global shortcut (ADR 0071). */
  panel: PanelSettings;
  /** The version whose What's new window was shown */
  updateShown?: string | null;
  /** MoleCP → Requirements → Ignore: ids of missing tools that raise no warning. */
  ignoredRequirements?: string[];
  /** Monitor (ADR 0058): web page checks – default off */
  monitorEnabled: boolean;
  /** MCP tools monitor_status / monitor_page (each check decides what it shares) – default on */
  monitorMcp: boolean;
  /** ADR 0065: AI assistants may propose changes (each one confirmed in a dialog) – per area, default off */
  aiChanges: { connections: boolean; monitor: boolean; glossary: boolean };
  launchAtLogin: boolean;
  /** The login item was written once (first start or toggle) – owned by the backend. */
  launchAtLoginApplied: boolean;
  /** How often AI assistants ask (ADR 0076). */
  aiAskMode: AskMode;
  mcpEnabled: boolean;
  /** AI file access (ADR 0037): metadata age, read limit (MB, 1–100) and summaries – a module may override them;
   *  fileSummaries null = ask once */
  fileCatalogMaxAgeHours: number;
  fileReadMaxMb: number;
  fileSummaries: "always" | "session" | "never" | null;
  /** Log modules (ADR 0062): transfer (MB), run time (s) and rows per run – a module may override these three –,
   *  the answer size for AI assistants (KB) and the rows of a Data tab result */
  logMaxTransferMb: number;
  logMaxSeconds: number;
  logMaxRows: number;
  logMaxAnswerKb: number;
  logMaxGridRows: number;
  /** MCP activity log (ADR 0040) – off by default */
  mcpLogEnabled: boolean;
  /** Days the MCP log keeps its day files (1–365) */
  mcpLogDays: number;
  /** Statements run in the Query tab are remembered on this computer (ADR 0079), days without another run (1–365) */
  queryHistory: boolean;
  queryHistoryDays: number;
  /** Words AI assistants searched for that no glossary term explains are noted (ADR 0084) – off by default, days (1–365) */
  glossaryGaps: boolean;
  glossaryGapDays: number;
  /** Parallel calls of AI assistants (ADR 0068): calls at once overall / per server, calls per run_parallel batch,
   *  its default wait in seconds. Off = one call at a time. */
  mcpParallel: { enabled: boolean; overall: number; perServer: number; maxCalls: number; waitSeconds: number };
  reconnectOnNetworkChange: boolean;
  notifyTunnelDrop: boolean;
  autoReconnectTunnels: boolean;
  /** Mount again automatically after a lost connection (ADR 0020 addendum 2026-12-07) */
  autoRemount: boolean;
  /** Attempts while the server is down (1–1000) */
  remountAttempts: number;
  /** Seconds before each attempt (1–3600) */
  remountPauseSeconds: number;
  keyRemovalWatch: boolean;
  keyRemovalDisconnect: boolean;
  keyRemovalLock: boolean;
  /** UI-only state, stored verbatim by the engine (see UiState). */
  ui: Record<string, unknown>;
}
/** Keys the UI keeps in `settings.ui` (per-user conveniences, never secrets). */
export interface UiState {
  /** Activity page: calls as a list (default) or by task; overview of a day folded (ADR 0087) */
  activityView?: "list" | "tasks";
  activityOverviewHidden?: boolean;
  /** Data page of the main window: its tabs over a restart (ADR 0075). */
  dataTabs?: SavedDataTabs;
  /** "Open in <tool>" on a value of an MCP answer: the tool chosen last per "source|tool|column" (`lib/toolJump.ts`). */
  dataToolJumps?: Record<string, string>;
  /** Page of the main window (the key kept its name from the tab bar before ADR 0061). */
  mainTab?: MainPage;
  /** Data rules (ADR 0083): column names not suggested again, per database. */
  dataRulesIgnored?: Record<string, string[]>;
  /** Command palette: entries used last, newest first – ids only, never search texts (`lib/paletteSearch.ts`). */
  paletteRecent?: string[];
  /** Section of the Sources page (holds "general" in settings of builds before ADR 0061 – checked on read). */
  mcpSection?: SourcesSection;
  settingsTab?: SettingsTab;
  /** Main window: the sidebar shows icons only. */
  sidebarCollapsed?: boolean;
  sftpBrowserShowHidden?: boolean;
  /** Team filter of the menu bar panel ("" / absent = all teams). */
  panelTeam?: string;
  /** Connect tab: list or connection map (plan 2026-12-connection-map.md). */
  connectView?: ConnectView;
  /** Connection map: also the connections not ticked for Connect. */
  connectMapAll?: boolean;
  /** Connect: groups folded by the user (group names) – ADR 0066. */
  connectGroupsFolded?: string[];
  /** Connect: the row buttons (terminal, file browser, Finder, upload) always (default since 2026-12-22, ADR 0072) or
   *  on hover. */
  connectButtons?: "hover" | "always";
  /** Connect: host names next to the name on hover (default) or always. */
  connectHosts?: "hover" | "always";
  /** Connect: buttons of modules a connection does not have – hidden (default since 2026-12-22) or faint and dashed. */
  connectUnavailable?: "shown" | "hidden";
  /** Connect: the "Running now" section on top (default) or not – ADR 0072. */
  connectRunning?: "shown" | "hidden";
  /** Connect: what "Running now" shows also stays in its group (default: only on top). */
  connectRunningInGroups?: boolean;
  /** Connect: the "Recent" line under the favorites (default) or not. */
  connectRecent?: "shown" | "hidden";
  /** Menu bar panel: unfolded "Logs" / "Files" rows (`<connection>:<kind>`) – ADR 0066. Connect showed them as rows
   *  too before its module chips (`connectAiOpen` of older settings files is ignored). */
  panelAiOpen?: string[];
  /** Menu bar panel: groups pinned open (group names). */
  panelPinned?: string[];
  /** Menu bar panel: order of its sections (`lib/panelSections.ts`, ADR 0071 addendum 2026-12-21). */
  panelSectionOrder?: string[];
  /** Menu bar panel: folded sections – only their title line with a count stays. */
  panelSectionsFolded?: string[];
  /** Menu bar panel: the Monitor section shows only checks with a problem (warning and worse, login missing, broken). */
  panelMonitorProblems?: boolean;
  /** Monitor: expanded folders (folder ids) – ADR 0058 addendum 2026-12-19. */
  monitorFoldersOpen?: string[];
}
export type ConnectView = "list" | "map";
export type PathField = "sshfsPath" | "mysqlPath" | "psqlPath" | "clickhousePath" | "sqlitePath" | "mongoshPath" | "redisCliPath" | "terminalApp" | "mountBase";
export type McpRegistration = "registered" | "outdated" | "missing";
/** One AI client (AI Assistants → Access, setup wizard). setup: command = copy a command, link = install link, file = MoleCP adds the entry on click. */
export interface McpClientRow {
  id: string;
  name: string;
  setup: "command" | "link" | "file";
  installed: boolean;
  status: McpRegistration;
  command: string | null;
  /** File that holds the entry ("~/…"). */
  config: string;
  message: string | null;
  pending: boolean;
  /** Our entry for adding it by hand (a file with comments is not rewritten). */
  entry: string;
  hint: string | null;
  /** Can tell when a task ends (ADR 0076); "registered" includes its hooks then. */
  reportsTasks: boolean;
  /** What the user has to do for that in the client. */
  taskNote: string | null;
}
/** An identity in Settings → Logins & Keychain with its usage. */
export interface IdentityStatus extends SshIdentity {
  isDefault: boolean;
  /** Servers whose login uses it (file order). */
  usedBy: { id: string; name: string; group: string; assigned: boolean }[];
  keyWarning: string | null;
  securityKey: boolean;
}
export interface SettingsStatus {
  /** Problem of the default user (spaces). */
  userError: string | null;
  /** All identities, also the one built from the settings of builds without identities. */
  identities: IdentityStatus[];
  /** Login item problem (needs approval …), null = fine. */
  loginItemStatus: string | null;
  terminalApps: { path: string; name: string }[];
  terminalAppName: string;
  serversPath: string | null;
  hasSavedSecrets: boolean;
  securityKeyRequired: boolean;
  defaultSshfsOptions: string;
  tools: Record<"sshfs" | "mysql" | "psql" | "clickhouse" | "sqlite" | "mongosh" | "redis", { found: boolean; install: string }>;
  hasPostgresServers: boolean;
  /** A connection has a MySQL database module (Settings → Tools shows the mysql client then). */
  hasMysqlServers: boolean;
  /** A connection has a ClickHouse database module (ADR 0052). */
  hasClickhouseServers: boolean;
  /** A connection has a MongoDB / Redis module (ADR 0054). */
  hasMongodbServers: boolean;
  hasRedisServers: boolean;
  /** A SQLite module reads its copy on this computer (ADR 0052). */
  hasLocalSqlite: boolean;
  /** A connection has a mount module (Settings → Network & Mounts is shown only then). */
  hasMounts: boolean;
  catalog: { summary: string; running: number };
  glossary: { count: number; path: string };
  mcp: {
    /** Every AI client of the one table in Rust (`registration::Client`), installed or not. */
    clients: McpClientRow[];
    name: string;
    /** `molecp-cli` an assistant starts with `--mcp`, and our `mcpServers` entry to add by hand. */
    binary: string;
    manualEntry: string;
  };
  requirementsMissing: boolean;
  /** Sources reviews waiting (sources in use only): the sidebar badge and the Sources page's section counts. */
  reviews: ReviewsWaiting;
}
export interface ReviewsWaiting {
  /** Tools of remote MCP servers */
  remote: number;
  /** Operations of API modules */
  apis: number;
  /** Databases with new tables / columns waiting (data rules, ADR 0083) */
  data: number;
  /** One line per source for the tooltip ("2 tools (shop · common)") */
  sources: string[];
}
export interface Requirement {
  id: string;
  name: string;
  feature: string;
  installed: boolean;
  command: string | null;
  detail: string | null;
  actionTitle: string | null;
  note: string | null;
  /** Missing, but the user ignores it (`ignoredRequirements`): greyed, no warning anywhere. */
  ignored: boolean;
}
export interface PinRetries {
  checking: boolean;
  devices: { name: string; retries: number | null }[] | null;
  max: number;
  error: string | null;
  /** Why checking is not possible right now ("a login is in progress"). */
  blocker: string | null;
}
export type SecretKind = "passphrase" | "pin" | "password" | "database";
export interface SecretEntry {
  account: string;
  label: string;
  kind: SecretKind;
  /** "used by stats1, webstats-db2". */
  usage: string | null;
}
export type VaultState =
  | "unknown" | "empty" | "open" | "former" | "missingKey" | "wrongKey" | "damaged" | "denied" | "unavailable"
  | "passwordNeeded";
/** How the secrets file is opened (ADR 0059) – derived from the file and the store, never stored. */
export type UnlockMode = "keychain" | "keychainOrPassword" | "password";
/** The encrypted secrets file (ADR 0043) – never the key. */
export interface VaultInfo {
  state: VaultState;
  /** The file cannot be read until the key is entered or the values are discarded. */
  needsRecovery: boolean;
  problem: string | null;
  /** Linux: program serving the Secret Service ("KWallet", "GNOME Keyring", "KeePassXC", …); null on macOS or when none runs. */
  provider: string | null;
  file: string;
  mode: UnlockMode;
  /** The saved values wait for the unlock password ("Unlock…"). */
  needsPassword: boolean;
}
export interface SecretsStatus {
  autoFill: boolean;
  vault: VaultInfo;
  hasSaved: boolean;
  /** null until the item was read in this app run (Show Entries). */
  entries: SecretEntry[] | null;
  /** Values unlocked in memory (names only). */
  session: { account: string; label: string; kind: SecretKind }[];
  lock: LockState;
}

// ---------- File browser ----------
export interface BrowserRef {
  server: string;
  sftp: boolean;
}
export interface RemoteFile {
  name: string;
  kind: "directory" | "file" | "symlink" | "other";
  size: number | null;
  /** Unix seconds. */
  modified: number | null;
  permissions: string | null;
}
export interface BrowserTransfer {
  title: string;
  detail: string;
  /** 0…1, null = indeterminate. */
  fraction: number | null;
}
export interface BrowserState {
  state: BrowserConnState;
  /** Progress text (connecting) or reason (disconnected). */
  message: string | null;
  serverId: string;
  user: string;
  hostName: string;
  startPath: string;
  /** Master already logged in – "opens right away". */
  alreadyLoggedIn: boolean;
  path: string;
  entries: RemoteFile[];
  skippedNames: number;
  loading: boolean;
  canGoBack: boolean;
  transfer: BrowserTransfer | null;
  notice: { text: string; failed: boolean; revealable: boolean } | null;
  /** Other open, connected browsers ("Copy to"). */
  copyTargets: (BrowserRef & { label: string })[];
}

// ---------- Dialogs ----------
export type Dialog =
  | {
      id: number;
      kind: "secret";
      secretKind: "passphrase" | "pin" | "password";
      title: string;
      /** Which login asks ("1/2 Jump host SalesJump"), from LoginContext. */
      headline: string | null;
      /** ssh's prompt plus notes ("The saved password was rejected …"). */
      message: string;
      /** Offer "Remember in Keychain" (false for logins not started by this app run). */
      canRemember: boolean;
      /** A saved value exists: an empty field + OK answers `keep` (the value itself never reaches the UI). */
      prefilled: boolean;
    }
  | { id: number; kind: "code"; title: string; headline: string | null; message: string }
  | { id: number; kind: "hostKey"; host: string; message: string; fingerprint: string | null }
  | { id: number; kind: "hostKeyMismatch"; host: string; fingerprint: string | null; expected: string[] }
  | { id: number; kind: "touch"; headline: string | null; text: string }
  /** icon "app": the question is MoleCP's own (unlock) – shows the app logo */
  | { id: number; kind: "confirm"; message: string; icon?: "app" }
  /** ADR 0076: the access requests of one AI assistant; more can join while it is open (`dialogChanged`). */
  | { id: number; kind: "accessRequests"; requester: string | null; mode: AskMode; timed: boolean; items: AccessRequest[] }
  | { id: number; kind: "mcpWrite"; requester: string | null; server: string; tool: string; arguments: string; api?: boolean }
  /** an AI assistant called a tool of a remote MCP server that needs a login (OAuth) */
  | { id: number; kind: "mcpLogin"; requester: string | null; server: string }
  | { id: number; kind: "fileSummaries"; requester: string | null; source: string; first: boolean }
  | { id: number; kind: "overwrite"; name: string; location: string }
  | { id: number; kind: "notice"; title: string; message: string }
  /** ADR 0059: the unlock password of the secrets file (a password manager may fill it). */
  | { id: number; kind: "unlockPassword"; context: string | null; wrong: boolean; keychain: boolean; confirmOnly: boolean }
  /** ADR 0065: a configuration change an AI assistant proposed – shown as a diff, written only on Apply. */
  | ({ id: number; kind: "configChange" } & ConfigChange);

/** How often AI assistants ask (ADR 0076). */
export type AskMode = "once" | "task" | "close";
export type AccessRefusal = "once" | "session" | "never";
export interface AccessRequest {
  id: number;
  kind: "database" | "logs" | "files" | "api" | "mcp";
  title: string;
  detail: string;
  /** The tunnel or session is up already. */
  open: boolean;
  /** Not selected in Connect – starts switched off. */
  warning: string | null;
  note: string | null;
  /** Joined while the dialog was open. */
  fresh: boolean;
}
export interface AccessDecision {
  id: number;
  allow: boolean;
  refusal: AccessRefusal | null;
}

export type DiffState = "added" | "removed" | "changed" | "same";
export interface DiffField {
  field: string;
  before: string | null;
  after: string | null;
  state: DiffState;
  /** word diff of a changed value (empty when not useful) */
  words: { state: DiffState; text: string }[];
}
/** One line of a YAML line diff (ADR 0065, 0082). */
export type DiffLine = { state: "same" | "added" | "removed"; text: string } | { state: "gap"; count: number };
export interface ConfigChange {
  requester: string | null;
  area: "connections" | "monitor" | "glossary";
  areaTitle: string;
  /** "connection" / "check" / "term" */
  noun: string;
  item: string;
  change: "add" | "extend" | "change";
  differences: number;
  reason: string | null;
  risks: string[];
  notes: string[];
  fields: DiffField[];
  itemsTitle: string;
  items: { kind: string; label: string; state: DiffState; detail: string; fields: DiffField[] }[];
  lines: DiffLine[];
  /** the checkbox: "Use in Connect and the menu bar" (new connection) / "Start checking right away" (new check) */
  option: { label: string; value: boolean } | null;
  /** "Open in Editor…" offered (connections) */
  editor: boolean;
  /** further proposals of the same assistant waiting */
  waiting: number;
  /** the item changed while the dialog was open – Apply is off */
  conflict: string | null;
}

export type DialogAnswer =
  | { kind: "secret"; value: string; remember: boolean }
  | { kind: "keep"; remember: boolean }
  | { kind: "code"; value: string }
  | { kind: "accept" }
  | { kind: "reject" }
  | { kind: "cancel" }
  | { kind: "allow" }
  | { kind: "deny" }
  | { kind: "access"; mode: AskMode | null; items: AccessDecision[] }
  | { kind: "overwrite"; decision: "replace" | "skip" | "replaceAll" | "cancel" }
  | { kind: "choice"; value: "always" | "session" | "never" | "keychain" | "without" }
  | { kind: "proposal"; decision: "apply" | "decline" | "declineAll" | "editor"; note: string | null; option: boolean }
  | { kind: "ok" };

// ---------- Events ----------
export type EngineEvent =
  | { kind: "stateChanged" }
  | { kind: "status"; server: string }
  | { kind: "log"; server: string; channel: string }
  | { kind: "touch"; active: boolean; text: string }
  | { kind: "alert"; title: string; message: string }
  | { kind: "dialog"; id: number }
  /** An open dialog has new content (ADR 0076: another request joined). */
  | { kind: "dialogChanged"; id: number }
  | { kind: "progress"; id: string; done: number; total: number }
  /** connections.yaml changed outside the editor: an applied AI proposal (ADR 0065), a restored version (ADR 0082) */
  | { kind: "connectionsChanged"; reason: VersionReason }
  /** ADR 0065: a proposed connection waits for the editor (`connectionsProposalTake`) */
  | { kind: "connectionsProposal" };

export const onEngineEvent = listenEngine;

const b = (ref: BrowserRef) => ({ server: ref.server, sftp: ref.sftp });

// ---------- Monitor (ADR 0058) ----------
export type MonitorLevel = "ok" | "notice" | "warning" | "failure" | "blocker";
export type MonitorAuthKind = "none" | "api-key" | "bearer" | "basic" | "digest" | "ntlm" | "negotiate" | "oauth-client" | "aws-sigv4";
export type MonitorState = MonitorLevel | "paused" | "waiting" | "broken" | "login" | "locked" | "pending";
export type MonitorMcp = "off" | "status" | "content";

export interface MonitorCheckView {
  id: string;
  name: string;
  url: string;
  dependency: string | null;
  state: MonitorState;
  summary: string;
  matched: string[];
  checkedAt: number | null;
  status: number | null;
  ms: number | null;
  cert: { expires: string; days: number; subject: string; issuer: string } | null;
  history: { state: MonitorLevel | "none"; ms: number | null }[];
  active: boolean;
  notify: boolean;
  mcp: MonitorMcp;
  interval: number;
  mutedUntil: number | null;
  checking: boolean;
  scriptRendered: boolean;
  hasPage: boolean;
  /** Distinct results since MoleCP started, last seen first – memory only (ADR 0058 addendum 2026-12-18). */
  messages: MonitorMessageView[];
  /** The folder's id (ADR 0058 addendum 2026-12-19) – null = no folder. */
  folder: string | null;
  /** Its own "always show" – null = the folder's. */
  showFrom: MonitorShowFrom | null;
}

/** "Always show": which checks stay visible under a collapsed folder (`always` only for a check's own choice). */
export type MonitorShowFrom = "never" | Exclude<MonitorLevel, "ok"> | "always";
export type MonitorPanelMode = "expanded" | "dropdown" | "line" | "hidden";
export type MonitorFolderNotify = "checks" | "off" | "bundled";

/** A folder of checks (ADR 0058 addendum 2026-12-19) – also the folder dialog's form (`id` "" = new). */
export interface MonitorFolderView {
  id: string;
  name: string;
  showFrom: Exclude<MonitorShowFrom, "always">;
  panel: MonitorPanelMode;
  /** The folder line shows the counts per level. */
  counts: boolean;
  /** The folder line shows the combined history (worst result per run). */
  history: boolean;
  /** The folder icon takes the worst level's color. */
  color: boolean;
  notify: MonitorFolderNotify;
}

/** One distinct result of a check: the same level and rules count up instead of being kept again. */
export interface MonitorMessageView {
  seq: number;
  level: MonitorLevel;
  /** The rules that matched its last time, highest level first. */
  matched: string[];
  count: number;
  first: number;
  last: number;
  /** Runs of it in a row, [from, to] in unix seconds, oldest first. */
  stretches: [number, number][];
  status: number | null;
  msMin: number | null;
  msMax: number | null;
  hasPage: boolean;
  /** The page text was dropped to stay within the memory budget. */
  pageDropped: boolean;
  /** It is the check's last result. */
  current: boolean;
}

export interface MonitorView {
  enabled: boolean;
  loadError: string | null;
  /** In their order; checks without a folder come after them. */
  folders: MonitorFolderView[];
  checks: MonitorCheckView[];
}

export interface MonitorRuleDraft {
  level: Exclude<MonitorLevel, "ok">;
  when: string;
  value: string;
}

export interface CheckDraft {
  id: string;
  name: string;
  url: string;
  dependency: { connection: string; module: string; label: string } | null;
  interval: number;
  timeout: number;
  active: boolean;
  /** The module logins without a browser (ADR 0070); `scope` = scopes separated by spaces. */
  auth: {
    kind: MonitorAuthKind; user: string; tokenUrl: string; clientId: string; scope: string;
    keyIn: "" | "header" | "query" | "cookie"; keyName: string; region: string; service: string; mtls: boolean;
  };
  rules: MonitorRuleDraft[];
  notify: { enabled: boolean; from: Exclude<MonitorLevel, "ok">; after: number; recovery: boolean };
  mcp: MonitorMcp;
  folder: string | null;
  showFrom: MonitorShowFrom | null;
  secretSaved: boolean;
}

export interface DependencyOption {
  connection: string;
  module: string;
  label: string;
  kind: "forward" | "database" | "mcp";
  port: number | null;
  group: string;
}

export interface MonitorTestResult {
  state: MonitorState | "error";
  summary: string;
  matched: string[];
}

export interface MonitorImportItem {
  id: string;
  name: string;
  change: "new" | "changed" | "same";
  hosts: string[];
  needsLogin: boolean;
  broken: boolean;
  /** The folder (name) a new check goes into. */
  folder: string | null;
}

export interface MonitorImportReview {
  fileName: string;
  items: MonitorImportItem[];
}

export const api = {
  // app / windows
  appInfo: () => call<AppInfo>("app_info"),
  /** The main window on a page (ADR 0061) – from other windows; inside the main window use `stores/navigation`. */
  openMainWindow: (tab?: MainPage, section?: SourcesSection) => call<void>("open_main_window", { tab, section }),
  /** MCP activity in its own window (ADR 0040) */
  openActivityWindow: () => call<void>("activity_window_open"),
  /** A sidebar page in its own window (ADR 0061 addendum) – not Data / Activity, they have their own windows */
  openPageWindow: (page: MainPage) => call<void>("page_window_open", { page }),
  openSettings: (tab?: SettingsTab) => call<void>("open_settings", { tab }),
  openSetup: () => call<void>("open_setup"),
  /** Connections: test a saved database module (message, or the error as rejection). */
  databaseTest: (server: string, module: string) => call<string>("database_test", { server, module }),
  /** Settings → Network & Mounts: the mount folder in the Finder / file manager. */
  mountFolderOpen: () => call<void>("mount_folder_open"),
  /** Connections at the field that pins a host key: by the host ssh named, or a connection (+ endpoint). */
  /** Connections at the login of a database (source id), its module opened (ADR 0077). */
  openDatabaseLogin: (source: string) => call<void>("open_database_login", { source }),
  openHostKeyPin: (target: { host: string } | { server: string; sftp: boolean }) => call<void>("open_host_key_pin", target),
  openBrowser: (server: string, sftp: boolean) => call<void>("open_browser", { server, sftp }),
  quit: () => call<void>("quit_app"),
  panelSetHeight: (height: number) => call<void>("panel_set_height", { height }),
  copyText: (text: string) => call<void>("copy_text", { text }),
  /** "Open" of a forward module – the address comes from the connection in Rust, never from the UI. */
  forwardOpen: (server: string, index: number) => call<void>("forward_open", { server, index }),
  /** Opens https://github.com/MoleCP/MoleCP in the system browser (the address is fixed in Rust). */
  openProjectPage: () => call<void>("open_project_page"),
  /** Update check (ADR 0057) – changes come as data event "app-update" */
  updateState: () => call<UpdateView | null>("update_state"),
  updateCheckNow: () => call<void>("update_check_now"),
  /** Opens the newer release's file for this computer or its release page in the browser */
  openUpdate: (target: "download" | "release") => call<void>("open_update", { target }),
  /** The What's new window of the newer version (opened by the user – with focus) */
  openUpdateWindow: () => call<void>("open_update_window"),
  /** "Don't show update notices in a popup" – only this setting (the What's new window has no settings_patch) */
  setUpdatePopup: (on: boolean) => call<void>("update_popup_set", { on }),
  updatePopup: () => call<boolean>("update_popup_get"),
  copyDiagnostics: () => call<string>("diagnostics_copy"),

  // monitor (ADR 0058)
  monitorState: () => call<MonitorView>("monitor_state"),
  monitorDraft: (id: string | null) => call<CheckDraft>("monitor_draft", { id }),
  monitorDependencies: () => call<DependencyOption[]>("monitor_dependencies"),
  /** Login values go to Rust once and never come back (null keeps the saved one). */
  monitorSave: (draft: CheckDraft, secret: string | null, id: string | null, certPass: string | null) =>
    call<string>("monitor_save", { draft, secret, id, certPass }),
  monitorTest: (draft: CheckDraft, secret: string | null, id: string | null, certPass: string | null) =>
    call<MonitorTestResult>("monitor_test", { draft, secret, id, certPass }),
  monitorDelete: (id: string) => call<void>("monitor_delete", { id }),
  monitorOrder: (ids: string[]) => call<void>("monitor_order", { ids }),
  monitorSetActive: (id: string, active: boolean) => call<void>("monitor_set_active", { id, active }),
  monitorSetNotify: (id: string, enabled: boolean) => call<void>("monitor_set_notify", { id, enabled }),
  monitorSetMcp: (id: string, access: MonitorMcp) => call<void>("monitor_set_mcp", { id, access }),
  monitorMute: (id: string, minutes: number | null) => call<void>("monitor_mute", { id, minutes }),
  monitorCheckNow: (id: string | null) => call<void>("monitor_check_now", { id }),
  monitorMessageText: (id: string, seq: number) => call<string | null>("monitor_message_text", { id, seq }),
  monitorOpenPage: (id: string) => call<void>("monitor_open_page", { id }),
  monitorExport: (ids: string[]) => call<string | null>("monitor_export", { ids }),
  monitorImportPick: () => call<MonitorImportReview | null>("monitor_import_pick"),
  monitorImportApply: (ids: string[]) => call<number>("monitor_import_apply", { ids }),
  monitorFolderSave: (folder: MonitorFolderView) => call<string>("monitor_folder_save", { folder }),
  monitorFolderDelete: (id: string) => call<void>("monitor_folder_delete", { id }),
  monitorFolderOrder: (ids: string[]) => call<void>("monitor_folder_order", { ids }),
  monitorMove: (ids: string[], folder: string | null) => call<void>("monitor_move", { ids, folder }),
  monitorFolderSetActive: (id: string, active: boolean) => call<void>("monitor_folder_set_active", { id, active }),
  monitorFolderMute: (id: string, minutes: number | null) => call<void>("monitor_folder_mute", { id, minutes }),
  monitorFolderCheckNow: (id: string) => call<void>("monitor_folder_check_now", { id }),

  // overview
  overview: () => call<Overview>("overview"),
  connectTopology: () => call<TopologyView>("connect_topology"),
  connect: (server: string) => call<void>("tunnel_connect", { server }),
  disconnect: (server: string) => call<void>("tunnel_disconnect", { server }),
  connectMany: (servers: string[]) => call<void>("tunnels_connect", { servers }),
  disconnectAll: () => call<void>("tunnels_disconnect_all"),
  networkRunStop: () => call<void>("network_run_stop"),
  connectGroup: (group: string, rest = false) => call<void>("group_connect", { group, rest }),
  cancelGroup: (group: string) => call<void>("group_cancel", { group }),
  showGroup: (group: string, entry?: string) => call<void>("group_show", { group, entry }),
  switchMember: (group: string, entry: string, on: boolean) => call<void>("group_switch", { group, entry, on }),
  disconnectGroup: (group: string) => call<void>("group_disconnect", { group }),
  aiAccess: (ids: string[]) => call<void>("ai_access", { ids }),
  aiEndAccess: (ids: string[]) => call<void>("ai_end_access", { ids }),
  aiEndAll: () => call<void>("ai_end_all"),
  aiEndConnection: (connection: string) => call<void>("ai_end_connection", { connection }),
  aiAskAgain: (connection: string) => call<void>("ai_ask_again", { connection }),
  aiBlock: (connection: string, blocked: boolean) => call<void>("ai_block", { connection, blocked }),
  /** Tunnels, mounts, terminals and AI access at once (ADR 0071 addendum 2026-12-22) */
  endEverything: () => call<void>("end_everything"),
  /** Locks the saved values and ends every connection, like pulling the security key */
  lockAndDisconnect: () => call<void>("lock_and_disconnect"),
  /** Unlocks the saved values, then reconnects the tunnels in `waitingForUnlock` */
  unlockAndReconnect: () => call<void>("unlock_and_reconnect"),
  openTerminal: (server: string) => call<void>("terminal_open", { server }),
  closeTerminal: (server: string) => call<void>("terminal_close", { server }),
  closeAllTerminals: () => call<void>("terminals_close_all"),
  mount: (server: string) => call<void>("mount", { server }),
  unmount: (server: string) => call<void>("unmount", { server }),
  unmountAll: () => call<void>("unmount_all"),
  /** Connect / the panel is on screen: failures shown start their time to fade (10 minutes). */
  failuresSeen: () => call<void>("failures_seen"),
  /** ✕ on a row (one connection) or Clear Errors (all): failures and grey notes go; logs stay. */
  failuresDismiss: (server?: string) => call<void>("failures_dismiss", { server: server ?? null }),
  openMountFolder: (server: string) => call<void>("mount_open_folder", { server }),
  uploadChoose: (server: string) => call<void>("upload_choose", { server }),
  uploadPaths: (server: string, paths: string[]) => call<void>("upload_paths", { server, paths }),
  activateFirstSearchResult: (query: string) => call<void>("activate_first_search_result", { query }),
  setPort: (server: string, index: number, text: string) => call<void>("set_port", { server, index, text }),
  resetPort: (server: string, index: number) => call<void>("reset_port", { server, index }),
  setSftpUser: (server: string, text: string) => call<void>("set_sftp_user", { server, text }),
  setIdentity: (server: string, identity: string | null) => call<void>("set_identity", { server, identity }),
  /** Your settings of a files / mount module (ADR 0048); empty strings = the connection's. */
  setFileModuleSettings: (server: string, module: string, identity: string, path: string, ai: string) =>
    call<void>("set_file_module_settings", { server, module, identity, path, ai }),
  setMountText: (server: string, text: string) => call<void>("set_mount_text", { server, text }),
  resetSftp: (server: string) => call<void>("reset_sftp", { server }),
  setConnect: (servers: string[], on: boolean) => call<void>("set_connect", { servers, on }),
  setModule: (server: string, module: string, on: boolean) => call<void>("set_module", { server, module, on }),
  readLog: (server: string, channel: LogChannel) => call<LogText>("log_read", { server, channel }),
  lockNow: () => call<void>("lock_now"),
  removeKnownHost: (c: KnownHostConflict) =>
    call<void>("known_hosts_remove", { server: c.server, sftp: c.sftp, name: c.name }),

  // favorites
  favoriteCreate: (name: string, server?: string) => call<FavoriteGroup>("favorite_create", { name, server }),
  favoriteRename: (group: string, name: string) => call<void>("favorite_rename", { group, name }),
  favoriteDelete: (group: string) => call<void>("favorite_delete", { group }),
  favoriteOrder: (groups: string[]) => call<void>("favorite_order", { groups }),
  favoritePut: (group: string, entry: string, change: { open?: boolean; index?: number } = {}) => call<FavoriteGroup>("favorite_put", { group, entry, ...change }),
  favoriteRemove: (group: string, entry: string) => call<FavoriteGroup>("favorite_remove", { group, entry }),
  favoriteEntriesOrder: (group: string, entries: string[]) => call<FavoriteGroup>("favorite_entries_order", { group, entries }),
  favoriteWindows: (group: string, windows: OpenWindows) => call<FavoriteGroup>("favorite_windows", { group, windows }),
  favoriteDuplicate: (group: string) => call<FavoriteGroup>("favorite_duplicate", { group }),

  // servers editor
  connectionsDrafts: () => call<DraftsPayload>("connections_drafts"),
  connectionsValidate: (drafts: ConnectionDraft[]) => call<Record<string, string[]>>("connections_validate", { drafts }),
  connectionsSave: (drafts: ConnectionDraft[], imported: boolean) => call<DraftsPayload>("connections_save", { drafts, imported }),
  connectionsDuplicates: (drafts: ConnectionDraft[]) => call<DuplicatePair[]>("connections_duplicates", { drafts }),
  connectionsDuplicateIntended: (a: string, b: string, on: boolean) => call<void>("connections_duplicate_intended", { a, b, on }),
  connectionsMergePreview: (keep: string, other: string, choices: MergeChoices) => call<MergePreview>("connections_merge_preview", { keep, other, choices }),
  connectionsMerge: (keep: string, other: string, choices: MergeChoices) => call<DraftsPayload>("connections_merge", { keep, other, choices }),
  connectionsVersions: () => call<ConnectionVersions>("connections_versions"),
  connectionsVersionDiff: (id: string) => call<VersionComparison>("connections_version_diff", { id }),
  connectionsVersionRestore: (id: string) => call<DraftsPayload>("connections_version_restore", { id }),
  connectionsImportPick: () => call<ImportPick>("connections_import_pick"),
  connectionsImportReview: (drafts: ConnectionDraft[], scope: FileScope, team: string | null, blocks: string[]) =>
    call<ReviewEntry[]>("connections_import_review", { drafts, scope, team, blocks }),
  connectionsImportApply: (drafts: ConnectionDraft[], scope: FileScope, team: string | null, blocks: string[], decisions: ImportDecision[]) =>
    call<ConnectionDraft[]>("connections_import_apply", { drafts, scope, team, blocks, decisions }),
  /** ADR 0065: the connection an AI assistant proposed and the user opened in the editor (taken once) */
  connectionsProposalTake: (drafts: ConnectionDraft[]) =>
    call<{ drafts: ConnectionDraft[]; selected: string; name: string } | null>("connections_proposal_take", { drafts }),
  connectionsExport: (ids: string[], scope: FileScope, suffix: string, team: string | null) =>
    call<string | null>("connections_export", { ids, scope, suffix, team }),
  dataRules: (sourceId: string) => call<DataRulesView>("data_rules", { sourceId }),
  dataRulesWaiting: () => call<DataRulesView[]>("data_rules_waiting"),
  dataRulesChange: (sourceId: string, team: boolean, add: string[], remove: string[]) =>
    call<DataRulesView>("data_rules_change", { sourceId, team, add, remove }),
  dataRulesConfirm: (sourceId: string, database: string | null, revision: string) =>
    call<DataRulesView>("data_rules_confirm", { sourceId, database, revision }),
  dataRulesDiscard: (sourceId: string) => call<DataRulesView>("data_rules_discard", { sourceId }),
  dataRulesGrants: (sourceId: string) => call<string>("data_rules_grants", { sourceId }),
  apiModules: () => call<ApiModuleView[]>("api_modules"),
  apiOperationText: (key: string, operation: string) => call<string>("api_operation_text", { key, operation }),
  apiLoad: (key: string) => call<ApiModuleView>("api_load", { key }),
  apiUpload: (key: string) => call<ApiModuleView | null>("api_upload", { key }),
  apiRemoveSpec: (key: string) => call<ApiModuleView>("api_remove_spec", { key }),
  apiReview: (key: string, decisions: { operation: string; access: ApiAccess }[]) => call<ApiModuleView>("api_review", { key, decisions }),
  apiWriteAccess: (key: string, on: boolean) => call<ApiModuleView>("api_write_access", { key, on }),
  /** Login values go to Rust once and never come back; empty = keep, clear = remove all. */
  apiSaveLogin: (key: string, secret: string | null, id: string | null, certPass: string | null, clear: boolean) =>
    call<ApiModuleView>("api_save_login", { key, secret, id, certPass, clear }),
  apiLogin: (key: string) => call<ApiModuleView>("api_login", { key }),
  /** Connections → an API / MCP module → Your settings → Login (ADR 0034 addendum 2026-12-15). Values go to Rust once
   * and never come back; empty = keep, clear = remove all. */
  moduleLogin: (kind: LoginModuleKind, connection: string, module: string) =>
    call<ModuleLoginView>("module_login", { kind, connection, module }),
  moduleLoginSave: (kind: LoginModuleKind, connection: string, module: string, secret: string | null, id: string | null, certPass: string | null, clear: boolean) =>
    call<ModuleLoginView>("module_login_save", { kind, connection, module, secret, id, certPass, clear }),
  moduleLoginBrowser: (kind: LoginModuleKind, connection: string, module: string) =>
    call<ModuleLoginView>("module_login_browser", { kind, connection, module }),
  /** Ends a browser / device login that waits (`key` = `ModuleLoginView.key`); false = none was waiting. */
  moduleLoginCancel: (key: string) => call<boolean>("module_login_cancel", { key }),
  moduleLoginTest: (kind: LoginModuleKind, connection: string, module: string) =>
    call<ModuleLoginTest>("module_login_test", { kind, connection, module }),
  /** The Certificate / Own CA rows of a login (ADR 0070): public certificate details only. `key` = the module key
   * (`<connection id>/<module>`) or the Monitor check id. */
  certState: (owner: CertOwner, key: string) => call<CertState>("cert_state", { owner, key }),
  certChoose: (owner: CertOwner, key: string, part: CertPart, source: CertSource, id: string | null) =>
    call<CertState>("cert_choose", { owner, key, part, source, id }),
  certKeepCopy: (owner: CertOwner, key: string, keep: boolean) => call<CertState>("cert_keep_copy", { owner, key, keep }),
  certStoreList: (part: CertPart) => call<CertStoreEntry[]>("cert_store_list", { part }),
  remoteMcpList: () => call<RemoteServerView[]>("remote_mcp_list"),
  remoteMcpLogin: (key: string) => call<RemoteServerView>("remote_mcp_login", { key }),
  remoteMcpLogout: (key: string) => call<RemoteServerView>("remote_mcp_logout", { key }),
  remoteMcpRefresh: (key: string) => call<RemoteServerView>("remote_mcp_refresh", { key }),
  remoteMcpReview: (key: string, decisions: { tool: string; access: ToolAccess }[]) =>
    call<RemoteServerView>("remote_mcp_review", { key, decisions }),
  remoteMcpWriteAccess: (key: string, on: boolean) => call<RemoteServerView>("remote_mcp_write_access", { key, on }),
  fileSources: () => call<FileSourcesView>("file_sources"),
  fileSourceAccess: (id: string) => call<string>("file_source_access", { id }),
  fileSourceEndAccess: (id: string) => call<FileSourcesView>("file_source_end_access", { id }),
  fileSourceRefresh: (id: string, checksums: boolean) => call<string>("file_source_refresh", { id, checksums }),
  fileSourceClear: (id: string) => call<FileSourcesView>("file_source_clear", { id }),
  fileSourceClearSummaries: (id: string) => call<FileSourcesView>("file_source_clear_summaries", { id }),
  fileSourceEntries: (id: string, filter: string, summaries: boolean) => call<FileEntryView[]>("file_source_entries", { id, filter, summaries }),
  logSources: () => call<LogSourceView[]>("log_sources"),
  logSourceRefresh: (id: string) => call<LogSourceView>("log_source_refresh", { id }),
  logSourceEndAccess: (id: string) => call<LogSourceView>("log_source_end_access", { id }),
  logSourceForget: (id: string) => call<LogSourceView>("log_source_forget", { id }),
  logPresets: () => call<LogPresetView[]>("log_presets"),
  logDetect: (connection: string) => call<LogDetected[]>("log_detect", { connection }),
  /** Ends the editor's log session of a connection (null = all) – kept open for detection and previews. */
  logSetupEnd: (connection: string | null) => call<void>("log_setup_end", { connection }),
  logDataState: (id: string) => call<LogDataState>("log_data_state", { id }),
  logDataOpen: (id: string) => call<LogDataState>("log_data_open", { id }),
  logDataClose: (id: string) => call<LogDataState>("log_data_close", { id }),
  /** Data tab sidebar Reload / Connect: the field list and files read again (logs in if needed). */
  logDataRefresh: (id: string) => call<LogDataState>("log_data_refresh", { id }),
  logDataRun: (id: string, kind: "search" | "aggregate", args: LogRunArgs) => call<LogRunView>("log_data_run", { id, kind, args }),
  logLiveStart: (id: string, args: LogRunArgs) => call<LogLivePoll>("log_live_start", { id, args }),
  logLivePoll: (id: string, after: number) => call<LogLivePoll | null>("log_live_poll", { id, after }),
  logLiveStop: (id: string) => call<void>("log_live_stop", { id }),
  logPreview: (connection: string, module: ModuleDraft) => call<LogPreview>("log_preview", { connection, module }),
  chooseFolder: (purpose?: "mount") => call<string | null>("choose_folder", { purpose: purpose ?? null }),
  /** A SQLite file on this computer (connection without host, ADR 0052). */
  chooseDatabaseFile: () => call<string | null>("choose_database_file"),
  catalogClearAll: () => call<void>("catalog_clear_all"),
  mcpLogState: () => call<McpLogState>("mcp_log_state"),
  mcpLogDay: (day: string, filter: ActivityDayFilter, before: number | null, limit: number) => call<McpLogEntry[]>("mcp_log_day", { day, filter, before, limit }),
  mcpLogOverview: (day: string) => call<ActivityOverview>("mcp_log_overview", { day }),
  mcpLogChange: (id: string, day: string | null) => call<ActivityChange>("mcp_log_change", { id, day }),
  mcpLogUndo: (id: string, day: string | null, again: boolean) => call<ActivityChange>("mcp_log_undo", { id, day, again }),
  mcpLogDelete: () => call<McpLogState>("mcp_log_delete"),
  mcpLogOpenFolder: () => call<void>("mcp_log_open_folder"),
  /** Stops a running call (the assistant gets "Cancelled by the user"); false = it ended meanwhile or cannot be stopped */
  mcpLogCancel: (id: string) => call<boolean>("mcp_log_cancel", { call: id }),
  resetPreview: (level: ResetLevel) => call<ResetPreview>("reset_preview", { level }),
  resetRun: (level: ResetLevel) => call<ResetResult>("reset_run", { level }),
  resetQuit: () => call<void>("reset_quit"),
  chooseKeyFile: () => call<string | null>("choose_key_file"),
  listSshKeys: () => call<string[]>("list_ssh_keys"),
  sshConfigRead: () => call<SshConfigRead>("ssh_config_read"),
  sshConfigBlocks: (candidates: SshConfigCandidate[], choices: SshConfigChoice[]) => call<string[]>("ssh_config_blocks", { candidates, choices }),
  loginTestStart: (draft: ConnectionDraft, drafts: ConnectionDraft[]) => call<void>("login_test_start", { draft, drafts }),
  loginTestResult: (draftId: string) => call<LoginTestResult>("login_test_result", { draftId }),

  // database logins
  databaseLoginSave: (login: DatabaseLoginInput, password: string | null, assignTo?: string) =>
    call<DatabaseLogin>("database_login_save", { login, password, assignTo }),
  /** Tries login values without saving them; `password` null = the saved one of `login.id`. */
  databaseLoginTest: (server: string, login: DatabaseLoginInput, password: string | null) =>
    call<DatabaseLoginTest>("database_login_test", { server, login, password }),
  databaseLoginDelete: (id: string) => call<void>("database_login_delete", { id }),
  databaseLoginAssign: (server: string, login: string | null) => call<void>("database_login_assign", { server, login }),

  // SSH export
  exportState: (filter?: string) => call<ExportState>("export_state", { filter }),
  setExportSelection: (servers: string[], on: boolean) => call<void>("set_export_selection", { servers, on }),
  exportUseConnectServers: () => call<void>("export_use_connect_servers"),
  exportSave: () => call<string>("export_save"),

  // settings
  settingsGet: () => call<Settings>("settings_get"),
  settingsPatch: (patch: Partial<Settings>) => call<Settings>("settings_patch", { patch }),
  settingsStatus: () => call<SettingsStatus>("settings_status"),
  settingsChoosePath: (field: PathField) => call<Settings>("settings_choose_path", { field }),
  openLoginItems: () => call<void>("open_login_items"),
  catalogUpdateAll: () => call<void>("catalog_update_all"),
  mcpSetup: (client: string) => call<void>("mcp_setup", { client }),
  requirements: () => call<Requirement[]>("requirements"),
  requirementAction: (id: string) => call<void>("requirement_action", { id }),
  requirementTerminal: () => call<void>("requirement_terminal"),
  pinRetries: () => call<PinRetries>("pin_retries"),
  pinRetriesCheck: () => call<PinRetries>("pin_retries_check"),

  // secrets
  secretsStatus: () => call<SecretsStatus>("secrets_status"),
  secretsShowEntries: () => call<SecretsStatus>("secrets_show_entries"),
  secretRemove: (account: string) => call<SecretsStatus>("secret_remove", { account }),
  secretsRemoveAll: () => call<SecretsStatus>("secrets_remove_all"),
  secretsMasterKey: () => call<{ key: string }>("secrets_master_key"),
  secretsRecover: (key: string) => call<SecretsStatus>("secrets_recover", { key }),
  secretsDiscard: () => call<SecretsStatus>("secrets_discard"),
  secretsSetPassword: (password: string, mode: UnlockMode, current: string | null) =>
    call<SecretsStatus>("secrets_set_password", { password, mode, current }),
  secretsSetMode: (mode: UnlockMode, current: string | null) => call<SecretsStatus>("secrets_set_mode", { mode, current }),
  secretsUnlock: () => call<SecretsStatus>("secrets_unlock"),

  // file browser
  browserState: (r: BrowserRef) => call<BrowserState>("browser_state", b(r)),
  browserConnect: (r: BrowserRef) => call<void>("browser_connect", b(r)),
  browserDisconnect: (r: BrowserRef) => call<void>("browser_disconnect", b(r)),
  browserNavigate: (r: BrowserRef, path: string) => call<void>("browser_navigate", { ...b(r), path }),
  browserUp: (r: BrowserRef) => call<void>("browser_up", b(r)),
  browserBack: (r: BrowserRef) => call<void>("browser_back", b(r)),
  browserRefresh: (r: BrowserRef) => call<void>("browser_refresh", b(r)),
  browserOpen: (r: BrowserRef, name: string) => call<void>("browser_open", { ...b(r), name }),
  browserUploadChoose: (r: BrowserRef, directory?: string) =>
    call<void>("browser_upload_choose", { ...b(r), directory }),
  browserUploadPaths: (r: BrowserRef, paths: string[], directory?: string) =>
    call<void>("browser_upload_paths", { ...b(r), paths, directory }),
  browserDownload: (r: BrowserRef, names: string[]) => call<void>("browser_download", { ...b(r), names }),
  browserRename: (r: BrowserRef, from: string, to: string) => call<void>("browser_rename", { ...b(r), from, to }),
  browserMkdir: (r: BrowserRef, name: string) => call<void>("browser_mkdir", { ...b(r), name }),
  browserDelete: (r: BrowserRef, names: string[]) => call<void>("browser_delete", { ...b(r), names }),
  browserCopyTo: (r: BrowserRef, names: string[], target: BrowserRef) =>
    call<void>("browser_copy_to", { ...b(r), names, target }),
  browserCancel: (r: BrowserRef) => call<void>("browser_cancel", b(r)),
  browserDismissMessage: (r: BrowserRef) => call<void>("browser_dismiss_message", b(r)),
  browserReveal: (r: BrowserRef) => call<void>("browser_reveal", b(r)),
  browserDragBegin: (r: BrowserRef, names: string[]) => call<void>("browser_drag_begin", { ...b(r), names }),
  browserDragEnd: () => call<void>("browser_drag_end"),
  browserDragDrop: (r: BrowserRef, directory?: string) => call<void>("browser_drag_drop", { ...b(r), directory }),
  browserSetSelection: (r: BrowserRef, names: string[]) => call<void>("browser_set_selection", { ...b(r), names }),

  // dialogs
  dialogGet: (id: number) => call<Dialog | null>("dialog_get", { id }),
  dialogAnswer: (id: number, answer: DialogAnswer) => call<void>("dialog_answer", { id, answer }),
};

