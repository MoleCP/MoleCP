//! Runtime model of a connection (`ServerEntry`): forwards, SFTP endpoint, database sources – projected from
//! connections.yaml (`connections::Connection::server`).
//!
//! Connection files are passed around in chats – they are untrusted input. `unsafe_value_problem` rejects
//! values that could add own lines to the ssh config, run in the terminal script or be read as an ssh option.

use std::fmt;

use crate::data_rule::DataRules;
use crate::text::{has_control_characters, last_path_component, lower};
use crate::yaml;

/// `auth:` – login with a key (default) or a password (saved in the Keychain / Secret Service).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoginAuth {
    Key,
    Password,
}

impl LoginAuth {
    pub fn from_yaml(value: &str) -> Option<Self> {
        match lower(value).as_str() {
            "key" => Some(Self::Key),
            "password" => Some(Self::Password),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::Password => "password",
        }
    }
}

/// `ssh: address-family:` – which IP version ssh uses (`AddressFamily`). `inet` helps with `.local` (mDNS) names that
/// resolve to an IPv6 link-local address first, and with networks that announce IPv6 without routing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddressFamily {
    Any,
    Inet,
    Inet6,
}

impl AddressFamily {
    pub fn parse(value: &str) -> Option<Self> {
        match lower(value).as_str() {
            "any" => Some(Self::Any),
            "inet" | "ipv4" => Some(Self::Inet),
            "inet6" | "ipv6" => Some(Self::Inet6),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Inet => "inet",
            Self::Inet6 => "inet6",
        }
    }
}

/// Seconds a connection's `connect-timeout` may take (ADR 0056).
pub const SSH_TIMEOUT_RANGE: std::ops::RangeInclusive<u32> = 1..=300;
/// Seconds of a connection's `keepalive` (`ServerAliveInterval`, ADR 0056) – the app detects a dead connection after
/// three missed answers, so a long interval delays reconnects.
pub const SSH_KEEPALIVE_RANGE: std::ops::RangeInclusive<u32> = 5..=300;

/// `ssh:` block of a connection (ADR 0056): a fixed allowlist of plain ssh options – never commands, never host key
/// checking or file paths. Algorithm lists only *add* to ssh's defaults (`+name`), so a shared file cannot switch off
/// the strong ones; adding is shown as a risk in the import review.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct SshOptions {
    pub address_family: Option<AddressFamily>,
    /// `Compression` – helps on slow links, costs CPU on fast ones.
    pub compression: Option<bool>,
    /// `ConnectTimeout` in seconds; the app's own config uses 10 s for hosts without a jump host otherwise.
    pub connect_timeout: Option<u32>,
    /// `ServerAliveInterval` in seconds; the app's own config uses 15 s otherwise.
    pub keepalive: Option<u32>,
    /// `HostKeyAlgorithms +…` – older servers that only offer e.g. `ssh-rsa`.
    pub host_key_algorithms: Vec<String>,
    /// `PubkeyAcceptedAlgorithms +…` – an `ssh-rsa` key against an older server.
    pub pubkey_algorithms: Vec<String>,
    /// `KexAlgorithms +…`
    pub kex_algorithms: Vec<String>,
    /// `Ciphers +…`
    pub ciphers: Vec<String>,
}

impl SshOptions {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The algorithm lists with their ssh keyword and their `ssh:` key.
    pub fn algorithms(&self) -> [(&'static str, &'static str, &[String]); 4] {
        [
            ("HostKeyAlgorithms", "host-key-algorithms", &self.host_key_algorithms),
            ("PubkeyAcceptedAlgorithms", "pubkey-algorithms", &self.pubkey_algorithms),
            ("KexAlgorithms", "kex-algorithms", &self.kex_algorithms),
            ("Ciphers", "ciphers", &self.ciphers),
        ]
    }

    /// Why the options must not be used (`None` = fine).
    pub fn problem(&self) -> Option<String> {
        if let Some(t) = self.connect_timeout.filter(|t| !SSH_TIMEOUT_RANGE.contains(t)) {
            return Some(format!(
                "connect-timeout {t} must be {}–{} seconds",
                SSH_TIMEOUT_RANGE.start(),
                SSH_TIMEOUT_RANGE.end()
            ));
        }
        if let Some(k) = self.keepalive.filter(|k| !SSH_KEEPALIVE_RANGE.contains(k)) {
            return Some(format!(
                "keepalive {k} must be {}–{} seconds",
                SSH_KEEPALIVE_RANGE.start(),
                SSH_KEEPALIVE_RANGE.end()
            ));
        }
        for (_, key, names) in self.algorithms() {
            if let Some(bad) = names.iter().find(|n| !is_algorithm_name(n)) {
                return Some(format!(
                    "{key}: “{bad}” is not an algorithm name (letters, digits, “@”, “.”, “-”; no “+”, “^” or “,”)"
                ));
            }
        }
        None
    }
}

/// An ssh algorithm name like `ssh-rsa`, `diffie-hellman-group14-sha1`, `aes128-cbc` or
/// `ssh-rsa-cert-v01@openssh.com`. Lists are joined by the config writer, so `,` and ssh's list operators (`+-^`
/// at the start) never come from the file – the writer always appends.
pub fn is_algorithm_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '@' | '.' | '-'))
}

/// Database behind a forward (MCP queries, data catalog, Data tab).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DatabaseEngine {
    Mysql,
    /// `MariaDB` (ADR 0051): the MySQL dialect, client and read-only rules – its own name in the file and the UI.
    Mariadb,
    Postgresql,
    /// `ClickHouse` (ADR 0052): through a tunnel like the others, `clickhouse-client` with `readonly=2`.
    Clickhouse,
    /// `SQLite` (ADR 0052): a database file – read with `sqlite3 -readonly -safe` on the server (over ssh) or on this
    /// computer (a downloaded copy, or a local file).
    Sqlite,
    /// `MongoDB` (ADR 0054): through a tunnel, `mongosh` runs a fixed script; requests are checked documents
    /// (`molecp_sql::mongo`), never JavaScript from the user.
    Mongodb,
    /// `Redis` (ADR 0054): through a tunnel, `redis-cli` runs read commands of an allowlist (`molecp_sql::redis`).
    Redis,
    /// `Elasticsearch` (ADR 0085): through a tunnel, curl sends requests of a closed list (`molecp_sql::elastic`).
    Elasticsearch,
}

impl DatabaseEngine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mysql => "mysql",
            Self::Mariadb => "mariadb",
            Self::Postgresql => "postgresql",
            Self::Clickhouse => "clickhouse",
            Self::Sqlite => "sqlite",
            Self::Mongodb => "mongodb",
            Self::Redis => "redis",
            Self::Elasticsearch => "elasticsearch",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Mysql => "MySQL",
            Self::Mariadb => "MariaDB",
            Self::Postgresql => "PostgreSQL",
            Self::Clickhouse => "ClickHouse",
            Self::Sqlite => "SQLite",
            Self::Mongodb => "MongoDB",
            Self::Redis => "Redis",
            Self::Elasticsearch => "Elasticsearch",
        }
    }

    pub fn from_raw(value: &str) -> Option<Self> {
        match value {
            "mysql" => Some(Self::Mysql),
            "mariadb" => Some(Self::Mariadb),
            "postgresql" => Some(Self::Postgresql),
            "clickhouse" => Some(Self::Clickhouse),
            "sqlite" => Some(Self::Sqlite),
            "mongodb" => Some(Self::Mongodb),
            "redis" => Some(Self::Redis),
            "elasticsearch" => Some(Self::Elasticsearch),
            _ => None,
        }
    }

    /// The SQL dialect the UI works with (`mysql` / `postgresql`): the Data tab, editor, completion and logins know
    /// these two – `MariaDB` is MySQL there (ADR 0051). `as_str` stays the file / MCP name.
    pub fn dialect_name(self) -> &'static str {
        match self {
            Self::Mysql | Self::Mariadb => "mysql",
            Self::Postgresql => "postgresql",
            Self::Clickhouse => "clickhouse",
            Self::Sqlite => "sqlite",
            Self::Mongodb => "mongodb",
            Self::Redis => "redis",
            Self::Elasticsearch => "elasticsearch",
        }
    }

    /// Back from [`DatabaseEngine::dialect_name`] (what the UI sends).
    pub fn from_dialect(name: &str) -> Option<Self> {
        match name {
            "mysql" => Some(Self::Mysql),
            "postgresql" => Some(Self::Postgresql),
            "clickhouse" => Some(Self::Clickhouse),
            "sqlite" => Some(Self::Sqlite),
            "mongodb" => Some(Self::Mongodb),
            "redis" => Some(Self::Redis),
            "elasticsearch" => Some(Self::Elasticsearch),
            _ => None,
        }
    }

    /// Name of the command-line client (copy menus, messages).
    pub fn client_name(self) -> &'static str {
        match self {
            Self::Mysql | Self::Mariadb => "mysql",
            Self::Postgresql => "psql",
            Self::Clickhouse => "clickhouse-client",
            Self::Sqlite => "sqlite3",
            Self::Mongodb => "mongosh",
            Self::Redis => "redis-cli",
            Self::Elasticsearch => "curl",
        }
    }

    /// MySQL or `MariaDB`: the same SQL dialect, client (`mysql` / `mariadb`) and read-only rules (ADR 0051).
    pub fn is_mysql(self) -> bool {
        matches!(self, Self::Mysql | Self::Mariadb)
    }

    /// Not SQL (ADR 0054, 0085): `MongoDB` requests, `Redis` commands and `Elasticsearch` requests – the SQL lexer,
    /// completion, `TableQuery` WHERE filters and the SQL read-only scanner do not apply; `molecp_sql::mongo`, `redis` and
    /// `elastic` check instead.
    pub fn is_nosql(self) -> bool {
        matches!(self, Self::Mongodb | Self::Redis | Self::Elasticsearch)
    }
}

/// `tls:` of a database module (ADR 0047) – how the client encrypts the connection it opens through the tunnel.
/// Cloud databases (Amazon RDS / Aurora, Azure Database) often demand TLS; the tunnel only encrypts the way to the
/// SSH server, the last hop from there to the database is the client's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DatabaseTls {
    /// The client's default: TLS when the server offers it, certificate not checked (every build before 0047).
    #[default]
    Prefer,
    /// TLS or no connection – the certificate is not checked (the client only sees `127.0.0.1`).
    Require,
    /// TLS with the certificate checked against the system CAs and the target's host name (PostgreSQL only: libpq
    /// connects to the tunnel with `hostaddr` and checks the name given as `host`; the MySQL clients cannot).
    Verify,
}

impl DatabaseTls {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prefer => "prefer",
            Self::Require => "require",
            Self::Verify => "verify",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match lower(value).as_str() {
            "prefer" => Some(Self::Prefer),
            "require" => Some(Self::Require),
            "verify" => Some(Self::Verify),
            _ => None,
        }
    }
}

/// `cloud:` of a connection (ADR 0047): ssh reaches the host through a cloud provider's session service instead of a
/// network route – no public SSH port, no bastion VM. Rendered as a fixed `ProxyCommand`; a shared file only names
/// the provider and validated values, never a command.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CloudProxy {
    /// AWS Systems Manager Session Manager: `aws ssm start-session --document-name AWS-StartSSHSession` – `host` is
    /// the instance id (`i-…` / `mi-…`), the AWS CLI + Session Manager plugin must be installed and logged in.
    AwsSsm { region: String, profile: Option<String> },
}

impl CloudProxy {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::AwsSsm { .. } => "aws-ssm",
        }
    }

    /// `ProxyCommand` value; `aws` = the AWS CLI command (absolute path in the app-internal config). ssh fills in
    /// `%h` (the instance id) and `%p`.
    pub fn proxy_command(&self, aws: &str) -> String {
        match self {
            Self::AwsSsm { region, profile } => {
                let mut command = format!(
                    "{aws} ssm start-session --target %h --document-name AWS-StartSSHSession \
                     --parameters portNumber=%p --region {region}"
                );
                if let Some(profile) = profile {
                    command.push_str(" --profile ");
                    command.push_str(profile);
                }
                command
            }
        }
    }

    /// Why the values must not be used (`None` = fine). They end up in a command line run by the user's shell, so
    /// only plain names pass – no quoting is ever needed. `host` is the connection's host (the instance id).
    pub fn problem(&self, host: &str) -> Option<String> {
        match self {
            Self::AwsSsm { region, profile } => {
                if !is_aws_instance_id(host) {
                    return Some(format!(
                        "AWS Session Manager needs the instance id as host (i-… or mi-…), not “{host}”"
                    ));
                }
                if !is_aws_region(region) {
                    return Some(format!("AWS region “{region}” is not a region name like eu-central-1"));
                }
                if let Some(p) = profile
                    && !is_valid_alias(p)
                {
                    return Some(format!(
                        "AWS profile “{p}” may only contain letters, digits, “.”, “_” and “-” (not at the start)"
                    ));
                }
                None
            }
        }
    }
}

/// EC2 instance (`i-` + 8 or 17 hex digits) or SSM managed instance (`mi-` + 17 hex digits).
pub fn is_aws_instance_id(value: &str) -> bool {
    let hex = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
    if let Some(rest) = value.strip_prefix("mi-") {
        return rest.len() == 17 && hex(rest);
    }
    value
        .strip_prefix("i-")
        .is_some_and(|rest| (rest.len() == 8 || rest.len() == 17) && hex(rest))
}

/// `eu-central-1`, `us-gov-west-1`, `ap-southeast-4`: lower-case words separated by “-”, ending in a number.
pub fn is_aws_region(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    value.len() <= 32
        && parts.len() >= 3
        && parts
            .last()
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        && parts[..parts.len() - 1]
            .iter()
            .all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase()))
}

/// Host of a `host:port` forward target (`None` for a unix socket path or a bracketed IPv6 address).
pub fn target_host(target: &str) -> Option<&str> {
    if target.starts_with('/') || target.starts_with('[') {
        return None;
    }
    let (host, port) = target.rsplit_once(':')?;
    (!host.is_empty() && !port.is_empty() && port.chars().all(|c| c.is_ascii_digit())).then_some(host)
}

/// A DNS name or IPv4 address (letters, digits, “.”, “-”; not starting with “-”) – the name a TLS certificate is
/// checked against.
pub fn is_host_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 253
        && !value.starts_with(['-', '.'])
        && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// Use of a database by AI assistants (MCP): `auto` = `find_data` may pick it, `named` = only when the user names
/// it, `off` = never.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AiAccess {
    #[default]
    Auto,
    Named,
    Off,
}

impl AiAccess {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Named => "named",
            Self::Off => "off",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match lower(value).as_str() {
            "auto" => Some(Self::Auto),
            "named" => Some(Self::Named),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

/// What a forward is for – set explicitly in connections.yaml (database modules name their engine).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ForwardKind {
    #[default]
    Plain,
    Database(DatabaseEngine),
    /// Tunnel to a remote MCP server (gateway).
    Mcp,
    /// Tunnel to a REST API (ADR 0060).
    Api,
}

/// One `LocalForward` of a server.
/// Where a `SQLite` file is read (ADR 0052).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SqliteProcess {
    /// Default (ADR 0052 addendum 2026-12-15): `sqlite3` on the server when a probe finds 3.37 or newer there, else a
    /// copy read on this computer – decided once per app run and module (`molecp_data::sqlite`).
    #[default]
    Auto,
    /// `sqlite3` on the server over the connection's ssh login – never a copy, an error when sqlite3 is missing.
    Server,
    /// A copy fetched to this computer (cached encrypted) and read with the local `sqlite3`.
    Local,
}

impl SqliteProcess {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Server => "server",
            Self::Local => "local",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "server" => Some(Self::Server),
            "local" => Some(Self::Local),
            _ => None,
        }
    }
}

/// How the app reaches a database module (ADR 0052 addendum 2026-12-14): `ClickHouse`'s own client protocol
/// (`clickhouse-client`, default) or its HTTP interface with curl (`protocol: http` – the target is the HTTP port,
/// usually 8123; `clickhouse-client` has no Windows build, ADR 0064). Only `ClickHouse` has a choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DatabaseProtocol {
    #[default]
    Native,
    Http,
}

impl DatabaseProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Http => "http",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match lower(value).as_str() {
            "native" => Some(Self::Native),
            "http" => Some(Self::Http),
            _ => None,
        }
    }
}

/// How a `SQLite` database module reads its file (ADR 0052; the path is the module's `target`). Such a module has no
/// tunnel – its "forward" never gets a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SqliteFile {
    pub process: SqliteProcess,
    /// Hours a copy fetched to this computer is kept (encrypted); 0 = not cached.
    pub cache_hours: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ForwardEntry {
    /// Optional label, e.g. "mysql".
    pub name: Option<String>,
    /// Default local port.
    pub port: Option<i64>,
    /// Remote side: unix socket path or host:port.
    pub target: String,
    pub kind: ForwardKind,
    /// URL for "Open" (plain forwards; http/https only, checked on load).
    pub open: Option<String>,
    /// Database shown in the Data tab.
    pub data_tab: bool,
    /// Database use by AI assistants.
    pub ai: AiAccess,
    /// Database: TLS of the client connection (ADR 0047).
    pub tls: DatabaseTls,
    /// `SQLite`: how the file (`target`) is read – `Some` only for `engine: sqlite`.
    pub sqlite: Option<SqliteFile>,
    /// Database: native client or HTTP (`ClickHouse` only).
    pub protocol: DatabaseProtocol,
    /// Database: tables and columns AI assistants never read (ADR 0083).
    pub rules: DataRules,
}

impl ForwardEntry {
    pub fn label(&self) -> String {
        if let Some(name) = &self.name
            && !name.is_empty()
        {
            return name.clone();
        }
        if self.target.ends_with("mysqld.sock") {
            return "mysql".to_owned();
        }
        last_path_component(&self.target)
    }

    /// Database behind the forward (explicit kind).
    pub fn engine(&self) -> Option<DatabaseEngine> {
        match self.kind {
            ForwardKind::Database(engine) => Some(engine),
            ForwardKind::Plain | ForwardKind::Mcp | ForwardKind::Api => None,
        }
    }
}

/// One database of a server: a MySQL/PostgreSQL forward. The unit of the Data tab, MCP, the data catalog and database
/// logins (ADR 0031) – a server may run several MySQL and PostgreSQL instances.
///
/// The id of the server's **first** database forward is the server id itself, so catalogs, login assignments, query
/// tabs and MCP calls saved before several databases per server existed keep working. Further ones are
/// `<server>/<forward label>` (`dev-password1/postgres`), or `<server>/forward<n>` (n = position, 1-based) when the
/// label is not unique among the server's forwards or not a valid name. `/` never occurs in a server id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DatabaseSource {
    pub id: String,
    /// Server id – the tunnel, SSH login and Connect selection belong to the server.
    pub server: String,
    /// Index into `ServerEntry::forwards`.
    pub forward: usize,
    pub engine: DatabaseEngine,
    /// The forward's label ("mysql", "postgres").
    pub label: String,
    /// The server's first database forward (id = server id).
    pub primary: bool,
    /// Offered in the Data tab (database module, ADR 0033).
    pub data_tab: bool,
    /// Use by AI assistants (MCP): `off` sources are left out of MCP entirely.
    pub ai: AiAccess,
    /// Its own tunnel `<server>+<module>` (ADR 0033) – state, connect and disconnect go there.
    pub tunnel: String,
    /// TLS of the client connection (ADR 0047).
    pub tls: DatabaseTls,
    /// Host name of the forward's target – what `tls: verify` checks the certificate against (empty for a socket).
    pub tls_name: String,
    /// `SQLite` (ADR 0052): the file's path and how it is read; such a source has no tunnel.
    pub sqlite: Option<(String, SqliteFile)>,
    /// `protocol: http` of a `ClickHouse` module.
    pub protocol: DatabaseProtocol,
    /// The connection's data rules for AI assistants (ADR 0083); the user's own ones are in the settings.
    pub rules: DataRules,
}

impl DatabaseSource {
    /// Separator between server id and forward in a source id.
    pub const SEPARATOR: char = '/';

    /// Key of the user's own data rules and the confirmed structure (ADR 0083).
    pub fn rules_key(&self) -> String {
        crate::data_rule::key(&self.server, &self.label)
    }

    /// "dev-password1 · postgres" for further databases, the server id for the first one.
    pub fn title(&self) -> String {
        if self.primary {
            self.server.clone()
        } else {
            format!("{} · {}", self.server, self.label)
        }
    }
}

/// Server id of a source id (`dev-password1/postgres` → `dev-password1`).
pub fn source_server_id(source: &str) -> &str {
    source
        .split_once(DatabaseSource::SEPARATOR)
        .map_or(source, |(server, _)| server)
}

/// The files module as the runtime sees it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum Files {
    /// No files module – no file browser.
    #[default]
    None,
    /// File browser over the SSH login; the start folder (`""` = the login folder).
    Browser(String),
    /// `protocol: scp`: the server has no SFTP subsystem – no file browser, only AI file access over `ssh ls/find` +
    /// `scp` (ADR 0037). Over a ControlMaster ssh reports the missing subsystem only as exit 255, so the browser
    /// showed a bare "Connection closed" (Linux test 2026-11-28); Connect now shows why the browser is missing.
    ScpOnly,
}

impl Files {
    /// Start folder of the file browser (`None` = no browser over the SSH login).
    pub fn browser_start(&self) -> Option<&str> {
        match self {
            Self::Browser(start) => Some(start),
            Self::None | Self::ScpOnly => None,
        }
    }
}

/// Device keys of the single modules (`ModuleKind::device_key`) – the projection's terminal, unnamed files and mount.
pub const TERMINAL_MODULE_KEY: &str = ":terminal";
pub const FILES_MODULE_KEY: &str = ":files";
pub const MOUNT_MODULE_KEY: &str = ":mount";

/// One `files` module of a connection (ADR 0048): several per connection, each but one named.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct FileModuleEntry {
    /// `None` = the connection's unnamed files module (the only one before ADR 0048).
    pub name: Option<String>,
    /// Start folder (`""` = the login folder).
    pub path: String,
    /// `protocol: scp` – no SFTP subsystem.
    pub scp: bool,
}

impl FileModuleEntry {
    /// Key of the unnamed files module (settings, aliases); reserved as a module name.
    pub const UNNAMED: &'static str = "files";

    /// Key in settings and aliases: the name, or `files`.
    pub fn key(&self) -> &str {
        self.name.as_deref().unwrap_or(Self::UNNAMED)
    }

    /// Name shown in menus and titles.
    pub fn label(&self) -> &str {
        self.key()
    }

    /// Key in this device's module switches (`ModuleKind::device_key`).
    pub fn device_key(&self) -> String {
        self.name.clone().unwrap_or_else(|| FILES_MODULE_KEY.to_owned())
    }
}

/// Optional SFTP endpoint of a server (mount, file browser, upload).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct SftpEntry {
    /// `None` = the server itself (its host, port and jump host).
    pub host: Option<String>,
    pub port: Option<i64>,
    /// Jump host for an own SFTP host; `None` = direct connection.
    pub proxy: Option<String>,
    /// `None` = the server's user, then the user from the settings.
    pub user: Option<String>,
    /// `None` = the server's key, then the key from the settings.
    pub key: Option<String>,
    /// `None` = like the server.
    pub auth: Option<LoginAuth>,
    /// Pinned host keys of an own SFTP host (without own host the server's apply).
    pub host_keys: Vec<String>,
    /// Remote directory to mount.
    pub path: String,
    /// Default local mount point: a plain name (below the mount folder from the settings) or a path.
    pub mount: String,
}

/// Runtime view of one SSH connection (server or jump host) – projected from connections.yaml
/// (`connections::Connection::server`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ServerEntry {
    /// First alias of `name`, unique within the file – the key of selections and settings.
    pub id: String,
    /// Stable connection id (connections.yaml).
    pub uid: String,
    /// Display group (`group:` of the connection).
    pub group: String,
    pub names: Vec<String>,
    pub host: String,
    pub port: Option<i64>,
    pub proxy: Option<String>,
    /// Reached through a cloud session service instead of a network route (ADR 0047) – `ProxyCommand`.
    pub cloud: Option<CloudProxy>,
    /// Login user; `None` = the user from the settings.
    pub user: Option<String>,
    /// Key file (`IdentityFile`); `None` = the key from the settings.
    pub key: Option<String>,
    /// Login method; `None` = key.
    pub auth: Option<LoginAuth>,
    /// Pinned host keys (`hostkey:`): SHA256 fingerprints or public key lines.
    pub host_keys: Vec<String>,
    /// Local port forwards, several per server possible.
    pub forwards: Vec<ForwardEntry>,
    pub forward_agent: Option<bool>,
    pub control_master: Option<String>,
    pub control_path: Option<String>,
    pub control_persist: Option<String>,
    /// `ssh:` options of the connection (ADR 0056).
    pub ssh: SshOptions,
    pub sftp: Option<SftpEntry>,
    /// Offered as jump host (`jump-host: yes`).
    pub jump_host: bool,
    /// Has a terminal module (logins without a terminal: `no-pty`, sftp-only accounts).
    pub terminal: bool,
    /// The unnamed files module: file browser over the SSH login, or SCP only.
    pub files: Files,
    /// Every files module in module order – the unnamed one included (ADR 0048).
    pub file_modules: Vec<FileModuleEntry>,
    /// Team tags of the connection (ADR 0033) – the panel filters by them when more than one team is loaded.
    pub teams: Vec<String>,
    /// Modules with own teams (ADR 0063): device key (`ModuleKind::device_key`) → teams. An empty
    /// list = no team chosen yet (ADR 0078). Modules not listed are for every team of the connection – the panel's team filter hides the others.
    pub module_teams: std::collections::BTreeMap<String, Vec<String>>,
    /// Personal connection (not part of team exports).
    pub personal: bool,
}

impl ServerEntry {
    pub fn is_jump_proxy(&self) -> bool {
        self.jump_host
    }

    pub fn display_name(&self) -> String {
        self.names.join(" ")
    }

    /// A tunnel is possible when the yaml defines at least one forward target.
    pub fn can_forward(&self) -> bool {
        !self.forwards.is_empty()
    }

    /// Tunnel of forward `index` (ADR 0033: one tunnel per module, connected on its own): `<server>+<label>` – also its
    /// host alias in the app-internal config. `+` never occurs in a name, so the key splits unambiguously.
    pub fn tunnel_key(&self, index: usize) -> Option<String> {
        self.forwards
            .get(index)
            .map(|f| format!("{}{TUNNEL_SEPARATOR}{}", self.id, f.label()))
    }

    /// Tunnel keys of all forwards, in forward order.
    pub fn tunnel_keys(&self) -> Vec<String> {
        (0..self.forwards.len()).filter_map(|i| self.tunnel_key(i)).collect()
    }

    /// Index of the forward a tunnel key names.
    pub fn forward_of_key(&self, key: &str) -> Option<usize> {
        let (server, label) = split_tunnel_key(key)?;
        (server == self.id).then(|| self.forwards.iter().position(|f| f.label() == label))?
    }

    /// Key for per-forward settings (local port overrides). The first forward uses the server id, so overrides
    /// saved before multiple forwards existed still apply.
    pub fn forward_key(&self, index: usize) -> String {
        if index == 0 {
            self.id.clone()
        } else {
            format!("{}#{index}", self.id)
        }
    }

    /// The server's databases (MySQL/PostgreSQL forwards) in forward order – see [`DatabaseSource`].
    pub fn database_sources(&self) -> Vec<DatabaseSource> {
        let labels: Vec<String> = self.forwards.iter().map(ForwardEntry::label).collect();
        let mut sources = Vec::new();
        for (index, forward) in self.forwards.iter().enumerate() {
            let Some(engine) = forward.engine() else {
                continue;
            };
            let label = labels[index].clone();
            let primary = sources.is_empty();
            let id = if primary {
                self.id.clone()
            } else if is_valid_alias(&label) && labels.iter().filter(|l| **l == label).count() == 1 {
                format!("{}{}{label}", self.id, DatabaseSource::SEPARATOR)
            } else {
                format!("{}{}forward{}", self.id, DatabaseSource::SEPARATOR, index + 1)
            };
            sources.push(DatabaseSource {
                id,
                server: self.id.clone(),
                forward: index,
                engine,
                label,
                primary,
                data_tab: forward.data_tab,
                ai: forward.ai,
                tunnel: format!("{}{TUNNEL_SEPARATOR}{}", self.id, labels[index]),
                tls: forward.tls,
                tls_name: target_host(&forward.target).unwrap_or_default().to_owned(),
                sqlite: forward.sqlite.map(|f| (forward.target.clone(), f)),
                protocol: forward.protocol,
                rules: forward.rules.clone(),
            });
        }
        sources
    }

    /// The database with this source id. `<server>/<label>` also names the first database (an AI assistant may
    /// write it that way).
    pub fn database_source(&self, id: &str) -> Option<DatabaseSource> {
        if source_server_id(id) != self.id {
            return None;
        }
        let sources = self.database_sources();
        if let Some(found) = sources.iter().find(|s| s.id == id) {
            return Some(found.clone());
        }
        let (_, rest) = id.split_once(DatabaseSource::SEPARATOR)?;
        sources.into_iter().find(|s| s.primary && s.label == rest)
    }

    /// Host alias of the SFTP endpoint in the generated configs.
    pub fn sftp_alias(&self) -> String {
        format!("{}-sftp", self.id)
    }

    /// A files module by key (`files` = the unnamed one, else its name).
    pub fn file_module(&self, key: &str) -> Option<&FileModuleEntry> {
        self.file_modules.iter().find(|m| m.key() == key)
    }

    /// Host alias of a files module that logs in with an own (personal) login (ADR 0048): `<id>-files` for the unnamed
    /// module, `<id>-files-<name>` – like the mount's `<id>-sftp`. Only rendered into the app-internal config.
    pub fn file_module_alias(&self, key: &str) -> String {
        if key == FileModuleEntry::UNNAMED {
            format!("{}-files", self.id)
        } else {
            format!("{}-files-{key}", self.id)
        }
    }

    pub fn sftp_has_own_host(&self) -> bool {
        self.sftp.as_ref().is_some_and(|s| s.host.is_some())
    }

    /// SFTP endpoint as connected: without own host it is the server itself (host, port, jump host).
    pub fn sftp_host_name(&self) -> String {
        self.sftp
            .as_ref()
            .and_then(|s| s.host.clone())
            .unwrap_or_else(|| self.host.clone())
    }

    pub fn sftp_port(&self) -> Option<i64> {
        self.sftp
            .as_ref()
            .and_then(|s| s.port)
            .or(if self.sftp_has_own_host() { None } else { self.port })
    }

    pub fn sftp_proxy(&self) -> Option<String> {
        if self.sftp_has_own_host() {
            self.sftp.as_ref().and_then(|s| s.proxy.clone())
        } else {
            self.proxy.clone()
        }
    }

    pub fn sftp_user(&self) -> Option<String> {
        self.sftp
            .as_ref()
            .and_then(|s| s.user.clone())
            .or_else(|| self.user.clone())
    }

    pub fn sftp_key(&self) -> Option<String> {
        self.sftp
            .as_ref()
            .and_then(|s| s.key.clone())
            .or_else(|| self.key.clone())
    }

    pub fn sftp_auth(&self) -> LoginAuth {
        self.sftp
            .as_ref()
            .and_then(|s| s.auth)
            .or(self.auth)
            .unwrap_or(LoginAuth::Key)
    }

    pub fn sftp_host_keys(&self) -> Vec<String> {
        if self.sftp_has_own_host() {
            self.sftp.as_ref().map(|s| s.host_keys.clone()).unwrap_or_default()
        } else {
            self.host_keys.clone()
        }
    }

    /// Why the entry must not be used (`None` = fine).
    pub fn unsafe_value_problem(&self) -> Option<String> {
        let label = if self.id.is_empty() { "Server" } else { &self.id };
        let mut names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        names.extend(self.proxy.as_deref());
        names.extend(self.sftp.as_ref().and_then(|s| s.proxy.as_deref()));
        for name in names {
            if !is_valid_alias(name) {
                return Some(format!(
                    "{label}: name “{name}” may only contain letters, digits, “.”, “_” and “-” (not at the start)"
                ));
            }
        }
        let sftp = self.sftp.as_ref();
        let mut values: Vec<(&str, Option<&str>)> = vec![
            ("group", Some(&self.group)),
            ("host", Some(&self.host)),
            ("user", self.user.as_deref()),
            ("key", self.key.as_deref()),
            ("control master", self.control_master.as_deref()),
            ("control path", self.control_path.as_deref()),
            ("control persist", self.control_persist.as_deref()),
            ("SFTP host", sftp.and_then(|s| s.host.as_deref())),
            ("SFTP user", sftp.and_then(|s| s.user.as_deref())),
            ("SFTP key", sftp.and_then(|s| s.key.as_deref())),
            ("SFTP path", sftp.map(|s| s.path.as_str())),
            ("SFTP mount", sftp.map(|s| s.mount.as_str())),
        ];
        for forward in &self.forwards {
            values.push(("forward name", forward.name.as_deref()));
            values.push(("forward target", Some(&forward.target)));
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
            // joins sshfs' comma separated `-o` list as `volname` (mirrors `Connection::problem`)
            if field == "SFTP mount" && value.contains(',') {
                return Some(format!("{label}: {field} must not contain “,”"));
            }
        }
        // the host becomes part of a command line the user's shell runs (`ProxyCommand` / `-W [%h]:%p` of a jump)
        for (field, host) in [("host", self.host.as_str())]
            .into_iter()
            .chain(sftp.map(|s| ("SFTP host", s.host.as_deref().unwrap_or_default())))
        {
            if !is_safe_host(host) {
                return Some(format!(
                    "{label}: {field} “{host}” is not a valid hostname (letters, digits, “.”, “-”, “_”, “:” and “%” only)"
                ));
            }
        }
        if let Some(problem) = self.cloud.as_ref().and_then(|c| c.problem(&self.host)) {
            return Some(format!("{label}: {problem}"));
        }
        None
    }
}

/// Separator of a tunnel key `<server>+<module>`.
pub const TUNNEL_SEPARATOR: char = '+';

/// `(server, module)` of a tunnel key; `None` for a plain server id.
pub fn split_tunnel_key(key: &str) -> Option<(&str, &str)> {
    key.rsplit_once(TUNNEL_SEPARATOR)
}

/// The server a tunnel key or server id belongs to.
pub fn server_of(key_or_id: &str) -> &str {
    split_tunnel_key(key_or_id).map_or(key_or_id, |(server, _)| server)
}

/// A hostname the app hands to ssh. ssh substitutes `%h` into the `ProxyCommand` / `-W [%h]:%p` it runs for a jump
/// host, and that command line is run by the user's shell – a host with shell metacharacters (`'`, `` ` ``, `$`, `;`,
/// `&`, spaces, …) could run a command the moment the connection is used (security check 2026-12-22; a plain `'` in
/// `host` already broke out of the `-W '[…]'` quoting). A real host is a DNS name, an IPv4 / IPv6 literal or a cloud
/// instance id: letters, digits, `.`, `-`, `_`, `:` (IPv6) and `%` (IPv6 zone id) only, never a leading `-` (ssh
/// would read it as an option). The empty host (a connection without ssh) passes here and is rejected where a host is
/// actually required.
pub fn is_safe_host(host: &str) -> bool {
    host.is_empty()
        || (!host.starts_with('-')
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '%')))
}

/// ssh host alias: letters, digits, ".", "_", "-" – not "-" first (would be read as an ssh option).
pub fn is_valid_alias(name: &str) -> bool {
    match name.chars().next() {
        None | Some('-') => false,
        Some(_) => name
            .chars()
            .all(|c| c.is_alphabetic() || c.is_numeric() || "._-".contains(c)),
    }
}

/// Loading error of connections.yaml (message shown to the user).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogError(pub String);

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CatalogError {}

impl From<yaml::YamlError> for CatalogError {
    fn from(e: yaml::YamlError) -> Self {
        Self(e.to_string())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn forward_engine() {
        let f = ForwardEntry {
            name: None,
            port: Some(1),
            target: "/var/run/mysqld/mysqld.sock".into(),
            ..ForwardEntry::default()
        };
        assert_eq!(f.label(), "mysql");
        assert_eq!(f.engine(), None, "only an explicit kind makes a database");
        let f = ForwardEntry {
            name: Some("reporting".into()),
            port: None,
            target: "127.0.0.1:8443".into(),
            ..ForwardEntry::default()
        };
        assert_eq!(f.label(), "reporting");
    }
}
