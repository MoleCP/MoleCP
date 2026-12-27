//! Drafts of Connections (ADR 0033): every field as text, converted to a `molecp_core::connections::Connection`
//! for validation, saving and the login test. Drafts come from the web view and are untrusted – the problems below
//! block saving, and a save renders the file and loads it again with the same checks as a file from chat.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use molecp_core::connections::{
    self, ApiKeyIn, ApiModule, Connection, ConnectionsFile, DEFAULT_CACHE_HOURS, DatabaseModule, FileAi, FileProtocol,
    FileScope, FolderModule, ForwardModule, HttpAuth, HttpLogin, LogModule, McpModule, Module, ModuleKind,
    MountEndpoint, Scope, SummaryPolicy,
};
use molecp_core::data_rule::DataRules;
use molecp_core::log_format::{CsvDelimiter, LogFormat};
use molecp_core::models::{
    AddressFamily, AiAccess, CloudProxy, DatabaseEngine, DatabaseProtocol, DatabaseTls, LoginAuth, ServerEntry,
    SqliteFile, SqliteProcess, SshOptions, is_valid_alias,
};
use molecp_core::text::{last_path_component, trim_blank};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Agent {
    #[default]
    Unset,
    Yes,
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Auth {
    #[default]
    Key,
    Password,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ScopeDraft {
    #[default]
    Team,
    Personal,
}

/// Module scope: `inherit` = the connection's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ModuleScopeDraft {
    #[default]
    Inherit,
    Team,
    Personal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ModuleType {
    #[default]
    Terminal,
    Files,
    Mount,
    Database,
    Forward,
    Mcp,
    /// Local folder for AI assistants (connection without SSH, ADR 0037).
    Folder,
    /// REST API for AI assistants (ADR 0060).
    Api,
    /// A log for AI assistants and the Data tab (ADR 0062).
    Logs,
}

/// `summaries:` of a file module – `general` = the user's setting (AI Assistants → Access).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SummariesDraft {
    #[default]
    General,
    Never,
    Session,
    Always,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum EngineDraft {
    #[default]
    Mysql,
    Mariadb,
    Postgresql,
    Clickhouse,
    Sqlite,
    Mongodb,
    Redis,
    Elasticsearch,
}

/// `tls:` of a database module (ADR 0047).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum TlsDraft {
    #[default]
    Prefer,
    Require,
    Verify,
}

/// `process:` of a `SQLite` module (ADR 0052 addendum 2026-12-15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SqliteProcessDraft {
    #[default]
    Auto,
    Server,
    Local,
}

/// `cloud:` of a connection (ADR 0047): `none` = ssh reaches the host itself (directly or via a jump host).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum CloudDraft {
    #[default]
    None,
    AwsSsm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AiDraft {
    #[default]
    Auto,
    Named,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ProtocolDraft {
    #[default]
    Sftp,
    Scp,
}

impl From<AiAccess> for AiDraft {
    fn from(ai: AiAccess) -> Self {
        match ai {
            AiAccess::Auto => Self::Auto,
            AiAccess::Named => Self::Named,
            AiAccess::Off => Self::Off,
        }
    }
}

impl From<AiDraft> for AiAccess {
    fn from(ai: AiDraft) -> Self {
        match ai {
            AiDraft::Auto => Self::Auto,
            AiDraft::Named => Self::Named,
            AiDraft::Off => Self::Off,
        }
    }
}

/// `ApiDraft` in ui/src/lib/api.ts – the fields of an API module (ADR 0060); base URL, tunnel and local port use the
/// draft's `url`, `tunnel` and `local_port`. Empty text = not set. An MCP module uses its login fields too (ADR 0034
/// addendum 2026-12-15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ApiDraft {
    pub spec: String,
    /// `none`, `api-key`, … (`HttpAuth::as_str`).
    pub auth: String,
    /// `header` | `query` | `cookie`.
    pub key_in: String,
    pub key_name: String,
    pub user: String,
    pub token_url: String,
    pub authorization_url: String,
    pub device_url: String,
    pub discovery_url: String,
    pub client_id: String,
    /// The fixed loopback port of a browser login ("" = any free port).
    pub callback_port: String,
    /// Scopes separated by spaces or commas.
    pub scopes: String,
    pub region: String,
    pub service: String,
    pub mtls: bool,
    /// Team rules, one per line.
    pub exclude: String,
    pub include: String,
    /// Fields removed from answers for AI assistants (ADR 0083), one per line.
    pub exclude_fields: String,
}

impl ApiDraft {
    /// The login fields of a saved module.
    fn set_login(&mut self, l: &HttpLogin) {
        let text = |v: &Option<String>| v.clone().unwrap_or_default();
        l.auth.as_str().clone_into(&mut self.auth);
        self.key_in = l.key_in.map(|k| k.as_str().to_owned()).unwrap_or_default();
        self.key_name = text(&l.key_name);
        self.user = text(&l.user);
        self.token_url = text(&l.token_url);
        self.authorization_url = text(&l.authorization_url);
        self.device_url = text(&l.device_url);
        self.discovery_url = text(&l.discovery_url);
        self.client_id = text(&l.client_id);
        self.callback_port = l.callback_port.map(|p| p.to_string()).unwrap_or_default();
        self.scopes = l.scopes.join(" ");
        self.region = text(&l.region);
        self.service = text(&l.service);
        self.mtls = l.client_cert;
    }

    /// The login of the form (`mcp`: the server's own `oauth` allowed).
    fn login(&self, mcp: bool, label: &str, problems: &mut Vec<String>) -> HttpLogin {
        HttpLogin {
            auth: match trim_blank(&self.auth) {
                "" => HttpAuth::None,
                v => HttpAuth::parse(v)
                    .filter(|a| HttpAuth::offered(mcp).any(|o| o == *a))
                    .unwrap_or_else(|| {
                        problems.push(format!("{label}: unknown login “{v}”"));
                        HttpAuth::None
                    }),
            },
            key_in: match trim_blank(&self.key_in) {
                "" => None,
                v => ApiKeyIn::parse(v).or_else(|| {
                    problems.push(format!("{label}: unknown key place “{v}”"));
                    None
                }),
            },
            key_name: text(&self.key_name),
            user: text(&self.user),
            token_url: text(&self.token_url),
            authorization_url: text(&self.authorization_url),
            device_url: text(&self.device_url),
            discovery_url: text(&self.discovery_url),
            client_id: text(&self.client_id),
            callback_port: match trim_blank(&self.callback_port) {
                "" => None,
                v => v.parse::<u16>().ok().filter(|p| *p >= 1024).or_else(|| {
                    problems.push(format!("{label}: callback port “{v}” is no port from 1024 to 65535"));
                    None
                }),
            },
            scopes: self
                .scopes
                .split([' ', ',', '\n'])
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            region: text(&self.region),
            service: text(&self.service),
            client_cert: self.mtls,
        }
    }
}

/// `LogDraft` in ui/src/lib/api.ts – the fields of a log module (ADR 0062); name, path and AI access use the draft's
/// `name`, `path` and `ai`. Empty text = not set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LogDraft {
    /// `json`, `logfmt`, `csv`, `pattern`, `text`, `table` (`LogFormat::as_str`).
    pub format: String,
    /// Include rotated files (default on – a new draft from the UI sets it).
    pub rotated: bool,
    pub pattern: String,
    /// csv column names separated by commas or spaces ("" = the file's first line).
    pub columns: String,
    /// `comma` | `semicolon` | `tab` | `pipe`.
    pub delimiter: String,
    pub database: String,
    pub table: String,
    pub time_field: String,
    pub mask_ips: bool,
    /// Limit overrides, whole numbers ("" = the general setting).
    pub max_transfer: String,
    pub max_time: String,
    pub max_rows: String,
}

/// `ModuleDraft` in ui/src/lib/api.ts – one flat shape for every module type (the form shows the fields of `type`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
#[allow(clippy::struct_excessive_bools)] // one flat shape for every module type – the fields are the JSON contract
pub struct ModuleDraft {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: ModuleType,
    pub scope: ModuleScopeDraft,
    /// Teams of the module (ADR 0063): `false` = all teams of the connection; `true` = only `teams`.
    pub own_teams: bool,
    pub teams: Vec<String>,
    /// No teams chosen yet (ADR 0078) – wins over `own_teams` / `teams`.
    pub unassigned: bool,
    pub name: String,
    pub path: String,
    pub mount: String,
    pub engine: EngineDraft,
    pub local_port: String,
    pub target: String,
    pub data_tab: bool,
    /// Database: `exclude` entries, one per line (ADR 0083), and `new-columns: review`.
    pub data_rules: String,
    pub review_new_columns: bool,
    /// Database: TLS of the client connection (ADR 0047).
    pub tls: TlsDraft,
    /// `SQLite` (ADR 0052): where the file is read – automatically (default), on the server, or as a copy here.
    pub sqlite_process: SqliteProcessDraft,
    /// `SQLite`: hours the local copy is cached, whole number; empty = the default (24).
    pub cache_hours: String,
    /// `ClickHouse`: `protocol: http` – curl and the HTTP port instead of `clickhouse-client` (ADR 0052 addendum).
    pub clickhouse_http: bool,
    /// Database, files and mount modules: use by AI assistants (ADR 0033, 0037).
    pub ai: AiDraft,
    /// Files module: `scp` = the server has no SFTP subsystem – AI file access uses `scp -O` (ADR 0037).
    pub protocol: ProtocolDraft,
    /// Files / mount / folder: hidden files (“.*”) are shared with AI assistants (ADR 0037).
    pub hidden_files: bool,
    /// Files / mount / folder: summaries policy of the module.
    pub summaries: SummariesDraft,
    /// Files / mount / folder: metadata age in hours ("" = the general setting).
    pub max_age: String,
    /// Files / mount / folder: `read_file` size limit in MB ("" = the general setting).
    pub max_file_size: String,
    pub open: String,
    pub url: String,
    /// MCP: reach the URL through a tunnel of the connection (local port) instead of directly.
    pub tunnel: bool,
    /// Mount on another host – the `endpoint*` fields.
    pub endpoint: bool,
    pub endpoint_host: String,
    pub endpoint_port: String,
    pub endpoint_via: String,
    pub endpoint_user: String,
    pub endpoint_key: String,
    /// `inherit` (like the connection), `key`, `password`.
    pub endpoint_auth: EndpointAuth,
    /// Pinned host keys of the mount host, comma separated.
    pub endpoint_host_key: String,
    /// API module fields (ADR 0060).
    pub api: ApiDraft,
    /// Log module fields (ADR 0062).
    pub logs: LogDraft,
}

/// Login of a mount's own host: `inherit` = like the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum EndpointAuth {
    #[default]
    Inherit,
    Key,
    Password,
}

/// `ConnectionDraft` in ui/src/lib/api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ConnectionDraft {
    /// Draft id (UI only).
    pub id: String,
    /// Stable connection id ("" = new, assigned on save).
    pub uid: String,
    /// Name before editing (None = new) – carries selections, favorites and logins over a rename.
    pub original_name: Option<String>,
    pub alias_list: Vec<String>,
    pub group: String,
    pub teams: Vec<String>,
    pub scope: ScopeDraft,
    pub host: String,
    pub port: String,
    pub via: String,
    /// Reached through a cloud session service instead of a network route (ADR 0047).
    pub cloud: CloudDraft,
    /// `cloud: aws-ssm`: AWS region and (optional) profile.
    pub cloud_region: String,
    pub cloud_profile: String,
    pub user: String,
    pub key: String,
    pub auth: Auth,
    /// Pinned host keys, comma separated (public key lines contain spaces).
    pub host_key: String,
    pub jump_host: bool,
    pub forward_agent: Agent,
    pub control_master: String,
    pub control_path: String,
    pub control_persist: String,
    /// `ssh:` options (ADR 0056).
    pub ssh: SshDraft,
    pub modules: Vec<ModuleDraft>,
}

/// `SshDraft` in ui/src/lib/api.ts: the `ssh:` options as the editor's fields; empty text = not set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SshDraft {
    /// "" | "any" | "inet" | "inet6"
    pub address_family: String,
    pub compression: Agent,
    pub connect_timeout: String,
    pub keepalive: String,
    /// Algorithm names, comma separated – always added to ssh's defaults.
    pub host_key_algorithms: String,
    pub pubkey_algorithms: String,
    pub kex_algorithms: String,
    pub ciphers: String,
}

impl SshDraft {
    fn from_options(o: &SshOptions) -> Self {
        let seconds = |v: Option<u32>| v.map(|n| n.to_string()).unwrap_or_default();
        Self {
            address_family: o.address_family.map(|f| f.as_str().to_owned()).unwrap_or_default(),
            compression: tri_state(o.compression),
            connect_timeout: seconds(o.connect_timeout),
            keepalive: seconds(o.keepalive),
            host_key_algorithms: o.host_key_algorithms.join(", "),
            pubkey_algorithms: o.pubkey_algorithms.join(", "),
            kex_algorithms: o.kex_algorithms.join(", "),
            ciphers: o.ciphers.join(", "),
        }
    }

    /// The options; the ranges and names are checked by `Connection::problem` (one rule, ADR 0056).
    fn to_options(&self, problems: &mut Vec<String>) -> SshOptions {
        let mut seconds = |value: &str, label: &str| {
            let value = trim_blank(value);
            if value.is_empty() {
                return None;
            }
            let parsed = value.parse::<u32>().ok();
            if parsed.is_none() {
                problems.push(format!("{label} must be a number of seconds"));
            }
            parsed
        };
        let connect_timeout = seconds(&self.connect_timeout, "Connect timeout");
        let keepalive = seconds(&self.keepalive, "Keepalive");
        let family = trim_blank(&self.address_family);
        SshOptions {
            address_family: if family.is_empty() {
                None
            } else {
                let parsed = AddressFamily::parse(family);
                if parsed.is_none() {
                    problems.push(format!("Unknown address family “{family}”"));
                }
                parsed
            },
            compression: from_tri_state(self.compression),
            connect_timeout,
            keepalive,
            host_key_algorithms: key_list(&self.host_key_algorithms),
            pubkey_algorithms: key_list(&self.pubkey_algorithms),
            kex_algorithms: key_list(&self.kex_algorithms),
            ciphers: key_list(&self.ciphers),
        }
    }
}

fn tri_state(value: Option<bool>) -> Agent {
    match value {
        None => Agent::Unset,
        Some(true) => Agent::Yes,
        Some(false) => Agent::No,
    }
}

fn from_tri_state(value: Agent) -> Option<bool> {
    match value {
        Agent::Unset => None,
        Agent::Yes => Some(true),
        Agent::No => Some(false),
    }
}

/// Fresh ids for drafts and modules (the UI only needs them unique within a session).
pub fn new_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("draft-r{:x}-{n}", molecp_platform::time::unix_now())
}

/// The non-empty lines of a text field.
fn lines(v: &str) -> Vec<String> {
    v.lines()
        .map(trim_blank)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

fn text(s: &str) -> Option<String> {
    let t = trim_blank(s);
    (!t.is_empty()).then(|| t.to_owned())
}

/// `"a, b ,, c"` → `a`, `b`, `c`.
pub fn key_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(trim_blank)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn port_text(port: Option<i64>) -> String {
    port.map(|p| p.to_string()).unwrap_or_default()
}

/// A port field: empty = none, else 1–65535.
fn port(value: &str, label: &str, problems: &mut Vec<String>) -> Option<i64> {
    let value = trim_blank(value);
    if value.is_empty() {
        return None;
    }
    match value.parse::<i64>() {
        Ok(p) if (1..=65_535).contains(&p) => Some(p),
        _ => {
            problems.push(format!("{label} must be 1–65535"));
            None
        }
    }
}

impl ModuleDraft {
    pub fn from_module(m: &Module) -> Self {
        let mut d = Self {
            id: new_id(),
            scope: match m.scope {
                None => ModuleScopeDraft::Inherit,
                Some(Scope::Team) => ModuleScopeDraft::Team,
                Some(Scope::Personal) => ModuleScopeDraft::Personal,
            },
            own_teams: !m.teams.is_empty(),
            teams: m.teams.clone(),
            unassigned: m.unassigned,
            data_tab: true,
            data_rules: String::new(),
            review_new_columns: false,
            ..Self::default()
        };
        match &m.kind {
            ModuleKind::Terminal => d.kind = ModuleType::Terminal,
            ModuleKind::Files {
                name,
                path,
                protocol,
                ai,
            } => {
                d.kind = ModuleType::Files;
                d.name = name.clone().unwrap_or_default();
                d.path = path.clone().unwrap_or_default();
                d.protocol = match protocol {
                    FileProtocol::Sftp => ProtocolDraft::Sftp,
                    FileProtocol::Scp => ProtocolDraft::Scp,
                };
                d.set_file_ai(ai);
            }
            ModuleKind::Mount {
                path,
                mount,
                endpoint,
                ai,
            } => {
                d.kind = ModuleType::Mount;
                d.path.clone_from(path);
                d.mount.clone_from(mount);
                d.set_file_ai(ai);
                if let Some(e) = endpoint {
                    d.endpoint = true;
                    d.endpoint_host.clone_from(&e.host);
                    d.endpoint_port = port_text(e.port);
                    d.endpoint_via = e.via.clone().unwrap_or_default();
                    d.endpoint_user = e.user.clone().unwrap_or_default();
                    d.endpoint_key = e.key.clone().unwrap_or_default();
                    d.endpoint_auth = match e.auth {
                        None => EndpointAuth::Inherit,
                        Some(LoginAuth::Key) => EndpointAuth::Key,
                        Some(LoginAuth::Password) => EndpointAuth::Password,
                    };
                    d.endpoint_host_key = e.host_keys.join(", ");
                }
            }
            ModuleKind::Database(db) => {
                d.kind = ModuleType::Database;
                d.name.clone_from(&db.name);
                d.engine = match db.engine {
                    DatabaseEngine::Mysql => EngineDraft::Mysql,
                    DatabaseEngine::Mariadb => EngineDraft::Mariadb,
                    DatabaseEngine::Clickhouse => EngineDraft::Clickhouse,
                    DatabaseEngine::Sqlite => EngineDraft::Sqlite,
                    DatabaseEngine::Postgresql => EngineDraft::Postgresql,
                    DatabaseEngine::Mongodb => EngineDraft::Mongodb,
                    DatabaseEngine::Redis => EngineDraft::Redis,
                    DatabaseEngine::Elasticsearch => EngineDraft::Elasticsearch,
                };
                d.local_port = port_text(db.local_port);
                d.target.clone_from(&db.target);
                d.data_tab = db.data_tab;
                d.data_rules = db.rules.exclude.join("\n");
                d.review_new_columns = db.rules.review_new;
                d.ai = AiDraft::from(db.ai);
                d.tls = match db.tls {
                    DatabaseTls::Prefer => TlsDraft::Prefer,
                    DatabaseTls::Require => TlsDraft::Require,
                    DatabaseTls::Verify => TlsDraft::Verify,
                };
                d.clickhouse_http = db.protocol == DatabaseProtocol::Http;
                if let Some(s) = db.sqlite {
                    d.sqlite_process = match s.process {
                        SqliteProcess::Auto => SqliteProcessDraft::Auto,
                        SqliteProcess::Server => SqliteProcessDraft::Server,
                        SqliteProcess::Local => SqliteProcessDraft::Local,
                    };
                    d.cache_hours = s.cache_hours.to_string();
                }
            }
            ModuleKind::Forward(f) => {
                d.kind = ModuleType::Forward;
                d.name.clone_from(&f.name);
                d.local_port = port_text(f.local_port);
                d.target.clone_from(&f.target);
                d.open = f.open.clone().unwrap_or_default();
            }
            ModuleKind::Mcp(mcp) => {
                d.kind = ModuleType::Mcp;
                d.name.clone_from(&mcp.name);
                d.url.clone_from(&mcp.url);
                d.tunnel = mcp.local_port.is_some();
                d.local_port = port_text(mcp.local_port);
                d.api.set_login(&mcp.login);
            }
            ModuleKind::Folder(f) => {
                d.kind = ModuleType::Folder;
                d.name.clone_from(&f.name);
                d.path.clone_from(&f.path);
                d.set_file_ai(&f.ai);
            }
            ModuleKind::Api(a) => {
                d.kind = ModuleType::Api;
                d.name.clone_from(&a.name);
                d.url.clone_from(&a.base_url);
                d.tunnel = a.local_port.is_some();
                d.local_port = port_text(a.local_port);
                d.ai = AiDraft::from(a.ai);
                d.api = ApiDraft {
                    spec: a.spec.clone().unwrap_or_default(),
                    exclude: a.exclude.join("\n"),
                    include: a.include.join("\n"),
                    exclude_fields: a.exclude_fields.join("\n"),
                    ..ApiDraft::default()
                };
                d.api.set_login(&a.login);
            }
            ModuleKind::Logs(l) => {
                d.kind = ModuleType::Logs;
                d.name.clone_from(&l.name);
                d.path = l.path.clone().unwrap_or_default();
                d.ai = AiDraft::from(l.ai);
                let text = |v: &Option<String>| v.clone().unwrap_or_default();
                let number = |v: Option<u32>| v.map(|n| n.to_string()).unwrap_or_default();
                d.logs = LogDraft {
                    format: l.format.as_str().to_owned(),
                    rotated: l.rotated,
                    pattern: text(&l.pattern),
                    columns: l.columns.join(", "),
                    delimiter: l.delimiter.as_str().to_owned(),
                    database: text(&l.database),
                    table: text(&l.table),
                    time_field: text(&l.time_field),
                    mask_ips: l.mask_ips,
                    max_transfer: number(l.max_transfer_mb),
                    max_time: number(l.max_seconds),
                    max_rows: number(l.max_rows),
                };
            }
        }
        d
    }

    /// The log module of a draft for the editor's preview – refused while the form has a problem.
    pub fn preview_log_module(&self) -> Result<LogModule, String> {
        let mut problems = Vec::new();
        let name = trim_blank(&self.name).to_owned();
        let module = self.log_module(name, "Logs", &mut problems);
        match problems.first() {
            Some(p) => Err(p.clone()),
            None => Ok(module),
        }
    }

    /// The log module of this draft (ADR 0062).
    fn log_module(&self, name: String, label: &str, problems: &mut Vec<String>) -> LogModule {
        let l = &self.logs;
        let format = match trim_blank(&l.format) {
            "" => LogFormat::Json,
            v => LogFormat::parse(v).unwrap_or_else(|| {
                problems.push(format!("{label}: unknown format “{v}”"));
                LogFormat::Json
            }),
        };
        let mut number = |v: &str, what: &str| -> Option<u32> {
            match trim_blank(v) {
                "" => None,
                t => t.parse().ok().or_else(|| {
                    problems.push(format!("{label}: {what} must be a whole number"));
                    None
                }),
            }
        };
        let max_transfer_mb = number(&l.max_transfer, "transfer limit");
        let max_seconds = number(&l.max_time, "time limit");
        let max_rows = number(&l.max_rows, "row limit");
        let file = format.is_file();
        LogModule {
            name,
            format,
            path: if file { text(&self.path) } else { None },
            rotated: l.rotated,
            pattern: if format == LogFormat::Pattern {
                text(&l.pattern)
            } else {
                None
            },
            columns: if format == LogFormat::Csv {
                l.columns
                    .split([',', ' ', '\n'])
                    .map(trim_blank)
                    .filter(|c| !c.is_empty())
                    .map(str::to_owned)
                    .collect()
            } else {
                Vec::new()
            },
            delimiter: if format == LogFormat::Csv {
                CsvDelimiter::parse(&l.delimiter).unwrap_or_default()
            } else {
                CsvDelimiter::Comma
            },
            database: if file { None } else { text(&l.database) },
            table: if file { None } else { text(&l.table) },
            time_field: text(&l.time_field),
            ai: self.ai.into(),
            mask_ips: l.mask_ips,
            max_transfer_mb,
            max_seconds,
            max_rows,
        }
    }

    /// The API module of this draft (ADR 0060).
    fn api_module(&self, name: String, label: &str, problems: &mut Vec<String>) -> ApiModule {
        let a = &self.api;
        ApiModule {
            name,
            base_url: trim_blank(&self.url).to_owned(),
            local_port: self.tunnel_port(label, problems),
            spec: text(&a.spec),
            login: a.login(false, label, problems),
            ai: self.ai.into(),
            exclude: lines(&a.exclude),
            include: lines(&a.include),
            exclude_fields: lines(&a.exclude_fields),
        }
    }

    /// Local port of a module that may go through a tunnel (MCP, API); `None` = direct.
    fn tunnel_port(&self, label: &str, problems: &mut Vec<String>) -> Option<i64> {
        if !self.tunnel {
            return None;
        }
        let p = port(&self.local_port, &format!("{label}: local port"), problems);
        if p.is_none() && trim_blank(&self.local_port).is_empty() {
            problems.push(format!("{label}: a tunnel needs a local port"));
        }
        p
    }

    /// AI file access of a files / mount / folder module (`ai: off` = no access).
    fn set_file_ai(&mut self, ai: &FileAi) {
        self.ai = ai.access.map_or(AiDraft::Off, AiDraft::from);
        self.hidden_files = ai.hidden;
        self.summaries = match ai.summaries {
            None => SummariesDraft::General,
            Some(SummaryPolicy::Never) => SummariesDraft::Never,
            Some(SummaryPolicy::Session) => SummariesDraft::Session,
            Some(SummaryPolicy::Always) => SummariesDraft::Always,
        };
        self.max_age = ai.max_age_hours.map(|h| h.to_string()).unwrap_or_default();
        self.max_file_size = ai.max_file_size_mb.map(|mb| mb.to_string()).unwrap_or_default();
    }

    fn file_ai(&self, label: &str, problems: &mut Vec<String>) -> FileAi {
        let max_age = trim_blank(&self.max_age);
        let max_age_hours = if max_age.is_empty() {
            None
        } else {
            match max_age.parse::<u32>() {
                Ok(h) if (1..=connections::MAX_AGE_HOURS).contains(&h) => Some(h),
                _ => {
                    problems.push(format!(
                        "{label}: metadata age must be 1–{} hours",
                        connections::MAX_AGE_HOURS
                    ));
                    None
                }
            }
        };
        let max_file_size = trim_blank(&self.max_file_size);
        let max_file_size_mb = if max_file_size.is_empty() {
            None
        } else {
            match max_file_size.parse::<u32>() {
                Ok(mb) if (1..=connections::MAX_FILE_SIZE_MB).contains(&mb) => Some(mb),
                _ => {
                    problems.push(format!(
                        "{label}: max file size must be 1–{} MB",
                        connections::MAX_FILE_SIZE_MB
                    ));
                    None
                }
            }
        };
        FileAi {
            access: match AiAccess::from(self.ai) {
                AiAccess::Off => None,
                other => Some(other),
            },
            hidden: self.hidden_files,
            summaries: match self.summaries {
                SummariesDraft::General => None,
                SummariesDraft::Never => Some(SummaryPolicy::Never),
                SummariesDraft::Session => Some(SummaryPolicy::Session),
                SummariesDraft::Always => Some(SummaryPolicy::Always),
            },
            max_age_hours,
            max_file_size_mb,
        }
    }

    fn to_module(&self, index: usize, problems: &mut Vec<String>) -> Module {
        let label = format!("Module {}", index + 1);
        let name = trim_blank(&self.name).to_owned();
        let kind = match self.kind {
            ModuleType::Terminal => ModuleKind::Terminal,
            ModuleType::Files => ModuleKind::Files {
                name: (!name.is_empty()).then(|| name.clone()),
                path: text(&self.path),
                protocol: match self.protocol {
                    ProtocolDraft::Sftp => FileProtocol::Sftp,
                    ProtocolDraft::Scp => FileProtocol::Scp,
                },
                ai: self.file_ai(&label, problems),
            },
            ModuleType::Mount => {
                let path = text(&self.path).unwrap_or_else(|| "/".into());
                let mount = text(&self.mount).unwrap_or_else(|| last_path_component(&path));
                let endpoint = self.endpoint.then(|| MountEndpoint {
                    host: trim_blank(&self.endpoint_host).to_owned(),
                    port: port(
                        &self.endpoint_port,
                        &format!("{label}: port of the mount host"),
                        problems,
                    ),
                    via: text(&self.endpoint_via),
                    user: text(&self.endpoint_user),
                    key: if self.endpoint_auth == EndpointAuth::Password {
                        None
                    } else {
                        text(&self.endpoint_key)
                    },
                    auth: match self.endpoint_auth {
                        EndpointAuth::Inherit => None,
                        EndpointAuth::Key => Some(LoginAuth::Key),
                        EndpointAuth::Password => Some(LoginAuth::Password),
                    },
                    host_keys: key_list(&self.endpoint_host_key),
                });
                ModuleKind::Mount {
                    path,
                    mount,
                    endpoint,
                    ai: self.file_ai(&label, problems),
                }
            }
            ModuleType::Database => {
                let engine = match self.engine {
                    EngineDraft::Mysql => DatabaseEngine::Mysql,
                    EngineDraft::Mariadb => DatabaseEngine::Mariadb,
                    EngineDraft::Clickhouse => DatabaseEngine::Clickhouse,
                    EngineDraft::Sqlite => DatabaseEngine::Sqlite,
                    EngineDraft::Postgresql => DatabaseEngine::Postgresql,
                    EngineDraft::Mongodb => DatabaseEngine::Mongodb,
                    EngineDraft::Redis => DatabaseEngine::Redis,
                    EngineDraft::Elasticsearch => DatabaseEngine::Elasticsearch,
                };
                ModuleKind::Database(DatabaseModule {
                    name: if name.is_empty() {
                        engine.as_str().to_owned()
                    } else {
                        name
                    },
                    engine,
                    local_port: port(&self.local_port, &format!("{label}: local port"), problems),
                    target: trim_blank(&self.target).to_owned(),
                    data_tab: self.data_tab,
                    rules: DataRules {
                        exclude: lines(&self.data_rules),
                        review_new: self.review_new_columns,
                    },
                    ai: self.ai.into(),
                    tls: match self.tls {
                        TlsDraft::Prefer => DatabaseTls::Prefer,
                        TlsDraft::Require => DatabaseTls::Require,
                        TlsDraft::Verify => DatabaseTls::Verify,
                    },
                    protocol: if engine == DatabaseEngine::Clickhouse && self.clickhouse_http {
                        DatabaseProtocol::Http
                    } else {
                        DatabaseProtocol::Native
                    },
                    sqlite: (engine == DatabaseEngine::Sqlite).then(|| SqliteFile {
                        process: match self.sqlite_process {
                            SqliteProcessDraft::Auto => SqliteProcess::Auto,
                            SqliteProcessDraft::Server => SqliteProcess::Server,
                            SqliteProcessDraft::Local => SqliteProcess::Local,
                        },
                        cache_hours: match trim_blank(&self.cache_hours) {
                            "" => DEFAULT_CACHE_HOURS,
                            text => text.parse().unwrap_or_else(|_| {
                                problems.push(format!("{label}: cache hours must be a whole number"));
                                DEFAULT_CACHE_HOURS
                            }),
                        },
                    }),
                })
            }
            ModuleType::Forward => ModuleKind::Forward(ForwardModule {
                name,
                local_port: port(&self.local_port, &format!("{label}: local port"), problems),
                target: trim_blank(&self.target).to_owned(),
                open: text(&self.open),
            }),
            ModuleType::Mcp => ModuleKind::Mcp(McpModule {
                name,
                url: trim_blank(&self.url).to_owned(),
                local_port: self.tunnel_port(&label, problems),
                login: self.api.login(true, &label, problems),
            }),
            ModuleType::Folder => ModuleKind::Folder(FolderModule {
                name,
                path: trim_blank(&self.path).to_owned(),
                ai: self.file_ai(&label, problems),
            }),
            ModuleType::Api => ModuleKind::Api(self.api_module(name, &label, problems)),
            ModuleType::Logs => ModuleKind::Logs(self.log_module(name, &label, problems)),
        };
        let scope = match self.scope {
            ModuleScopeDraft::Inherit => None,
            ModuleScopeDraft::Team => Some(Scope::Team),
            ModuleScopeDraft::Personal => Some(Scope::Personal),
        };
        // ADR 0063: "Selected" with nothing ticked must not fall back to all teams; a personal module has none.
        let unassigned = self.unassigned && scope != Some(Scope::Personal);
        let own_teams = self.own_teams && !unassigned && scope != Some(Scope::Personal);
        let teams: Vec<String> = if own_teams {
            let mut seen = BTreeSet::new();
            self.teams
                .iter()
                .map(|t| trim_blank(t).to_owned())
                .filter(|t| !t.is_empty() && seen.insert(t.clone()))
                .collect()
        } else {
            Vec::new()
        };
        if own_teams && teams.is_empty() {
            problems.push(format!(
                "{label}: choose at least one team, or “All teams” of the connection"
            ));
        }
        Module {
            scope,
            teams,
            unassigned,
            kind,
        }
    }
}

impl ConnectionDraft {
    pub fn aliases(&self) -> Vec<&str> {
        self.alias_list
            .iter()
            .map(|a| trim_blank(a))
            .filter(|a| !a.is_empty())
            .collect()
    }

    pub fn from_connection(c: &Connection) -> Self {
        Self {
            id: new_id(),
            uid: c.id.clone(),
            original_name: Some(c.name().to_owned()),
            alias_list: c.names.clone(),
            group: c.group.clone(),
            teams: c.teams.clone(),
            scope: match c.scope {
                Scope::Team => ScopeDraft::Team,
                Scope::Personal => ScopeDraft::Personal,
            },
            host: c.host.clone(),
            port: port_text(c.port),
            via: c.via.clone().unwrap_or_default(),
            cloud: match &c.cloud {
                None => CloudDraft::None,
                Some(CloudProxy::AwsSsm { .. }) => CloudDraft::AwsSsm,
            },
            cloud_region: match &c.cloud {
                Some(CloudProxy::AwsSsm { region, .. }) => region.clone(),
                None => String::new(),
            },
            cloud_profile: match &c.cloud {
                Some(CloudProxy::AwsSsm { profile, .. }) => profile.clone().unwrap_or_default(),
                None => String::new(),
            },
            user: c.user.clone().unwrap_or_default(),
            key: c.key.clone().unwrap_or_default(),
            auth: if c.auth == Some(LoginAuth::Password) {
                Auth::Password
            } else {
                Auth::Key
            },
            host_key: c.host_keys.join(", "),
            jump_host: c.jump_host,
            forward_agent: tri_state(c.forward_agent),
            control_master: c.control_master.clone().unwrap_or_default(),
            control_path: c.control_path.clone().unwrap_or_default(),
            control_persist: c.control_persist.clone().unwrap_or_default(),
            ssh: SshDraft::from_options(&c.ssh),
            modules: c.modules.iter().map(ModuleDraft::from_module).collect(),
        }
    }

    /// The connection and the problems of the text fields (ports, empty modules) – the model's own checks come on
    /// top ([`ConnectionDraft::problems`]).
    pub fn to_connection(&self) -> (Connection, Vec<String>) {
        let mut problems = Vec::new();
        let password = self.auth == Auth::Password;
        let modules = self
            .modules
            .iter()
            .enumerate()
            .map(|(i, m)| m.to_module(i, &mut problems))
            .collect();
        let connection = Connection {
            id: trim_blank(&self.uid).to_owned(),
            names: self.aliases().into_iter().map(str::to_owned).collect(),
            group: text(&self.group).unwrap_or_else(|| "Ungrouped".into()),
            teams: {
                let mut seen = BTreeSet::new();
                self.teams
                    .iter()
                    .map(|t| trim_blank(t).to_owned())
                    .filter(|t| !t.is_empty() && seen.insert(t.clone()))
                    .collect()
            },
            scope: match self.scope {
                ScopeDraft::Team => Scope::Team,
                ScopeDraft::Personal => Scope::Personal,
            },
            host: trim_blank(&self.host).to_owned(),
            port: port(&self.port, "Port", &mut problems),
            via: text(&self.via),
            cloud: match self.cloud {
                CloudDraft::None => None,
                CloudDraft::AwsSsm => {
                    let region = trim_blank(&self.cloud_region).to_owned();
                    if region.is_empty() {
                        problems.push("AWS Session Manager needs a region".to_owned());
                    }
                    Some(CloudProxy::AwsSsm {
                        region,
                        profile: text(&self.cloud_profile),
                    })
                }
            },
            user: text(&self.user),
            key: if password { None } else { text(&self.key) },
            auth: password.then_some(LoginAuth::Password),
            host_keys: key_list(&self.host_key),
            jump_host: self.jump_host,
            forward_agent: from_tri_state(self.forward_agent),
            control_master: text(&self.control_master),
            control_path: text(&self.control_path),
            control_persist: text(&self.control_persist),
            ssh: self.ssh.to_options(&mut problems),
            modules,
        };
        (connection, problems)
    }

    /// The runtime view for the login test (`None` without SSH host).
    pub fn to_entry(&self) -> Option<ServerEntry> {
        self.to_connection().0.server()
    }

    /// Problems that prevent saving (empty = fine).
    pub fn problems(&self, all: &[ConnectionDraft]) -> Vec<String> {
        let (connection, mut list) = self.to_connection();
        let aliases = self.aliases();
        if aliases.is_empty() {
            list.push("Name is required".to_owned());
        }
        // without a host only direct MCP servers and APIs, local folders and SQLite files on this computer (ADR 0052) – the
        // editor refused the SQLite case before (2026-12-03), although connections.yaml allows it
        let local = |m: &Module| match &m.kind {
            ModuleKind::Mcp(_) | ModuleKind::Folder(_) => true,
            ModuleKind::Api(a) => a.local_port.is_none(),
            ModuleKind::Database(db) => db.engine == DatabaseEngine::Sqlite,
            _ => false,
        };
        if connection.host.is_empty() && !connection.modules.iter().all(local) {
            list.push("Host is required".to_owned());
        }
        if connection.host.is_empty() && connection.modules.is_empty() {
            list.push("Add a host, an MCP server, an API, a local folder or a SQLite file".to_owned());
        }
        if !aliases.is_empty()
            && let Some(problem) = connection.problem()
        {
            list.push(problem);
        }
        let others: HashSet<&str> = all
            .iter()
            .filter(|d| d.id != self.id)
            .flat_map(ConnectionDraft::aliases)
            .collect();
        if let Some(duplicate) = aliases.iter().find(|a| others.contains(*a)) {
            list.push(format!("Name “{duplicate}” is used twice"));
        } else if let Some(duplicate) = aliases.iter().enumerate().find(|(i, a)| aliases[..*i].contains(*a)) {
            list.push(format!("Name “{}” is used twice", duplicate.1));
        }
        // A mount renders the extra alias `<name>-sftp` into the app's ssh config – a connection of that name would
        // be shadowed by it (or shadow it).
        let has_mount =
            |c: &connections::Connection| c.modules.iter().any(|m| matches!(m.kind, ModuleKind::Mount { .. }));
        for other in all.iter().filter(|d| d.id != self.id) {
            let (other_connection, _) = other.to_connection();
            let Some(other_name) = other.aliases().first().map(|a| (*a).to_owned()) else {
                continue;
            };
            if has_mount(&other_connection) && aliases.contains(&format!("{other_name}-sftp").as_str()) {
                list.push(format!(
                    "Name “{other_name}-sftp” is taken by the mount of “{other_name}”"
                ));
            }
            if let Some(own) = aliases.first()
                && has_mount(&connection)
                && other.aliases().contains(&format!("{own}-sftp").as_str())
            {
                list.push(format!(
                    "“{own}-sftp” is the name of another connection – the mount needs it"
                ));
            }
        }
        let ports: Vec<i64> = connection
            .modules
            .iter()
            .filter_map(|m| match &m.kind {
                ModuleKind::Database(d) => d.local_port,
                ModuleKind::Forward(f) => f.local_port,
                ModuleKind::Mcp(x) => x.local_port,
                ModuleKind::Api(x) => x.local_port,
                _ => None,
            })
            .collect();
        if ports.iter().collect::<HashSet<_>>().len() != ports.len() {
            list.push("Two modules use the same local port".to_owned());
        }
        if let Some(via) = &connection.via {
            match all.iter().find(|d| d.aliases().contains(&via.as_str())) {
                None => list.push(format!("Jump host “{via}” does not exist")),
                Some(j) if !j.jump_host => list.push(format!("“{via}” is not marked as a jump host")),
                Some(j) if j.id == self.id => list.push("A connection cannot be its own jump host".to_owned()),
                _ => {}
            }
        }
        if trim_blank(&self.user).contains(' ') {
            list.push("User must not contain spaces".to_owned());
        }
        for team in &connection.teams {
            if !is_valid_alias(team) {
                list.push(format!(
                    "Team “{team}” may only contain letters, digits, “.”, “_” and “-”"
                ));
            }
        }
        if let Some(e) = connection.mount_endpoint() {
            if let Some(via) = &e.via
                && !all.iter().any(|d| d.jump_host && d.aliases().contains(&via.as_str()))
            {
                list.push(format!("Jump host “{via}” of the mount does not exist"));
            }
            if trim_blank(&e.user.clone().unwrap_or_default()).contains(' ') {
                list.push("Mount user must not contain spaces".to_owned());
            }
        }
        let endpoint_keys = connection
            .mount_endpoint()
            .map(|e| e.host_keys.clone())
            .unwrap_or_default();
        for key in connection.host_keys.iter().chain(&endpoint_keys) {
            if molecp_ssh::host_keys::fingerprint(key).is_none() {
                let short: String = key.chars().take(30).collect();
                list.push(format!("Host key “{short}” is neither SHA256:… nor a public key line"));
            }
        }
        if !self.jump_host {
            let name = aliases.first().copied().unwrap_or_default();
            let users: Vec<String> = all
                .iter()
                .filter(|d| d.id != self.id && !name.is_empty() && aliases.contains(&trim_blank(&d.via)))
                .map(|d| d.aliases().first().map_or_else(String::new, |a| (*a).to_owned()))
                .collect();
            if !users.is_empty() {
                list.push(format!(
                    "Used as jump host by {} – keep “Offer as jump host” on",
                    users.join(", ")
                ));
            }
        }
        list.dedup();
        list
    }

    /// Fingerprints of the pinned keys – for "pinned" / "Pin (differs!)" after a test.
    pub fn pinned(&self) -> Vec<String> {
        key_list(&self.host_key)
            .iter()
            .filter_map(|k| molecp_ssh::host_keys::fingerprint(k))
            .collect()
    }

    /// Fingerprints pinned for the mount's own host (empty without one).
    pub fn mount_pinned(&self) -> Vec<String> {
        self.modules
            .iter()
            .filter(|m| m.kind == ModuleType::Mount && m.endpoint)
            .flat_map(|m| key_list(&m.endpoint_host_key))
            .filter_map(|k| molecp_ssh::host_keys::fingerprint(&k))
            .collect()
    }
}

/// Problems per draft id (only drafts with problems).
pub fn validate(drafts: &[ConnectionDraft]) -> BTreeMap<String, Vec<String>> {
    drafts
        .iter()
        .map(|d| (d.id.clone(), d.problems(drafts)))
        .filter(|(_, p)| !p.is_empty())
        .collect()
}

/// The drafts as a store file (no checks) – for review and merge.
pub fn to_file(drafts: &[ConnectionDraft]) -> ConnectionsFile {
    ConnectionsFile {
        scope: FileScope::Complete,
        team: None,
        connections: drafts.iter().map(|d| d.to_connection().0).collect(),
    }
}

/// Validates the drafts, assigns ids to new connections, renders the store file and loads the text again (the same
/// checks as for a file from chat) – only text that loads again is ever written.
pub fn render_checked(drafts: &[ConnectionDraft], new_id: impl FnMut() -> String) -> Result<String, String> {
    if let Some((draft, problems)) = drafts
        .iter()
        .map(|d| (d, d.problems(drafts)))
        .find(|(_, p)| !p.is_empty())
    {
        let title = draft.aliases().first().map_or("(unnamed)", |a| a).to_owned();
        return Err(format!("{title}: {} – fix it first.", problems.join("; ")));
    }
    let mut file = to_file(drafts);
    file.fill_ids(new_id);
    let text = connections::render(&file);
    connections::load(&text).map_err(|e| format!("The connections could not be written: {e}"))?;
    Ok(text)
}

/// Renamed connections (old name → new name) – selections, favorites and database logins follow them.
pub fn renames(drafts: &[ConnectionDraft], saved_names: &[String]) -> BTreeMap<String, String> {
    drafts
        .iter()
        .filter_map(|d| {
            let old = d.original_name.as_ref().filter(|o| saved_names.contains(o))?;
            let new = d.aliases().first().map(|a| (*a).to_owned())?;
            (old != &new).then(|| (old.clone(), new))
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const FILE: &str = "format: molecp-connections\nversion: 1\nconnections:\n\
        - id: J\n  name: J J2\n  group: Jump hosts\n  host: j.example\n  port: 2222\n  agent: yes\n  jump-host: yes\n\
        \x20 control:\n    master: auto\n    path: /tmp/jp-%h:%p\n    persist: 1h\n  modules:\n    - type: terminal\n\
        - id: S\n  name: s1 s1b\n  group: team\n  teams:\n    - sales\n  host: s.example\n  port: 2222\n\
        \x20 via: J2\n  hostkey: SHA256:abc\n  modules:\n    - type: terminal\n    - type: database\n      name: mysql\n\
        \x20     engine: mysql\n      local-port: 33238\n      target: /var/run/mysqld/mysqld.sock\n      ai: named\n\
        \x20   - type: forward\n      name: web\n      scope: personal\n      local-port: 8080\n      target: 127.0.0.1:80\n\
        \x20     open: http://127.0.0.1:8080/\n    - type: files\n      path: /data\n    - type: mount\n      path: /data\n\
        \x20     mount: data\n\
        - id: M\n  name: mcp1\n  group: team\n  modules:\n    - type: mcp\n      name: common\n      url: https://mcp.example/mcp\n\
        \x20     auth: oauth\n";

    fn drafts() -> Vec<ConnectionDraft> {
        connections::load(FILE)
            .unwrap()
            .connections
            .iter()
            .map(ConnectionDraft::from_connection)
            .collect()
    }

    #[test]
    fn round_trip_through_drafts() {
        let file = connections::load(FILE).unwrap();
        let d = drafts();
        assert_eq!(validate(&d), BTreeMap::new());
        let text = render_checked(&d, || "X".into()).unwrap();
        assert_eq!(connections::load(&text).unwrap(), file);
    }

    #[test]
    fn problems() {
        let mut d = drafts();
        d[1].via = "nope".into();
        d[1].modules[1].local_port = "70000".into();
        d[0].alias_list = vec!["-bad".into()];
        let p = validate(&d);
        let s1 = &p[&d[1].id];
        assert!(s1.iter().any(|x| x.contains("nope")), "{s1:?}");
        assert!(s1.iter().any(|x| x.contains("1–65535")), "{s1:?}");
        assert!(p[&d[0].id].iter().any(|x| x.contains("may only contain")));
        let mut d = drafts();
        d[0].jump_host = false;
        assert!(validate(&d)[&d[0].id].iter().any(|x| x.contains("Used as jump host")));
        let mut d = drafts();
        d[1].modules[2].open = "file:///etc/passwd".into();
        assert!(validate(&d)[&d[1].id].iter().any(|x| x.contains("http")));
    }

    /// ADR 0063: "Selected" with no team ticked and a team the connection lost both block saving – neither turns the
    /// module into one for all teams.
    #[test]
    fn module_teams_never_widen() {
        let mut d = drafts();
        d[1].teams = vec!["finance".into(), "sales".into()];
        d[1].modules[0].own_teams = true;
        d[1].modules[0].teams = vec!["sales".into()];
        assert_eq!(validate(&d).get(&d[1].id), None);
        let (c, _) = d[1].to_connection();
        assert_eq!(c.modules[0].teams, ["sales"]);
        d[1].teams = vec!["finance".into()];
        assert!(
            validate(&d)[&d[1].id]
                .iter()
                .any(|x| x.contains("“sales”, which the connection does not have"))
        );
        d[1].modules[0].teams.clear();
        assert!(
            validate(&d)[&d[1].id]
                .iter()
                .any(|x| x.contains("choose at least one team"))
        );
        d[1].modules[0].own_teams = false;
        assert_eq!(validate(&d).get(&d[1].id), None, "All teams again");
        // ADR 0078: no team yet is allowed, survives the round trip and is not "all teams"
        d[1].modules[0].unassigned = true;
        assert_eq!(validate(&d).get(&d[1].id), None);
        let (c, _) = d[1].to_connection();
        assert!(c.modules[0].unassigned && !c.module_for_team(&c.modules[0], "finance"));
        assert!(ConnectionDraft::from_connection(&c).modules[0].unassigned);
        d[1].modules[0].scope = ModuleScopeDraft::Personal;
        assert!(
            !d[1].to_connection().0.modules[0].unassigned,
            "a personal module needs no team"
        );
    }

    #[test]
    fn local_sqlite_needs_no_host() {
        let mut d = drafts();
        let mut local = ConnectionDraft {
            id: "l".into(),
            alias_list: vec!["budget".into()],
            port: String::new(),
            ..ConnectionDraft::default()
        };
        local.modules.push(ModuleDraft {
            kind: ModuleType::Database,
            name: "sqlite".into(),
            engine: EngineDraft::Sqlite,
            target: "~/budget.sqlite".into(),
            ..ModuleDraft::default()
        });
        d.push(local);
        let p = validate(&d);
        assert!(
            !p.get("l")
                .is_some_and(|l| l.iter().any(|x| x.contains("Host is required"))),
            "{p:?}"
        );
    }

    #[test]
    fn every_alias_and_the_mount_alias_are_unique() {
        let mut d = drafts();
        d[1].alias_list = vec!["s1".into(), "s1".into()];
        assert!(validate(&d)[&d[1].id].iter().any(|x| x.contains("used twice")));
        let mut d = drafts();
        d[2].alias_list = vec!["s1-sftp".into()];
        let p = validate(&d);
        assert!(
            p[&d[2].id].iter().any(|x| x.contains("taken by the mount of “s1”")),
            "{p:?}"
        );
        assert!(p[&d[1].id].iter().any(|x| x.contains("the mount needs it")), "{p:?}");
    }

    #[test]
    fn renames_follow_names() {
        let mut d = drafts();
        d[1].alias_list[0] = "s2".into();
        let r = renames(&d, &["J".into(), "s1".into()]);
        assert_eq!(r.get("s1").map(String::as_str), Some("s2"));
    }

    #[test]
    fn new_connections_get_ids() {
        let mut d = drafts();
        let mut extra = ConnectionDraft {
            id: "n".into(),
            alias_list: vec!["new1".into()],
            host: "h".into(),
            ..ConnectionDraft::default()
        };
        extra.modules.push(ModuleDraft {
            kind: ModuleType::Terminal,
            ..ModuleDraft::default()
        });
        d.push(extra);
        let text = render_checked(&d, || "NEWID".into()).unwrap();
        assert!(text.contains("id: NEWID"));
    }
}
