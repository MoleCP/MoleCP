//! Connections file (`connections.yaml`, ADR 0033): a connection says *how* to reach something (SSH host, optionally
//! through a jump host, or a direct URL), its modules say *what* to do there (terminal, files, mount, database,
//! port forward, remote MCP server).
//!
//! The same format is the app's own store and the shared files (`connections_team_<suffix>.yaml`, …). Shared files
//! come from chat – untrusted input: every value is checked by [`Connection::problem`] on load (and again before a
//! save), a second line of defense stays in `config::single_line`.
//!
//! The runtime still works on [`ServerEntry`] (tunnels, mounts, sessions, config rendering): [`Connection::server`]
//! projects a connection onto it, so the ssh behavior stays the one the golden files pin.

use std::collections::HashSet;
use std::fmt::Write as _;

use crate::data_rule::{DataRules, FieldRule};
use crate::log_format::{CsvDelimiter, LogFormat, LogPattern, is_field_name, is_table_name, path_problem};
use crate::models::{
    AddressFamily, AiAccess, CatalogError, CloudProxy, DatabaseEngine, DatabaseProtocol, DatabaseTls, FileModuleEntry,
    Files, ForwardEntry, ForwardKind, LoginAuth, ServerEntry, SftpEntry, SqliteFile, SqliteProcess, SshOptions,
    is_host_name, is_valid_alias, target_host,
};
use crate::text::{has_control_characters, last_path_component, lower, trim_blank};
use crate::yaml::{self, Value, quote};

/// Hours a fetched `SQLite` copy is cached when the module sets none (user, 2026-12-01: 24 h, ADR 0052).
pub const DEFAULT_CACHE_HOURS: u32 = 24;
/// Upper bound of `cache-hours` (30 days).
pub const MAX_CACHE_HOURS: u32 = 720;

/// First key of every connections file – recognizes the file by content, never by its name ("… (1).yaml").
pub const FORMAT: &str = "molecp-connections";
/// Format version written by this build; files with a higher version are rejected (fail visibly).
pub const VERSION: i64 = 2;

/// The version a file is written with: 2 only when it holds data rules (ADR 0083). An older app would ignore those keys
/// and with them the protection – version 2 makes it refuse the file; every other file stays readable for it.
fn version_of(connections: &[Connection]) -> i64 {
    let rules = connections.iter().any(|c| !c.data_rules().is_empty());
    if rules { 2 } else { 1 }
}

/// Team or personal – of a connection (inherited by its modules) or a module (override).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Scope {
    #[default]
    Team,
    Personal,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Team => "team",
            Self::Personal => "personal",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match lower(value).as_str() {
            "team" => Some(Self::Team),
            "personal" => Some(Self::Personal),
            _ => None,
        }
    }
}

/// What a file contains: the app's store and "Complete" exports hold both scopes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FileScope {
    #[default]
    Complete,
    Team,
    Personal,
}

impl FileScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Team => "team",
            Self::Personal => "personal",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match lower(value).as_str() {
            "complete" => Some(Self::Complete),
            "team" => Some(Self::Team),
            "personal" => Some(Self::Personal),
            _ => None,
        }
    }

    /// Does an entry of this scope go into a file of this kind?
    pub fn includes(self, scope: Scope) -> bool {
        match self {
            Self::Complete => true,
            Self::Team => scope == Scope::Team,
            Self::Personal => scope == Scope::Personal,
        }
    }
}

/// Login of an API module (ADR 0060) or a remote MCP server (ADR 0034 addendum 2026-12-15). Values (keys, tokens,
/// passwords, client secrets) live only in the secret store of the device; the file names the kind and the non-secret
/// parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HttpAuth {
    #[default]
    None,
    /// A key in a header, query parameter or cookie (`key-in`, `key-name`).
    ApiKey,
    /// A static token (`Authorization: Bearer …`).
    Bearer,
    /// User + password.
    Basic,
    Digest,
    Ntlm,
    /// Kerberos / SPNEGO – the system's ticket, no value saved.
    Negotiate,
    /// OAuth 2 client credentials (`token-url`, `client-id`, `scopes`; client secret saved).
    OauthClient,
    /// OAuth 2 authorization code + PKCE in the browser (`authorization-url`, `token-url` or `discovery-url`).
    OauthCode,
    /// OAuth 2 device code (`device-url`, `token-url`).
    OauthDevice,
    /// `OpenID` Connect discovery (`discovery-url`) – then like `oauth-code`.
    Oidc,
    /// AWS Signature Version 4 (`region`, `service`; access key id + secret saved).
    AwsSigv4,
    /// MCP servers only (`auth: oauth`, ADR 0034): the server's own OAuth 2.1 – discovery from its metadata, dynamic
    /// client registration, browser with PKCE.
    McpOauth,
}

impl HttpAuth {
    pub const ALL: [HttpAuth; 13] = [
        Self::None,
        Self::ApiKey,
        Self::Bearer,
        Self::Basic,
        Self::Digest,
        Self::Ntlm,
        Self::Negotiate,
        Self::OauthClient,
        Self::OauthCode,
        Self::OauthDevice,
        Self::Oidc,
        Self::AwsSigv4,
        Self::McpOauth,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ApiKey => "api-key",
            Self::Bearer => "bearer",
            Self::Basic => "basic",
            Self::Digest => "digest",
            Self::Ntlm => "ntlm",
            Self::Negotiate => "negotiate",
            Self::OauthClient => "oauth-client",
            Self::OauthCode => "oauth-code",
            Self::OauthDevice => "oauth-device",
            Self::Oidc => "oidc",
            Self::AwsSigv4 => "aws-sigv4",
            Self::McpOauth => "oauth",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let v = lower(value);
        Self::ALL.into_iter().find(|a| a.as_str() == v)
    }

    /// Kinds that need a user name (the password is saved).
    pub fn has_user(self) -> bool {
        matches!(self, Self::Basic | Self::Digest | Self::Ntlm)
    }

    /// Kinds whose login runs in the browser / with a device code (on the user's click).
    pub fn needs_browser(self) -> bool {
        matches!(self, Self::OauthCode | Self::Oidc | Self::OauthDevice | Self::McpOauth)
    }

    /// The kinds a module of this type offers: `oauth` (the MCP server's own login) only for MCP servers.
    pub fn offered(mcp: bool) -> impl Iterator<Item = HttpAuth> {
        Self::ALL.into_iter().filter(move |a| mcp || *a != Self::McpOauth)
    }
}

/// How an API module or a remote MCP server logs in – the kind and its non-secret parts (the same keys in both
/// module types; one reader, check and writer).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct HttpLogin {
    pub auth: HttpAuth,
    pub key_in: Option<ApiKeyIn>,
    pub key_name: Option<String>,
    pub user: Option<String>,
    pub token_url: Option<String>,
    pub authorization_url: Option<String>,
    pub device_url: Option<String>,
    pub discovery_url: Option<String>,
    pub client_id: Option<String>,
    /// `callback-port`: the fixed loopback port a browser login waits on (`http://localhost:<port>/callback`) – for a
    /// client registered with exactly that redirect URI, like Claude Code's `--callback-port`. Absent = any free port.
    pub callback_port: Option<u16>,
    pub scopes: Vec<String>,
    pub region: Option<String>,
    pub service: Option<String>,
    /// `mtls: yes` – a client certificate (files chosen per device) with any login kind.
    pub client_cert: bool,
}

impl HttpLogin {
    /// The file values of the login, for the control-character check of a connection.
    pub fn values(&self) -> Vec<(&'static str, Option<&str>)> {
        let mut values: Vec<(&'static str, Option<&str>)> = [
            ("key name", &self.key_name),
            ("user", &self.user),
            ("token URL", &self.token_url),
            ("authorization URL", &self.authorization_url),
            ("device URL", &self.device_url),
            ("discovery URL", &self.discovery_url),
            ("client id", &self.client_id),
            ("region", &self.region),
            ("service", &self.service),
        ]
        .into_iter()
        .map(|(field, v)| (field, v.as_deref()))
        .collect();
        values.extend(self.scopes.iter().map(|v| ("scope", Some(v.as_str()))));
        values
    }
}

/// Where an API key goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ApiKeyIn {
    #[default]
    Header,
    Query,
    Cookie,
}

impl ApiKeyIn {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Header => "header",
            Self::Query => "query",
            Self::Cookie => "cookie",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match lower(value).as_str() {
            "header" => Some(Self::Header),
            "query" => Some(Self::Query),
            "cookie" => Some(Self::Cookie),
            _ => None,
        }
    }
}

/// A REST API described by `OpenAPI` / Swagger (ADR 0060) – directly by URL or through a tunnel of the connection.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ApiModule {
    pub name: String,
    /// The only target of requests (the description's `servers` are suggestions only).
    pub base_url: String,
    /// Set = reach `base_url`'s host:port through a local forward of the connection's SSH login on this port.
    pub local_port: Option<i64>,
    /// Where the description comes from: an http(s) URL, a path on the API (`/openapi.json`), or `file` (uploaded on
    /// this device). `None` = not set yet.
    pub spec: Option<String>,
    pub login: HttpLogin,
    pub ai: AiAccess,
    /// Team rules (`molecp_core::api_rule`): excluded operations are invisible to AI assistants and refused.
    pub exclude: Vec<String>,
    /// Optional allowlist: only matching operations exist for AI assistants.
    pub include: Vec<String>,
    /// Fields removed from every answer for AI assistants (`molecp_core::data_rule::FieldRule`, ADR 0083).
    pub exclude_fields: Vec<String>,
}

impl ApiModule {
    /// The `spec` value names a file uploaded on this device.
    pub fn spec_is_file(&self) -> bool {
        self.spec.as_deref().is_some_and(|s| lower(s) == "file")
    }
}

/// One module of a connection.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Module {
    /// `None` = the connection's scope.
    pub scope: Option<Scope>,
    /// Teams this module is for (ADR 0063) – a subset of the connection's `teams`; empty = all of them. A team export
    /// for one team takes only the modules for it, and importing it keeps the modules of the other teams.
    pub teams: Vec<String>,
    /// `unassigned: yes` – nobody chose the module's teams yet (ADR 0078): in no single team's export, only in a file
    /// without team filter. Its own key and not an empty `teams` list, because that means every team of the connection.
    pub unassigned: bool,
    pub kind: ModuleKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ModuleKind {
    /// Interactive shell (`ssh <alias>` in a terminal). Absent for logins without a terminal (`no-pty`, sftp-only).
    Terminal,
    /// SFTP file browser; `path` = start folder (`None` = the login folder). `protocol: scp` = a server without the
    /// SFTP subsystem (AI file access lists with a shell command and reads with `scp -O`, ADR 0037); `ai` = use by AI
    /// assistants (file tools).
    Files {
        /// `None` = the connection's unnamed files module; further files modules need a name (ADR 0048).
        name: Option<String>,
        path: Option<String>,
        protocol: FileProtocol,
        ai: FileAi,
    },
    /// sshfs mount of `path` at `mount` (plain name below the mount folder, or a path) – on the connection's host, or on
    /// another host (`endpoint`: one connection with terminal + mount whose files live elsewhere).
    Mount {
        path: String,
        mount: String,
        endpoint: Option<MountEndpoint>,
        /// Use of the mounted files by AI assistants – read over SFTP, never through the mount (ADR 0037).
        ai: FileAi,
    },
    /// MySQL / PostgreSQL behind a forward – Data tab, MCP, data catalog.
    Database(DatabaseModule),
    /// Any other port forward, optionally with a URL to open ("Open").
    Forward(ForwardModule),
    /// Remote MCP server (gateway) – directly by URL or through a tunnel of the connection.
    Mcp(McpModule),
    /// A local folder for AI assistants (ADR 0037) – only in a connection without SSH (like a direct MCP server).
    Folder(FolderModule),
    /// A REST API for AI assistants (ADR 0060) – directly by URL or through a tunnel.
    Api(ApiModule),
    /// A log for AI assistants and the Data tab (ADR 0062) – files on the host or a table of a database module.
    Logs(LogModule),
}

/// Largest `max-transfer` (MB) of a log module and of the general setting.
pub const MAX_LOG_TRANSFER_MB: u32 = 10_000;
/// Largest `max-time` (seconds).
pub const MAX_LOG_SECONDS: u32 = 3600;
/// Largest `max-rows` (rows per AI answer).
pub const MAX_LOG_ROWS: u32 = 10_000;

/// A log module (ADR 0062): the format says how lines are written, never which product wrote them – presets in the
/// app only fill these generic values.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogModule {
    pub name: String,
    pub format: LogFormat,
    /// The log file on the host (file formats) – absolute, checked by `log_format::path_problem`.
    pub path: Option<String>,
    /// Also the rotated files next to it (`access.log.1`, `access.log.2.gz`) – default yes.
    pub rotated: bool,
    /// `format: pattern` – literals with `{field}` placeholders.
    pub pattern: Option<String>,
    /// `format: csv` – column names (empty = the file's first line).
    pub columns: Vec<String>,
    pub delimiter: CsvDelimiter,
    /// `format: table` – a database module of the same connection and its table.
    pub database: Option<String>,
    pub table: Option<String>,
    /// The field with the line's time (`None` = detected).
    pub time_field: Option<String>,
    /// Default `named`: logs hold personal data.
    pub ai: AiAccess,
    /// AI answers get masked addresses (the Data tab shows the real ones).
    pub mask_ips: bool,
    /// Overrides of the general limits.
    pub max_transfer_mb: Option<u32>,
    pub max_seconds: Option<u32>,
    pub max_rows: Option<u32>,
}

impl LogModule {
    /// The parsed pattern of a `pattern` log (checked on load – `None` for other formats).
    pub fn parsed_pattern(&self) -> Option<LogPattern> {
        self.pattern.as_deref().and_then(|p| LogPattern::parse(p).ok())
    }

    fn problem(&self, c: &Connection) -> Option<String> {
        if let Some(path) = &self.path
            && let Some(p) = path_problem(path)
        {
            return Some(format!("the file {p}"));
        }
        if self.format == LogFormat::Table {
            if self.path.is_some() {
                return Some("a table log has no path".into());
            }
            let Some(db) = &self.database else {
                return Some("format table needs “database” (a database module of this connection)".into());
            };
            if !c
                .modules
                .iter()
                .any(|m| matches!(&m.kind, ModuleKind::Database(d) if &d.name == db))
            {
                return Some(format!("“database: {db}” names no database module of this connection"));
            }
            match &self.table {
                Some(t) if is_table_name(t) => {}
                Some(t) => return Some(format!("table “{t}” may only be name or schema.name ([A-Za-z0-9_$])")),
                None => return Some("format table needs “table”".into()),
            }
        } else {
            if self.path.is_none() {
                return Some(format!("format {} needs the log file's “path”", self.format.as_str()));
            }
            if self.database.is_some() || self.table.is_some() {
                return Some("“database” / “table” belong to format table".into());
            }
            if !c.has_ssh() {
                return Some("a log file needs a connection with a host".into());
            }
        }
        match (&self.pattern, self.format) {
            (Some(p), LogFormat::Pattern) => {
                if let Err(e) = LogPattern::parse(p) {
                    return Some(e);
                }
            }
            (None, LogFormat::Pattern) => return Some("format pattern needs “pattern”".into()),
            (Some(_), _) => return Some("“pattern” belongs to format pattern".into()),
            (None, _) => {}
        }
        if self.format != LogFormat::Csv && (!self.columns.is_empty() || self.delimiter != CsvDelimiter::Comma) {
            return Some("“columns” / “delimiter” belong to format csv".into());
        }
        if self.columns.len() > crate::log_format::MAX_FIELDS {
            return Some("too many columns".into());
        }
        let mut seen = HashSet::new();
        for col in &self.columns {
            if !is_field_name(col) {
                return Some(format!(
                    "column “{col}” may only contain letters, digits, “_”, “@”, “-” and “.”"
                ));
            }
            if !seen.insert(col) {
                return Some(format!("column “{col}” is listed twice"));
            }
        }
        if let Some(t) = &self.time_field
            && !is_field_name(t)
        {
            return Some(format!("time-field “{t}” is not a field name"));
        }
        for (key, value, max) in [
            ("max-transfer", self.max_transfer_mb, MAX_LOG_TRANSFER_MB),
            ("max-time", self.max_seconds, MAX_LOG_SECONDS),
            ("max-rows", self.max_rows, MAX_LOG_ROWS),
        ] {
            if let Some(v) = value
                && !(1..=max).contains(&v)
            {
                return Some(format!("{key} {v} is not between 1 and {max}"));
            }
        }
        None
    }
}

/// A local folder (Dropbox, shared drive …) AI assistants may read after the user's approval.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FolderModule {
    pub name: String,
    /// Absolute or `~/…` path on this computer.
    pub path: String,
    pub ai: FileAi,
}

/// What a file module (`files`, `mount`, `folder`) shares with AI assistants (ADR 0037). Part of the connection
/// (team or personal) – every access still needs the user's approval.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct FileAi {
    /// `None` = not a file source (`ai: off`, the default of files / mount: not every server is a source).
    pub access: Option<AiAccess>,
    /// `hidden-files: yes` – names starting with “.” are listed and readable (default: left out).
    pub hidden: bool,
    /// `summaries:` – overrides the user's general setting for this module.
    pub summaries: Option<SummaryPolicy>,
    /// `max-age:` (hours) – overrides the general metadata age for this module.
    pub max_age_hours: Option<u32>,
    /// `max-file-size:` (MB) – overrides the general limit of what `read_file` hands to an assistant.
    pub max_file_size_mb: Option<u32>,
}

/// Summaries of a module (ADR 0037): `never`, `session` (ask once per access session), `always`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SummaryPolicy {
    Never,
    Session,
    Always,
}

impl SummaryPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Session => "session",
            Self::Always => "always",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match lower(value).as_str() {
            "never" => Some(Self::Never),
            "session" => Some(Self::Session),
            "always" => Some(Self::Always),
            _ => None,
        }
    }
}

/// How the files of a `files` module are reached by AI file access (ADR 0037).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FileProtocol {
    #[default]
    Sftp,
    /// No SFTP subsystem on the server: listing with a shell command, reading with `scp -O`.
    Scp,
}

impl FileProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sftp => "sftp",
            Self::Scp => "scp",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match lower(value).as_str() {
            "sftp" => Some(Self::Sftp),
            "scp" => Some(Self::Scp),
            _ => None,
        }
    }
}

/// Another host for a mount (SFTP endpoint): every login field falls back to the connection's when `None`, the port
/// to ssh's default; `via` is direct when `None`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct MountEndpoint {
    pub host: String,
    pub port: Option<i64>,
    pub via: Option<String>,
    pub user: Option<String>,
    pub key: Option<String>,
    pub auth: Option<LoginAuth>,
    pub host_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DatabaseModule {
    pub name: String,
    pub engine: DatabaseEngine,
    pub local_port: Option<i64>,
    pub target: String,
    /// Shown as a source in the Data tab.
    pub data_tab: bool,
    /// Use by AI assistants (MCP).
    pub ai: AiAccess,
    /// `tls:` – encryption of the client connection through the tunnel (ADR 0047).
    pub tls: DatabaseTls,
    /// `engine: sqlite` (ADR 0052): `process: auto | server | local`, `cache-hours` – the file is `target`.
    pub sqlite: Option<SqliteFile>,
    /// `protocol: http` (`ClickHouse` only, ADR 0052 addendum 2026-12-14): the target is the HTTP port.
    pub protocol: DatabaseProtocol,
    /// `exclude` / `new-columns` (ADR 0083): tables and columns AI assistants never read.
    pub rules: DataRules,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ForwardModule {
    pub name: String,
    pub local_port: Option<i64>,
    pub target: String,
    /// http/https URL opened by "Open" – never a command (shared files come from chat).
    pub open: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct McpModule {
    pub name: String,
    /// Endpoint as reachable from the server (through the tunnel) or from this Mac (direct).
    pub url: String,
    /// Set = reach `url`'s host:port through a local forward of the connection's SSH login on this port.
    pub local_port: Option<i64>,
    pub login: HttpLogin,
}

impl ModuleKind {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Files { .. } => "files",
            Self::Mount { .. } => "mount",
            Self::Database(_) => "database",
            Self::Forward(_) => "forward",
            Self::Mcp(_) => "mcp",
            Self::Folder(_) => "folder",
            Self::Api(_) => "api",
            Self::Logs(_) => "logs",
        }
    }

    /// Name of a named module (database, forward, MCP, folder) – unique within the connection.
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Database(d) => Some(&d.name),
            Self::Forward(f) => Some(&f.name),
            Self::Mcp(m) => Some(&m.name),
            Self::Folder(f) => Some(&f.name),
            Self::Api(a) => Some(&a.name),
            Self::Logs(l) => Some(&l.name),
            Self::Files { name, .. } => name.as_deref(),
            _ => None,
        }
    }

    /// Key of the module in this device's settings (`disabledModules`): the name of a named module, `:terminal`,
    /// `:files` or `:mount` for the single ones – names cannot contain “:”, so the two never collide (a forward may be
    /// called “terminal”).
    pub fn device_key(&self) -> String {
        self.name()
            .map_or_else(|| format!(":{}", self.type_name()), str::to_owned)
    }

    /// AI file access of a files / mount / folder module.
    pub fn file_ai(&self) -> Option<&FileAi> {
        match self {
            Self::Files { ai, .. } | Self::Mount { ai, .. } | Self::Folder(FolderModule { ai, .. }) => Some(ai),
            _ => None,
        }
    }
}

/// One connection.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Connection {
    /// Stable id (UUID text), never shown; empty while a hand-written file is loaded – [`ConnectionsFile::fill_ids`].
    pub id: String,
    /// ssh host aliases; the first one is the name (Connect, selections, settings keys).
    pub names: Vec<String>,
    /// Display grouping.
    pub group: String,
    /// Team tags – a team export takes every connection with the tag.
    pub teams: Vec<String>,
    pub scope: Scope,
    /// SSH host; empty = no SSH login (direct MCP URL only).
    pub host: String,
    pub port: Option<i64>,
    /// Jump host: name of a connection with `jump_host`.
    pub via: Option<String>,
    /// `cloud:` – reached through a cloud session service (ADR 0047); excludes `via`.
    pub cloud: Option<CloudProxy>,
    pub user: Option<String>,
    pub key: Option<String>,
    pub auth: Option<LoginAuth>,
    pub host_keys: Vec<String>,
    /// Offered as `via` to other connections.
    pub jump_host: bool,
    pub forward_agent: Option<bool>,
    pub control_master: Option<String>,
    pub control_path: Option<String>,
    pub control_persist: Option<String>,
    /// `ssh:` – plain ssh options from a fixed allowlist (ADR 0056).
    pub ssh: SshOptions,
    pub modules: Vec<Module>,
}

impl Connection {
    /// Modules with data rules (ADR 0083): the excluded entries and "new columns wait" – database and API modules.
    pub fn data_rules(&self) -> Vec<(&Module, &[String], bool)> {
        self.modules
            .iter()
            .filter_map(|m| match &m.kind {
                ModuleKind::Database(d) if !d.rules.is_empty() => {
                    Some((m, d.rules.exclude.as_slice(), d.rules.review_new))
                }
                ModuleKind::Api(a) if !a.exclude_fields.is_empty() => Some((m, a.exclude_fields.as_slice(), false)),
                _ => None,
            })
            .collect()
    }

    pub fn name(&self) -> &str {
        self.names.first().map_or("", String::as_str)
    }

    pub fn has_ssh(&self) -> bool {
        !self.host.is_empty()
    }

    /// Scope of a module after inheritance.
    pub fn module_scope(&self, module: &Module) -> Scope {
        module.scope.unwrap_or(self.scope)
    }

    /// Teams of a module after inheritance (ADR 0063): its own, else all of the connection's – none while it is
    /// unassigned (ADR 0078).
    pub fn module_teams<'a>(&'a self, module: &'a Module) -> &'a [String] {
        if module.unassigned {
            &[]
        } else if module.teams.is_empty() {
            &self.teams
        } else {
            &module.teams
        }
    }

    /// The modules with own teams or none yet (empty list), by device key – what the panel's team filter needs (`ServerEntry::module_teams`).
    pub fn module_teams_map(&self) -> std::collections::BTreeMap<String, Vec<String>> {
        self.modules
            .iter()
            .filter(|m| (m.unassigned || !m.teams.is_empty()) && self.module_scope(m) == Scope::Team)
            .map(|m| (m.kind.device_key(), m.teams.clone()))
            .collect()
    }

    /// Does a team export for `team` take this module? Team modules whose (inherited) teams name it.
    pub fn module_for_team(&self, module: &Module, team: &str) -> bool {
        self.module_scope(module) == Scope::Team && self.module_teams(module).iter().any(|t| t == team)
    }

    /// Why the connection must not be used (`None` = fine). Checks the connection on its own – references to other
    /// connections (`via`) are checked by [`ConnectionsFile::problem`].
    pub fn problem(&self) -> Option<String> {
        let label = if self.names.is_empty() {
            "Connection"
        } else {
            self.name()
        };
        if self.names.is_empty() {
            return Some("Connection: a name is required".into());
        }
        let mut names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        names.extend(self.via.as_deref());
        names.extend(self.mount_endpoint().and_then(|e| e.via.as_deref()));
        for name in names {
            if !is_valid_alias(name) {
                return Some(format!(
                    "{label}: name “{name}” may only contain letters, digits, “.”, “_” and “-” (not at the start)"
                ));
            }
        }
        if !self.id.is_empty() && !is_valid_id(&self.id) {
            return Some(format!("{label}: id may only contain letters, digits and “-”"));
        }
        let mut values: Vec<(&str, Option<&str>)> = vec![
            ("group", Some(&self.group)),
            ("host", Some(&self.host)),
            ("user", self.user.as_deref()),
            ("key", self.key.as_deref()),
            ("control master", self.control_master.as_deref()),
            ("control path", self.control_path.as_deref()),
            ("control persist", self.control_persist.as_deref()),
        ];
        values.extend(self.teams.iter().map(|t| ("team", Some(t.as_str()))));
        values.extend(self.host_keys.iter().map(|k| ("host key", Some(k.as_str()))));
        for module in &self.modules {
            match &module.kind {
                ModuleKind::Terminal => {}
                ModuleKind::Files { path, .. } => values.push(("files path", path.as_deref())),
                ModuleKind::Mount {
                    path, mount, endpoint, ..
                } => {
                    values.push(("mount path", Some(path)));
                    values.push(("mount point", Some(mount)));
                    if let Some(e) = endpoint {
                        values.push(("mount host", Some(&e.host)));
                        values.push(("mount user", e.user.as_deref()));
                        values.push(("mount key", e.key.as_deref()));
                        values.extend(e.host_keys.iter().map(|k| ("mount host key", Some(k.as_str()))));
                    }
                }
                ModuleKind::Database(d) => {
                    values.push(("database name", Some(&d.name)));
                    values.push(("database target", Some(&d.target)));
                    values.extend(d.rules.exclude.iter().map(|v| ("data rule", Some(v.as_str()))));
                }
                ModuleKind::Forward(f) => {
                    values.push(("forward name", Some(&f.name)));
                    values.push(("forward target", Some(&f.target)));
                    values.push(("forward URL", f.open.as_deref()));
                }
                ModuleKind::Mcp(m) => {
                    values.push(("MCP name", Some(&m.name)));
                    values.push(("MCP URL", Some(&m.url)));
                    values.extend(m.login.values());
                }
                ModuleKind::Folder(f) => {
                    values.push(("folder name", Some(&f.name)));
                    values.push(("folder path", Some(&f.path)));
                }
                ModuleKind::Api(a) => {
                    values.push(("API name", Some(&a.name)));
                    values.push(("API base URL", Some(&a.base_url)));
                    values.push(("API description", a.spec.as_deref()));
                    values.extend(a.login.values());
                    values.extend(
                        a.exclude
                            .iter()
                            .chain(&a.include)
                            .chain(&a.exclude_fields)
                            .map(|v| ("API rule", Some(v.as_str()))),
                    );
                }
                ModuleKind::Logs(l) => {
                    values.push(("log name", Some(&l.name)));
                    values.push(("log path", l.path.as_deref()));
                    values.push(("log pattern", l.pattern.as_deref()));
                    values.push(("log database", l.database.as_deref()));
                    values.push(("log table", l.table.as_deref()));
                    values.push(("log time field", l.time_field.as_deref()));
                    values.extend(l.columns.iter().map(|v| ("log column", Some(v.as_str()))));
                }
            }
        }
        for (field, value) in values {
            let Some(value) = value else { continue };
            if has_control_characters(value) {
                return Some(format!(
                    "{label}: {field} must not contain line breaks or control characters"
                ));
            }
            if value.starts_with('-') {
                return Some(format!("{label}: {field} must not start with “-”"));
            }
            // a host reaches the user's shell through ssh's `ProxyCommand` / `-W [%h]:%p` of a jump – no shell
            // metacharacters (security check 2026-12-22, mirrors `ServerEntry::unsafe_value_problem`)
            if matches!(field, "host" | "mount host") && !crate::models::is_safe_host(value) {
                return Some(format!(
                    "{label}: {field} “{value}” is not a valid hostname (letters, digits, “.”, “-”, “_”, “:” and “%” only)"
                ));
            }
            // the mount point's name joins sshfs' comma separated `-o` list (`volname`) – a `,` there would add an
            // option of its own, e.g. `ssh_command` (security re-check 2026-12-22)
            if field == "mount point" && value.contains(',') {
                return Some(format!("{label}: {field} “{value}” must not contain “,”"));
            }
        }
        for team in &self.teams {
            if !is_valid_alias(team) {
                return Some(format!(
                    "{label}: team “{team}” may only contain letters, digits, “.”, “_” and “-” (not at the start)"
                ));
            }
        }
        if let Some(problem) = self.ssh.problem() {
            return Some(format!("{label}: {problem}"));
        }
        if !self.ssh.is_empty() && !self.has_ssh() {
            return Some(format!("{label}: “ssh” options need a host"));
        }
        if let Some(cloud) = &self.cloud {
            if !self.has_ssh() {
                return Some(format!("{label}: “cloud” needs a host (the instance id)"));
            }
            if self.via.is_some() {
                return Some(format!(
                    "{label}: a connection reached through “cloud” cannot also use a jump host (via)"
                ));
            }
            if let Some(problem) = cloud.problem(&self.host) {
                return Some(format!("{label}: {problem}"));
            }
        }
        self.module_problem(label)
    }

    /// The module's own teams (ADR 0063): valid names, only for team modules, and only teams of the connection – a
    /// module never reaches a team the connection is not shared with, and a team removed from the connection never
    /// turns a module into one for all teams.
    fn module_teams_problem(&self, module: &Module) -> Option<String> {
        let which = module.kind.name().map_or_else(
            || module.kind.type_name().to_owned(),
            |name| format!("{} “{name}”", module.kind.type_name()),
        );
        if module.unassigned && !module.teams.is_empty() {
            return Some(format!(
                "{which} is “unassigned” and names teams – only one of both is possible"
            ));
        }
        if module.unassigned && self.module_scope(module) == Scope::Personal {
            return Some(format!("{which} is personal and cannot be “unassigned”"));
        }
        for team in &module.teams {
            if !is_valid_alias(team) {
                return Some(format!(
                    "team “{team}” of {which} may only contain letters, digits, “.”, “_” and “-” (not at the start)"
                ));
            }
        }
        if module.teams.is_empty() {
            return None;
        }
        if self.module_scope(module) == Scope::Personal {
            return Some(format!("{which} is personal and cannot be for teams"));
        }
        module.teams.iter().find(|t| !self.teams.contains(t)).map(|team| {
            format!(
                "{which} is for team “{team}”, which the connection does not have – choose its teams or make it \
                     personal"
            )
        })
    }

    fn module_problem(&self, label: &str) -> Option<String> {
        let mut seen_names = HashSet::new();
        let mut seen_single = HashSet::new();
        for module in &self.modules {
            let type_name = module.kind.type_name();
            if self.scope == Scope::Personal && module.scope == Some(Scope::Team) {
                return Some(format!(
                    "{label}: a personal connection cannot contain team modules ({type_name})"
                ));
            }
            if let Some(problem) = self.module_teams_problem(module) {
                return Some(format!("{label}: {problem}"));
            }
            let local_sqlite = matches!(&module.kind, ModuleKind::Database(d) if d.engine == DatabaseEngine::Sqlite);
            let without_ssh = matches!(&module.kind, ModuleKind::Mcp(m) if m.local_port.is_none())
                || matches!(&module.kind, ModuleKind::Api(a) if a.local_port.is_none())
                || matches!(module.kind, ModuleKind::Folder(_))
                || matches!(&module.kind, ModuleKind::Logs(l) if l.format == LogFormat::Table)
                || local_sqlite;
            if !self.has_ssh() && !without_ssh {
                return Some(format!(
                    "{label}: without a host only MCP servers and APIs reached by URL, local folders, SQLite \
                     files and their log tables are possible ({type_name})"
                ));
            }
            // a SQLite file on this computer is read there – nothing to fetch or cache (ADR 0052)
            if !self.has_ssh()
                && let ModuleKind::Database(d) = &module.kind
                && d.sqlite
                    .is_some_and(|s| s.process != SqliteProcess::Auto || s.cache_hours != DEFAULT_CACHE_HOURS)
            {
                return Some(format!(
                    "{label}: SQLite file “{}” on this computer takes no process / cache-hours",
                    d.name
                ));
            }
            if self.has_ssh() && matches!(module.kind, ModuleKind::Folder(_)) {
                return Some(format!(
                    "{label}: a local folder belongs to a connection without SSH (no host)"
                ));
            }
            match &module.kind {
                ModuleKind::Terminal | ModuleKind::Files { name: None, .. } | ModuleKind::Mount { .. } => {
                    if !seen_single.insert(type_name) {
                        return Some(if type_name == "files" {
                            format!("{label}: more than one files module – give each further one a “name”")
                        } else {
                            format!("{label}: module “{type_name}” is listed twice")
                        });
                    }
                }
                ModuleKind::Database(_)
                | ModuleKind::Forward(_)
                | ModuleKind::Mcp(_)
                | ModuleKind::Api(_)
                | ModuleKind::Logs(_)
                | ModuleKind::Folder(_)
                | ModuleKind::Files { name: Some(_), .. } => {
                    let name = module.kind.name().unwrap_or_default();
                    // `files:<connection>/mount` is the mount's file source and `files` the unnamed module's key
                    if matches!(module.kind, ModuleKind::Files { .. })
                        && ["files", "mount"].contains(&lower(name).as_str())
                    {
                        return Some(format!(
                            "{label}: “{name}” is reserved – choose another files module name"
                        ));
                    }
                    if !is_valid_alias(name) {
                        return Some(format!(
                            "{label}: {type_name} name “{name}” may only contain letters, digits, “.”, “_” and “-”"
                        ));
                    }
                    if !seen_names.insert(name.to_owned()) {
                        return Some(format!("{label}: module name “{name}” is used twice"));
                    }
                }
            }
            if let ModuleKind::Database(d) = &module.kind
                && let Some(problem) = d.rules.problem(d.engine)
            {
                return Some(format!("{label}: database “{}”: {problem}", d.name));
            }
            match &module.kind {
                ModuleKind::Mount { path, mount, .. } if path.is_empty() || mount.is_empty() => {
                    return Some(format!("{label}: mount needs a path and a mount point"));
                }
                ModuleKind::Mount { endpoint: Some(e), .. } => {
                    if e.host.is_empty() {
                        return Some(format!("{label}: the mount's own host is empty"));
                    }
                    if let Some(port) = e.port
                        && !(1..=65535).contains(&port)
                    {
                        return Some(format!("{label}: mount port {port} is not between 1 and 65535"));
                    }
                }
                ModuleKind::Database(d) if d.target.is_empty() => {
                    return Some(format!("{label}: database “{}” needs a target", d.name));
                }
                // ADR 0052: a file, no tunnel – the path reaches the server's shell only quoted (`remote_cmd::quote`)
                ModuleKind::Database(d) if d.engine == DatabaseEngine::Sqlite => {
                    if d.local_port.is_some() || d.tls != DatabaseTls::Prefer {
                        return Some(format!(
                            "{label}: SQLite database “{}” is a file – no local-port or tls",
                            d.name
                        ));
                    }
                    // a drive path only for a file on this computer (Windows, ADR 0064) – a server path stays Unix
                    if !(d.target.starts_with('/')
                        || d.target.starts_with("~/")
                        || !self.has_ssh() && is_drive_path(&d.target))
                    {
                        return Some(format!(
                            "{label}: SQLite database “{}” needs the file's path as target (/… or ~/…)",
                            d.name
                        ));
                    }
                    if d.sqlite.is_some_and(|s| s.cache_hours > MAX_CACHE_HOURS) {
                        return Some(format!(
                            "{label}: SQLite database “{}”: cache-hours at most {MAX_CACHE_HOURS}",
                            d.name
                        ));
                    }
                }
                // ADR 0052 addendum 2026-12-14: only ClickHouse has an HTTP interface the app speaks; curl connects to
                // the tunnel's 127.0.0.1:<local port>
                ModuleKind::Database(d)
                    if d.protocol == DatabaseProtocol::Http && d.engine != DatabaseEngine::Clickhouse =>
                {
                    return Some(format!(
                        "{label}: database “{}”: protocol: http works only for ClickHouse",
                        d.name
                    ));
                }
                ModuleKind::Database(d) if d.protocol == DatabaseProtocol::Http && target_host(&d.target).is_none() => {
                    return Some(format!(
                        "{label}: ClickHouse database “{}” with protocol: http needs a target host:port (the HTTP \
                         port, usually 8123), not a socket",
                        d.name
                    ));
                }
                // ADR 0054: the clients connect to 127.0.0.1:<local port> – the tunnel's target is host:port
                ModuleKind::Database(d) if d.engine.is_nosql() && target_host(&d.target).is_none() => {
                    return Some(format!(
                        "{label}: {} database “{}” needs a target host:port, not a socket",
                        d.engine.title(),
                        d.name
                    ));
                }
                ModuleKind::Database(d) if d.engine.is_nosql() && d.tls == DatabaseTls::Verify => {
                    return Some(format!(
                        "{label}: database “{}”: tls: verify works only for PostgreSQL – {} cannot check the server \
                         name through a tunnel; use tls: require",
                        d.name,
                        d.engine.client_name()
                    ));
                }
                ModuleKind::Database(d) if d.tls == DatabaseTls::Verify => {
                    if d.engine != DatabaseEngine::Postgresql {
                        return Some(format!(
                            "{label}: database “{}”: tls: verify works only for PostgreSQL – the MySQL clients \
                             cannot check the server name through a tunnel; use tls: require",
                            d.name
                        ));
                    }
                    if !target_host(&d.target).is_some_and(is_host_name) {
                        return Some(format!(
                            "{label}: database “{}”: tls: verify needs a target host:port (the name on the \
                             certificate), not a socket",
                            d.name
                        ));
                    }
                }
                ModuleKind::Forward(f) => {
                    if f.target.is_empty() {
                        return Some(format!("{label}: forward “{}” needs a target", f.name));
                    }
                    if let Some(url) = &f.open
                        && !is_web_url(url)
                    {
                        return Some(format!(
                            "{label}: forward “{}” may only open http:// or https:// addresses",
                            f.name
                        ));
                    }
                }
                ModuleKind::Folder(f) => {
                    let path = f.path.trim();
                    if !(path.starts_with('/') || path.starts_with("~/") || path == "~" || is_drive_path(path)) {
                        return Some(format!(
                            "{label}: folder “{}” needs an absolute path (/…, ~/… or C:\\…)",
                            f.name
                        ));
                    }
                }
                ModuleKind::Api(a) => {
                    if let Some(problem) = api_problem(a) {
                        return Some(format!("{label}: API “{}”: {problem}", a.name));
                    }
                }
                ModuleKind::Logs(l) => {
                    if let Some(problem) = l.problem(self) {
                        return Some(format!("{label}: log “{}”: {problem}", l.name));
                    }
                }
                ModuleKind::Mcp(m) => {
                    if !is_web_url(&m.url) {
                        return Some(format!("{label}: MCP “{}” needs an http:// or https:// URL", m.name));
                    }
                    if m.local_port.is_some() && url_host_port(&m.url).is_none() {
                        return Some(format!("{label}: MCP “{}”: the URL has no host", m.name));
                    }
                    if let Some(problem) = login_problem(&m.login) {
                        return Some(format!("{label}: MCP “{}”: {problem}", m.name));
                    }
                }
                _ => {}
            }
            let port = match &module.kind {
                ModuleKind::Database(d) => d.local_port,
                ModuleKind::Forward(f) => f.local_port,
                ModuleKind::Mcp(m) => m.local_port,
                ModuleKind::Api(a) => a.local_port,
                _ => None,
            };
            if let Some(port) = port
                && !(1..=65535).contains(&port)
            {
                return Some(format!("{label}: local port {port} is not between 1 and 65535"));
            }
            if let Some(hours) = module.kind.file_ai().and_then(|a| a.max_age_hours)
                && !(1..=MAX_AGE_HOURS).contains(&hours)
            {
                return Some(format!(
                    "{label}: max-age {hours} is not between 1 and {MAX_AGE_HOURS} hours"
                ));
            }
            if let Some(mb) = module.kind.file_ai().and_then(|a| a.max_file_size_mb)
                && !(1..=MAX_FILE_SIZE_MB).contains(&mb)
            {
                return Some(format!(
                    "{label}: max-file-size {mb} is not between 1 and {MAX_FILE_SIZE_MB} MB"
                ));
            }
        }
        if let Some(port) = self.port
            && !(1..=65535).contains(&port)
        {
            return Some(format!("{label}: port {port} is not between 1 and 65535"));
        }
        None
    }

    /// The own host of the mount module, if it has one.
    pub fn mount_endpoint(&self) -> Option<&MountEndpoint> {
        self.modules.iter().find_map(|m| match &m.kind {
            ModuleKind::Mount { endpoint, .. } => endpoint.as_ref(),
            _ => None,
        })
    }

    /// The runtime view (tunnels, mounts, sessions, ssh config) – `None` for connections without SSH.
    /// The `SQLite` files of a connection without host (ADR 0052) as a database entry for the Data tab / MCP: no host,
    /// so it never reaches an ssh config, Connect, tunnels or exports – those use [`Connection::server`] only.
    pub fn local_databases(&self) -> Option<ServerEntry> {
        if self.has_ssh() {
            return None;
        }
        let forwards: Vec<ForwardEntry> = self
            .modules
            .iter()
            .filter_map(|m| match &m.kind {
                ModuleKind::Database(d) if d.engine == DatabaseEngine::Sqlite => Some(ForwardEntry {
                    name: Some(d.name.clone()),
                    port: None,
                    target: d.target.clone(),
                    kind: ForwardKind::Database(d.engine),
                    open: None,
                    data_tab: d.data_tab,
                    ai: d.ai,
                    tls: d.tls,
                    sqlite: d.sqlite,
                    protocol: d.protocol,
                    rules: d.rules.clone(),
                }),
                _ => None,
            })
            .collect();
        if forwards.is_empty() {
            return None;
        }
        Some(ServerEntry {
            id: self.name().to_owned(),
            uid: self.id.clone(),
            group: self.group.clone(),
            names: vec![self.name().to_owned()],
            forwards,
            teams: self.teams.clone(),
            module_teams: self.module_teams_map(),
            personal: self.scope == Scope::Personal,
            ..ServerEntry::default()
        })
    }

    pub fn server(&self) -> Option<ServerEntry> {
        if !self.has_ssh() {
            return None;
        }
        let mut forwards = Vec::new();
        let mut files = Files::None;
        let mut file_modules = Vec::new();
        let mut mount = None;
        let mut terminal = false;
        for module in &self.modules {
            match &module.kind {
                ModuleKind::Terminal => terminal = true,
                ModuleKind::Files {
                    name, path, protocol, ..
                } => {
                    if name.is_none() {
                        files = match protocol {
                            FileProtocol::Sftp => Files::Browser(path.clone().unwrap_or_default()),
                            FileProtocol::Scp => Files::ScpOnly,
                        };
                    }
                    file_modules.push(FileModuleEntry {
                        name: name.clone(),
                        path: path.clone().unwrap_or_default(),
                        scp: *protocol == FileProtocol::Scp,
                    });
                }
                ModuleKind::Mount {
                    path,
                    mount: point,
                    endpoint,
                    ..
                } => mount = Some((path.clone(), point.clone(), endpoint.clone())),
                ModuleKind::Database(d) => forwards.push(ForwardEntry {
                    name: Some(d.name.clone()),
                    port: d.local_port,
                    target: d.target.clone(),
                    kind: ForwardKind::Database(d.engine),
                    open: None,
                    data_tab: d.data_tab,
                    ai: d.ai,
                    tls: d.tls,
                    sqlite: d.sqlite,
                    protocol: d.protocol,
                    rules: d.rules.clone(),
                }),
                ModuleKind::Forward(f) => forwards.push(ForwardEntry {
                    name: Some(f.name.clone()),
                    port: f.local_port,
                    target: f.target.clone(),
                    kind: ForwardKind::Plain,
                    open: f.open.clone(),
                    data_tab: false,
                    ai: AiAccess::Off,
                    tls: DatabaseTls::Prefer,
                    sqlite: None,
                    protocol: DatabaseProtocol::Native,
                    rules: DataRules::default(),
                }),
                ModuleKind::Folder(_) | ModuleKind::Logs(_) => {}
                ModuleKind::Api(a) => {
                    if let (Some(port), Some(target)) = (a.local_port, url_host_port(&a.base_url)) {
                        forwards.push(ForwardEntry {
                            name: Some(a.name.clone()),
                            port: Some(port),
                            target,
                            kind: ForwardKind::Api,
                            open: None,
                            data_tab: false,
                            ai: AiAccess::Off,
                            tls: DatabaseTls::Prefer,
                            sqlite: None,
                            protocol: DatabaseProtocol::Native,
                            rules: DataRules::default(),
                        });
                    }
                }
                ModuleKind::Mcp(m) => {
                    if let (Some(port), Some(target)) = (m.local_port, url_host_port(&m.url)) {
                        forwards.push(ForwardEntry {
                            name: Some(m.name.clone()),
                            port: Some(port),
                            target,
                            kind: ForwardKind::Mcp,
                            open: None,
                            data_tab: false,
                            ai: AiAccess::Off,
                            tls: DatabaseTls::Prefer,
                            sqlite: None,
                            protocol: DatabaseProtocol::Native,
                            rules: DataRules::default(),
                        });
                    }
                }
            }
        }
        // the sshfs endpoint (`<name>-sftp` alias) exists only for a mount; the file browser uses the SSH login
        let sftp = mount.map(|(path, point, endpoint)| {
            let e = endpoint.unwrap_or_default();
            SftpEntry {
                host: (!e.host.is_empty()).then_some(e.host),
                port: e.port,
                proxy: e.via,
                user: e.user,
                key: e.key,
                auth: e.auth,
                host_keys: e.host_keys,
                path,
                mount: point,
            }
        });
        Some(ServerEntry {
            id: self.name().to_owned(),
            uid: self.id.clone(),
            group: self.group.clone(),
            names: self.names.clone(),
            host: self.host.clone(),
            port: self.port,
            proxy: self.via.clone(),
            cloud: self.cloud.clone(),
            user: self.user.clone(),
            key: self.key.clone(),
            auth: self.auth,
            host_keys: self.host_keys.clone(),
            forwards,
            forward_agent: self.forward_agent,
            control_master: self.control_master.clone(),
            control_path: self.control_path.clone(),
            control_persist: self.control_persist.clone(),
            ssh: self.ssh.clone(),
            sftp,
            files,
            file_modules,
            teams: self.teams.clone(),
            module_teams: self.module_teams_map(),
            jump_host: self.jump_host,
            terminal,
            personal: self.scope == Scope::Personal,
        })
    }
}

/// Stable ids: UUID text or any short token of letters, digits and "-".
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// `http://` or `https://` with a host – the only URLs a file may make the app open or call.
pub fn is_web_url(url: &str) -> bool {
    let lowered = lower(url);
    let rest = lowered
        .strip_prefix("https://")
        .or_else(|| lowered.strip_prefix("http://"));
    rest.is_some_and(|r| {
        let host = r.split(['/', '?', '#']).next().unwrap_or_default();
        !host.is_empty() && !host.contains('@') && !r.chars().any(char::is_whitespace)
    })
}

/// Host of a web URL in lower case, without port and IPv6 brackets ("" if none).
pub fn url_host(url: &str) -> String {
    let lowered = lower(url);
    let rest = lowered
        .strip_prefix("https://")
        .or_else(|| lowered.strip_prefix("http://"))
        .unwrap_or_default();
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if let Some(v6) = authority.strip_prefix('[') {
        return v6.split(']').next().unwrap_or_default().to_owned();
    }
    authority.split(':').next().unwrap_or_default().to_owned()
}

/// The URL points at this machine (`localhost`, 127.0.0.0/8, `::1`) – plain http never leaves it.
pub fn is_loopback_url(url: &str) -> bool {
    let host = url_host(url);
    host == "localhost" || host.ends_with(".localhost") || host == "::1" || host.starts_with("127.")
}

/// A Windows drive path `C:\…` or `C:/…` (ADR 0064) – valid for paths on this computer only (local folders and `SQLite`
/// files of a connection without host), never for a server: the file is read by the computer that has it, a team
/// file with another person's drive path just finds nothing there.
pub fn is_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/')
}

/// A remote MCP URL that sends requests – and with OAuth the bearer token – unencrypted over the network: `http://`
/// to another machine without an SSH tunnel of the connection (audit 2026-11-30, ADR 0046). Through a tunnel the
/// way to the SSH server is encrypted; loopback never leaves the machine. Shown as a warning, never refused (an
/// internal test server may only speak http).
pub fn is_unencrypted_mcp_url(url: &str, tunnelled: bool) -> bool {
    !tunnelled && lower(url).starts_with("http://") && !is_loopback_url(url)
}

/// Warning text for [`is_unencrypted_mcp_url`] (import review, AI Assistants → Sources, the connection editor).
pub const UNENCRYPTED_MCP_WARNING: &str = "not encrypted (http://) – requests, answers and login tokens can be read \
                                           on the network; use https:// or a tunnel of the connection";

/// The control socket of a connection lies outside the user's home folder (`/tmp/…`): another local user could
/// create it first and take over the connection – ssh does not check who owns a control socket (ADR 0046).
pub fn control_path_is_shared(path: &str) -> bool {
    let path = path.trim();
    !(path.starts_with("~/") || path.starts_with("%d/") || lower(path) == "none")
}

/// `host:port` of a web URL (default port by scheme) – the remote side of an MCP tunnel.
pub fn url_host_port(url: &str) -> Option<String> {
    let lowered = lower(url);
    let (rest, default_port) =
        if let Some(rest) = url.get("https://".len()..).filter(|_| lowered.starts_with("https://")) {
            (rest, 443)
        } else if let Some(rest) = url.get("http://".len()..).filter(|_| lowered.starts_with("http://")) {
            (rest, 80)
        } else {
            return None;
        };
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if authority.starts_with('[') {
        // IPv6 literal: [::1]:8080
        let end = authority.find(']')?;
        let host = &authority[..=end];
        let port = authority[end + 1..].strip_prefix(':').unwrap_or_default();
        return Some(format!(
            "{host}:{}",
            if port.is_empty() {
                default_port.to_string()
            } else {
                port.to_owned()
            }
        ));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && port.chars().all(|c| c.is_ascii_digit()) && !port.is_empty() => {
            Some(format!("{host}:{port}"))
        }
        Some(_) => None,
        None => Some(format!("{authority}:{default_port}")),
    }
}

/// A parsed connections file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnectionsFile {
    pub scope: FileScope,
    /// Team suffix of a team / personal export (`sales`); `None` for the store.
    pub team: Option<String>,
    pub connections: Vec<Connection>,
}

impl ConnectionsFile {
    /// Assigns new ids to connections without one (hand-written files) – `new_id` comes from the caller (core does
    /// no I/O). Returns whether anything changed.
    pub fn fill_ids(&mut self, mut new_id: impl FnMut() -> String) -> bool {
        let mut changed = false;
        for connection in &mut self.connections {
            if connection.id.is_empty() {
                connection.id = new_id();
                changed = true;
            }
        }
        changed
    }

    /// The runtime view of every SSH connection, in file order.
    pub fn servers(&self) -> Vec<ServerEntry> {
        self.connections.iter().filter_map(Connection::server).collect()
    }

    /// `SQLite` files on this computer (connections without host, ADR 0052), in file order.
    pub fn local_databases(&self) -> Vec<ServerEntry> {
        self.connections
            .iter()
            .filter_map(Connection::local_databases)
            .collect()
    }

    /// Problems across connections: unique names / ids, `via` names a jump host connection, jump host chains end (no
    /// loop – `topology::chain_problem`).
    pub fn problem(&self) -> Option<String> {
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        for c in &self.connections {
            if let Some(problem) = c.problem() {
                return Some(problem);
            }
            if !names.insert(c.name().to_owned()) {
                return Some(format!("Connection name “{}” is used twice", c.name()));
            }
            if !c.id.is_empty() && !ids.insert(c.id.clone()) {
                return Some(format!("{}: id is used twice", c.name()));
            }
        }
        for c in &self.connections {
            if let Some(via) = c.mount_endpoint().and_then(|e| e.via.as_ref())
                && !self
                    .connections
                    .iter()
                    .any(|j| j.jump_host && j.names.iter().any(|n| n == via))
            {
                return Some(format!("{}: the mount's jump host “{via}” does not exist", c.name()));
            }
        }
        for c in &self.connections {
            let Some(via) = &c.via else { continue };
            let target = self.connections.iter().find(|j| j.names.iter().any(|n| n == via));
            match target {
                None => return Some(format!("{}: jump host “{via}” does not exist", c.name())),
                Some(j) if !j.jump_host => {
                    return Some(format!("{}: “{via}” is not marked as a jump host", c.name()));
                }
                Some(j) if j.name() == c.name() => {
                    return Some(format!("{}: a connection cannot be its own jump host", c.name()));
                }
                _ => {}
            }
            if !c.has_ssh() {
                return Some(format!("{}: a jump host needs an SSH host", c.name()));
            }
        }
        crate::topology::chain_problem(self)
    }
}

/// Parses and validates a connections file (incl. references between connections).
pub fn load(text: &str) -> Result<ConnectionsFile, CatalogError> {
    let file = parse(text)?;
    if let Some(problem) = file.problem() {
        return Err(CatalogError(problem));
    }
    Ok(file)
}

/// Parses a connections file and checks every connection on its own – `via` may name a jump host that only exists
/// in the importing app (checked after the merge, `sharing::merge`).
pub fn parse(text: &str) -> Result<ConnectionsFile, CatalogError> {
    let root = yaml::parse(text)?;
    if str_of(&root, "format").as_deref() != Some(FORMAT) {
        return Err(CatalogError(format!(
            "Not a MoleCP connections file (the first line must be “format: {FORMAT}”)"
        )));
    }
    let version = root.get("version").and_then(Value::as_int).unwrap_or(0);
    if version < 1 {
        return Err(CatalogError("Connections file: version is missing".into()));
    }
    if version > VERSION {
        return Err(CatalogError(format!(
            "Connections file version {version} is newer than this app understands ({VERSION}) – update MoleCP"
        )));
    }
    let scope = match str_of(&root, "scope") {
        None => FileScope::Complete,
        Some(s) => FileScope::parse(&s).ok_or_else(|| CatalogError(format!("Unknown file scope “{s}”")))?,
    };
    let team = str_of(&root, "team").filter(|t| !t.is_empty());
    if let Some(t) = &team
        && !is_valid_alias(t)
    {
        return Err(CatalogError(format!(
            "Team “{t}” may only contain letters, digits, “.”, “_” and “-”"
        )));
    }
    let items = match root.get("connections") {
        None | Some(Value::Null) => &[][..],
        Some(v) => v
            .as_list()
            .ok_or_else(|| CatalogError("“connections” must be a list".into()))?,
    };
    let mut connections = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let number = index + 1;
        let connection = connection(item).map_err(|e| CatalogError(format!("Connection {number}: {e}")))?;
        connections.push(connection);
    }
    for c in &connections {
        if let Some(problem) = c.problem() {
            return Err(CatalogError(problem));
        }
    }
    Ok(ConnectionsFile {
        scope,
        team,
        connections,
    })
}

fn str_of(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_string)
}

fn bool_of(value: &Value, key: &str) -> Result<Option<bool>, String> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("“{key}” must be yes or no")),
    }
}

fn port_of(value: &Value, key: &str) -> Result<Option<i64>, String> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_int().map(Some).ok_or_else(|| format!("“{key}” must be a number")),
    }
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::List(list)) => list.iter().filter_map(Value::as_string).collect(),
        Some(Value::Null) | None => Vec::new(),
        Some(v) => v.as_string().into_iter().collect(),
    }
}

fn connection(item: &Value) -> Result<Connection, String> {
    if !item.is_map() {
        return Err("must be a map".into());
    }
    let name = str_of(item, "name").ok_or("“name” is required")?;
    let names: Vec<String> = name
        .split(char::is_whitespace)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let scope = match str_of(item, "scope") {
        None => Scope::Team,
        Some(s) => Scope::parse(&s).ok_or_else(|| format!("unknown scope “{s}”"))?,
    };
    let auth = match str_of(item, "auth") {
        None => None,
        Some(a) => Some(LoginAuth::from_yaml(&a).ok_or("auth must be “key” or “password”")?),
    };
    let control = item.get("control");
    let ssh = match item.get("ssh") {
        None | Some(Value::Null) => SshOptions::default(),
        Some(s) if s.is_map() => ssh_options_of(s)?,
        Some(_) => return Err("“ssh” must be a map".into()),
    };
    let cloud = match item.get("cloud") {
        None | Some(Value::Null) => None,
        Some(c) if c.is_map() => Some(cloud_of(c)?),
        Some(_) => return Err("“cloud” must be a map".into()),
    };
    let mut modules = Vec::new();
    match item.get("modules") {
        None | Some(Value::Null) => {}
        Some(Value::List(list)) => {
            for m in list {
                modules.push(module(m)?);
            }
        }
        Some(_) => return Err("“modules” must be a list".into()),
    }
    Ok(Connection {
        id: str_of(item, "id").unwrap_or_default(),
        names,
        group: str_of(item, "group").unwrap_or_else(|| "Ungrouped".into()),
        teams: string_list(item.get("teams")),
        scope,
        host: str_of(item, "host").unwrap_or_default(),
        port: port_of(item, "port")?,
        via: str_of(item, "via").filter(|v| !v.is_empty()),
        cloud,
        user: str_of(item, "user"),
        key: str_of(item, "key"),
        auth,
        host_keys: string_list(item.get("hostkey")),
        jump_host: bool_of(item, "jump-host")?.unwrap_or(false),
        forward_agent: bool_of(item, "agent")?,
        control_master: control.and_then(|c| str_of(c, "master")),
        control_path: control.and_then(|c| str_of(c, "path")),
        control_persist: control.and_then(|c| str_of(c, "persist")),
        ssh,
        modules,
    })
}

/// Keys of the `ssh:` block (ADR 0056) – anything else is refused, so a file cannot slip in an option the app does not
/// know (and an older app does not silently drop one a newer app wrote).
const SSH_KEYS: [&str; 8] = [
    "address-family",
    "compression",
    "connect-timeout",
    "keepalive",
    "host-key-algorithms",
    "pubkey-algorithms",
    "kex-algorithms",
    "ciphers",
];

/// `ssh:` block of a connection (ADR 0056).
fn ssh_options_of(item: &Value) -> Result<SshOptions, String> {
    if let Value::Map(entries) = item
        && let Some((key, _)) = entries.iter().find(|(k, _)| !SSH_KEYS.contains(&k.as_str()))
    {
        return Err(format!("unknown ssh option “{key}” ({})", SSH_KEYS.join(", ")));
    }
    let seconds = |key: &str| -> Result<Option<u32>, String> {
        match port_of(item, key)? {
            None => Ok(None),
            Some(n) => u32::try_from(n)
                .map(Some)
                .map_err(|_| format!("“{key}” must be a number of seconds")),
        }
    };
    Ok(SshOptions {
        address_family: match str_of(item, "address-family") {
            None => None,
            Some(a) => Some(
                AddressFamily::parse(&a).ok_or_else(|| format!("unknown address-family “{a}” (any, inet, inet6)"))?,
            ),
        },
        compression: bool_of(item, "compression")?,
        connect_timeout: seconds("connect-timeout")?,
        keepalive: seconds("keepalive")?,
        host_key_algorithms: string_list(item.get("host-key-algorithms")),
        pubkey_algorithms: string_list(item.get("pubkey-algorithms")),
        kex_algorithms: string_list(item.get("kex-algorithms")),
        ciphers: string_list(item.get("ciphers")),
    })
}

/// `cloud:` block of a connection (ADR 0047): `type` names the service, the other keys are its values.
fn cloud_of(item: &Value) -> Result<CloudProxy, String> {
    let kind = str_of(item, "type").ok_or("“cloud” needs a “type” (aws-ssm)")?;
    match lower(&kind).as_str() {
        "aws-ssm" => Ok(CloudProxy::AwsSsm {
            region: str_of(item, "region").ok_or("“cloud: aws-ssm” needs a “region”")?,
            profile: str_of(item, "profile").filter(|p| !p.is_empty()),
        }),
        other => Err(format!("unknown cloud type “{other}” (aws-ssm)")),
    }
}

/// Longest `max-age` of a file module (one year).
pub const MAX_AGE_HOURS: u32 = 24 * 365;
/// Largest `max-file-size` (MB) of a file module and of the general setting: the file goes base64-encoded through
/// the control socket and the MCP client's stdio pipe.
pub const MAX_FILE_SIZE_MB: u32 = 100;

/// AI file access of a files / mount / folder module; `default` = access without an `ai:` key (files, mount: none;
/// folder: auto – it exists for AI assistants).
fn file_ai_of(item: &Value, default: Option<AiAccess>) -> Result<FileAi, String> {
    let access = match str_of(item, "ai") {
        None => default,
        Some(a) => match AiAccess::parse(&a).ok_or_else(|| format!("unknown ai access “{a}” (auto, named, off)"))? {
            AiAccess::Off => None,
            other => Some(other),
        },
    };
    let summaries = match str_of(item, "summaries") {
        None => None,
        Some(v) => {
            Some(SummaryPolicy::parse(&v).ok_or_else(|| format!("unknown summaries “{v}” (never, session, always)"))?)
        }
    };
    let max_age_hours = match port_of(item, "max-age")? {
        None => None,
        Some(h) => Some(u32::try_from(h).map_err(|_| format!("max-age {h} is not a number of hours"))?),
    };
    let max_file_size_mb = match port_of(item, "max-file-size")? {
        None => None,
        Some(mb) => Some(u32::try_from(mb).map_err(|_| format!("max-file-size {mb} is not a number of MB"))?),
    };
    Ok(FileAi {
        access,
        hidden: bool_of(item, "hidden-files")?.unwrap_or(false),
        summaries,
        max_age_hours,
        max_file_size_mb,
    })
}

/// The AI file access keys of a module (`default` as in [`file_ai_of`] – the access is written when it differs).
fn write_file_ai(out: &mut String, ai: &FileAi, default: Option<AiAccess>) {
    if ai.access != default {
        let _ = writeln!(out, "        ai: {}", ai.access.map_or("off", AiAccess::as_str));
    }
    if ai.hidden {
        out.push_str("        hidden-files: yes\n");
    }
    if let Some(s) = ai.summaries {
        let _ = writeln!(out, "        summaries: {}", s.as_str());
    }
    if let Some(h) = ai.max_age_hours {
        let _ = writeln!(out, "        max-age: {h}");
    }
    if let Some(mb) = ai.max_file_size_mb {
        let _ = writeln!(out, "        max-file-size: {mb}");
    }
}

fn api_module(item: &Value, name: String) -> Result<ApiModule, String> {
    let opt = |key: &str| str_of(item, key).filter(|v| !trim_blank(v).is_empty());
    Ok(ApiModule {
        name,
        base_url: str_of(item, "base-url").unwrap_or_default(),
        local_port: port_of(item, "local-port")?,
        spec: opt("spec"),
        login: http_login(item, false)?,
        ai: match str_of(item, "ai") {
            None => AiAccess::Auto,
            Some(a) => AiAccess::parse(&a).ok_or_else(|| format!("unknown ai “{a}” (auto, named, off)"))?,
        },
        exclude: string_list(item.get("exclude")),
        include: string_list(item.get("include")),
        exclude_fields: string_list(item.get("exclude-fields")),
    })
}

/// The login keys of an API module or MCP server (`mcp`: `auth: oauth` allowed).
fn http_login(item: &Value, mcp: bool) -> Result<HttpLogin, String> {
    http_login_keyed(item, "auth", mcp)
}

/// The login keys with the kind under `kind_key` – a Monitor check's `auth:` block names it `kind` (ADR 0070).
pub(crate) fn http_login_keyed(item: &Value, kind_key: &str, mcp: bool) -> Result<HttpLogin, String> {
    let opt = |key: &str| str_of(item, key).filter(|v| !trim_blank(v).is_empty());
    let what = if mcp { "MCP" } else { "API" };
    Ok(HttpLogin {
        auth: match str_of(item, kind_key) {
            None => HttpAuth::None,
            Some(a) => HttpAuth::parse(&a)
                .filter(|a| HttpAuth::offered(mcp).any(|o| o == *a))
                .ok_or_else(|| {
                    let all: Vec<&str> = HttpAuth::offered(mcp).map(HttpAuth::as_str).collect();
                    format!("unknown {what} auth “{a}” ({})", all.join(", "))
                })?,
        },
        key_in: match str_of(item, "key-in") {
            None => None,
            Some(k) => {
                Some(ApiKeyIn::parse(&k).ok_or_else(|| format!("unknown key-in “{k}” (header, query, cookie)"))?)
            }
        },
        key_name: opt("key-name"),
        user: opt("user"),
        token_url: opt("token-url"),
        authorization_url: opt("authorization-url"),
        device_url: opt("device-url"),
        discovery_url: opt("discovery-url"),
        client_id: opt("client-id"),
        callback_port: match port_of(item, "callback-port")? {
            None => None,
            Some(p) => Some(
                u16::try_from(p)
                    .ok()
                    .filter(|p| *p >= 1024)
                    .ok_or("“callback-port” must be a port from 1024 to 65535")?,
            ),
        },
        scopes: string_list(item.get("scopes")),
        region: opt("region"),
        service: opt("service"),
        client_cert: bool_of(item, "mtls")?.unwrap_or(false),
    })
}

/// A login endpoint (OAuth, OIDC) must be https – or loopback for test servers: tokens and secrets go there.
fn is_login_url(url: &str) -> bool {
    is_web_url(url) && (lower(url).starts_with("https://") || is_loopback_url(url))
}

/// Why an API module must not be used (ADR 0060).
fn api_problem(a: &ApiModule) -> Option<String> {
    let url = &a.base_url;
    if !is_web_url(url) || url.contains('?') || url.contains('#') || url.split('/').any(|s| s == "..") {
        return Some("needs an http:// or https:// base URL without query".into());
    }
    if a.local_port.is_some() && url_host_port(url).is_none() {
        return Some("the base URL has no host".into());
    }
    if let Some(spec) = &a.spec {
        let path_ok = spec.starts_with('/')
            && !spec.starts_with("//")
            && !spec.contains('\\')
            && !spec.split(['/', '?']).any(|s| s == "..");
        if !(lower(spec) == "file" || path_ok || is_web_url(spec)) {
            return Some("“spec” is an http(s) URL, a path on the API (/openapi.json) or “file”".into());
        }
    }
    if let Some(p) = login_problem(&a.login) {
        return Some(p);
    }
    for rule in a.exclude.iter().chain(&a.include) {
        if let Err(e) = crate::api_rule::ApiRule::parse(rule) {
            return Some(e);
        }
    }
    if a.exclude_fields.len() > crate::data_rule::MAX_RULES {
        return Some("too many “exclude-fields” entries".into());
    }
    a.exclude_fields.iter().find_map(|r| FieldRule::parse(r).err())
}

/// Why the login keys of an API module, MCP server or Monitor check must not be used.
pub(crate) fn login_problem(a: &HttpLogin) -> Option<String> {
    let token = |v: &str| !v.is_empty() && v.len() <= 200 && v.chars().all(|c| c.is_ascii_graphic());
    if let Some(k) = &a.key_name
        && !k.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    {
        return Some(format!(
            "key-name “{k}” may only contain letters, digits, “-”, “_” and “.”"
        ));
    }
    if let Some(s) = a.scopes.iter().find(|s| !token(s)) {
        return Some(format!("scope “{s}” must be one word"));
    }
    for (field, v) in [("region", &a.region), ("service", &a.service)] {
        if let Some(v) = v
            && !(v.len() <= 64 && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        {
            return Some(format!("{field} “{v}” may only contain letters, digits and “-”"));
        }
    }
    for (field, v) in [
        ("token-url", &a.token_url),
        ("authorization-url", &a.authorization_url),
        ("device-url", &a.device_url),
        ("discovery-url", &a.discovery_url),
    ] {
        if let Some(v) = v
            && !is_login_url(v)
        {
            return Some(format!("{field} must be an https:// URL (or loopback)"));
        }
    }
    if a.callback_port.is_some() && !matches!(a.auth, HttpAuth::OauthCode | HttpAuth::Oidc | HttpAuth::McpOauth) {
        return Some(format!(
            "callback-port is only for a browser login, not auth {}",
            a.auth.as_str()
        ));
    }
    let missing = |what: &str| Some(format!("auth {} needs {what}", a.auth.as_str()));
    match a.auth {
        HttpAuth::ApiKey if a.key_name.is_none() => return missing("key-name"),
        HttpAuth::OauthClient if a.token_url.is_none() || a.client_id.is_none() => {
            return missing("token-url and client-id");
        }
        HttpAuth::OauthCode
            if a.client_id.is_none()
                || (a.discovery_url.is_none() && (a.authorization_url.is_none() || a.token_url.is_none())) =>
        {
            return missing("client-id and authorization-url + token-url (or discovery-url)");
        }
        HttpAuth::OauthDevice if a.device_url.is_none() || a.token_url.is_none() || a.client_id.is_none() => {
            return missing("device-url, token-url and client-id");
        }
        HttpAuth::Oidc if a.discovery_url.is_none() || a.client_id.is_none() => {
            return missing("discovery-url and client-id");
        }
        HttpAuth::AwsSigv4 if a.region.is_none() || a.service.is_none() => return missing("region and service"),
        _ => {}
    }
    None
}

fn module(item: &Value) -> Result<Module, String> {
    let type_name = str_of(item, "type").ok_or("a module needs a “type”")?;
    let scope = match str_of(item, "scope") {
        None => None,
        Some(s) => Some(Scope::parse(&s).ok_or_else(|| format!("unknown scope “{s}”"))?),
    };
    let name = || str_of(item, "name").filter(|n| !trim_blank(n).is_empty());
    let kind = match lower(&type_name).as_str() {
        "terminal" => ModuleKind::Terminal,
        "files" => ModuleKind::Files {
            name: name(),
            path: str_of(item, "path").filter(|p| !p.is_empty()),
            protocol: match str_of(item, "protocol") {
                None => FileProtocol::Sftp,
                Some(p) => {
                    FileProtocol::parse(&p).ok_or_else(|| format!("unknown files protocol “{p}” (sftp, scp)"))?
                }
            },
            ai: file_ai_of(item, None)?,
        },
        "folder" => ModuleKind::Folder(FolderModule {
            name: name().ok_or("a folder module needs a “name”")?,
            path: str_of(item, "path").unwrap_or_default(),
            ai: file_ai_of(item, Some(AiAccess::Auto))?,
        }),
        "mount" => {
            let path = str_of(item, "path").unwrap_or_else(|| "/".into());
            let mount = str_of(item, "mount").unwrap_or_else(|| last_path_component(&path));
            let endpoint = match item.get("endpoint") {
                None | Some(Value::Null) => None,
                Some(e) if e.is_map() => Some(MountEndpoint {
                    host: str_of(e, "host").ok_or("the mount's “endpoint” needs a host")?,
                    port: port_of(e, "port")?,
                    via: str_of(e, "via").filter(|v| !v.is_empty()),
                    user: str_of(e, "user"),
                    key: str_of(e, "key"),
                    auth: match str_of(e, "auth") {
                        None => None,
                        Some(a) => Some(LoginAuth::from_yaml(&a).ok_or("mount auth must be “key” or “password”")?),
                    },
                    host_keys: string_list(e.get("hostkey")),
                }),
                Some(_) => return Err("the mount's “endpoint” must be a map".into()),
            };
            ModuleKind::Mount {
                path,
                mount,
                endpoint,
                ai: file_ai_of(item, None)?,
            }
        }
        "database" => {
            let engine = str_of(item, "engine").ok_or(
                "a database module needs an “engine” (mysql, mariadb, postgresql, clickhouse, sqlite, mongodb, redis, elasticsearch)",
            )?;
            let engine = DatabaseEngine::from_raw(&lower(&engine)).ok_or_else(|| {
                format!("unknown database engine “{engine}” (mysql, mariadb, postgresql, clickhouse, sqlite, mongodb, redis, elasticsearch)")
            })?;
            ModuleKind::Database(DatabaseModule {
                name: name().unwrap_or_else(|| engine.as_str().to_owned()),
                engine,
                local_port: port_of(item, "local-port")?,
                target: str_of(item, "target").unwrap_or_default(),
                data_tab: bool_of(item, "data-tab")?.unwrap_or(true),
                ai: match str_of(item, "ai") {
                    None => AiAccess::Auto,
                    Some(a) => {
                        AiAccess::parse(&a).ok_or_else(|| format!("unknown ai access “{a}” (auto, named, off)"))?
                    }
                },
                tls: match str_of(item, "tls") {
                    None => DatabaseTls::Prefer,
                    Some(t) => DatabaseTls::parse(&t)
                        .ok_or_else(|| format!("unknown database tls “{t}” (prefer, require, verify)"))?,
                },
                protocol: match str_of(item, "protocol") {
                    None => DatabaseProtocol::Native,
                    Some(p) => DatabaseProtocol::parse(&p)
                        .ok_or_else(|| format!("unknown database protocol “{p}” (native, http)"))?,
                },
                rules: DataRules {
                    exclude: string_list(item.get("exclude")),
                    review_new: match str_of(item, "new-columns") {
                        None => false,
                        Some(v) if lower(&v) == "review" => true,
                        // never read a typo as "off"
                        Some(v) => return Err(format!("unknown new-columns “{v}” (review)")),
                    },
                },
                sqlite: if engine == DatabaseEngine::Sqlite {
                    Some(SqliteFile {
                        process: match str_of(item, "process") {
                            None => SqliteProcess::Auto,
                            Some(p) => SqliteProcess::parse(&lower(&p))
                                .ok_or_else(|| format!("unknown SQLite process “{p}” (auto, server, local)"))?,
                        },
                        cache_hours: match port_of(item, "cache-hours")? {
                            None => DEFAULT_CACHE_HOURS,
                            Some(h) => u32::try_from(h).map_err(|_| "“cache-hours” must be 0 or more".to_owned())?,
                        },
                    })
                } else {
                    None
                },
            })
        }
        "forward" => ModuleKind::Forward(ForwardModule {
            name: name().ok_or("a forward module needs a “name”")?,
            local_port: port_of(item, "local-port")?,
            target: str_of(item, "target").unwrap_or_default(),
            open: str_of(item, "open").filter(|o| !o.is_empty()),
        }),
        "mcp" => ModuleKind::Mcp(McpModule {
            name: name().ok_or("an MCP module needs a “name”")?,
            url: str_of(item, "url").unwrap_or_default(),
            local_port: port_of(item, "local-port")?,
            login: http_login(item, true)?,
        }),
        "api" => ModuleKind::Api(api_module(item, name().ok_or("an API module needs a “name”")?)?),
        "logs" => ModuleKind::Logs(log_module(item, name().ok_or("a log module needs a “name”")?)?),
        other => return Err(format!("unknown module type “{other}”")),
    };
    Ok(Module {
        scope,
        teams: string_list(item.get("teams")),
        unassigned: bool_of(item, "unassigned")?.unwrap_or(false),
        kind,
    })
}

/// Writes a connections file. Connections keep their order, grouped by `group` (jump host groups first); a
/// `# <group>` line per group. Round trip: `render(load(render(x)))` = `render(x)`.
pub fn render(file: &ConnectionsFile) -> String {
    let mut out = format!(
        "format: {FORMAT}\nversion: {}\nscope: {}\n",
        version_of(&file.connections),
        file.scope.as_str()
    );
    if let Some(team) = &file.team {
        let _ = writeln!(out, "team: {}", quote(team));
    }
    out += "connections:\n";
    let mut last_group: Option<&str> = None;
    for c in grouped(&file.connections) {
        if last_group != Some(c.group.as_str()) {
            let _ = writeln!(out, "  # {}", crate::config::single_line(&c.group));
            last_group = Some(&c.group);
        }
        render_connection(&mut out, c);
    }
    out
}

fn render_connection(out: &mut String, c: &Connection) {
    let _ = writeln!(out, "  - id: {}", quote(&c.id));
    let _ = writeln!(out, "    name: {}", quote(&c.names.join(" ")));
    let _ = writeln!(out, "    group: {}", quote(&c.group));
    if !c.teams.is_empty() {
        out.push_str("    teams:\n");
        for t in &c.teams {
            let _ = writeln!(out, "      - {}", quote(t));
        }
    }
    if c.scope != Scope::Team {
        let _ = writeln!(out, "    scope: {}", c.scope.as_str());
    }
    if !c.host.is_empty() {
        let _ = writeln!(out, "    host: {}", quote(&c.host));
    }
    if let Some(port) = c.port {
        let _ = writeln!(out, "    port: {port}");
    }
    if let Some(via) = &c.via {
        let _ = writeln!(out, "    via: {}", quote(via));
    }
    if let Some(cloud) = &c.cloud {
        out.push_str("    cloud:\n");
        let _ = writeln!(out, "      type: {}", cloud.type_name());
        match cloud {
            CloudProxy::AwsSsm { region, profile } => {
                let _ = writeln!(out, "      region: {}", quote(region));
                if let Some(profile) = profile {
                    let _ = writeln!(out, "      profile: {}", quote(profile));
                }
            }
        }
    }
    if let Some(user) = &c.user {
        let _ = writeln!(out, "    user: {}", quote(user));
    }
    if let Some(key) = &c.key {
        let _ = writeln!(out, "    key: {}", quote(key));
    }
    if let Some(auth) = c.auth {
        let _ = writeln!(out, "    auth: {}", auth.as_str());
    }
    match c.host_keys.as_slice() {
        [] => {}
        [one] => {
            let _ = writeln!(out, "    hostkey: {}", quote(one));
        }
        many => {
            out.push_str("    hostkey:\n");
            for k in many {
                let _ = writeln!(out, "      - {}", quote(k));
            }
        }
    }
    if c.jump_host {
        out.push_str("    jump-host: yes\n");
    }
    if let Some(agent) = c.forward_agent {
        let _ = writeln!(out, "    agent: {}", yes_no(agent));
    }
    if c.control_master.is_some() || c.control_path.is_some() || c.control_persist.is_some() {
        out.push_str("    control:\n");
        for (key, value) in [
            ("master", &c.control_master),
            ("path", &c.control_path),
            ("persist", &c.control_persist),
        ] {
            if let Some(v) = value {
                let _ = writeln!(out, "      {key}: {}", quote(v));
            }
        }
    }
    if !c.ssh.is_empty() {
        let o = &c.ssh;
        out.push_str("    ssh:\n");
        if let Some(family) = o.address_family {
            let _ = writeln!(out, "      address-family: {}", family.as_str());
        }
        if let Some(compression) = o.compression {
            let _ = writeln!(out, "      compression: {}", yes_no(compression));
        }
        if let Some(t) = o.connect_timeout {
            let _ = writeln!(out, "      connect-timeout: {t}");
        }
        if let Some(k) = o.keepalive {
            let _ = writeln!(out, "      keepalive: {k}");
        }
        for (_, key, names) in o.algorithms() {
            match names {
                [] => {}
                [one] => {
                    let _ = writeln!(out, "      {key}: {}", quote(one));
                }
                many => {
                    let _ = writeln!(out, "      {key}:");
                    for n in many {
                        let _ = writeln!(out, "        - {}", quote(n));
                    }
                }
            }
        }
    }
    if c.modules.is_empty() {
        return;
    }
    out.push_str("    modules:\n");
    for m in &c.modules {
        let _ = writeln!(out, "      - type: {}", m.kind.type_name());
        if let Some(scope) = m.scope {
            let _ = writeln!(out, "        scope: {}", scope.as_str());
        }
        write_list(out, "teams", &m.teams);
        if m.unassigned {
            out.push_str("        unassigned: yes\n");
        }
        match &m.kind {
            ModuleKind::Terminal => {}
            ModuleKind::Files {
                name,
                path,
                protocol,
                ai,
            } => {
                if let Some(name) = name {
                    let _ = writeln!(out, "        name: {}", quote(name));
                }
                if let Some(path) = path {
                    let _ = writeln!(out, "        path: {}", quote(path));
                }
                if *protocol != FileProtocol::Sftp {
                    let _ = writeln!(out, "        protocol: {}", protocol.as_str());
                }
                write_file_ai(out, ai, None);
            }
            ModuleKind::Mount {
                path,
                mount,
                endpoint,
                ai,
            } => {
                let _ = writeln!(out, "        path: {}", quote(path));
                let _ = writeln!(out, "        mount: {}", quote(mount));
                write_file_ai(out, ai, None);
                if let Some(e) = endpoint {
                    out.push_str("        endpoint:\n");
                    let _ = writeln!(out, "          host: {}", quote(&e.host));
                    if let Some(port) = e.port {
                        let _ = writeln!(out, "          port: {port}");
                    }
                    if let Some(via) = &e.via {
                        let _ = writeln!(out, "          via: {}", quote(via));
                    }
                    if let Some(user) = &e.user {
                        let _ = writeln!(out, "          user: {}", quote(user));
                    }
                    if let Some(key) = &e.key {
                        let _ = writeln!(out, "          key: {}", quote(key));
                    }
                    if let Some(auth) = e.auth {
                        let _ = writeln!(out, "          auth: {}", auth.as_str());
                    }
                    match e.host_keys.as_slice() {
                        [] => {}
                        [one] => {
                            let _ = writeln!(out, "          hostkey: {}", quote(one));
                        }
                        many => {
                            out.push_str("          hostkey:\n");
                            for k in many {
                                let _ = writeln!(out, "            - {}", quote(k));
                            }
                        }
                    }
                }
            }
            ModuleKind::Database(d) => {
                let _ = writeln!(out, "        name: {}", quote(&d.name));
                let _ = writeln!(out, "        engine: {}", d.engine.as_str());
                if let Some(port) = d.local_port {
                    let _ = writeln!(out, "        local-port: {port}");
                }
                let _ = writeln!(out, "        target: {}", quote(&d.target));
                if !d.data_tab {
                    out.push_str("        data-tab: no\n");
                }
                if d.ai != AiAccess::Auto {
                    let _ = writeln!(out, "        ai: {}", d.ai.as_str());
                }
                if d.tls != DatabaseTls::Prefer {
                    let _ = writeln!(out, "        tls: {}", d.tls.as_str());
                }
                if d.protocol != DatabaseProtocol::Native {
                    let _ = writeln!(out, "        protocol: {}", d.protocol.as_str());
                }
                if let Some(s) = d.sqlite {
                    if s.process != SqliteProcess::Auto {
                        let _ = writeln!(out, "        process: {}", s.process.as_str());
                    }
                    if s.cache_hours != DEFAULT_CACHE_HOURS {
                        let _ = writeln!(out, "        cache-hours: {}", s.cache_hours);
                    }
                }
                write_list(out, "exclude", &d.rules.exclude);
                if d.rules.review_new {
                    out.push_str("        new-columns: review\n");
                }
            }
            ModuleKind::Forward(f) => {
                let _ = writeln!(out, "        name: {}", quote(&f.name));
                if let Some(port) = f.local_port {
                    let _ = writeln!(out, "        local-port: {port}");
                }
                let _ = writeln!(out, "        target: {}", quote(&f.target));
                if let Some(open) = &f.open {
                    let _ = writeln!(out, "        open: {}", quote(open));
                }
            }
            ModuleKind::Mcp(mcp) => {
                let _ = writeln!(out, "        name: {}", quote(&mcp.name));
                let _ = writeln!(out, "        url: {}", quote(&mcp.url));
                if let Some(port) = mcp.local_port {
                    let _ = writeln!(out, "        local-port: {port}");
                }
                render_login(out, &mcp.login);
            }
            ModuleKind::Folder(f) => {
                let _ = writeln!(out, "        name: {}", quote(&f.name));
                let _ = writeln!(out, "        path: {}", quote(&f.path));
                write_file_ai(out, &f.ai, Some(AiAccess::Auto));
            }
            ModuleKind::Api(a) => render_api(out, a),
            ModuleKind::Logs(l) => render_logs(out, l),
        }
    }
}

fn log_module(item: &Value, name: String) -> Result<LogModule, String> {
    let opt = |key: &str| str_of(item, key).filter(|v| !trim_blank(v).is_empty());
    let format = match str_of(item, "format") {
        None => return Err("a log module needs a “format” (json, logfmt, csv, pattern, text, table)".into()),
        Some(f) => LogFormat::parse(&f)
            .ok_or_else(|| format!("unknown log format “{f}” (json, logfmt, csv, pattern, text, table)"))?,
    };
    let number = |key: &str| -> Result<Option<u32>, String> {
        match port_of(item, key)? {
            None => Ok(None),
            Some(v) => Ok(Some(
                u32::try_from(v).map_err(|_| format!("{key} {v} is not a positive number"))?,
            )),
        }
    };
    Ok(LogModule {
        name,
        format,
        path: opt("path"),
        rotated: bool_of(item, "rotated")?.unwrap_or(true),
        pattern: opt("pattern"),
        columns: string_list(item.get("columns")),
        delimiter: match str_of(item, "delimiter") {
            None => CsvDelimiter::Comma,
            Some(d) => CsvDelimiter::parse(&d)
                .ok_or_else(|| format!("unknown delimiter “{d}” (comma, semicolon, tab, pipe)"))?,
        },
        database: opt("database"),
        table: opt("table"),
        time_field: opt("time-field"),
        ai: match str_of(item, "ai") {
            None => AiAccess::Named,
            Some(a) => AiAccess::parse(&a).ok_or_else(|| format!("unknown ai access “{a}” (auto, named, off)"))?,
        },
        mask_ips: bool_of(item, "mask-ips")?.unwrap_or(false),
        max_transfer_mb: number("max-transfer")?,
        max_seconds: number("max-time")?,
        max_rows: number("max-rows")?,
    })
}

fn render_logs(out: &mut String, l: &LogModule) {
    let _ = writeln!(out, "        name: {}", quote(&l.name));
    let _ = writeln!(out, "        format: {}", l.format.as_str());
    if let Some(path) = &l.path {
        let _ = writeln!(out, "        path: {}", quote(path));
    }
    if !l.rotated {
        out.push_str("        rotated: no\n");
    }
    if let Some(p) = &l.pattern {
        // patterns quote fields with `"` – `yaml::quote` would turn them into `'` (its double quotes have no escapes)
        if !p.contains('"') {
            let _ = writeln!(out, "        pattern: {}", quote(p));
        } else if !p.contains('\'') {
            let _ = writeln!(out, "        pattern: '{p}'");
        } else {
            let _ = writeln!(out, "        pattern: |-\n          {p}");
        }
    }
    write_list(out, "columns", &l.columns);
    if l.delimiter != CsvDelimiter::Comma {
        let _ = writeln!(out, "        delimiter: {}", l.delimiter.as_str());
    }
    for (key, v) in [
        ("database", &l.database),
        ("table", &l.table),
        ("time-field", &l.time_field),
    ] {
        if let Some(v) = v {
            let _ = writeln!(out, "        {key}: {}", quote(v));
        }
    }
    if l.ai != AiAccess::Named {
        let _ = writeln!(out, "        ai: {}", l.ai.as_str());
    }
    if l.mask_ips {
        out.push_str("        mask-ips: yes\n");
    }
    for (key, v) in [
        ("max-transfer", l.max_transfer_mb),
        ("max-time", l.max_seconds),
        ("max-rows", l.max_rows),
    ] {
        if let Some(v) = v {
            let _ = writeln!(out, "        {key}: {v}");
        }
    }
}

fn render_api(out: &mut String, a: &ApiModule) {
    let _ = writeln!(out, "        name: {}", quote(&a.name));
    let _ = writeln!(out, "        base-url: {}", quote(&a.base_url));
    if let Some(port) = a.local_port {
        let _ = writeln!(out, "        local-port: {port}");
    }
    if let Some(spec) = &a.spec {
        let _ = writeln!(out, "        spec: {}", quote(spec));
    }
    render_login(out, &a.login);
    if a.ai != AiAccess::Auto {
        let _ = writeln!(out, "        ai: {}", a.ai.as_str());
    }
    write_list(out, "exclude", &a.exclude);
    write_list(out, "include", &a.include);
    write_list(out, "exclude-fields", &a.exclude_fields);
}

fn render_login(out: &mut String, a: &HttpLogin) {
    if a.auth != HttpAuth::None {
        let _ = writeln!(out, "        auth: {}", a.auth.as_str());
    }
    render_login_keys(out, a, "        ");
}

/// The login keys after the kind, indented by `pad` (a Monitor check's `auth:` block uses its own indent).
pub(crate) fn render_login_keys(out: &mut String, a: &HttpLogin, pad: &str) {
    if let Some(k) = a.key_in {
        let _ = writeln!(out, "{pad}key-in: {}", k.as_str());
    }
    for (key, v) in [
        ("key-name", &a.key_name),
        ("user", &a.user),
        ("token-url", &a.token_url),
        ("authorization-url", &a.authorization_url),
        ("device-url", &a.device_url),
        ("discovery-url", &a.discovery_url),
        ("client-id", &a.client_id),
    ] {
        if let Some(v) = v {
            let _ = writeln!(out, "{pad}{key}: {}", quote(v));
        }
    }
    if let Some(p) = a.callback_port {
        let _ = writeln!(out, "{pad}callback-port: {p}");
    }
    if !a.scopes.is_empty() {
        let _ = writeln!(out, "{pad}scopes:");
        for scope in &a.scopes {
            let _ = writeln!(out, "{pad}  - {}", quote(scope));
        }
    }
    for (key, v) in [("region", &a.region), ("service", &a.service)] {
        if let Some(v) = v {
            let _ = writeln!(out, "{pad}{key}: {}", quote(v));
        }
    }
    if a.client_cert {
        let _ = writeln!(out, "{pad}mtls: yes");
    }
}

fn write_list(out: &mut String, key: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    let _ = writeln!(out, "        {key}:");
    for item in items {
        let _ = writeln!(out, "          - {}", quote(item));
    }
}

/// One connection as an editable YAML block (the import review shows and edits them one by one): the list item of a
/// connections file without indentation, `- id: …`.
pub fn render_block(c: &Connection) -> String {
    let mut out = String::new();
    render_connection(&mut out, c);
    out.lines()
        .map(|l| l.strip_prefix("  ").unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// Parses one block of [`render_block`] (edited by the user – untrusted like any file).
pub fn parse_block(text: &str) -> Result<Connection, CatalogError> {
    let mut wrapped = format!("format: {FORMAT}\nversion: {VERSION}\nconnections:\n");
    for line in text.lines() {
        wrapped.push_str("  ");
        wrapped.push_str(line);
        wrapped.push('\n');
    }
    let file = parse(&wrapped)?;
    match file.connections.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(CatalogError("The block contains no connection".into())),
        _ => Err(CatalogError("The block contains more than one connection".into())),
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

/// Keeps the order but puts connections of one group together; groups that contain a jump host come first.
pub fn grouped(connections: &[Connection]) -> Vec<&Connection> {
    let mut order: Vec<&str> = Vec::new();
    for c in connections {
        if !order.contains(&c.group.as_str()) {
            order.push(&c.group);
        }
    }
    let jump_groups: Vec<&str> = order
        .iter()
        .copied()
        .filter(|g| connections.iter().any(|c| c.group == *g && c.jump_host))
        .collect();
    order.retain(|g| !jump_groups.contains(g));
    let mut sorted = jump_groups;
    sorted.extend(order);
    sorted
        .iter()
        .flat_map(|group| connections.iter().filter(move |c| c.group == *group))
        .collect()
}

/// Runtime entries of connection list items (the `- name: …` blocks of a connections file, without its header) –
/// the compact form of inline test fixtures and the self-test. Every item is checked like an import (`parse`); ids
/// are filled with `test-<n>`.
pub fn servers_of(items: &str) -> Result<Vec<ServerEntry>, CatalogError> {
    let mut text = format!("format: {FORMAT}\nversion: {VERSION}\nconnections:\n");
    for line in items.lines() {
        if !line.is_empty() {
            text.push_str("  ");
        }
        text.push_str(line);
        text.push('\n');
    }
    let mut file = parse(&text)?;
    let mut n = 0;
    file.fill_ids(|| {
        n += 1;
        format!("test-{n}")
    });
    Ok(file.servers())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// ADR 0053: device keys never collide – a forward may be called “terminal”.
    #[test]
    fn device_keys() {
        let file = parse(
            "format: molecp-connections\nversion: 1\nconnections:\n  - name: s\n    host: h\n    modules:\n\
             \x20     - type: terminal\n      - type: files\n      - type: files\n        name: logs\n\
             \x20     - type: forward\n        name: terminal\n        local-port: 48001\n        target: 127.0.0.1:1\n\
             \x20     - type: mount\n        path: /d\n        mount: d\n",
        )
        .unwrap();
        let keys: Vec<String> = file.connections[0]
            .modules
            .iter()
            .map(|m| m.kind.device_key())
            .collect();
        assert_eq!(keys, [":terminal", ":files", "logs", "terminal", ":mount"]);
    }

    const FILE: &str = "format: molecp-connections\nversion: 1\nconnections:\n\
        - id: J1\n  name: jump jump2\n  group: Jump hosts\n  host: j.example\n  port: 2222\n  jump-host: yes\n\
        \x20 modules:\n    - type: terminal\n    - type: files\n\
        - id: S1\n  name: srv\n  group: team\n  teams:\n    - sales\n  host: s.example\n  via: jump2\n\
        \x20 modules:\n    - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33238\n\
        \x20     target: /var/run/mysqld/mysqld.sock\n      ai: named\n\
        \x20   - type: forward\n      name: grafana\n      scope: personal\n      local-port: 48300\n\
        \x20     target: 127.0.0.1:3000\n      open: http://127.0.0.1:48300/\n\
        \x20   - type: mount\n      path: /data\n      mount: data\n\
        - id: M1\n  name: common-mcp\n  group: team\n  modules:\n    - type: mcp\n      name: common\n\
        \x20     url: https://mcp.example/mcp\n      auth: oauth\n";

    #[test]
    fn loads_and_projects() {
        let file = load(FILE).unwrap();
        assert_eq!(file.connections.len(), 3);
        let servers = file.servers();
        assert_eq!(servers.len(), 2, "the MCP-only connection has no SSH");
        let srv = &servers[1];
        assert_eq!(srv.id, "srv");
        assert_eq!(srv.uid, "S1");
        assert_eq!(srv.proxy.as_deref(), Some("jump2"));
        assert_eq!(srv.forwards.len(), 2);
        assert_eq!(srv.forwards[0].engine(), Some(DatabaseEngine::Mysql));
        assert_eq!(srv.forwards[1].engine(), None, "a plain forward is never a database");
        assert_eq!(srv.sftp.as_ref().unwrap().mount, "data");
        assert!(!srv.terminal);
        assert!(servers[0].is_jump_proxy());
        assert_eq!(servers[0].files, Files::Browser(String::new()));
        assert_eq!(srv.files, Files::None);
        assert_eq!(srv.teams, ["sales"]);
        assert!(servers[0].teams.is_empty());
    }

    #[test]
    fn scp_only_files_have_no_browser() {
        let file = |protocol: &str| {
            load(&format!(
                "format: molecp-connections\nversion: 1\nconnections:\n- name: f\n  host: f.example\n  modules:\n\
                 \x20   - type: files\n      path: /srv/files\n{protocol}"
            ))
            .unwrap()
            .servers()
            .remove(0)
        };
        assert_eq!(file("").files, Files::Browser("/srv/files".into()));
        assert_eq!(file("").files.browser_start(), Some("/srv/files"));
        let scp = file("      protocol: scp\n");
        assert_eq!(scp.files, Files::ScpOnly);
        assert_eq!(scp.files.browser_start(), None);
    }

    #[test]
    fn round_trip() {
        let file = load(FILE).unwrap();
        let text = render(&file);
        let again = load(&text).unwrap();
        assert_eq!(file, again);
        assert_eq!(render(&again), text);
    }

    /// ADR 0062: log modules – every format round-trips; defaults are not written.
    #[test]
    fn log_modules() {
        let text = "format: molecp-connections\nversion: 1\nconnections:\n- name: web\n  host: web.example.com\n  modules:\n\
                    \x20   - type: database\n      name: db\n      engine: mysql\n      target: /run/mysqld.sock\n\
                    \x20   - type: logs\n      name: access\n      format: pattern\n      path: /var/log/web/access.log\n\
                    \x20     pattern: \"{ip} - - [{time:%d/%b/%Y:%H:%M:%S %z}] {request:quoted} {status}\"\n\
                    \x20     ai: auto\n      mask-ips: yes\n      max-transfer: 500\n\
                    \x20   - type: logs\n      name: audit\n      format: csv\n      path: /var/log/db/audit.log\n\
                    \x20     rotated: no\n      columns:\n        - time\n        - user\n      delimiter: semicolon\n\
                    \x20   - type: logs\n      name: slow\n      format: table\n      database: db\n      table: mysql.slow_log\n\
                    \x20     time-field: start_time\n";
        let file = load(text).unwrap();
        let rendered = render(&file);
        assert_eq!(load(&rendered).unwrap(), file);
        assert_eq!(render(&load(&rendered).unwrap()), rendered);
        let logs: Vec<&LogModule> = file.connections[0]
            .modules
            .iter()
            .filter_map(|m| match &m.kind {
                ModuleKind::Logs(l) => Some(l),
                _ => None,
            })
            .collect();
        assert_eq!(logs.len(), 3);
        assert!(logs[0].rotated && logs[0].mask_ips && logs[0].ai == AiAccess::Auto);
        assert_eq!(logs[1].delimiter, CsvDelimiter::Semicolon);
        assert_eq!(logs[2].ai, AiAccess::Named, "logs default to named");
        assert!(!rendered.contains("rotated: yes"));
        // quotes of both kinds survive the round trip (single quotes, else a literal block)
        for pattern in [r#"{a} "{b}" x"#, r#"{a} "{b}" 'c'"#] {
            let mut changed = file.clone();
            if let ModuleKind::Logs(l) = &mut changed.connections[0].modules[1].kind {
                l.pattern = Some(pattern.to_owned());
            }
            assert_eq!(load(&render(&changed)).unwrap(), changed, "{pattern}");
        }
        // a log file needs SSH, a table log the database module
        let bad = |module: &str| {
            load(&format!(
                "format: molecp-connections\nversion: 1\nconnections:\n- name: a\n  modules:\n    - type: logs\n      name: x\n{module}"
            ))
            .unwrap_err()
            .0
        };
        assert!(bad("      format: json\n      path: /a.log\n").contains("host"));
        assert!(bad("      format: table\n      database: db\n      table: t\n").contains("database module"));
        assert!(bad("      path: /a.log\n").contains("format"));
    }

    /// ADR 0060: API modules – direct by URL (no host) or through a tunnel; round trip and refused values.
    #[test]
    fn api_modules() {
        let head = "format: molecp-connections\nversion: 1\nconnections:\n";
        let text = format!(
            "{head}- name: billing\n  host: b.example\n  modules:\n    - type: api\n      name: billing\n\
             \x20     base-url: http://127.0.0.1:8080/v1\n      local-port: 48950\n      spec: /openapi.json\n\
             \x20     auth: oauth-client\n      token-url: https://login.example/token\n      client-id: molecp\n\
             \x20     scopes:\n        - read\n      mtls: yes\n      exclude:\n        - \"DELETE /**\"\n\
             \x20       - tag:admin\n\
             - name: public\n  modules:\n    - type: api\n      name: weather\n\
             \x20     base-url: https://api.example/v2\n      spec: file\n      auth: api-key\n      key-in: query\n\
             \x20     key-name: appid\n      ai: named\n      include:\n        - getForecast\n"
        );
        let file = load(&text).unwrap();
        let rendered = render(&file);
        assert_eq!(load(&rendered).unwrap(), file);
        assert_eq!(render(&load(&rendered).unwrap()), rendered);
        let servers = file.servers();
        assert_eq!(servers.len(), 1, "a direct API needs no SSH");
        assert_eq!(servers[0].forwards[0].kind, ForwardKind::Api);
        assert_eq!(servers[0].forwards[0].target, "127.0.0.1:8080");
        let api = match &file.connections[1].modules[0].kind {
            ModuleKind::Api(api) => Some(api),
            _ => None,
        }
        .unwrap();
        assert!(api.spec_is_file());
        assert_eq!(api.login.key_in, Some(ApiKeyIn::Query));

        let bad = |module: &str| {
            load(&format!(
                "{head}- name: a\n  modules:\n    - type: api\n      name: x\n{module}"
            ))
            .unwrap_err()
            .0
        };
        assert!(bad("      base-url: ftp://x\n").contains("base URL"));
        assert!(bad("      base-url: https://x/?a=1\n").contains("base URL"));
        assert!(bad("      base-url: https://x\n      spec: ../etc\n").contains("spec"));
        assert!(bad("      base-url: https://x\n      spec: //evil.example/a\n").contains("spec"));
        assert!(bad("      base-url: https://x\n      auth: api-key\n").contains("key-name"));
        assert!(bad("      base-url: https://x\n      auth: magic\n").contains("unknown API auth"));
        assert!(
            bad("      base-url: https://x\n      auth: oauth-client\n      client-id: c\n      token-url: http://login.example/t\n")
                .contains("https")
        );
        assert!(bad("      base-url: https://x\n      exclude:\n        - \"FETCH /a\"\n").contains("FETCH"));
        assert!(bad("      base-url: https://x\n      local-port: 48950\n").contains("without a host"));
        assert!(bad("      base-url: https://x\n      auth: oauth\n").contains("unknown API auth"));
    }

    /// ADR 0034 addendum 2026-12-15: MCP servers log in like API modules (plus `oauth`, the server's own login).
    #[test]
    fn mcp_logins() {
        let head = "format: molecp-connections\nversion: 1\nconnections:\n- name: a\n  modules:\n    - type: mcp\n\
                    \x20     name: x\n      url: https://mcp.example/mcp\n";
        for login in [
            "      auth: oauth\n",
            "      auth: bearer\n",
            "      auth: api-key\n      key-in: header\n      key-name: X-Api-Key\n",
            "      auth: basic\n      user: reader\n      mtls: yes\n",
            "      auth: oauth-client\n      token-url: https://login.example/token\n      client-id: c\n\
             \x20     scopes:\n        - mcp.read\n",
            "      auth: oauth\n      client-id: molecp-mcp\n      callback-port: 8765\n      scopes:\n        - openid\n",
        ] {
            let file = load(&format!("{head}{login}")).unwrap();
            let rendered = render(&file);
            assert!(rendered.contains(login.lines().next().unwrap().trim()), "{rendered}");
            assert_eq!(load(&rendered).unwrap(), file);
        }
        let bad = |login: &str| load(&format!("{head}{login}")).unwrap_err().0;
        assert!(bad("      auth: api-key\n").contains("key-name"));
        assert!(bad("      auth: magic\n").contains("unknown MCP auth"));
        assert!(
            bad("      auth: oauth-client\n      client-id: c\n      token-url: http://login.example/t\n")
                .contains("https")
        );
    }

    #[test]
    fn rejects_bad_files() {
        let bad = |t: &str| {
            load(&format!("format: molecp-connections\nversion: 1\nconnections:\n{t}"))
                .unwrap_err()
                .0
        };
        assert!(bad("- name: a\n  host: \"-oProxyCommand=x\"\n").contains("must not start with"));
        assert!(bad("- name: \"a;rm\"\n  host: h\n").contains("may only contain"));
        assert!(bad("- name: a\n  host: |\n    h\n    ProxyCommand x\n").contains("line breaks"));
        assert!(bad("- name: a\n  host: h\n  via: nope\n").contains("does not exist"));
        assert!(bad("- name: j\n  host: j\n- name: a\n  host: h\n  via: j\n").contains("not marked as a jump host"));
        assert!(
            bad("- name: a\n  host: h\n  modules:\n    - type: forward\n      name: w\n      target: x:1\n      open: \"file:///etc/passwd\"\n")
                .contains("http")
        );
        assert!(
            bad("- name: a\n  scope: personal\n  host: h\n  modules:\n    - type: terminal\n      scope: team\n")
                .contains("personal connection")
        );
        assert!(bad("- name: a\n  modules:\n    - type: terminal\n").contains("without a host"));
        assert!(bad("- name: a\n  host: h\n  modules:\n    - type: database\n      target: x\n").contains("engine"));
        // ADR 0054: MongoDB / Redis go through a tunnel to host:port – no socket, no certificate check
        assert!(
            bad("- name: a\n  host: h\n  modules:\n    - type: database\n      engine: redis\n      target: /run/redis.sock\n")
                .contains("needs a target host:port")
        );
        assert!(
            bad(
                "- name: a\n  host: h\n  modules:\n    - type: database\n      engine: mongodb\n      target: m:27017\n\
                 \x20     tls: verify\n"
            )
            .contains("verify works only for PostgreSQL")
        );
        // ADR 0084: the same for Elasticsearch, with index patterns as data rules
        let elastic = |rest: &str| {
            format!(
                "- name: a\n  host: h\n  modules:\n    - type: database\n      engine: elasticsearch\n\
                 \x20     local-port: 48906\n{rest}"
            )
        };
        assert!(bad(&elastic("      target: /run/es.sock\n")).contains("needs a target host:port"));
        assert!(bad(&elastic("      target: e:9200\n      tls: verify\n")).contains("only for PostgreSQL"));
        assert!(bad(&elastic("      target: e:9200\n      protocol: http\n")).contains("only for ClickHouse"));
        assert!(
            bad(&elastic("      target: e:9200\n      exclude:\n        - \"a b\"\n")).contains("invalid data rule")
        );
        let ok = elastic("      target: e:9200\n      tls: require\n      exclude:\n        - \"*->email\"\n");
        let source = &servers_of(&ok).unwrap()[0].database_sources()[0];
        assert_eq!(source.engine, DatabaseEngine::Elasticsearch);
        let servers = servers_of(
            "- name: a\n  host: h\n  modules:\n    - type: database\n      engine: mongodb\n      local-port: 48903\n\
             \x20     target: m:27017\n    - type: database\n      engine: redis\n      local-port: 48904\n\
             \x20     target: r:6379\n      tls: require\n",
        )
        .unwrap();
        let sources = servers[0].database_sources();
        assert_eq!(
            sources.iter().map(|s| (s.label.as_str(), s.engine)).collect::<Vec<_>>(),
            [("mongodb", DatabaseEngine::Mongodb), ("redis", DatabaseEngine::Redis)]
        );
        assert!(bad("- name: a\n  host: h\n- name: a\n  host: h2\n").contains("used twice"));
        assert!(bad("- name: a\n  host: h\n  modules:\n    - type: shell\n").contains("unknown module"));
        assert!(
            load("version: 1\nconnections:\n")
                .unwrap_err()
                .0
                .contains("Not a MoleCP")
        );
        assert!(
            load("format: molecp-connections\nversion: 9\n")
                .unwrap_err()
                .0
                .contains("newer")
        );
    }

    #[test]
    fn blocks() {
        let file = load(FILE).unwrap();
        for c in &file.connections {
            let block = render_block(c);
            assert!(block.starts_with("- id: "), "{block}");
            assert_eq!(&parse_block(&block).unwrap(), c);
        }
        assert!(parse_block("- name: a\n  host: \"-x\"\n").is_err());
        assert!(parse_block("").is_err());
    }

    #[test]
    fn urls() {
        assert!(is_web_url("https://mcp.example/mcp"));
        assert!(is_web_url("http://127.0.0.1:8080"));
        assert!(!is_web_url("file:///etc"));
        assert!(!is_web_url("javascript:alert(1)"));
        assert!(!is_web_url("https://user@evil/"));
        assert_eq!(
            url_host_port("https://mcp.example/mcp").as_deref(),
            Some("mcp.example:443")
        );
        assert_eq!(
            url_host_port("http://mcp.molecp.test:8080/mcp").as_deref(),
            Some("mcp.molecp.test:8080")
        );
        assert_eq!(url_host_port("http://[::1]:9/x").as_deref(), Some("[::1]:9"));
        assert_eq!(url_host_port("http://h:abc/"), None);
    }
}
