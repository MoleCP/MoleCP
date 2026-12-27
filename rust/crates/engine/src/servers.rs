//! Loaded servers and everything derived from them plus the settings (loading, derived data
//! and forwards). Pure functions over `Catalog` + `Settings`; file access only in `load`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use molecp_core::config::{self, GlobalOptions, PersonalLogin, ResolvedLogin, SelectedServer};
use molecp_core::connections::{self, ConnectionsFile};
use molecp_core::models::{self, DatabaseEngine, LoginAuth, ServerEntry};
use molecp_core::search::SearchQuery;
use molecp_core::text::trim_blank;
use molecp_core::versions;

use crate::config::SessionStrategy;
use crate::connection_store;
use crate::settings::{DatabaseLogin, FileModuleSettings, IdentityAuth, Settings, SshIdentity};

/// The loaded connections file (`connections.yaml`, ADR 0033) and its runtime view.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub path: Option<PathBuf>,
    /// The file as stored – Connections edits it, exports and imports work on it.
    pub file: ConnectionsFile,
    /// Runtime view of every SSH connection (`Connection::server`).
    pub servers: Vec<ServerEntry>,
    /// `SQLite` files on this computer (connections without host, ADR 0052) – database sources only, never ssh.
    pub local_databases: Vec<ServerEntry>,
    /// Shown instead of the servers (file broken or unsafe).
    pub load_error: Option<String>,
}

impl Catalog {
    /// Loads `path`; a missing file = no connections yet (created or imported in Connections). Connections
    /// without an id (hand-written file) get one, and the file is written back so the ids stay stable (its former
    /// text, with the free comments a rewrite drops, stays as a version – ADR 0082).
    pub fn load(path: &Path) -> Self {
        let mut catalog = Self {
            path: Some(path.to_owned()),
            ..Self::default()
        };
        match std::fs::read_to_string(path) {
            Ok(text) => match connections::load(&text) {
                Ok(mut file) => {
                    if file.fill_ids(molecp_platform::ids::new_uuid)
                        && let Err(e) =
                            connection_store::write(path, &connections::render(&file), versions::Reason::IdsAdded)
                    {
                        catalog.load_error = Some(format!("{}: {e}", path.display()));
                    }
                    catalog.set_file(file);
                }
                Err(e) => catalog.load_error = Some(e.to_string()),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => catalog.load_error = Some(format!("{}: {e}", path.display())),
        }
        catalog
    }

    /// Replaces the connections (after a save or import) – the runtime view follows.
    pub fn set_file(&mut self, file: ConnectionsFile) {
        self.servers = file.servers();
        self.local_databases = file.local_databases();
        self.file = file;
        self.load_error = None;
    }

    pub fn jump_proxies(&self) -> Vec<&ServerEntry> {
        self.servers.iter().filter(|s| s.is_jump_proxy()).collect()
    }

    /// Every SSH connection – jump hosts included: they show up in Connect with their own modules (ADR 0033).
    pub fn selectable(&self) -> impl Iterator<Item = &ServerEntry> {
        self.servers.iter()
    }

    pub fn server(&self, id: &str) -> Option<&ServerEntry> {
        self.servers.iter().find(|s| s.id == id)
    }

    /// Every entry with databases: the SSH connections and the local `SQLite` files (ADR 0052) – for the Data tab,
    /// MCP and the catalog only.
    pub fn database_servers(&self) -> impl Iterator<Item = &ServerEntry> {
        self.servers.iter().chain(&self.local_databases)
    }

    /// Servers by group (file order), filtered by name, host or group.
    pub fn grouped(&self, filter: &str) -> Vec<(String, Vec<&ServerEntry>)> {
        let query = SearchQuery::phrase(filter);
        let mut result: Vec<(String, Vec<&ServerEntry>)> = Vec::new();
        for server in self.selectable() {
            if !query.matches(&[&server.display_name(), &server.host, &server.group]) {
                continue;
            }
            match result.iter_mut().find(|(name, _)| *name == server.group) {
                Some((_, list)) => list.push(server),
                None => result.push((server.group.clone(), vec![server])),
            }
        }
        result
    }

    /// Menu bar search: servers whose name, host or group contain every word of one `|` alternative
    /// (`molecp_core::search`; the panel's `matchesSearch` shows the same hits).
    pub fn search(&self, text: &str) -> Vec<&ServerEntry> {
        let query = SearchQuery::words(text);
        if query.is_empty() {
            return Vec::new();
        }
        self.selectable()
            .filter(|s| query.matches(&[&s.display_name(), &s.host, &s.group]))
            .collect()
    }

    /// The stable id of a connection by its name (settings that must survive a rename); its name where the connections
    /// file does not hold it.
    pub fn connection_id(&self, name: &str) -> String {
        self.file
            .connections
            .iter()
            .find(|c| c.name() == name && !c.id.is_empty())
            .map_or_else(|| name.to_owned(), |c| c.id.clone())
    }

    /// Drops selections of servers that no longer exist (only when servers were loaded).
    pub fn prune_selection(&self, settings: &mut Settings) {
        if self.servers.is_empty() {
            return;
        }
        let ids: Vec<&str> = self.selectable().map(|s| s.id.as_str()).collect();
        settings.selected_servers.retain(|id| ids.contains(&id.as_str()));
        settings.connect_servers.retain(|id| ids.contains(&id.as_str()));
        // connections without host keep their entries – they have no Connect checkbox (ADR 0053 addendum)
        let local: Vec<&str> = self
            .file
            .connections
            .iter()
            .filter(|c| !c.has_ssh())
            .map(connections::Connection::name)
            .collect();
        settings.disabled_modules.retain(|key| {
            key.split_once('/')
                .is_some_and(|(id, _)| settings.connect_servers.contains(id) || local.contains(&id))
        });
    }
}

/// A personal identity as the config generator needs it.
fn personal_login(identity: &SshIdentity) -> PersonalLogin {
    PersonalLogin {
        user: identity.user_trimmed(),
        key: identity.key_file(),
        auth: match identity.auth {
            IdentityAuth::Key => LoginAuth::Key,
            IdentityAuth::Password => LoginAuth::Password,
        },
        add_to_agent: identity.adds_to_agent(),
    }
}

/// Where a files module logs in and starts (ADR 0048).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEndpoint {
    /// Host alias ssh / sftp / scp use: the server's own, or `<id>-files[-<name>]` with a personal login.
    pub alias: String,
    /// The master the module runs over (= `alias`).
    pub master: String,
    /// Login user (may be empty: ssh's default).
    pub user: String,
    /// Start folder ("" = the login folder) – your path, else the module's.
    pub start: String,
    pub scp: bool,
}

/// The local user name (what ssh sends without a `User` line; MySQL `auth_socket` then expects it too).
pub fn local_user() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_default()
}

/// Settings + catalog: the questions the UI and the managers ask.
#[derive(Debug, Clone, Copy)]
pub struct View<'a> {
    pub catalog: &'a Catalog,
    pub settings: &'a Settings,
}

impl<'a> View<'a> {
    pub fn new(catalog: &'a Catalog, settings: &'a Settings) -> Self {
        Self { catalog, settings }
    }

    /// The default identity (ADR 0030).
    pub fn default_identity(&self) -> Option<SshIdentity> {
        self.settings.default_identity()
    }

    /// Default login user (the default identity's) – may be empty: then ssh uses the local user name.
    pub fn user(&self) -> String {
        self.default_identity().map(|i| i.user_trimmed()).unwrap_or_default()
    }

    /// The default user is optional; a user with spaces would break the config line.
    pub fn user_error(&self) -> Option<&'static str> {
        self.user()
            .chars()
            .any(char::is_whitespace)
            .then_some("Spaces are not allowed")
    }

    /// Key file of the default identity (`None` = password login or ssh's default keys).
    pub fn identity_file(&self) -> Option<String> {
        self.default_identity().and_then(|i| i.key_file())
    }

    /// The login ssh uses for a server's own host block (personal identity > connections.yaml > default identity).
    pub fn login_of(&self, server: &ServerEntry) -> ResolvedLogin {
        config::server_login(server, &self.global_options(&self.user()))
    }

    /// The login of a server's SFTP endpoint (incl. the per-user SFTP user override).
    pub fn sftp_login_of(&self, server: &ServerEntry) -> ResolvedLogin {
        config::sftp_login(server, &self.global_options(&self.user()))
    }

    /// Where a files module (key `files` or its name) logs in: over the server's own login and master, or – with a
    /// personal login that differs from it – over its own alias (ADR 0048). `None` = no such module.
    pub fn file_endpoint(&self, server: &ServerEntry, key: &str) -> Option<FileEndpoint> {
        let module = server.file_module(key)?;
        let options = self.global_options(&self.user());
        let own = config::file_module_login(server, key, &options);
        let alias = if own == config::server_login(server, &options) {
            server.id.clone()
        } else {
            server.file_module_alias(key)
        };
        let path = self.settings.file_module(&server.id, key).path;
        Some(FileEndpoint {
            master: alias.clone(),
            alias,
            user: own.user,
            start: path.map_or_else(|| module.path.clone(), |p| trim_blank(&p).to_owned()),
            scp: module.scp,
        })
    }

    /// Remote path of the mount: your path (ADR 0048), else the module's.
    pub fn mount_remote_path(&self, server: &ServerEntry) -> Option<String> {
        let sftp = server.sftp.as_ref()?;
        Some(
            self.settings
                .file_module(&server.id, FileModuleSettings::MOUNT)
                .path
                .map(|p| trim_blank(&p).to_owned())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| sftp.path.clone()),
        )
    }

    /// User name a server's login sends – the local user name when no user is configured (what ssh does too).
    pub fn ssh_user(&self, server: &ServerEntry) -> String {
        let user = self.login_of(server).user;
        if user.is_empty() { local_user() } else { user }
    }

    /// Servers (ids) whose login uses an identity: assigned to them, or – for the default identity – servers without
    /// an assignment that take the user or the key from it (no complete own login in the connection).
    pub fn identity_usage(&self, identity_id: &str) -> Vec<String> {
        let is_default = self.settings.default_identity().is_some_and(|d| d.id == identity_id);
        self.catalog
            .servers
            .iter()
            .filter(|s| {
                if let Some(assigned) = self.settings.assigned_identity(&s.id) {
                    return assigned.id == identity_id;
                }
                let own_auth = s.auth.is_some_and(|a| a == LoginAuth::Password) || s.key.is_some();
                is_default && !(s.user.is_some() && own_auth)
            })
            .map(|s| s.id.clone())
            .collect()
    }

    /// A module the user switched off on this device (ADR 0053) – `key` is its device key.
    pub fn module_off(&self, server: &ServerEntry, key: &str) -> bool {
        self.settings.module_off(&server.id, key)
    }

    /// Local port of forward `index` (`None` = off).
    pub fn forward_port(&self, server: &ServerEntry, index: usize) -> Option<i64> {
        let forward = server.forwards.get(index)?;
        // a SQLite module is a file – never a tunnel, whatever a port override says (ADR 0052); a module switched off
        // on this device opens no tunnel either (ADR 0053)
        if forward.sqlite.is_some() || forward.name.as_deref().is_some_and(|n| self.module_off(server, n)) {
            return None;
        }
        self.settings
            .forward_port(&server.forward_key(index), forward.port)
            .filter(|p| (1..=65_535).contains(p))
    }

    pub fn forward_ports(&self, server: &ServerEntry) -> Vec<Option<i64>> {
        (0..server.forwards.len())
            .map(|i| self.forward_port(server, i))
            .collect()
    }

    /// At least one active forward – a tunnel can be started.
    pub fn has_tunnel(&self, server: &ServerEntry) -> bool {
        self.forward_ports(server).iter().any(Option::is_some)
    }

    pub fn global_options(&self, user: &str) -> GlobalOptions {
        let sftp_users: std::collections::HashMap<String, String> = self
            .catalog
            .selectable()
            .filter(|s| s.sftp.is_some())
            .filter_map(|s| {
                self.settings
                    .sftp_user_overrides
                    .get(&s.id)
                    .map(|u| (s.id.clone(), u.clone()))
            })
            .collect();
        let personal = self
            .catalog
            .servers
            .iter()
            .filter_map(|s| {
                let identity = self.settings.assigned_identity(&s.id)?;
                Some((s.id.clone(), personal_login(&identity)))
            })
            .collect();
        let mut file_logins: std::collections::HashMap<String, Vec<(String, PersonalLogin)>> =
            std::collections::HashMap::new();
        let mut sftp_personal = std::collections::HashMap::new();
        for s in &self.catalog.servers {
            for m in &s.file_modules {
                if let Some(identity) = self.settings.module_identity(&s.id, m.key()) {
                    file_logins
                        .entry(s.id.clone())
                        .or_default()
                        .push((m.key().to_owned(), personal_login(&identity)));
                }
            }
            if s.sftp.is_some()
                && let Some(identity) = self.settings.module_identity(&s.id, FileModuleSettings::MOUNT)
            {
                sftp_personal.insert(s.id.clone(), personal_login(&identity));
            }
        }
        let default = self.default_identity();
        GlobalOptions {
            user: user.to_owned(),
            default_add_to_agent: default.as_ref().is_some_and(SshIdentity::adds_to_agent),
            sftp_users,
            identity_file: self.identity_file(),
            default_auth: default
                .filter(|d| d.auth == IdentityAuth::Password)
                .map(|_| LoginAuth::Password),
            personal,
            file_logins,
            sftp_personal,
            app_internal: false,
            aws_command: None,
            win32_openssh: SessionStrategy::for_this_os() == SessionStrategy::Direct,
        }
    }

    /// Why connections cannot be started, if any.
    pub fn connection_blocker(&self, ssh_supports_security_keys: bool) -> Option<String> {
        if let Some(e) = &self.catalog.load_error {
            return Some(e.clone());
        }
        if let Some(e) = self.user_error() {
            return Some(format!("User: {e}"));
        }
        if let Some(file) = self.identity_file()
            && file.ends_with("_sk")
            && !ssh_supports_security_keys
        {
            return Some(format!(
                "This ssh cannot use security keys ({file}). Install OpenSSH with FIDO support (macOS: brew install openssh)"
            ));
        }
        None
    }

    /// Jump hosts with their own forward ports (always part of every config).
    fn jump_hosts(&self) -> Vec<SelectedServer<'_>> {
        self.catalog
            .jump_proxies()
            .into_iter()
            .map(|s| SelectedServer {
                server: s,
                forward_ports: self.forward_ports(s),
            })
            .collect()
    }

    /// App-internal config with all servers (`connections.conf`).
    pub fn connection_config(&self, output_path: &str, timestamp: &str) -> String {
        let mut options = self.global_options(&self.user());
        options.app_internal = true;
        options.aws_command = crate::config::aws_command();
        let selected: Vec<SelectedServer<'_>> = self
            .catalog
            .selectable()
            .filter(|s| !s.is_jump_proxy())
            .map(|s| SelectedServer {
                server: s,
                forward_ports: self.forward_ports(s),
            })
            .collect();
        config::render(&self.jump_hosts(), &selected, &options, output_path, timestamp)
    }

    /// The user's SSH export (only the servers ticked for the export).
    pub fn export_config(&self, output_path: &str, timestamp: &str) -> String {
        let options = self.global_options(&self.user());
        let selected: Vec<SelectedServer<'_>> = self
            .catalog
            .selectable()
            .filter(|s| !s.is_jump_proxy() && self.settings.selected_servers.contains(&s.id))
            .map(|s| SelectedServer {
                server: s,
                forward_ports: self.forward_ports(s),
            })
            .collect();
        config::render(&self.jump_hosts(), &selected, &options, output_path, timestamp)
    }

    /// Errors that block saving the SSH export.
    pub fn export_errors(&self) -> Vec<String> {
        let mut list = Vec::new();
        if let Some(e) = self.user_error() {
            list.push(format!("User: {e}"));
        }
        if self.settings.selected_servers.is_empty() {
            list.push("No server selected".into());
        }
        list
    }

    /// Warnings of the SSH export: same local port twice, aliases that also match foreign `Host` patterns.
    pub fn export_warnings(&self, identity_exists: bool, foreign: &[(String, String)]) -> Vec<String> {
        let mut list = Vec::new();
        if let Some(file) = self.identity_file()
            && !identity_exists
        {
            list.push(format!("IdentityFile {file}: file not found"));
        }
        let mut by_port: BTreeMap<i64, Vec<&str>> = BTreeMap::new();
        let selected: Vec<&ServerEntry> = self
            .catalog
            .selectable()
            .filter(|s| self.settings.selected_servers.contains(&s.id))
            .collect();
        for s in &selected {
            for port in self.forward_ports(s).into_iter().flatten() {
                by_port.entry(port).or_default().push(&s.id);
            }
        }
        for (port, ids) in by_port {
            if ids.len() > 1 {
                list.push(format!("Port {port} is used more than once: {}", ids.join(", ")));
            }
        }
        let aliases = self
            .catalog
            .jump_proxies()
            .into_iter()
            .chain(selected)
            .flat_map(|s| s.names.iter());
        for alias in aliases {
            for (pattern, file) in foreign {
                if glob_match(pattern, alias) {
                    list.push(format!(
                        "“{alias}” also matches “Host {pattern}” in {file} – values set there may take precedence"
                    ));
                }
            }
        }
        list
    }

    /// Mount point from connections.yaml: a plain name goes below the mount folder, `/…` or `~/…` is used as is.
    pub fn default_mount(&self, server: &ServerEntry) -> String {
        let Some(mount) = server.sftp.as_ref().map(|s| s.mount.as_str()) else {
            return String::new();
        };
        if mount.starts_with('/') || mount.starts_with('~') {
            return mount.to_owned();
        }
        let base = trim_blank(&self.settings.mount_base);
        if base.ends_with('/') {
            format!("{base}{mount}")
        } else {
            format!("{base}/{mount}")
        }
    }

    pub fn mount_text(&self, server: &ServerEntry) -> String {
        self.settings
            .mount_overrides
            .get(&server.id)
            .cloned()
            .unwrap_or_else(|| self.default_mount(server))
    }

    /// Absolute mount path (`None` = empty).
    pub fn mount_path(&self, server: &ServerEntry) -> Option<PathBuf> {
        let text = self.mount_text(server);
        let text = trim_blank(&text);
        (!text.is_empty()).then(|| molecp_platform::paths::expand_tilde(text))
    }

    /// SFTP user without the per-user override (the placeholder of the override field).
    pub fn default_sftp_user(&self, server: &ServerEntry) -> String {
        let mut options = self.global_options(&self.user());
        options.sftp_users.clear();
        config::sftp_login(server, &options).user
    }

    pub fn sftp_user(&self, server: &ServerEntry) -> String {
        let text = self
            .settings
            .sftp_user_overrides
            .get(&server.id)
            .map(|t| trim_blank(t).to_owned())
            .unwrap_or_default();
        if text.is_empty() {
            self.default_sftp_user(server)
        } else {
            text
        }
    }

    /// Shared ssh connection of a mount/file browser: the server's own (like its terminal) when the SFTP endpoint is
    /// the server with the same login – then terminal and mount log in once – otherwise the `-sftp` endpoint's.
    pub fn mount_master(&self, server: &ServerEntry) -> String {
        let sftp = server.sftp.as_ref();
        let same_login = sftp.is_some_and(|s| s.host.is_none()) && self.sftp_login_of(server) == self.login_of(server);
        if same_login {
            server.id.clone()
        } else {
            server.sftp_alias()
        }
    }

    /// Whether the login to a host alias (server, jump host, `-sftp` endpoint) uses the security key: its own key or
    /// the one of the jump host in between. Password logins and other keys don't. `is_sk(key)` checks a key file
    /// (`.pub` starts with `sk-`, fallback name `*_sk`) – file access stays with the caller.
    pub fn uses_security_key(&self, alias: &str, is_sk: &dyn Fn(&str) -> bool) -> bool {
        let options = self.global_options(&self.user());
        self.uses_key_inner(alias, is_sk, &options, 0)
    }

    fn uses_key_inner(&self, alias: &str, is_sk: &dyn Fn(&str) -> bool, options: &GlobalOptions, depth: u8) -> bool {
        let login = |resolved: ResolvedLogin, proxy: Option<String>| -> bool {
            if resolved.auth == LoginAuth::Key && resolved.key.as_deref().is_some_and(is_sk) {
                return true;
            }
            match proxy {
                Some(p) if depth < 5 => self.uses_key_inner(&p, is_sk, options, depth + 1),
                _ => false,
            }
        };
        // a module tunnel alias `<server>+<module>` logs in like its server
        let server_alias = models::server_of(alias);
        if let Some(s) = self
            .catalog
            .servers
            .iter()
            .find(|s| s.names.iter().any(|n| n == server_alias))
        {
            return login(config::server_login(s, options), s.proxy.clone());
        }
        if let Some(s) = self
            .catalog
            .servers
            .iter()
            .find(|s| s.sftp.is_some() && s.sftp_alias() == alias)
        {
            return login(config::sftp_login(s, options), s.sftp_proxy());
        }
        // a files module with a personal login (`<id>-files[-<name>]`, ADR 0048)
        for s in &self.catalog.servers {
            if let Some(m) = s.file_modules.iter().find(|m| s.file_module_alias(m.key()) == alias) {
                return login(config::file_module_login(s, m.key(), options), s.proxy.clone());
            }
        }
        // unknown alias (e.g. a test-login draft): the default key decides
        options.identity_file.as_deref().is_some_and(is_sk)
    }

    /// Ready-to-paste strings for DB tools: client command, JDBC URL, URL – with the database login or the SSH user,
    /// never the password. `None` = no database forward with a local port.
    pub fn database_strings(
        &self,
        server: &ServerEntry,
        index: usize,
        login: Option<&DatabaseLogin>,
        has_saved_secrets: bool,
        client: &dyn Fn(DatabaseEngine) -> String,
    ) -> Option<Vec<(String, String)>> {
        let engine = server.forwards.get(index)?.engine()?;
        let port = self.forward_port(server, index)?;
        let user = login.map_or_else(|| self.ssh_user(server), |l| l.user.clone());
        let login_db = login.map(|l| trim_blank(&l.database).to_owned()).unwrap_or_default();
        let database = if login_db.is_empty() {
            if engine == DatabaseEngine::Postgresql {
                "postgres".to_owned()
            } else {
                String::new()
            }
        } else {
            login_db
        };
        let encoded = percent_encode_user(&user);
        let exe = client(engine);
        Some(match engine {
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb => {
                let mut command = format!("{exe} --protocol=TCP -h 127.0.0.1 -P {port} -u {user}");
                if login.is_some() && has_saved_secrets {
                    command += " -p";
                }
                if !database.is_empty() {
                    command.push(' ');
                    command += &database;
                }
                vec![
                    ("mysql Command".into(), command),
                    (
                        "JDBC URL".into(),
                        format!("jdbc:mysql://127.0.0.1:{port}/{database}?user={encoded}"),
                    ),
                    (
                        "Connection URL".into(),
                        format!("mysql://{encoded}@127.0.0.1:{port}/{database}"),
                    ),
                ]
            }
            DatabaseEngine::Postgresql => vec![
                (
                    "psql Command".into(),
                    format!("{exe} -h 127.0.0.1 -p {port} -U {user} -d {database}"),
                ),
                (
                    "JDBC URL".into(),
                    format!("jdbc:postgresql://127.0.0.1:{port}/{database}?user={encoded}"),
                ),
                (
                    "Connection URL".into(),
                    format!("postgresql://{encoded}@127.0.0.1:{port}/{database}"),
                ),
            ],
            // the tunnel ends at the native protocol port (9000) – JDBC speaks HTTP, so only the client and its URL
            DatabaseEngine::Clickhouse => {
                let mut command = format!("{exe} --host 127.0.0.1 --port {port} --user {user}");
                if !database.is_empty() {
                    let _ = write!(command, " --database {database}");
                }
                vec![
                    ("clickhouse-client Command".into(), command),
                    (
                        "Connection URL".into(),
                        format!("clickhouse://{encoded}@127.0.0.1:{port}/{database}"),
                    ),
                ]
            }
            // no forward, no port – never reached (`forward_port` is None)
            DatabaseEngine::Sqlite => Vec::new(),
            // ADR 0054: the login's database is the authentication database (MongoDB URI semantics)
            DatabaseEngine::Mongodb => {
                let mut command = format!("{exe} --host 127.0.0.1 --port {port}");
                if login.is_some() {
                    let _ = write!(command, " --username {user}");
                    if !database.is_empty() {
                        let _ = write!(command, " --authenticationDatabase {database}");
                    }
                }
                vec![
                    ("mongosh Command".into(), command),
                    (
                        "Connection URL".into(),
                        if login.is_some() {
                            format!("mongodb://{encoded}@127.0.0.1:{port}/{database}?directConnection=true")
                        } else {
                            format!("mongodb://127.0.0.1:{port}/?directConnection=true")
                        },
                    ),
                ]
            }
            DatabaseEngine::Redis => {
                let mut command = format!("{exe} -h 127.0.0.1 -p {port}");
                if login.is_some() && !user.is_empty() && user != "default" {
                    let _ = write!(command, " --user {user}");
                }
                if login.is_some() && has_saved_secrets {
                    command += " --askpass";
                }
                if !database.is_empty() {
                    let _ = write!(command, " -n {database}");
                }
                vec![
                    ("redis-cli Command".into(), command),
                    ("Connection URL".into(), format!("redis://127.0.0.1:{port}/{database}")),
                ]
            }
            // ADR 0085: `--insecure` like the app – the certificate never names 127.0.0.1; curl asks for the password
            DatabaseEngine::Elasticsearch => {
                let tls = server
                    .database_sources()
                    .iter()
                    .any(|d| d.forward == index && d.tls != molecp_core::models::DatabaseTls::Prefer);
                let url = format!("{}://127.0.0.1:{port}", if tls { "https" } else { "http" });
                let mut command = exe.clone();
                if tls {
                    command += " --insecure";
                }
                if login.is_some() && !user.starts_with('(') {
                    let _ = write!(command, " --user {user}");
                }
                vec![("curl Command".into(), format!("{command} {url}")), ("URL".into(), url)]
            }
        })
    }
}

/// `addingPercentEncoding(withAllowedCharacters: .urlUserAllowed)`.
fn percent_encode_user(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        let allowed = b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=".contains(&b);
        if allowed {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// ssh `Host` pattern match (`*`, `?`) – like `fnmatch(pattern, alias, 0)` for the patterns ssh allows.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    fn inner(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|i| inner(rest, &t[i..])),
            Some(('?', rest)) => !t.is_empty() && inner(rest, &t[1..]),
            Some((c, rest)) => t.first() == Some(c) && inner(rest, &t[1..]),
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    inner(&p, &t)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        let text = "- name: J\n  group: Jump hosts\n  host: j\n  jump-host: yes\n  modules:\n    - type: terminal\n\
                    \x20   - type: files\n\
                    - name: s1\n  group: a\n  host: h1\n  via: J\n  modules:\n    - type: terminal\n\
                    \x20   - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33001\n\
                    \x20     target: /x/mysqld.sock\n    - type: files\n      path: /d\n\
                    \x20   - type: mount\n      path: /d\n      mount: d\n";
        Catalog {
            servers: molecp_core::connections::servers_of(text).unwrap(),
            ..Catalog::default()
        }
    }

    #[test]
    fn ports_and_overrides() {
        let c = catalog();
        let mut s = Settings::default();
        let server = c.server("s1").unwrap();
        assert_eq!(View::new(&c, &s).forward_ports(server), vec![Some(33001)]);
        s.port_overrides.insert("s1".into(), 0);
        assert!(!View::new(&c, &s).has_tunnel(server));
    }

    /// ADR 0053: a database module switched off on this device opens no tunnel; its port setting stays.
    #[test]
    fn switched_off_module_has_no_tunnel() {
        let c = catalog();
        let mut s = Settings::default();
        let server = c.server("s1").unwrap();
        s.set_connect("s1", true);
        s.set_module("s1", "mysql", false, &[":terminal".into(), "mysql".into()]);
        let v = View::new(&c, &s);
        assert_eq!(v.forward_ports(server), vec![None]);
        assert!(!v.has_tunnel(server) && v.module_off(server, "mysql") && !v.module_off(server, ":terminal"));
        assert_eq!(s.forward_port("s1", Some(33001)), Some(33001), "your port is kept");
    }

    #[test]
    fn security_key_via_jump_host() {
        let c = catalog();
        let s = Settings::with_default_login("", "~/.ssh/id_ed25519_sk");
        let v = View::new(&c, &s);
        assert!(v.uses_security_key("s1", &|k| k.ends_with("_sk")));
        assert!(v.uses_security_key("s1-sftp", &|k| k.ends_with("_sk")));
        assert!(!v.uses_security_key("s1", &|_| false));
    }

    /// ADR 0048: a files module with a personal identity logs in over its own alias (security key from that
    /// identity), its path override wins; without an identity it shares the server's login and master.
    #[test]
    fn file_module_personal_login() {
        let text = "- name: s1\n  group: a\n  host: h1\n  modules:\n    - type: files\n      path: /d\n\
                    \x20   - type: files\n      name: logs\n      path: /var/log\n\
                    \x20   - type: mount\n      path: /d\n      mount: d\n";
        let c = Catalog {
            servers: molecp_core::connections::servers_of(text).unwrap(),
            ..Catalog::default()
        };
        let mut s = Settings::with_default_login("me", "");
        s.ssh_identities.push(SshIdentity {
            id: "ops".into(),
            name: "Ops".into(),
            user: "ops".into(),
            auth: IdentityAuth::Key,
            key: "~/.ssh/ops_sk".into(),
            add_to_agent: false,
        });
        let server = c.server("s1").unwrap();
        let shared = View::new(&c, &s).file_endpoint(server, "logs").unwrap();
        assert_eq!((shared.alias.as_str(), shared.start.as_str()), ("s1", "/var/log"));
        s.file_module_settings.insert(
            "s1/logs".into(),
            FileModuleSettings {
                identity: "ops".into(),
                path: Some("/srv/app/log".into()),
                ai: None,
            },
        );
        let v = View::new(&c, &s);
        let own = v.file_endpoint(server, "logs").unwrap();
        assert_eq!(
            (own.alias.as_str(), own.user.as_str(), own.start.as_str()),
            ("s1-files-logs", "ops", "/srv/app/log")
        );
        assert_eq!(v.file_endpoint(server, "files").unwrap().alias, "s1");
        assert!(v.uses_security_key("s1-files-logs", &|k| k.ends_with("_sk")));
        assert!(!v.uses_security_key("s1", &|k| k.ends_with("_sk")));
        let conf = v.connection_config("~/x", "t");
        assert!(
            conf.contains("Host s1-files-logs\n    HostName h1\n    User ops\n    IdentityFile ~/.ssh/ops_sk\n"),
            "{conf}"
        );
        assert!(
            !v.export_config("~/x", "t").contains("s1-files-logs"),
            "app-internal only"
        );
        // the mount module: own identity → own master, its user unless the SFTP user override is set
        assert_eq!(v.mount_master(server), "s1");
        s.file_module_settings.insert(
            "s1/mount".into(),
            FileModuleSettings {
                identity: "ops".into(),
                path: Some("/other".into()),
                ai: None,
            },
        );
        let v = View::new(&c, &s);
        assert_eq!(v.mount_master(server), "s1-sftp");
        assert_eq!(v.sftp_login_of(server).user, "ops");
        assert_eq!(v.mount_remote_path(server).as_deref(), Some("/other"));
        assert!(v.uses_security_key("s1-sftp", &|k| k.ends_with("_sk")));
    }

    #[test]
    fn mount_master_same_login() {
        let c = catalog();
        let mut s = Settings::with_default_login("me", "");
        assert_eq!(View::new(&c, &s).mount_master(c.server("s1").unwrap()), "s1");
        s.sftp_user_overrides.insert("s1".into(), "other".into());
        assert_eq!(View::new(&c, &s).mount_master(c.server("s1").unwrap()), "s1-sftp");
    }

    #[test]
    fn globbing() {
        assert!(glob_match("*.example.*", "a.example.org"));
        assert!(glob_match("s?", "s1"));
        assert!(!glob_match("s?", "s12"));
    }
}
