//! Per-user settings, stored as one JSON file (camelCase field names) in the platform settings folder.
//! Shared data (connections) lives in connections.yaml, never here (ADR 0021, 0033).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use molecp_catalog::ai_access::AskMode;
use molecp_catalog::remote_data::DataRoles;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A favorites group (one click connects all its servers) – the model and its operations live in
/// `molecp_catalog::favorites`.
pub use molecp_catalog::favorites::FavoriteGroup;

/// A personal database login (password only in the secret store, account `database <id>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseLogin {
    pub id: String,
    pub name: String,
    pub user: String,
    /// Default database – PostgreSQL connects to it (empty: `postgres`), MySQL uses it for queries without one.
    #[serde(default)]
    pub database: String,
}

impl DatabaseLogin {
    pub const ACCOUNT_PREFIX: &'static str = "database ";

    /// Secret store account of the password (`database <UUID>`).
    pub fn secret_account(&self) -> String {
        format!("{}{}", Self::ACCOUNT_PREFIX, self.id)
    }

    pub fn title(&self) -> String {
        if self.name.is_empty() {
            self.user.clone()
        } else {
            format!("{} ({})", self.name, self.user)
        }
    }
}

/// Your settings of one files or mount module (ADR 0048) – on this device only, never in connections.yaml or exports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileModuleSettings {
    /// SSH identity this module logs in with (ADR 0030); empty = the connection's login.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub identity: String,
    /// Start folder (files) / remote path (mount); `None` = the module's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// AI file access `auto | named | off`; `None` = the module's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<String>,
}

impl FileModuleSettings {
    pub fn is_empty(&self) -> bool {
        self.identity.is_empty() && self.path.is_none() && self.ai.is_none()
    }

    /// Settings key of a module: `<server id>/<module key>` (`files`, a files module's name, or `mount`).
    pub fn key(server: &str, module: &str) -> String {
        format!("{server}/{module}")
    }

    /// The module key of a mount module.
    pub const MOUNT: &'static str = "mount";
}

/// How an SSH identity logs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IdentityAuth {
    /// A key file (`IdentityFile` + `IdentitiesOnly yes`); an empty path = ssh's default keys.
    #[default]
    Key,
    /// Password / keyboard-interactive (asked by the app, saved per `user@host` – ADR 0017).
    Password,
}

/// A personal SSH login (ADR 0030): user and key or password. One is the default for servers without an own login;
/// others are assigned per server in Connections (`identityAssignments`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshIdentity {
    pub id: String,
    pub name: String,
    /// Empty = no `User` line (ssh uses the local user name or the user's own `~/.ssh/config`).
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub auth: IdentityAuth,
    /// Key file for `auth: key` (`~` allowed); empty = ssh's default keys.
    #[serde(default)]
    pub key: String,
    /// `AddKeysToAgent yes` for this identity's servers in the exported SSH config (ADR 0049; default off = no line,
    /// the user's own `~/.ssh/config` decides).
    #[serde(default, rename = "addToAgent", skip_serializing_if = "std::ops::Not::not")]
    pub add_to_agent: bool,
}

impl SshIdentity {
    /// The key file if this identity logs in with an explicit key.
    pub fn key_file(&self) -> Option<String> {
        let key = molecp_core::text::trim_blank(&self.key);
        (self.auth == IdentityAuth::Key && !key.is_empty()).then(|| key.to_owned())
    }

    /// Whether the exported config adds this identity's key to the agent: never for a password login or a security
    /// key (ssh-agent and FIDO keys don't mix – "agent refused operation"; the check reads the key's `.pub`).
    pub fn adds_to_agent(&self) -> bool {
        self.add_to_agent
            && self.auth == IdentityAuth::Key
            && !self
                .key_file()
                .is_some_and(|k| molecp_platform::fido::is_security_key_identity(&k))
    }

    pub fn user_trimmed(&self) -> String {
        molecp_core::text::trim_blank(&self.user).to_owned()
    }

    /// Display name: the name, else the user, else "Identity".
    pub fn title(&self) -> String {
        let name = molecp_core::text::trim_blank(&self.name);
        if !name.is_empty() {
            name.to_owned()
        } else if !self.user_trimmed().is_empty() {
            self.user_trimmed()
        } else {
            "Identity".to_owned()
        }
    }
}

pub const DEFAULT_SSHFS_OPTIONS_MACOS: &str = "reconnect,modules=iconv,from_code=UTF-8,to_code=UTF-8-MAC,umask=0000";
pub const DEFAULT_SSHFS_OPTIONS_LINUX: &str = "reconnect";
/// Windows: no `reconnect` – sshfs' ssh logs in itself there, and a lost connection is mounted again by the app
/// (`mounts::without_reconnect`, ADR 0064 addendum 2026-12-14). Nothing else is needed by default.
pub const DEFAULT_SSHFS_OPTIONS_WINDOWS: &str = "";

fn yes() -> bool {
    true
}
fn five() -> i64 {
    5
}
/// The sshfs options of a new settings file on this OS (also Settings → Network & Mounts → Default).
pub fn default_sshfs_options_text() -> &'static str {
    if cfg!(target_os = "macos") {
        DEFAULT_SSHFS_OPTIONS_MACOS
    } else if cfg!(windows) {
        DEFAULT_SSHFS_OPTIONS_WINDOWS
    } else {
        DEFAULT_SSHFS_OPTIONS_LINUX
    }
}
fn default_sshfs_options() -> String {
    default_sshfs_options_text().to_owned()
}
fn default_mount_base() -> String {
    molecp_platform::paths::home()
        .join("mnt")
        .to_string_lossy()
        .into_owned()
}

/// Device settings of one remote MCP server (ADR 0034).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RemoteMcpSettings {
    /// Write tools may be offered (each call still asks).
    #[serde(default)]
    pub write_access: bool,
    /// Tool name → the decision and the fingerprint it was made for.
    #[serde(default)]
    pub tools: BTreeMap<String, ToolReview>,
    /// Tools chosen as table list / query tool of the Data tab (ADR 0075).
    #[serde(default, skip_serializing_if = "DataRoles::is_empty")]
    pub roles: DataRoles,
    /// Client certificate / CA files of the login (ADR 0034 addendum 2026-12-15).
    #[serde(flatten)]
    pub tls: TlsFiles,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolReview {
    pub fingerprint: String,
    /// `read`, `write` or `excluded` (`blocked` of older builds is read as excluded – ADR 0060).
    pub access: String,
}

/// Device settings of one API module (ADR 0060): the operation review, write access and the client certificate / CA
/// files – on this device only, never exported (the files' passphrase lives in the secret store).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ApiModuleSettings {
    /// Write operations may be offered (each call still asks).
    #[serde(default)]
    pub write_access: bool,
    /// Operation id → the decision and the fingerprint it was made for.
    #[serde(default)]
    pub operations: BTreeMap<String, ToolReview>,
    /// Client certificate / CA files of the login.
    #[serde(flatten)]
    pub tls: TlsFiles,
}

/// Device settings of one Monitor check (ADR 0070).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MonitorCheckSettings {
    #[serde(flatten)]
    pub tls: TlsFiles,
}

/// TLS choices of an API module's, MCP server's or Monitor check's login on this device (ADR 0070) – kept flat in the
/// module's settings (`clientCert`, `clientKey`, `clientKeychain`, `clientStore`, `caFile`, `caKeychain`). Settings of
/// builds before ADR 0070 hold only the file keys and read unchanged. At most one client choice and one CA choice is
/// set: [`Self::identity`] / [`Self::ca`] give the typed view, [`Self::set_identity`] / [`Self::set_ca`] keep it so.
/// Paths and fingerprints only – the key's passphrase and a kept Keychain copy live in the secret store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TlsFiles {
    /// `mtls: yes` from a file: a PKCS#12 (`.p12` / `.pfx`) or a PEM certificate (+ `client_key` unless inside).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client_cert: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client_key: String,
    /// macOS: SHA-256 fingerprint (hex) of a Keychain identity's certificate – exported per app run.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client_keychain: String,
    /// Windows: SHA-1 thumbprint (hex) of a certificate in `CurrentUser\MY` – Schannel's curl uses it in place.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client_store: String,
    /// Own CA file for an internal TLS certificate – never "insecure".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ca_file: String,
    /// macOS: SHA-256 fingerprint (hex) of a CA certificate the Keychain trusts.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ca_keychain: String,
}

/// Where the client certificate of a login comes from (ADR 0070).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientIdentity {
    None,
    /// A PKCS#12 or PEM file (`key`: a separate PEM key file).
    File {
        path: String,
        key: Option<String>,
    },
    /// macOS Keychain identity by its certificate's SHA-256.
    Keychain {
        sha256: String,
    },
    /// Windows certificate store (`CurrentUser\MY`) by SHA-1 thumbprint.
    CertStore {
        sha1: String,
    },
}

/// Where the CA that checks the server's certificate comes from (ADR 0070). `System` = curl's own trust.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaChoice {
    System,
    File(String),
    Keychain { sha256: String },
}

impl TlsFiles {
    pub fn identity(&self) -> ClientIdentity {
        if !self.client_keychain.is_empty() {
            ClientIdentity::Keychain {
                sha256: self.client_keychain.clone(),
            }
        } else if !self.client_store.is_empty() {
            ClientIdentity::CertStore {
                sha1: self.client_store.clone(),
            }
        } else if !self.client_cert.is_empty() {
            ClientIdentity::File {
                path: self.client_cert.clone(),
                key: Some(self.client_key.clone()).filter(|k| !k.is_empty()),
            }
        } else {
            ClientIdentity::None
        }
    }

    pub fn set_identity(&mut self, identity: ClientIdentity) {
        self.client_cert.clear();
        self.client_key.clear();
        self.client_keychain.clear();
        self.client_store.clear();
        match identity {
            ClientIdentity::None => {}
            ClientIdentity::File { path, key } => {
                self.client_cert = path;
                self.client_key = key.unwrap_or_default();
            }
            ClientIdentity::Keychain { sha256 } => self.client_keychain = sha256,
            ClientIdentity::CertStore { sha1 } => self.client_store = sha1,
        }
    }

    pub fn ca(&self) -> CaChoice {
        if !self.ca_keychain.is_empty() {
            CaChoice::Keychain {
                sha256: self.ca_keychain.clone(),
            }
        } else if !self.ca_file.is_empty() {
            CaChoice::File(self.ca_file.clone())
        } else {
            CaChoice::System
        }
    }

    pub fn set_ca(&mut self, ca: CaChoice) {
        self.ca_file.clear();
        self.ca_keychain.clear();
        match ca {
            CaChoice::System => {}
            CaChoice::File(path) => self.ca_file = path,
            CaChoice::Keychain { sha256 } => self.ca_keychain = sha256,
        }
    }
}

/// May AI assistants store file summaries (ADR 0037)? `None` in the settings = not chosen yet (asked once).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SummaryConsent {
    /// "Yes" – stored without asking.
    Always,
    /// "Yes, ask once per session" – once per access session of a source.
    Session,
    /// "Never" – the tool is not offered.
    Never,
}

fn default_mcp_log_days() -> u32 {
    molecp_catalog::mcp_log::DEFAULT_DAYS
}
fn default_query_history_days() -> u32 {
    30
}
fn default_glossary_gap_days() -> u32 {
    molecp_catalog::gaps::DEFAULT_DAYS
}
fn default_file_age() -> u32 {
    24
}

fn default_remount_attempts() -> u32 {
    crate::mounts::DEFAULT_REMOUNT_ATTEMPTS
}
fn default_remount_pause() -> u32 {
    crate::mounts::DEFAULT_REMOUNT_PAUSE_SECONDS
}
fn default_file_read_mb() -> u32 {
    molecp_catalog::files::DEFAULT_READ_MAX_MB
}
fn default_log_transfer_mb() -> u32 {
    200
}
fn default_log_seconds() -> u32 {
    300
}
fn default_log_rows() -> u32 {
    200
}
fn default_log_answer_kb() -> u32 {
    256
}
fn default_log_grid_rows() -> u32 {
    50_000
}

/// Light or dark windows (Settings → General). `System` follows the OS – the default; the forced variants exist
/// because a colleague's Linux desktop theme and the wish for the app differed (2026-11-28).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// Menu bar panel (ADR 0071): which optional parts it shows and the global shortcut that opens it. The panel's fixed
/// parts (search, favorites, active connections, attention) need no setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // one switch per panel part – the keys are the file format
pub struct PanelSettings {
    /// "Recent" rows above the favorites: the last connected modules not up right now (0 = no section, at most
    /// [`PanelSettings::MAX_RECENT`]).
    #[serde(default = "default_panel_recent")]
    pub recent: u32,
    /// A copy button for `127.0.0.1:<port>` on connected rows (shown on hover).
    #[serde(default = "yes")]
    pub copy_button: bool,
    /// Lock state of the saved values and the security key in the panel's header.
    #[serde(default = "yes")]
    pub lock_key: bool,
    /// Running AI assistant calls with a Stop button.
    #[serde(default = "yes")]
    pub ai_running: bool,
    /// The progress banner while connections come back after a network change.
    #[serde(default = "yes")]
    pub network_banner: bool,
    /// The menu bar / tray icon also shows Monitor outages and a dropped tunnel that waits for the unlock.
    #[serde(default = "yes")]
    pub status_icon: bool,
    /// Global shortcut that opens / closes the panel (Tauri accelerator, e.g. `Alt+CommandOrControl+M`); empty = none.
    #[serde(default)]
    pub hotkey: String,
}

impl PanelSettings {
    pub const MAX_RECENT: u32 = 5;
}

impl Default for PanelSettings {
    fn default() -> Self {
        Self {
            recent: default_panel_recent(),
            copy_button: true,
            lock_key: true,
            ai_running: true,
            network_banner: true,
            status_icon: true,
            hotkey: String::new(),
        }
    }
}

fn default_panel_recent() -> u32 {
    3
}

/// A module tunnel (`<server>+<module>`) or mount (`<server>:mount`) that came up, with the time (Unix seconds) –
/// the panel's "Recent" rows (ADR 0071).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentUse {
    pub entry: String,
    pub at: i64,
}

/// Entries `recent_connections` keeps – more than the panel shows, active ones are skipped there.
pub const RECENT_KEEP: usize = 12;

/// Moves `entry` to the front of the recent list (newest first, each entry once, at most [`RECENT_KEEP`]).
pub fn note_recent(list: &mut Vec<RecentUse>, entry: &str, at: i64) {
    list.retain(|r| r.entry != entry);
    list.insert(
        0,
        RecentUse {
            entry: entry.to_owned(),
            at,
        },
    );
    list.truncate(RECENT_KEEP);
}

/// Areas AI assistants may propose changes to (ADR 0065) – off = the area is not offered at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // one switch per area – the keys are the file format
pub struct AiChanges {
    #[serde(default)]
    pub connections: bool,
    /// Monitor checks – effective only while Monitor is on.
    #[serde(default)]
    pub monitor: bool,
    #[serde(default)]
    pub glossary: bool,
}

/// Parallel calls of AI assistants (ADR 0068, AI Assistants → Access → Parallel requests): one assistant's calls at
/// once overall and per server, calls per `run_parallel` batch, its default wait. Off = one call at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpParallel {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "default_parallel_overall")]
    pub overall: u32,
    #[serde(default = "default_parallel_per_server")]
    pub per_server: u32,
    #[serde(default = "default_parallel_max_calls")]
    pub max_calls: u32,
    #[serde(default = "default_parallel_wait")]
    pub wait_seconds: u32,
}

fn default_parallel_overall() -> u32 {
    molecp_catalog::parallel::DEFAULT_OVERALL
}
fn default_parallel_per_server() -> u32 {
    molecp_catalog::parallel::DEFAULT_PER_SERVER
}
fn default_parallel_max_calls() -> u32 {
    molecp_catalog::parallel::DEFAULT_MAX_CALLS
}
fn default_parallel_wait() -> u32 {
    molecp_catalog::parallel::DEFAULT_WAIT_SECONDS
}

impl Default for McpParallel {
    fn default() -> Self {
        Self {
            enabled: true,
            overall: default_parallel_overall(),
            per_server: default_parallel_per_server(),
            max_calls: default_parallel_max_calls(),
            wait_seconds: default_parallel_wait(),
        }
    }
}

impl McpParallel {
    /// The limits the MCP process applies (clamped to their ranges).
    pub fn limits(self) -> molecp_catalog::parallel::Limits {
        molecp_catalog::parallel::Limits {
            enabled: self.enabled,
            overall: self.overall,
            per_server: self.per_server,
            max_calls: self.max_calls,
            wait_seconds: self.wait_seconds,
        }
        .clamped()
    }
}

/// All settings. Unknown keys are kept (`ui`) so a newer UI's state survives an older engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // one bool per settings switch – the keys are the file format
pub struct Settings {
    /// Personal SSH logins (ADR 0030). Empty = no identity: ssh uses the local user name and its default keys
    /// (`id_ed25519`, `id_ed25519_sk`, …). Users with a security key add an identity with it in Settings → Logins & Keychain, so
    /// the app knows to wait for the key (`uses_security_key`).
    #[serde(default)]
    pub ssh_identities: Vec<SshIdentity>,
    /// Id of the identity used by servers without an own login (empty = none).
    #[serde(default)]
    pub default_identity: String,
    /// Server id → identity id, chosen in Connections's personal settings.
    #[serde(default)]
    pub identity_assignments: BTreeMap<String, String>,
    /// Servers in the SSH export.
    #[serde(default)]
    pub selected_servers: BTreeSet<String>,
    /// Servers in the Connect tab and the menu bar.
    #[serde(default)]
    pub connect_servers: BTreeSet<String>,
    /// Modules switched off on this device while their connection is in Connect, key `<server id>/<module key>`
    /// (`ModuleKind::device_key`). Only kept for ticked connections: unticking a connection, ticking it again or
    /// switching off its last module clears its entries (`set_connect`, `set_module`). Connections without host
    /// have no Connect checkbox: their entries stay while the connection exists (`set_local_module`, ADR 0053
    /// addendum 2026-12-15).
    #[serde(default)]
    pub disabled_modules: BTreeSet<String>,
    /// Local port per forward key (`<id>` / `<id>#<n>`); 0 = forward explicitly disabled by the user.
    #[serde(default)]
    pub port_overrides: BTreeMap<String, i64>,
    #[serde(default)]
    pub mount_overrides: BTreeMap<String, String>,
    /// Remote MCP modules (ADR 0034), key `<connection id>/<module name>`: the user's tool review and write access –
    /// on this device only, never exported.
    #[serde(default)]
    pub mcp_remote: BTreeMap<String, RemoteMcpSettings>,
    /// API modules (ADR 0060), key `<connection id>/<module name>`.
    #[serde(default)]
    pub api_modules: BTreeMap<String, ApiModuleSettings>,
    #[serde(default)]
    pub sftp_user_overrides: BTreeMap<String, String>,
    /// Your settings of files and mount modules (ADR 0048), key `<server id>/<module key>`.
    #[serde(default)]
    pub file_module_settings: BTreeMap<String, FileModuleSettings>,
    /// `SQLite` databases (source ids) whose copy on this computer is cached without encryption – the user's choice
    /// on this device, never in connections.yaml: a shared file must not switch the encryption off (ADR 0052
    /// addendum 2026-12-03).
    #[serde(default)]
    pub sqlite_cache_plain: BTreeSet<String>,
    #[serde(default = "default_mount_base")]
    pub mount_base: String,
    #[serde(default)]
    pub sshfs_path: String,
    #[serde(default = "default_sshfs_options")]
    pub sshfs_options: String,
    #[serde(default)]
    pub mysql_path: String,
    #[serde(default)]
    pub psql_path: String,
    /// `clickhouse-client` / `clickhouse` (ADR 0052); empty = detected.
    #[serde(default)]
    pub clickhouse_path: String,
    /// `sqlite3` on this computer – `SQLite` files read here (ADR 0052); empty = detected.
    #[serde(default)]
    pub sqlite_path: String,
    /// `mongosh` (ADR 0054); empty = detected.
    #[serde(default)]
    pub mongosh_path: String,
    /// `redis-cli` (ADR 0054); empty = detected.
    #[serde(default)]
    pub redis_cli_path: String,
    #[serde(default)]
    pub terminal_app: String,
    #[serde(default)]
    pub favorite_groups: Vec<FavoriteGroup>,
    #[serde(default)]
    pub extra_categories: Vec<String>,
    #[serde(default)]
    pub database_logins: Vec<DatabaseLogin>,
    /// Server id → database login id.
    #[serde(default)]
    pub database_login_assignments: BTreeMap<String, String>,
    /// Own data rules per database, `<connection>/<module>` (ADR 0083): tables / columns AI assistants never read, on this computer
    /// only – they add to the connection's rules and never undo one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub data_rules: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub glossary_path: Option<String>,
    /// Further glossary files next to the main one (`glossaryPath` / own copy) – e.g. one dedicated to a database
    /// (ADR 0044). Changed only by the Data tab's glossary commands.
    #[serde(default)]
    pub glossary_extra_paths: Vec<String>,
    #[serde(default = "yes")]
    pub askpass_auto_fill: bool,
    #[serde(default = "yes")]
    pub secret_lock_enabled: bool,
    #[serde(default = "five")]
    pub secret_lock_minutes: i64,
    /// "Keychain or password" (ADR 0059): after the timeout lock, ask the unlock password instead of Touch ID.
    #[serde(default)]
    pub secret_lock_password: bool,
    #[serde(default)]
    pub appearance: Appearance,
    #[serde(default = "yes")]
    pub menu_bar_enabled: bool,
    #[serde(default)]
    pub show_window_at_launch: bool,
    /// Settings → General → "Check for new versions" (ADR 0057): asks GitHub for published releases at launch and
    /// once a day and suggests a newer one – never downloads or installs. Default on (user, 2026-12-08).
    #[serde(default = "yes")]
    pub update_check: bool,
    /// Settings → General → "Show new versions in a popup at app start" (plan 2026-12-update-notice, ADR 0057
    /// addendum): the What's new window, unfocused, once per version. The window's "Don't show update notices in a
    /// popup" switches it off. Default on (user, 2026-12-10).
    #[serde(default = "yes")]
    pub update_popup: bool,
    /// The version whose What's new window was shown – the app starts at every login, so it is remembered here.
    #[serde(default)]
    pub update_shown: Option<String>,
    /// MoleCP → Requirements → "Ignore": ids of missing tools the user does not want (e.g. the VS Code MCP entry
    /// without VS Code). They stay listed, greyed, but raise no warning in the sidebar, the panel or Settings.
    #[serde(default)]
    pub ignored_requirements: Vec<String>,
    #[serde(default = "yes")]
    pub launch_at_login: bool,
    /// "Open at login" reached the OS once – at the first start (default on) or by the toggle. From then on only the
    /// toggle changes the login item: a user who removed it elsewhere is not overridden at every start. Builds before
    /// 2026-11-29 wrote the login item only when toggled, so the default never took effect.
    #[serde(default)]
    pub launch_at_login_applied: bool,
    #[serde(default = "yes")]
    pub mcp_enabled: bool,
    /// Settings → General → "Monitor" (ADR 0058): scheduled checks of web pages – off by default; off = no tab, no
    /// requests, no MCP tools. The setup wizard asks once.
    #[serde(default)]
    pub monitor_enabled: bool,
    /// AI Assistants → Access → "Monitor tools": `monitor_status` / `monitor_page` for AI assistants (each check still
    /// decides what it shares – default nothing). Effective only while MCP and Monitor are on.
    #[serde(default = "yes")]
    pub monitor_mcp: bool,
    /// Device settings of Monitor checks by check id (ADR 0070): the client certificate / own CA of a check's login –
    /// a path or fingerprint means nothing on another computer, so never in `monitors.yaml` or an export.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub monitor_checks: BTreeMap<String, MonitorCheckSettings>,
    /// AI Assistants → Access → "Changes" (ADR 0065): areas whose items AI assistants may *propose* to add or change –
    /// every proposal is shown in a dialog and applied only by the user's click. All off by default.
    #[serde(default)]
    pub ai_changes: AiChanges,
    /// How often AI assistants ask before they use a connection (ADR 0076; AI Assistants → Access, menu bar).
    #[serde(default)]
    pub ai_ask_mode: AskMode,
    /// Connections blocked for AI assistants on this computer (ADR 0076): connection id → when (Unix seconds). Never
    /// in connections.yaml or an export.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ai_blocked: BTreeMap<String, i64>,
    /// Two connections to the same server the user wants to keep apart ("It's Intended", ADR 0086): `<id> <id>`, sorted – only
    /// on this computer, no hint for them any more.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub intended_duplicates: BTreeSet<String>,
    #[serde(default = "yes")]
    pub reconnect_on_network_change: bool,
    #[serde(default = "yes")]
    pub notify_tunnel_drop: bool,
    #[serde(default = "yes")]
    pub auto_reconnect_tunnels: bool,
    /// Mount again automatically after the connection of a mount was lost (ADR 0020 addendum 2026-12-07).
    #[serde(default = "yes")]
    pub auto_remount: bool,
    /// Attempts of one automatic remount while the server is down (1–1000).
    #[serde(default = "default_remount_attempts")]
    pub remount_attempts: u32,
    /// Seconds before each remount attempt (1–3600).
    #[serde(default = "default_remount_pause")]
    pub remount_pause_seconds: u32,
    #[serde(default = "yes")]
    pub key_removal_watch: bool,
    #[serde(default = "yes")]
    pub key_removal_disconnect: bool,
    #[serde(default = "yes")]
    pub key_removal_lock: bool,
    /// Stored file metadata older than this is read again when a source is accessed (a module may override it).
    #[serde(default = "default_file_age")]
    pub file_catalog_max_age_hours: u32,
    /// Largest file `read_file` hands to an assistant, in MB (1–100; a module's `max-file-size` overrides it).
    #[serde(default = "default_file_read_mb")]
    pub file_read_max_mb: u32,
    /// `None` = not chosen yet: the first summary asks once.
    #[serde(default)]
    pub file_summaries: Option<SummaryConsent>,
    /// MCP activity log files (ADR 0040, "Write log files"): off by default – requests may contain personal data (SQL
    /// literals, search words). The live Activity view works without them (in memory only, addendum 2026-11-30).
    #[serde(default)]
    pub mcp_log_enabled: bool,
    /// Days the MCP log keeps its day files (1–365).
    #[serde(default = "default_mcp_log_days")]
    pub mcp_log_days: u32,
    /// Statements run in the Query tab are kept on this computer (ADR 0079). Off: nothing is kept, the file is removed.
    #[serde(default = "yes")]
    pub query_history: bool,
    /// Days without another run after which a statement is forgotten (1–365).
    #[serde(default = "default_query_history_days")]
    pub query_history_days: u32,
    /// Words AI assistants searched for that no glossary term explains are noted (ADR 0084). Off by default – search words
    /// may contain personal data; switching it off removes the file.
    #[serde(default)]
    pub glossary_gaps: bool,
    /// Days such a search is kept (1–365).
    #[serde(default = "default_glossary_gap_days")]
    pub glossary_gap_days: u32,
    /// Parallel calls of AI assistants (ADR 0068).
    #[serde(default)]
    pub mcp_parallel: McpParallel,
    /// Log modules (ADR 0062, AI Assistants → Access → Logs; a module's `max-transfer` / `max-time` / `max-rows`
    /// override the first three): bytes one run may bring to this computer (compressed), its time on the server, rows
    /// of one AI answer, size of one AI answer, rows the Data tab loads.
    #[serde(default = "default_log_transfer_mb")]
    pub log_max_transfer_mb: u32,
    #[serde(default = "default_log_seconds")]
    pub log_max_seconds: u32,
    #[serde(default = "default_log_rows")]
    pub log_max_rows: u32,
    #[serde(default = "default_log_answer_kb")]
    pub log_max_answer_kb: u32,
    #[serde(default = "default_log_grid_rows")]
    pub log_max_grid_rows: u32,
    /// Menu bar panel parts and its global shortcut (ADR 0071).
    #[serde(default)]
    pub panel: PanelSettings,
    /// Module tunnels / mounts that came up, newest first (ADR 0071) – written by the app, never by the web view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_connections: Vec<RecentUse>,
    /// UI-only state (tabs, Data tab queries, hidden columns, export options, filter history, …), owned by the
    /// frontend; the engine stores it verbatim.
    #[serde(default)]
    pub ui: BTreeMap<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        // An empty JSON object applies every serde default above – one source of truth for defaults.
        serde_json::from_value(Value::Object(serde_json::Map::new())).unwrap_or_else(|_| unreachable_defaults())
    }
}

/// Never reached (all fields have defaults); keeps `Default` free of `unwrap`.
fn unreachable_defaults() -> Settings {
    Settings {
        ssh_identities: Vec::new(),
        default_identity: String::new(),
        identity_assignments: BTreeMap::new(),
        selected_servers: BTreeSet::new(),
        connect_servers: BTreeSet::new(),
        disabled_modules: BTreeSet::new(),
        port_overrides: BTreeMap::new(),
        mount_overrides: BTreeMap::new(),
        mcp_remote: BTreeMap::new(),
        api_modules: BTreeMap::new(),
        sftp_user_overrides: BTreeMap::new(),
        file_module_settings: BTreeMap::new(),
        sqlite_cache_plain: BTreeSet::new(),
        mount_base: default_mount_base(),
        sshfs_path: String::new(),
        sshfs_options: default_sshfs_options(),
        mysql_path: String::new(),
        psql_path: String::new(),
        clickhouse_path: String::new(),
        sqlite_path: String::new(),
        mongosh_path: String::new(),
        redis_cli_path: String::new(),
        terminal_app: String::new(),
        favorite_groups: Vec::new(),
        extra_categories: Vec::new(),
        database_logins: Vec::new(),
        database_login_assignments: BTreeMap::new(),
        data_rules: BTreeMap::new(),
        glossary_path: None,
        glossary_extra_paths: Vec::new(),
        askpass_auto_fill: true,
        secret_lock_enabled: true,
        secret_lock_minutes: 5,
        secret_lock_password: false,
        appearance: Appearance::System,
        menu_bar_enabled: true,
        show_window_at_launch: false,
        update_check: true,
        update_popup: true,
        update_shown: None,
        ignored_requirements: Vec::new(),
        launch_at_login: true,
        launch_at_login_applied: false,
        mcp_enabled: true,
        monitor_enabled: false,
        monitor_mcp: true,
        monitor_checks: BTreeMap::new(),
        ai_changes: AiChanges::default(),
        ai_ask_mode: AskMode::default(),
        ai_blocked: BTreeMap::new(),
        intended_duplicates: BTreeSet::new(),
        reconnect_on_network_change: true,
        notify_tunnel_drop: true,
        auto_reconnect_tunnels: true,
        auto_remount: true,
        remount_attempts: default_remount_attempts(),
        remount_pause_seconds: default_remount_pause(),
        key_removal_watch: true,
        key_removal_disconnect: true,
        key_removal_lock: true,
        file_catalog_max_age_hours: default_file_age(),
        file_read_max_mb: default_file_read_mb(),
        file_summaries: None,
        mcp_log_enabled: false,
        mcp_log_days: default_mcp_log_days(),
        query_history: true,
        query_history_days: default_query_history_days(),
        glossary_gaps: false,
        glossary_gap_days: default_glossary_gap_days(),
        mcp_parallel: McpParallel::default(),
        log_max_transfer_mb: default_log_transfer_mb(),
        log_max_seconds: default_log_seconds(),
        log_max_rows: default_log_rows(),
        log_max_answer_kb: default_log_answer_kb(),
        log_max_grid_rows: default_log_grid_rows(),
        panel: PanelSettings::default(),
        recent_connections: Vec::new(),
        ui: BTreeMap::new(),
    }
}

/// Login fields of builds before SSH identities (ADR 0030). No longer part of [`Settings`]: [`Settings::load`]
/// turns them into one identity once and they vanish with the next save (conversion added 2026-11-28 – remove it
/// when no colleague runs a build from before that date).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FormerLogin {
    #[serde(default)]
    last_user: String,
    #[serde(default)]
    identity_file: String,
    #[serde(default = "yes")]
    use_identity_file: bool,
    /// The former global `AddKeysToAgent` switch (until 2026-12-01, ADR 0049).
    #[serde(default)]
    add_keys_to_agent: bool,
}

/// The former global `AddKeysToAgent yes` becomes the setting of every key identity (ADR 0049); the key vanishes
/// with the next save. Without an identity there is nothing to carry it – ssh's own config decides then.
fn take_former_agent_switch(settings: &mut Settings, text: &str) {
    let Ok(former) = serde_json::from_str::<FormerLogin>(text) else {
        return;
    };
    if former.add_keys_to_agent {
        for identity in &mut settings.ssh_identities {
            identity.add_to_agent |= identity.auth == IdentityAuth::Key;
        }
    }
}

/// Id of the converted identity – the id those builds already used, so assignments to it stay valid.
const FORMER_LOGIN_ID: &str = "default";

/// Adds the identity of the former login fields while no identity exists; nothing when they are empty (ssh's own
/// user and keys – the same as no identity).
fn take_former_login(settings: &mut Settings, text: &str) {
    if !settings.ssh_identities.is_empty() {
        return;
    }
    let Ok(former) = serde_json::from_str::<FormerLogin>(text) else {
        return;
    };
    let user = molecp_core::text::trim_blank(&former.last_user).to_owned();
    let key = if former.use_identity_file {
        molecp_core::text::trim_blank(&former.identity_file).to_owned()
    } else {
        String::new()
    };
    if user.is_empty() && key.is_empty() {
        return;
    }
    settings.ssh_identities.push(SshIdentity {
        id: FORMER_LOGIN_ID.to_owned(),
        name: "Default".to_owned(),
        user,
        auth: IdentityAuth::Key,
        key,
        add_to_agent: false,
    });
    FORMER_LOGIN_ID.clone_into(&mut settings.default_identity);
}

/// Settings file location.
pub fn settings_path() -> PathBuf {
    molecp_platform::paths::config_dir().join("settings.json")
}

/// Error while reading or writing the settings file.
#[derive(Debug)]
pub enum SettingsError {
    Io(PathBuf, std::io::Error),
    Format(PathBuf, serde_json::Error),
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(p, e) => write!(f, "{}: {e}", p.display()),
            Self::Format(p, e) => write!(f, "{}: invalid settings – {e}", p.display()),
        }
    }
}

impl std::error::Error for SettingsError {}

impl Settings {
    /// The login item still has to be written for "Open at login" (on, never applied yet – first start). Never true
    /// for a user who switched it off.
    pub fn login_item_pending(&self) -> bool {
        self.launch_at_login && !self.launch_at_login_applied
    }

    /// Reads the settings file; a missing file gives the defaults.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let mut settings: Self =
                    serde_json::from_str(&text).map_err(|e| SettingsError::Format(path.to_owned(), e))?;
                take_former_login(&mut settings, &text);
                take_former_agent_switch(&mut settings, &text);
                Ok(settings)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(SettingsError::Io(path.to_owned(), e)),
        }
    }

    /// Writes atomically with 0600 (the file names servers and database users, no secrets).
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        let text = serde_json::to_string_pretty(self).map_err(|e| SettingsError::Format(path.to_owned(), e))?;
        molecp_platform::fs::write_private(path, text.as_bytes()).map_err(|e| SettingsError::Io(path.to_owned(), e))
    }

    /// Settings whose default identity logs in as `user` with `key` (empty = ssh's default keys) – the starting point
    /// of tests in the crates built on the settings.
    pub fn with_default_login(user: &str, key: &str) -> Self {
        let mut settings = Self::default();
        settings.ssh_identities.push(SshIdentity {
            id: "default".to_owned(),
            name: "Default".to_owned(),
            user: user.to_owned(),
            auth: IdentityAuth::Key,
            key: key.to_owned(),
            add_to_agent: false,
        });
        "default".clone_into(&mut settings.default_identity);
        settings
    }

    /// The default identity (`None` = servers without an own login get no user and no key from the app).
    pub fn default_identity(&self) -> Option<SshIdentity> {
        self.ssh_identities
            .iter()
            .find(|i| i.id == self.default_identity)
            .cloned()
    }

    /// The identity assigned to a server in its personal settings (an assignment to a removed identity is ignored).
    pub fn assigned_identity(&self, server_id: &str) -> Option<SshIdentity> {
        let id = self.identity_assignments.get(server_id)?;
        self.ssh_identities.iter().find(|i| &i.id == id).cloned()
    }

    /// Your settings of a files / mount module (ADR 0048) – default when none are set.
    pub fn file_module(&self, server_id: &str, module: &str) -> FileModuleSettings {
        self.file_module_settings
            .get(&FileModuleSettings::key(server_id, module))
            .cloned()
            .unwrap_or_default()
    }

    /// The identity a files / mount module logs in with (a removed identity is ignored).
    pub fn module_identity(&self, server_id: &str, module: &str) -> Option<SshIdentity> {
        let id = self.file_module(server_id, module).identity;
        self.ssh_identities.iter().find(|i| i.id == id).cloned()
    }

    /// The client path set for an engine (empty = detected); `MariaDB` shares MySQL's (ADR 0051).
    pub fn client_setting(&self, engine: molecp_core::models::DatabaseEngine) -> &str {
        use molecp_core::models::DatabaseEngine as E;
        match engine {
            E::Mysql | E::Mariadb => &self.mysql_path,
            E::Postgresql => &self.psql_path,
            E::Clickhouse => &self.clickhouse_path,
            E::Sqlite => &self.sqlite_path,
            E::Mongodb => &self.mongosh_path,
            E::Redis => &self.redis_cli_path,
            // the system's curl – no path to set (ADR 0085)
            E::Elasticsearch => "",
        }
    }

    /// Local port of a forward key: override (0 = off) or the yaml default.
    /// A module the user switched off on this device (its connection may still be in Connect).
    pub fn module_off(&self, server_id: &str, module_key: &str) -> bool {
        self.disabled_modules.contains(&format!("{server_id}/{module_key}"))
    }

    /// Connect selection of one connection (ADR 0053): on = in Connect with every module, off = not in Connect.
    pub fn set_connect(&mut self, server_id: &str, on: bool) {
        if on {
            self.connect_servers.insert(server_id.to_owned());
        } else {
            self.connect_servers.remove(server_id);
        }
        self.clear_disabled_modules(server_id);
    }

    /// Switches one module of a connection (ADR 0053); `all` = the device keys of every module of it. A module of an
    /// unticked connection ticks the connection with only this module on; the last module off unticks it.
    pub fn set_module(&mut self, server_id: &str, module_key: &str, on: bool, all: &[String]) {
        let entry = format!("{server_id}/{module_key}");
        if !self.connect_servers.contains(server_id) {
            if !on {
                return;
            }
            self.connect_servers.insert(server_id.to_owned());
            self.clear_disabled_modules(server_id);
            for key in all.iter().filter(|k| *k != module_key) {
                self.disabled_modules.insert(format!("{server_id}/{key}"));
            }
            return;
        }
        if on {
            self.disabled_modules.remove(&entry);
        } else {
            self.disabled_modules.insert(entry);
        }
        if all.iter().all(|k| self.module_off(server_id, k)) {
            self.connect_servers.remove(server_id);
            self.clear_disabled_modules(server_id);
        }
    }

    /// Switches one module of a connection without host (MCP by URL, APIs, local folders, `SQLite` files on this
    /// computer – ADR 0053 addendum 2026-12-15): no Connect checkbox is its parent, so an entry is simply "off" and
    /// switching every module off changes nothing else.
    pub fn set_local_module(&mut self, connection: &str, module_key: &str, on: bool) {
        let entry = format!("{connection}/{module_key}");
        if on {
            self.disabled_modules.remove(&entry);
        } else {
            self.disabled_modules.insert(entry);
        }
    }

    fn clear_disabled_modules(&mut self, server_id: &str) {
        let prefix = format!("{server_id}/");
        self.disabled_modules.retain(|k| !k.starts_with(&prefix));
    }

    pub fn forward_port(&self, key: &str, default: Option<i64>) -> Option<i64> {
        match self.port_overrides.get(key) {
            Some(0) => None,
            Some(port) => Some(*port),
            None => default,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// ADR 0071: the recent list keeps each entry once, newest first, and a fixed number of entries.
    #[test]
    fn recent_moves_to_the_front() {
        let mut list = Vec::new();
        note_recent(&mut list, "a+db", 1);
        note_recent(&mut list, "b:mount", 2);
        note_recent(&mut list, "a+db", 3);
        assert_eq!(
            list,
            vec![
                RecentUse {
                    entry: "a+db".into(),
                    at: 3
                },
                RecentUse {
                    entry: "b:mount".into(),
                    at: 2
                }
            ]
        );
        for i in 0..20 {
            note_recent(&mut list, &format!("s{i}+x"), i);
        }
        assert_eq!(list.len(), RECENT_KEEP);
        assert_eq!(list[0].entry, "s19+x");
        let defaults = Settings::default();
        assert_eq!(defaults.panel, PanelSettings::default());
        assert_eq!((defaults.panel.recent, defaults.panel.hotkey.as_str()), (3, ""));
        assert!(defaults.panel.copy_button && defaults.panel.lock_key && defaults.panel.ai_running);
        let read: Settings = serde_json::from_str(r#"{"panel":{"recent":0,"hotkey":"Alt+Ctrl+M"}}"#).unwrap();
        assert_eq!(read.panel.recent, 0);
        assert!(
            read.panel.network_banner && read.panel.status_icon,
            "missing keys keep their default"
        );
    }

    /// ADR 0070: settings of builds before it (PEM paths only) read as a file choice; one choice at a time.
    #[test]
    fn tls_choice_reads_old_keys_and_keeps_one_choice() {
        let old: ApiModuleSettings = serde_json::from_str(
            r#"{"writeAccess":false,"clientCert":"/c.pem","clientKey":"/k.pem","caFile":"/ca.pem"}"#,
        )
        .unwrap();
        assert_eq!(
            old.tls.identity(),
            ClientIdentity::File {
                path: "/c.pem".into(),
                key: Some("/k.pem".into())
            }
        );
        assert_eq!(old.tls.ca(), CaChoice::File("/ca.pem".into()));
        let mut tls = old.tls;
        tls.set_identity(ClientIdentity::Keychain { sha256: "ab".into() });
        tls.set_ca(CaChoice::Keychain { sha256: "cd".into() });
        assert!(tls.client_cert.is_empty() && tls.client_key.is_empty() && tls.ca_file.is_empty());
        let text = serde_json::to_string(&tls).unwrap();
        assert_eq!(text, r#"{"clientKeychain":"ab","caKeychain":"cd"}"#);
        tls.set_identity(ClientIdentity::None);
        tls.set_ca(CaChoice::System);
        assert_eq!(tls, TlsFiles::default());
    }

    /// ADR 0053: the connection checkbox sets every module; a single module ticks / unticks the connection.
    #[test]
    fn module_switches_follow_the_connection() {
        let all: Vec<String> = [":terminal", "mysql", ":files"].map(str::to_owned).to_vec();
        let mut s = Settings::default();
        s.set_connect("a", true);
        assert!(s.connect_servers.contains("a") && s.disabled_modules.is_empty());
        s.set_module("a", "mysql", false, &all);
        assert!(s.module_off("a", "mysql") && !s.module_off("a", ":terminal"));
        // ticking the connection again switches every module on
        s.set_connect("a", true);
        assert!(!s.module_off("a", "mysql"));
        // the last module off unticks the connection and leaves no entries behind
        for key in &all {
            s.set_module("a", key, false, &all);
        }
        assert!(!s.connect_servers.contains("a") && s.disabled_modules.is_empty());
        // a module of an unticked connection ticks it with only this module on
        s.set_module("a", ":files", true, &all);
        assert!(s.connect_servers.contains("a"));
        assert!(s.module_off("a", ":terminal") && s.module_off("a", "mysql") && !s.module_off("a", ":files"));
        // switching off a module of an unticked connection changes nothing
        s.set_connect("a", false);
        s.set_module("a", "mysql", false, &all);
        assert!(!s.connect_servers.contains("a") && s.disabled_modules.is_empty());
        // keys of another connection with the same prefix stay
        s.set_connect("ab", true);
        s.set_module("ab", ":terminal", false, &all);
        s.set_connect("a", false);
        assert!(s.module_off("ab", ":terminal"));
    }

    /// ADR 0053 addendum 2026-12-15: a module of a connection without host is switched on its own – no parent.
    #[test]
    fn local_module_switches_need_no_connect_selection() {
        let mut s = Settings::default();
        s.set_local_module("api", "billing", false);
        s.set_local_module("api", "open", false);
        assert!(s.module_off("api", "billing") && s.module_off("api", "open"));
        assert!(s.connect_servers.is_empty());
        s.set_local_module("api", "billing", true);
        assert!(!s.module_off("api", "billing") && s.module_off("api", "open"));
    }

    /// Builds before 2026-11-29 stored `launchAtLogin` without ever writing the login item: still pending once. A
    /// user who switched it off is never touched.
    #[test]
    fn login_item_pending_only_when_on_and_not_applied() {
        let earlier: Settings = serde_json::from_str(r#"{"launchAtLogin": true}"#).unwrap();
        assert!(earlier.login_item_pending());
        let off: Settings = serde_json::from_str(r#"{"launchAtLogin": false}"#).unwrap();
        assert!(!off.login_item_pending());
        let applied: Settings =
            serde_json::from_str(r#"{"launchAtLogin": true, "launchAtLoginApplied": true}"#).unwrap();
        assert!(!applied.login_item_pending());
        assert!(
            serde_json::to_string(&applied)
                .unwrap()
                .contains("\"launchAtLoginApplied\":true")
        );
    }

    #[test]
    fn defaults() {
        let s = Settings::default();
        assert!(s.menu_bar_enabled && s.launch_at_login && s.askpass_auto_fill && s.secret_lock_enabled);
        assert!(!s.show_window_at_launch);
        assert!(
            s.login_item_pending(),
            "first start: the default login item is still to be written"
        );
        assert_eq!(s.secret_lock_minutes, 5);
        assert!(s.ssh_identities.is_empty() && s.default_identity().is_none());
        assert_eq!(s.appearance, Appearance::System);
        let dark: Settings = serde_json::from_str(r#"{"appearance": "dark"}"#).unwrap();
        assert_eq!(dark.appearance, Appearance::Dark);
        assert!(serde_json::from_str::<Settings>(r#"{"appearance": "blue"}"#).is_err());
    }

    #[test]
    fn former_login_becomes_an_identity_once() {
        let load = |text: &str| {
            let mut s: Settings = serde_json::from_str(text).unwrap();
            take_former_login(&mut s, text);
            s
        };
        let former = load(r#"{"lastUser":"me","identityFile":"~/.ssh/k","useIdentityFile":true}"#);
        let default = former.default_identity().unwrap();
        assert_eq!(
            (default.id.as_str(), default.user.as_str(), default.key_file()),
            ("default", "me", Some("~/.ssh/k".to_owned()))
        );
        let saved = serde_json::to_string(&former).unwrap();
        assert!(
            !saved.contains("lastUser") && !saved.contains("identityFile"),
            "{saved}"
        );
        let off = load(r#"{"lastUser":"me","identityFile":"~/.ssh/k","useIdentityFile":false}"#);
        assert_eq!(off.default_identity().unwrap().key_file(), None);
        assert!(
            load(r#"{"lastUser":" ","identityFile":""}"#).ssh_identities.is_empty(),
            "empty = no identity"
        );
        let edited_already =
            load(r#"{"lastUser":"old","sshIdentities":[{"id":"a","name":"A"}],"defaultIdentity":"a"}"#);
        assert_eq!(edited_already.default_identity().unwrap().user, "", "identities win");
    }

    #[test]
    fn identities_and_assignments() {
        let edited: Settings = serde_json::from_str(
            r#"{"lastUser":"old","sshIdentities":[{"id":"a","name":"Work","user":"w","auth":"password"},
                {"id":"b","name":"Partner","key":"~/.ssh/p"}],"defaultIdentity":"a",
                "identityAssignments":{"s1":"b","s2":"gone"}}"#,
        )
        .unwrap();
        assert_eq!(edited.default_identity().unwrap().auth, IdentityAuth::Password);
        assert_eq!(
            edited.assigned_identity("s1").unwrap().key_file(),
            Some("~/.ssh/p".to_owned())
        );
        assert!(edited.assigned_identity("s2").is_none(), "removed identity");
        let none: Settings = serde_json::from_str(r#"{"sshIdentities":[{"id":"a","name":"A"}]}"#).unwrap();
        assert!(none.default_identity().is_none(), "no default chosen");
    }

    #[test]
    fn former_agent_switch_moves_to_key_identities() {
        let dir = std::env::temp_dir().join(format!("molecp-agent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            r#"{"addKeysToAgent":true,"sshIdentities":[{"id":"a","name":"A","key":"~/.ssh/a"},
                {"id":"p","name":"P","auth":"password"}],"defaultIdentity":"a"}"#,
        )
        .unwrap();
        let s = Settings::load(&path).unwrap();
        assert!(s.ssh_identities[0].add_to_agent && s.ssh_identities[0].adds_to_agent());
        assert!(!s.ssh_identities[1].add_to_agent, "a password identity has no key");
        let saved = serde_json::to_string(&s).unwrap();
        assert!(!saved.contains("addKeysToAgent") && saved.contains(r#""addToAgent":true"#));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_unknown_ui_state() {
        let s: Settings = serde_json::from_str(r#"{"ui":{"mainTab":"data"}}"#).unwrap();
        assert_eq!(s.ui.get("mainTab"), Some(&Value::String("data".into())));
    }
}
