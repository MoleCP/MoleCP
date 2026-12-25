//! `overview` (Connect tab, menu bar panel, Linux tray): the engine snapshot plus settings, catalog and auth state in
//! the shape of `Overview` in ui/src/lib/api.ts. The mapping is pure ([`build`]); [`collect`] gathers the inputs.
//! Never contains secrets – only whether something is saved (the `-p` of the mysql copy command).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use molecp_catalog::ai_access::{AskMode, GrantView};
use molecp_core::connections::ModuleKind;
use molecp_core::models::{
    AiAccess, DatabaseEngine, FILES_MODULE_KEY, FileModuleEntry, Files, ForwardKind, LoginAuth, MOUNT_MODULE_KEY,
    ServerEntry, TERMINAL_MODULE_KEY, TUNNEL_SEPARATOR,
};
use molecp_engine::Snapshot;
use molecp_engine::mounts::MountStatus;
use molecp_engine::servers::{Catalog, View};
use molecp_engine::sessions::SessionStatus;
use molecp_engine::settings::{FavoriteGroup, FileModuleSettings, Settings};
use molecp_engine::tunnels::TunnelStatus;
use molecp_engine::uploads::UploadStatus;
use molecp_ssh::host_keys::Conflict;
use serde::Serialize;

use crate::core::AppCore;

/// Shown while a login waits for the security key to be plugged in.
pub const WAITING_FOR_KEY: &str = "Waiting for the security key…";
/// Shown while a tunnel waits for another login (one security-key touch at a time).
pub const WAITING_FOR_LOGIN: &str = "Waiting for another login…";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TunnelView {
    pub state: &'static str,
    pub message: Option<String>,
    /// Grey note of a faded failure while not connected (`molecp_engine::failures`).
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MountView {
    pub state: &'static str,
    pub message: Option<String>,
    pub waiting_for_key: bool,
    /// Being mounted again after a lost connection (button shows "Cancel").
    pub reconnecting: bool,
    /// Unix seconds of the next attempt while the remount waits – the UI shows a countdown after `message`.
    pub retry_at: Option<i64>,
    /// Grey note of a faded failure (`molecp_engine::failures`).
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub state: &'static str,
    pub message: Option<String>,
    /// Grey note of a faded failure (`molecp_engine::failures`).
    pub note: Option<String>,
    pub terminal_ready: bool,
    pub terminal_requested: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserStates {
    pub ssh: Option<&'static str>,
    pub sftp: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UploadView {
    pub state: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConflictView {
    pub server: String,
    pub sftp: bool,
    pub name: String,
    pub known: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CopyItem {
    pub title: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ForwardView {
    pub index: usize,
    pub label: String,
    pub target: String,
    pub default_port: Option<i64>,
    /// Current personal value ("" = forward off).
    pub port_text: String,
    pub engine: Option<&'static str>,
    /// Database source id (ADR 0031) of a MySQL/PostgreSQL forward – key of its database login.
    pub source: Option<String>,
    pub copy_items: Vec<CopyItem>,
    /// Module the forward comes from (ADR 0033): `database`, `forward`, `mcp`.
    pub kind: &'static str,
    /// http/https URL of "Open" (forward modules).
    pub open: Option<String>,
    /// Own tunnel of the module (ADR 0033): key `<server>+<module>`, state, log.
    pub key: String,
    pub tunnel: TunnelView,
    pub has_log: bool,
    /// Switched off on this device (ADR 0053): not in Connect / the menu bar, no tunnel.
    pub off: bool,
    /// The database denied the login when its tables were read (ADR 0077): `missing`, `password`, `rejected`.
    pub login_issue: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SftpView {
    pub host_name: String,
    pub port: Option<i64>,
    pub path: String,
    pub own_host: bool,
    pub auth: &'static str,
    pub user: String,
    pub default_user: String,
    pub mount_text: String,
    pub default_mount: String,
    pub mount_path: Option<String>,
}

/// A files or mount module with your settings for it (ADR 0048).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // flags of the JSON contract (api.ts `FileModuleView`)
pub struct FileModuleView {
    /// `files` (the unnamed files module), a files module's name, or `mount`.
    pub key: String,
    /// Named files module (its own browser button in Connect).
    pub named: bool,
    pub mount: bool,
    /// What the UI passes as `server` to open its browser (`<id>+<name>` for a named module).
    pub server_ref: String,
    pub scp: bool,
    /// Browser state of a named module (`connecting` / `ready`).
    pub browser: Option<&'static str>,
    /// The module's path from the connection (placeholder of "your path").
    pub default_path: String,
    /// Your settings: identity id (empty = the connection's login), path, AI access (`auto` / `named` / `off`).
    pub identity: String,
    pub path: Option<String>,
    pub ai: Option<String>,
    /// The module's own AI access from the connection (`off` when not a source).
    pub default_ai: &'static str,
    /// Logs in through its own alias (a personal login that differs from the connection's).
    pub own_login: bool,
    /// User of its login (empty = ssh's default).
    pub user: String,
    /// Switched off on this device (ADR 0053): no button in Connect / the menu bar.
    pub off: bool,
}

/// A log or file source AI assistants may read (ADR 0066): a module row in Connect and the menu bar, like a module
/// tunnel or the mount. Only sources with `ai: auto | named`; table logs are SQL and have no access.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiSourceView {
    /// Source id: `log:<connection>/<module>`, `files:<connection>[/<name>|/mount]`.
    pub id: String,
    /// `logs` or `files`.
    pub kind: &'static str,
    /// Log module name, file module key (`files`, a name, `mount`).
    pub module: String,
    /// Device key of the module (ADR 0053 / 0063 – the menu bar's team filter).
    pub device_key: String,
    /// The log file / the remote start folder ("" = login folder).
    pub target: String,
    /// `off`, `busy` (logging in, reading folders), `on` (AI assistants can read it).
    pub state: &'static str,
    /// What runs while busy ("Logging in…", "Reading folders…").
    pub message: Option<String>,
    /// Favorite member entry of this source (`<server>:ai:<kind>/<module>`).
    pub entry: String,
}

impl AiSourceView {
    pub fn is_open(&self) -> bool {
        self.state == "on"
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogFlags {
    pub tunnel: bool,
    pub mount: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // flags of the JSON contract (stores/overview.ts)
pub struct ServerView {
    pub id: String,
    pub display_name: String,
    pub group: String,
    pub host: String,
    pub proxy: Option<String>,
    pub forwards: Vec<ForwardView>,
    /// Files and mount modules with your settings (ADR 0048).
    pub file_modules: Vec<FileModuleView>,
    pub can_forward: bool,
    pub has_tunnel: bool,
    pub in_connect: bool,
    /// Identity assigned in the personal settings (`None` = connection login / default identity – ADR 0030).
    pub identity: Option<String>,
    /// User name the login sends (local user name when none is configured).
    pub ssh_user: String,
    pub sftp: Option<SftpView>,
    pub tunnel: TunnelView,
    pub mount: MountView,
    pub session: SessionView,
    pub browser: BrowserStates,
    pub upload: Option<UploadView>,
    pub logs: LogFlags,
    pub known_host_conflicts: Vec<ConflictView>,
    /// Offered as jump host (ADR 0033) – shows up in Connect with its own modules.
    pub jump_host: bool,
    /// Personal connection (not in team exports).
    pub personal: bool,
    /// Team tags (panel team filter).
    pub teams: Vec<String>,
    /// Modules with own teams (ADR 0063): device key → teams, empty = no team yet (ADR 0078); the others are for every team of the connection.
    pub module_teams: std::collections::BTreeMap<String, Vec<String>>,
    /// What Connect and the menu bar show – modules switched off on this device are left out (ADR 0053).
    pub modules: ModuleFlags,
    /// Device keys (`ModuleKind::device_key`) of the modules switched off on this device (ADR 0053).
    pub modules_off: Vec<String>,
    /// Log and file sources AI assistants may read, with their access (ADR 0066).
    pub ai: Vec<AiSourceView>,
}

/// Which buttons a connection's row shows (ADR 0033: one button per module).
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModuleFlags {
    pub terminal: bool,
    /// SFTP file browser.
    pub files: bool,
    /// Why there is no file browser although the connection has a files module (`protocol: scp`) – Connect shows a
    /// disabled button with this text.
    pub files_note: Option<&'static str>,
    pub mount: bool,
}

impl ServerView {
    /// Tunnel started (connecting or connected) – what "Disconnect" acts on.
    pub fn tunnel_active(&self) -> bool {
        matches!(self.tunnel.state, "connecting" | "connected")
    }

    pub fn mounted(&self) -> bool {
        self.mount.state == "mounted"
    }

    /// Shown under "active" in the panel / tray (`isActive` in stores/overview.ts).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))] // used by the Linux tray
    pub fn is_active(&self) -> bool {
        self.tunnel_active() || self.mounted() || self.session.state == "ready" || self.ai_open() > 0
    }

    /// AI sources open now.
    pub fn ai_open(&self) -> usize {
        self.ai.iter().filter(|a| a.is_open()).count()
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub active_tunnels: usize,
    pub mounted: usize,
    pub terminals_ready: usize,
    pub ready_masters: usize,
    /// Log and file sources AI assistants can read now (ADR 0066).
    pub ai_open: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LockState {
    pub enabled: bool,
    pub minutes: i64,
    /// Saved values need the unlock – also with the timeout lock off, after "Lock".
    pub locked: bool,
    /// Seconds until unlocked secrets are forgotten; `None` = locked (or the timeout lock is off).
    pub remaining_seconds: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TouchView {
    pub text: String,
}

/// An SSH identity as the personal settings' picker shows it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IdentityChoice {
    pub id: String,
    pub title: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // independent flags of a UI snapshot, no state machine
pub struct Overview {
    pub user: String,
    pub identities: Vec<IdentityChoice>,
    pub load_error: Option<String>,
    pub has_servers: bool,
    pub servers: Vec<ServerView>,
    /// Connections without host (no `ServerView`) → device keys of their modules switched off on this device (ADR
    /// 0053 addendum 2026-12-15) – the module checkboxes in Connections.
    pub local_modules_off: BTreeMap<String, Vec<String>>,
    pub groups: Vec<String>,
    pub favorites: Vec<FavoriteGroup>,
    pub connection_blocker: Option<String>,
    pub mount_blocker: Option<String>,
    pub counts: Counts,
    pub lock: LockState,
    pub touch: Option<TouchView>,
    pub mcp_enabled: bool,
    /// MCP access on (ADR 0040, live without log files since 2026-11-30): the panel's Activity button, the Activity
    /// tab and the Linux tray item.
    pub activity_enabled: bool,
    /// An MCP call runs or just ended while MCP access is on – the tray badge only (the panel follows `mcp-log`).
    #[serde(skip)]
    pub mcp_busy: bool,
    pub terminal_app_name: String,
    /// A connection ticked for Connect logs in with a security key: whether one is plugged in (ADR 0071 – the panel's
    /// header). `None` = no connection needs one.
    pub security_key: Option<SecurityKeyView>,
    /// The reconnect run after a network change while something still comes back (ADR 0071 – the panel's banner).
    pub network_run: Option<molecp_engine::NetworkRunView>,
    /// Module tunnels / mounts that came up, newest first (ADR 0071 – the panel's "Recent" rows).
    pub recent: Vec<molecp_engine::settings::RecentUse>,
    /// How often AI assistants ask (ADR 0076; panel, tray, Access page).
    pub ai_ask_mode: AskMode,
    /// Access AI assistants have for a task (empty with "Ask once").
    pub ai_grants: Vec<AiGrantView>,
    /// Connections blocked for AI assistants on this computer.
    pub ai_blocked: Vec<AiBlockedView>,
    /// Favorites that are starting, with the entries that wait for their turn (ADR 0074).
    pub favorite_runs: Vec<super::favorites::RunView>,
    /// Dropped module tunnels that wait for the saved values to be unlocked – empty while they are unlocked (ADR 0071
    /// addendum 2026-12-22: the panel's Attention row, the lock in the menu bar icon).
    pub waiting_for_unlock: Vec<String>,
    /// Tunnels that dropped together and are all still down (ADR 0020 addendum 3: one Attention row with what they
    /// share instead of a count of failed connections).
    pub drop_groups: Vec<DropGroupView>,
    /// Monitor checks with a failure – only for the icon and only while `panel.statusIcon` is on.
    #[serde(skip)]
    pub outages: usize,
    /// A click on the icon opens the unlock instead of the panel: something waits for it, `panel.statusIcon` is on and
    /// the user has not declined it for these tunnels.
    #[serde(skip)]
    pub offer_unlock: bool,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SecurityKeyView {
    pub present: bool,
}

/// One assistant's access to a connection.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiGrantView {
    pub connection: String,
    pub client: String,
    /// What it may use ("shop-db1", "web1 · access").
    pub titles: Vec<String>,
    /// Something the assistant opened is closed with the end of its access.
    pub closes: bool,
    /// Unix seconds – only for assistants that do not report the end of a task.
    pub until: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiBlockedView {
    pub connection: String,
    /// Unix seconds.
    pub since: i64,
}

/// One row per connection and assistant.
fn grant_views(grants: &[GrantView]) -> Vec<AiGrantView> {
    let mut list: Vec<AiGrantView> = Vec::new();
    for g in grants {
        let client = g.client.as_deref().unwrap_or("AI assistant");
        let row = list
            .iter_mut()
            .find(|v| v.connection == g.connection && v.client == client);
        match row {
            Some(row) => {
                if !row.titles.contains(&g.title) {
                    row.titles.push(g.title.clone());
                }
                row.closes |= g.closes;
                row.until = row.until.max(g.until);
            }
            None => list.push(AiGrantView {
                connection: g.connection.clone(),
                client: client.to_owned(),
                titles: vec![g.title.clone()],
                closes: g.closes,
                until: g.until,
            }),
        }
    }
    list
}

impl Overview {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))] // used by the Linux tray
    pub fn server(&self, id: &str) -> Option<&ServerView> {
        self.servers.iter().find(|s| s.id == id)
    }
}

/// "message – hint" (the row shows both; hints name the next step).
fn with_hint(message: &str, hint: Option<&String>) -> String {
    molecp_engine::failures::failure_text(message, hint)
}

pub fn tunnel_view(status: &TunnelStatus) -> TunnelView {
    let (state, message) = match status {
        TunnelStatus::Idle => ("disconnected", None),
        TunnelStatus::Queued => ("connecting", Some(WAITING_FOR_LOGIN.to_owned())),
        TunnelStatus::WaitingForKey => ("connecting", Some(WAITING_FOR_KEY.to_owned())),
        TunnelStatus::Connecting { phase } => ("connecting", Some(phase.clone())),
        TunnelStatus::Connected => ("connected", None),
        TunnelStatus::Failed { message, hint } => ("failed", Some(with_hint(message, hint.as_ref()))),
    };
    TunnelView {
        state,
        message,
        note: None,
    }
}

/// `None` = the server has no mount module (shown as unmounted). `reconnecting`: the automatic remount after a lost
/// connection runs (ADR 0020 addendum 2026-12-07).
/// `retry_at`: the remount waits for its next attempt (countdown).
pub fn mount_view(status: Option<&MountStatus>, reconnecting: bool, retry_at: Option<i64>) -> MountView {
    let (state, message, waiting_for_key) = match status {
        None | Some(MountStatus::Unmounted) => ("unmounted", None, false),
        Some(MountStatus::WaitingForKey) => ("busy", Some(WAITING_FOR_KEY.to_owned()), true),
        Some(MountStatus::Mounting { phase } | MountStatus::Unmounting { phase }) => {
            ("busy", Some(phase.clone()), false)
        }
        Some(MountStatus::Mounted) => ("mounted", None, false),
        Some(MountStatus::Failed { message, hint }) => ("failed", Some(with_hint(message, hint.as_ref())), false),
    };
    MountView {
        state,
        message,
        waiting_for_key,
        reconnecting: reconnecting && status.is_some(),
        retry_at: retry_at.filter(|_| reconnecting && matches!(status, Some(MountStatus::Mounting { .. }))),
        note: None,
    }
}

pub fn session_view(status: &SessionStatus, terminal_ready: bool, terminal_requested: bool) -> SessionView {
    let (state, message) = match status {
        SessionStatus::Idle => ("idle", None),
        SessionStatus::WaitingForKey => ("connecting", Some(WAITING_FOR_KEY.to_owned())),
        SessionStatus::Connecting { phase } => ("connecting", Some(phase.clone())),
        SessionStatus::Ready => ("ready", None),
        SessionStatus::Failed { message, hint } => ("failed", Some(with_hint(message, hint.as_ref()))),
    };
    SessionView {
        state,
        message,
        note: None,
        terminal_ready,
        terminal_requested,
    }
}

pub fn browser_state_name(state: &molecp_engine::browser::BrowserState) -> &'static str {
    use molecp_engine::browser::BrowserState as B;
    match state {
        B::Idle => "idle",
        B::Connecting { .. } => "connecting",
        B::Ready => "ready",
        B::Disconnected { .. } => "disconnected",
    }
}

pub fn upload_view(status: &UploadStatus) -> UploadView {
    match status {
        UploadStatus::Uploading { text } => UploadView {
            state: "uploading",
            message: text.clone(),
        },
        UploadStatus::Done { text } => UploadView {
            state: "done",
            message: text.clone(),
        },
        UploadStatus::Failed { message } => UploadView {
            state: "failed",
            message: message.clone(),
        },
    }
}

fn auth_name(auth: LoginAuth) -> &'static str {
    match auth {
        LoginAuth::Password => "password",
        LoginAuth::Key => "key",
    }
}

/// Client program for the copy menu: the configured path, else the name (found via `PATH` in the user's shell).
fn client_name(settings: &Settings, engine: DatabaseEngine) -> String {
    let (path, name) = (settings.client_setting(engine), engine.client_name());
    let path = path.trim();
    if path.is_empty() {
        name.to_owned()
    } else {
        path.to_owned()
    }
}

fn forward_views(
    view: &View<'_>,
    server: &ServerEntry,
    has_saved_secrets: bool,
    status: Option<&molecp_engine::ServerStatus>,
    login_denied: &BTreeMap<String, Option<bool>>,
) -> Vec<ForwardView> {
    let settings = view.settings;
    // each database forward has its own login (ADR 0031)
    let sources = server.database_sources();
    let source_of = |index: usize| sources.iter().find(|s| s.forward == index);
    let login_of = |index: usize| {
        let id = settings.database_login_assignments.get(&source_of(index)?.id)?;
        settings.database_logins.iter().find(|l| &l.id == id)
    };
    server
        .forwards
        .iter()
        .enumerate()
        .map(|(index, f)| {
            let copy_items = view
                .database_strings(server, index, login_of(index), has_saved_secrets, &|e| {
                    client_name(settings, e)
                })
                .unwrap_or_default()
                .into_iter()
                .map(|(title, value)| CopyItem { title, value })
                .collect();
            ForwardView {
                index,
                label: f.label(),
                target: f.target.clone(),
                default_port: f.port,
                // your port, also while the module is switched off (that is not "port off")
                port_text: if f.sqlite.is_some() {
                    String::new()
                } else {
                    settings
                        .forward_port(&server.forward_key(index), f.port)
                        .filter(|p| (1..=65_535).contains(p))
                        .map(|p| p.to_string())
                        .unwrap_or_default()
                },
                engine: f.engine().map(DatabaseEngine::dialect_name),
                source: source_of(index).map(|s| s.id.clone()),
                copy_items,
                kind: match f.kind {
                    ForwardKind::Database(_) => "database",
                    ForwardKind::Plain => "forward",
                    ForwardKind::Mcp => "mcp",
                    ForwardKind::Api => "api",
                },
                open: f.open.clone(),
                key: server.tunnel_key(index).unwrap_or_default(),
                tunnel: {
                    let info = status.and_then(|s| s.forwards.get(index));
                    TunnelView {
                        note: info.and_then(|f| f.note.clone()),
                        ..tunnel_view(&info.map_or(TunnelStatus::Idle, |f| f.tunnel.clone()))
                    }
                },
                has_log: status.and_then(|s| s.forwards.get(index)).is_some_and(|f| f.has_log),
                off: f.name.as_deref().is_some_and(|n| view.module_off(server, n)),
                login_issue: source_of(index).and_then(|s| {
                    let password = login_denied.get(&s.id)?;
                    Some(molecp_data::db::LoginIssue::of(settings, &s.id, *password).as_str())
                }),
            }
        })
        .collect()
}

/// Files and mount modules of a server with your settings (ADR 0048).
fn file_module_views(
    catalog: &Catalog,
    view: &View<'_>,
    server: &ServerEntry,
    status: Option<&molecp_engine::ServerStatus>,
) -> Vec<FileModuleView> {
    let ai_of = |key: &str| -> &'static str {
        let connection = catalog.file.connections.iter().find(|c| c.name() == server.id);
        connection
            .and_then(|c| {
                c.modules.iter().find_map(|m| match &m.kind {
                    ModuleKind::Files { name, ai, .. }
                        if name.as_deref().unwrap_or(FileModuleEntry::UNNAMED) == key =>
                    {
                        Some(ai.access)
                    }
                    ModuleKind::Mount { ai, .. } if key == FileModuleSettings::MOUNT => Some(ai.access),
                    _ => None,
                })
            })
            .flatten()
            .map_or("off", AiAccess::as_str)
    };
    let mut list: Vec<FileModuleView> = server
        .file_modules
        .iter()
        .map(|m| {
            let mine = view.settings.file_module(&server.id, m.key());
            let endpoint = view.file_endpoint(server, m.key());
            FileModuleView {
                key: m.key().to_owned(),
                named: m.name.is_some(),
                mount: false,
                server_ref: match &m.name {
                    Some(name) => format!("{}{TUNNEL_SEPARATOR}{name}", server.id),
                    None => server.id.clone(),
                },
                scp: m.scp,
                browser: m
                    .name
                    .as_ref()
                    .and_then(|n| status.and_then(|s| s.module_browsers.get(n)))
                    .map(browser_state_name),
                default_path: m.path.clone(),
                identity: mine.identity,
                path: mine.path,
                ai: mine.ai,
                default_ai: ai_of(m.key()),
                own_login: endpoint.as_ref().is_some_and(|e| e.alias != server.id),
                user: endpoint.map(|e| e.user).unwrap_or_default(),
                off: view.module_off(server, &m.device_key()),
            }
        })
        .collect();
    if let Some(sftp) = &server.sftp {
        let mine = view.settings.file_module(&server.id, FileModuleSettings::MOUNT);
        list.push(FileModuleView {
            key: FileModuleSettings::MOUNT.to_owned(),
            named: false,
            mount: true,
            server_ref: server.id.clone(),
            scp: false,
            browser: None,
            default_path: sftp.path.clone(),
            identity: mine.identity,
            path: mine.path,
            ai: mine.ai,
            default_ai: ai_of(FileModuleSettings::MOUNT),
            own_login: view.mount_master(server) != server.id,
            user: view.sftp_user(server),
            off: view.module_off(server, MOUNT_MODULE_KEY),
        });
    }
    list
}

fn sftp_view(view: &View<'_>, server: &ServerEntry, mount_path: Option<&String>) -> Option<SftpView> {
    let sftp = server.sftp.as_ref()?;
    Some(SftpView {
        host_name: server.sftp_host_name(),
        port: server.sftp_port(),
        path: sftp.path.clone(),
        own_host: sftp.host.is_some(),
        auth: auth_name(server.sftp_auth()),
        user: view.sftp_user(server),
        default_user: view.default_sftp_user(server),
        mount_text: view
            .settings
            .mount_overrides
            .get(&server.id)
            .cloned()
            .unwrap_or_default(),
        default_mount: view.default_mount(server),
        mount_path: mount_path.cloned(),
    })
}

/// Conflicts shown in a server's row: its own endpoints and those of its jump hosts (a jump host has no row – its
/// conflict is removed with the jump host's id, see `known_hosts_remove`).
fn conflicts_for(server: &ServerEntry, catalog: &Catalog, conflicts: &[Conflict]) -> Vec<ConflictView> {
    let proxies: Vec<String> = server.proxy.iter().cloned().chain(server.sftp_proxy()).collect();
    let proxies: Vec<&str> = proxies.iter().map(String::as_str).collect();
    let jump_ids: Vec<&str> = catalog
        .jump_proxies()
        .into_iter()
        .filter(|j| j.names.iter().any(|n| proxies.contains(&n.as_str())))
        .map(|j| j.id.as_str())
        .collect();
    conflicts
        .iter()
        .filter(|c| c.server_id == server.id || jump_ids.contains(&c.server_id.as_str()))
        .map(|c| ConflictView {
            server: c.server_id.clone(),
            sftp: c.sftp,
            name: c.name.clone(),
            known: c.known.clone(),
        })
        .collect()
}

/// Device keys of a connection's modules switched off on this device (ADR 0053).
fn modules_off(settings: &Settings, server_id: &str) -> Vec<String> {
    let prefix = format!("{server_id}/");
    settings
        .disabled_modules
        .iter()
        .filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned))
        .collect()
}

/// Everything [`build`] needs besides catalog and settings.
#[derive(Debug)]
pub struct Inputs {
    pub snapshot: Snapshot,
    pub has_saved_secrets: bool,
    pub lock_remaining: Option<Duration>,
    pub locked: bool,
    pub touch: Option<String>,
    pub terminal_app_name: String,
    pub conflicts: Vec<Conflict>,
    /// `McpLog::busy` – the activity log knows the running calls.
    pub mcp_busy: bool,
    /// AI sources of the connections in Connect: (server id, row) in module order (ADR 0066).
    pub ai_sources: Vec<(String, AiSourceView)>,
    pub network_run: Option<molecp_engine::NetworkRunView>,
    /// `Monitor::outages`
    pub outages: usize,
    /// Tunnels whose unlock the user declined at the icon (`tray::declined_unlock`).
    pub declined_unlock: Vec<String>,
    pub favorite_runs: Vec<super::favorites::RunView>,
    /// `AiRequests::grants`
    pub ai_grants: Vec<GrantView>,
    /// `CatalogUpdater::denied`
    pub login_denied: BTreeMap<String, Option<bool>>,
}

pub fn build(catalog: &Catalog, settings: &Settings, inputs: &Inputs) -> Overview {
    let view = View::new(catalog, settings);
    let snapshot = &inputs.snapshot;
    let servers: Vec<ServerView> = catalog
        .selectable()
        .map(|server| {
            let status = snapshot.servers.iter().find(|s| s.id == server.id);
            let tunnel = status.map_or(TunnelStatus::Idle, |s| s.tunnel.clone());
            let requested = snapshot.sessions.iter().any(|s| s.alias == server.id && s.terminal)
                || status.is_some_and(|s| s.terminal_failed);
            let session = status.map_or_else(
                || session_view(&SessionStatus::Idle, false, false),
                |s| SessionView {
                    note: s.notes.terminal.clone(),
                    ..session_view(&s.terminal, s.terminal_ready, requested)
                },
            );
            ServerView {
                id: server.id.clone(),
                display_name: server.display_name(),
                group: server.group.clone(),
                host: server.host.clone(),
                proxy: server.proxy.clone(),
                forwards: forward_views(&view, server, inputs.has_saved_secrets, status, &inputs.login_denied),
                file_modules: file_module_views(catalog, &view, server, status),
                can_forward: server.can_forward()
                    && server
                        .forwards
                        .iter()
                        .any(|f| !f.name.as_deref().is_some_and(|n| view.module_off(server, n))),
                has_tunnel: view.has_tunnel(server),
                in_connect: settings.connect_servers.contains(&server.id),
                identity: settings.assigned_identity(&server.id).map(|i| i.id),
                ssh_user: view.ssh_user(server),
                sftp: sftp_view(&view, server, status.and_then(|s| s.mount_path.as_ref())),
                tunnel: TunnelView {
                    note: status.and_then(|s| s.notes.tunnel.clone()),
                    ..tunnel_view(&tunnel)
                },
                mount: MountView {
                    note: status.and_then(|s| s.notes.mount.clone()),
                    ..mount_view(
                        status.and_then(|s| s.mount.as_ref()),
                        status.is_some_and(|s| s.mount_reconnecting),
                        status.and_then(|s| s.mount_retry_at),
                    )
                },
                session,
                browser: BrowserStates {
                    ssh: status.and_then(|s| s.browser.as_ref()).map(browser_state_name),
                    sftp: status.and_then(|s| s.sftp_browser.as_ref()).map(browser_state_name),
                },
                upload: status.and_then(|s| s.upload.as_ref()).map(upload_view),
                logs: LogFlags {
                    tunnel: status.is_some_and(|s| s.logs.tunnel),
                    mount: status.is_some_and(|s| s.logs.mount || s.logs.upload),
                },
                known_host_conflicts: conflicts_for(server, catalog, &inputs.conflicts),
                jump_host: server.jump_host,
                personal: server.personal,
                teams: server.teams.clone(),
                module_teams: server.module_teams.clone(),
                modules_off: modules_off(settings, &server.id),
                ai: inputs
                    .ai_sources
                    .iter()
                    .filter(|(id, _)| id == &server.id)
                    .map(|(_, a)| a.clone())
                    .collect(),
                modules: ModuleFlags {
                    terminal: server.terminal && !view.module_off(server, TERMINAL_MODULE_KEY),
                    files: (server.files.browser_start().is_some() && !view.module_off(server, FILES_MODULE_KEY))
                        || (server.sftp.is_some() && !view.module_off(server, MOUNT_MODULE_KEY)),
                    files_note: (server.files == Files::ScpOnly
                        && server.sftp.is_none()
                        && !view.module_off(server, FILES_MODULE_KEY))
                    .then_some(
                        "No file browser: this server has no SFTP (files module with protocol scp). AI assistants read \
                         its files over SCP – AI Assistants → Sources → File Sources.",
                    ),
                    mount: server.sftp.is_some() && !view.module_off(server, MOUNT_MODULE_KEY),
                },
            }
        })
        .collect();
    let mut groups: Vec<String> = Vec::new();
    for s in catalog.selectable() {
        if !groups.contains(&s.group) {
            groups.push(s.group.clone());
        }
    }
    let counts = Counts {
        active_tunnels: servers.iter().filter(|s| s.tunnel_active()).count(),
        mounted: servers.iter().filter(|s| s.mounted()).count(),
        terminals_ready: servers.iter().filter(|s| s.session.terminal_ready).count(),
        ready_masters: snapshot
            .sessions
            .iter()
            .filter(|s| s.status == SessionStatus::Ready)
            .count(),
        ai_open: servers.iter().map(ServerView::ai_open).sum(),
    };
    let default_id = settings.default_identity().map(|d| d.id);
    let waiting_for_unlock = if inputs.locked {
        snapshot.waiting_for_unlock.clone()
    } else {
        Vec::new()
    };
    let failed: BTreeSet<&str> = snapshot
        .servers
        .iter()
        .flat_map(|s| &s.forwards)
        .filter(|f| matches!(f.tunnel, TunnelStatus::Failed { .. }))
        .map(|f| f.key.as_str())
        .collect();
    let drop_groups = drop_groups(&snapshot.drop_notices, &failed);
    Overview {
        user: view.user(),
        identities: settings
            .ssh_identities
            .iter()
            .map(|i| IdentityChoice {
                is_default: default_id.as_deref() == Some(i.id.as_str()),
                title: i.title(),
                id: i.id.clone(),
            })
            .collect(),
        load_error: catalog.load_error.clone(),
        has_servers: !catalog.servers.is_empty(),
        servers,
        local_modules_off: catalog
            .file
            .connections
            .iter()
            .filter(|c| !c.has_ssh())
            .map(|c| (c.name().to_owned(), modules_off(settings, c.name())))
            .filter(|(_, off)| !off.is_empty())
            .collect(),
        groups,
        favorites: settings.favorite_groups.clone(),
        connection_blocker: snapshot.connection_blocker.clone(),
        mount_blocker: snapshot.mount_blocker.clone(),
        counts,
        lock: LockState {
            enabled: settings.secret_lock_enabled,
            minutes: settings.secret_lock_minutes,
            locked: inputs.locked,
            remaining_seconds: inputs.lock_remaining.map(|d| d.as_secs_f64()),
        },
        touch: inputs.touch.clone().map(|text| TouchView { text }),
        mcp_enabled: settings.mcp_enabled,
        // live activity needs MCP access only – log files are optional (ADR 0040 addendum 2026-11-30)
        activity_enabled: settings.mcp_enabled,
        mcp_busy: settings.mcp_enabled && inputs.mcp_busy,
        terminal_app_name: inputs.terminal_app_name.clone(),
        security_key: snapshot.security_key_used.then_some(SecurityKeyView {
            present: snapshot.security_key_present,
        }),
        network_run: inputs.network_run.clone(),
        recent: settings.recent_connections.clone(),
        favorite_runs: inputs.favorite_runs.clone(),
        ai_ask_mode: settings.ai_ask_mode,
        ai_grants: if settings.mcp_enabled {
            grant_views(&inputs.ai_grants)
        } else {
            Vec::new()
        },
        ai_blocked: catalog
            .file
            .connections
            .iter()
            .filter_map(|c| {
                let since = *settings.ai_blocked.get(&catalog.connection_id(c.name()))?;
                Some(AiBlockedView {
                    connection: c.name().to_owned(),
                    since,
                })
            })
            .collect(),
        outages: if settings.panel.status_icon { inputs.outages } else { 0 },
        offer_unlock: settings.panel.status_icon
            && waiting_for_unlock.iter().any(|id| !inputs.declined_unlock.contains(id)),
        waiting_for_unlock,
        drop_groups,
    }
}

/// Several tunnels that dropped together (`molecp_engine::drops`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropGroupView {
    /// "Connection through `FinanceJump` lost".
    pub title: String,
    /// The cause as far as it is known.
    pub cause: String,
    /// Tunnel keys `<server>+<module>`.
    pub keys: Vec<String>,
}

/// Only groups whose title is still true: as soon as one tunnel is no failure any more (reconnecting, dismissed,
/// faded to a note), the rows speak for themselves again.
fn drop_groups(notices: &[molecp_engine::drops::DropNotice], failed: &BTreeSet<&str>) -> Vec<DropGroupView> {
    notices
        .iter()
        .filter(|n| n.servers.len() > 1 && n.servers.iter().all(|k| failed.contains(k.as_str())))
        .map(|n| DropGroupView {
            title: n.headline.clone(),
            cause: n.cause.clone(),
            keys: n.servers.clone(),
        })
        .collect()
}

/// Name of the terminal app from the settings (or the default one).
pub fn terminal_app_name(settings: &Settings) -> String {
    molecp_platform::terminal::terminal_by_id(&settings.terminal_app)
        .or_else(molecp_platform::terminal::default_terminal)
        .map_or_else(|| "Terminal".to_owned(), |t| t.name)
}

/// Gathers the inputs from the running app (cheap: no processes, no mount point access; `known_hosts` is read only
/// when a server pins a host key).
pub fn collect(core: &AppCore) -> Overview {
    let snapshot = core.engine.snapshot();
    let catalog = core.catalog();
    let settings = core.settings();
    let inputs = Inputs {
        snapshot,
        has_saved_secrets: core.auth.has_saved_secrets(),
        // `tick` also locks when the time is up (the 1 s ticker does the same) – never a prompt.
        lock_remaining: core.auth.tick(),
        locked: !core.auth.is_unlocked(),
        touch: core.auth.current_touch().map(|n| n.headline),
        terminal_app_name: terminal_app_name(&settings),
        conflicts: super::known_hosts::conflicts(&catalog.servers, &super::known_hosts::user_files()),
        mcp_busy: core.mcp_log.busy(),
        ai_sources: ai_sources(core),
        network_run: core.engine.network_run(),
        outages: core.monitor.outages(),
        declined_unlock: crate::tray::declined_unlock(),
        favorite_runs: core.favorite_runs.views(),
        ai_grants: core.access.requests.grants(),
        login_denied: core.data.updater.denied(),
    };
    build(&catalog, &settings, &inputs)
}

/// The AI sources of the connections (ADR 0066): log modules and file sources with `ai: auto | named`, their access
/// and what runs. Cheap: in-memory state only (no catalog file is read, no process started).
pub fn ai_sources(core: &AppCore) -> Vec<(String, AiSourceView)> {
    use molecp_catalog::favorites::{AiKind, ai_entry};
    let busy = core.ai_busy();
    let state = |id: &str, open: bool, walking: Option<String>| -> (&'static str, Option<String>) {
        if let Some(text) = busy.get(id) {
            ("busy", Some(text.clone()))
        } else if open {
            ("on", walking)
        } else {
            ("off", None)
        }
    };
    let mut list = Vec::new();
    for s in core.logs.sources() {
        let Some(server) = s.server.clone() else { continue };
        if s.ai == AiAccess::Off || s.module.format == molecp_core::log_format::LogFormat::Table {
            continue;
        }
        let (state, message) = state(&s.id, core.logs.is_open(&s), None);
        list.push((
            server.clone(),
            AiSourceView {
                kind: AiKind::Logs.as_str(),
                module: s.module.name.clone(),
                device_key: s.module.name.clone(),
                target: s.module.path.clone().unwrap_or_default(),
                state,
                message,
                entry: ai_entry(&server, AiKind::Logs, Some(&s.module.name)),
                id: s.id,
            },
        ));
    }
    for f in core.files.access_states() {
        let Some(server) = f.source.server.clone() else {
            continue;
        };
        if f.source.ai == AiAccess::Off {
            continue;
        }
        let (state, message) = state(&f.source.id, f.accessed, f.busy);
        let key = f.source.module.clone();
        list.push((
            server.clone(),
            AiSourceView {
                kind: AiKind::Files.as_str(),
                device_key: if key == FileModuleEntry::UNNAMED || key == FileModuleSettings::MOUNT {
                    format!(":{key}")
                } else {
                    key.clone()
                },
                target: f.source.start.clone(),
                state,
                message,
                entry: ai_entry(&server, AiKind::Files, Some(&key)),
                module: key,
                id: f.source.id,
            },
        ));
    }
    list
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn statuses_map_to_the_ui_states() {
        assert_eq!(tunnel_view(&TunnelStatus::Idle).state, "disconnected");
        assert_eq!(
            tunnel_view(&TunnelStatus::WaitingForKey).message.as_deref(),
            Some(WAITING_FOR_KEY)
        );
        let failed = TunnelStatus::Failed {
            message: "Permission denied".into(),
            hint: Some("ask for access".into()),
        };
        assert_eq!(
            tunnel_view(&failed),
            TunnelView {
                state: "failed",
                message: Some("Permission denied – ask for access".into()),
                note: None,
            }
        );
        assert_eq!(mount_view(None, false, None).state, "unmounted");
        let waiting = mount_view(Some(&MountStatus::WaitingForKey), false, Some(5));
        assert!(waiting.waiting_for_key && waiting.state == "busy" && !waiting.reconnecting);
        let reconnecting = mount_view(
            Some(&MountStatus::Mounting {
                phase: "Server not reachable – trying again (2)…".into(),
            }),
            true,
            Some(1_800_000_000),
        );
        assert!(reconnecting.reconnecting && reconnecting.state == "busy");
        assert_eq!(reconnecting.retry_at, Some(1_800_000_000));
        assert_eq!(waiting.retry_at, None);
        let unmounting = mount_view(
            Some(&MountStatus::Unmounting {
                phase: "Unmounting…".into(),
            }),
            false,
            None,
        );
        assert_eq!(unmounting.message.as_deref(), Some("Unmounting…"));
        let s = session_view(&SessionStatus::Ready, true, true);
        assert_eq!((s.state, s.terminal_ready), ("ready", true));
        assert_eq!(
            upload_view(&UploadStatus::Failed { message: "x".into() }).state,
            "failed"
        );
    }

    #[test]
    fn a_drop_group_needs_every_tunnel_down() {
        let drop = |key: &str| molecp_engine::drops::Drop {
            key: key.into(),
            via: Some("Jump".into()),
            jump_connection_broke: false,
        };
        let notice = |keys: &[&str]| {
            let drops: Vec<_> = keys.iter().map(|k| drop(k)).collect();
            molecp_engine::drops::DropNotice::new(&drops, "reset", false).unwrap()
        };
        let both = [notice(&["a+db", "b+db"])];
        let groups = drop_groups(&both, &BTreeSet::from(["a+db", "b+db", "c+db"]));
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].title, "Connection through Jump lost");
        assert_eq!(groups[0].keys, ["a+db", "b+db"]);
        assert!(drop_groups(&both, &BTreeSet::from(["a+db"])).is_empty(), "one is back");
        let single = [notice(&["a+db"])];
        assert!(
            drop_groups(&single, &BTreeSet::from(["a+db"])).is_empty(),
            "its row says it"
        );
    }

    #[test]
    fn overview_json_uses_the_contract_names() {
        let catalog = Catalog {
            servers: molecp_core::connections::servers_of(
                "- name: J\n  group: Jump hosts\n  host: j.example\n  jump-host: yes\n  hostkey: SHA256:abc\n\
                 \x20 modules:\n    - type: terminal\n    - type: files\n\
                 - name: s1\n  group: dep\n  host: s1.example\n  via: J\n  modules:\n    - type: terminal\n\
                 \x20   - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33001\n\
                 \x20     target: /var/run/mysqld/mysqld.sock\n\
                 \x20   - type: files\n      path: /data\n    - type: mount\n      path: /data\n      mount: data\n",
            )
            .unwrap(),
            ..Catalog::default()
        };
        let settings = Settings::with_default_login("u", "");
        let snapshot = Snapshot {
            servers: Vec::new(),
            sessions: Vec::new(),
            browsers: Vec::new(),
            touch_notices: Vec::new(),
            connection_blocker: None,
            mount_blocker: Some("sshfs missing".into()),
            drop_notices: Vec::new(),
            waiting_for_unlock: Vec::new(),
            security_key_present: true,
            security_key_used: false,
            active_tunnels: 0,
            mounted: 0,
        };
        let conflict = Conflict {
            server_id: "J".into(),
            sftp: false,
            name: "j.example".into(),
            known: vec!["SHA256:x".into()],
        };
        let inputs = Inputs {
            ai_grants: Vec::new(),
            login_denied: BTreeMap::new(),
            snapshot,
            has_saved_secrets: false,
            lock_remaining: None,
            locked: true,
            touch: Some("1/2 Jump host J".into()),
            terminal_app_name: "Terminal".into(),
            conflicts: vec![conflict],
            mcp_busy: false,
            ai_sources: vec![(
                "s1".into(),
                AiSourceView {
                    id: "files:s1".into(),
                    kind: "files",
                    module: "files".into(),
                    device_key: ":files".into(),
                    target: "/data".into(),
                    state: "on",
                    message: None,
                    entry: "s1:ai:files/files".into(),
                },
            )],
            network_run: None,
            outages: 0,
            declined_unlock: Vec::new(),
            favorite_runs: Vec::new(),
        };
        let o = build(&catalog, &settings, &inputs);
        assert_eq!(o.servers.len(), 2, "jump hosts have their own row (ADR 0033)");
        assert!(o.servers[0].jump_host);
        let s = &o.servers[1];
        assert_eq!(
            s.known_host_conflicts.len(),
            1,
            "jump host conflict shown in the row of its servers"
        );
        assert_eq!(s.forwards[0].port_text, "33001");
        assert_eq!(s.forwards[0].copy_items.len(), 3);
        let json = serde_json::to_value(&o).unwrap();
        assert_eq!(json["servers"][1]["sftp"]["defaultUser"], "u");
        assert_eq!(json["servers"][1]["knownHostConflicts"][0]["server"], "J");
        assert_eq!(json["servers"][1]["mount"]["waitingForKey"], false);
        assert_eq!(json["servers"][1]["modules"]["mount"], true);
        assert_eq!(json["servers"][1]["forwards"][0]["kind"], "database");
        assert_eq!(json["counts"]["activeTunnels"], 0);
        assert_eq!(json["counts"]["aiOpen"], 1);
        assert_eq!(json["servers"][1]["ai"][0]["deviceKey"], ":files");
        assert_eq!(json["servers"][1]["ai"][0]["state"], "on");
        assert!(
            json["servers"][0]["ai"].as_array().unwrap().is_empty(),
            "rows only of their connection"
        );
        assert_eq!(json["touch"]["text"], "1/2 Jump host J");
        assert!(json["favorites"].is_array());
    }
}
