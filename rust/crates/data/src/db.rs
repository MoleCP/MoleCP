//! Database clients (connection of a server, MySQL/PostgreSQL client processes). The argument lists and the read-only
//! wrapper come from `molecp_sql::client`; this module starts the client, passes the password via environment only
//! (`MYSQL_PWD`, `PGPASSWORD` – never argv, visible in `ps`), reads stdout/stderr concurrently, caps the output and
//! kills the client after the timeout.

use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use molecp_catalog::catalog::RunOutput;
use molecp_core::models::{DatabaseEngine, DatabaseSource, ServerEntry, source_server_id};
use molecp_engine::servers::View;
use molecp_engine::settings::{DatabaseLogin, Settings};
use molecp_sql::client;
use molecp_sql::data_rules::AiStatement;
use molecp_sql::doc_rules::DocGuard;
use molecp_sql::elastic_rules::ElasticGuard;
use molecp_sql::key_rules::KeyGuard;
use molecp_sql::tabular::TabularResult;
use molecp_sql::text::trim_ws_nl;
use molecp_ssh::secrets::{Secret, StoredSecret};

use crate::access::{SecretAccess, TunnelInfo, TunnelStatus};
use crate::logins;

/// `mysql` candidates: Homebrew (Apple silicon, Intel, Linuxbrew), the distribution's client, the MySQL installer.
/// One list for every OS – paths of other systems simply do not exist there.
pub const MYSQL_CANDIDATES: &[&str] = &[
    "/opt/homebrew/bin/mysql",
    "/opt/homebrew/opt/mysql-client/bin/mysql",
    "/opt/homebrew/opt/mysql-client@8.4/bin/mysql",
    "/opt/homebrew/opt/mysql-client@8.0/bin/mysql",
    "/opt/homebrew/opt/mysql/bin/mysql",
    "/opt/homebrew/opt/mysql@8.4/bin/mysql",
    "/opt/homebrew/opt/mysql@8.0/bin/mysql",
    "/usr/local/bin/mysql",
    "/usr/local/opt/mysql-client/bin/mysql",
    "/usr/local/mysql/bin/mysql",
    "/home/linuxbrew/.linuxbrew/bin/mysql",
    "/home/linuxbrew/.linuxbrew/opt/mysql-client/bin/mysql",
    // `brew install mariadb` (MariaDB modules, ADR 0051)
    "/opt/homebrew/bin/mariadb",
    "/usr/local/bin/mariadb",
    // MariaDB's own name first: invoked as `mysql`, MariaDB 11+ prints "Deprecated program name …" to stderr, which
    // would precede every real error message (Arch / CachyOS only ship MariaDB's client; it reads MySQL 8 fine)
    "/usr/bin/mariadb",
    "/usr/bin/mysql",
];

/// `psql` candidates (libpq keg first – `brew install libpq` does not link it into bin).
pub const PSQL_CANDIDATES: &[&str] = &[
    "/opt/homebrew/opt/libpq/bin/psql",
    "/opt/homebrew/bin/psql",
    "/opt/homebrew/opt/postgresql@18/bin/psql",
    "/opt/homebrew/opt/postgresql@17/bin/psql",
    "/opt/homebrew/opt/postgresql@16/bin/psql",
    "/usr/local/opt/libpq/bin/psql",
    "/usr/local/bin/psql",
    "/Applications/Postgres.app/Contents/Versions/latest/bin/psql",
    "/home/linuxbrew/.linuxbrew/opt/libpq/bin/psql",
    "/home/linuxbrew/.linuxbrew/bin/psql",
    "/usr/bin/psql",
];

/// `ClickHouse`'s client: the `clickhouse-client` link of the packages, or the single `clickhouse` binary (Homebrew cask,
/// the curl installer) that takes `client` as its first argument (ADR 0052).
pub const CLICKHOUSE_CANDIDATES: &[&str] = &[
    "/opt/homebrew/bin/clickhouse-client",
    "/opt/homebrew/bin/clickhouse",
    "/usr/local/bin/clickhouse-client",
    "/usr/local/bin/clickhouse",
    "/home/linuxbrew/.linuxbrew/bin/clickhouse",
    "/usr/bin/clickhouse-client",
    "/usr/bin/clickhouse",
];

/// `sqlite3` on this computer (macOS ships one; Homebrew's is newer).
pub const SQLITE_CANDIDATES: &[&str] = &[
    "/opt/homebrew/opt/sqlite/bin/sqlite3",
    "/usr/local/opt/sqlite/bin/sqlite3",
    "/home/linuxbrew/.linuxbrew/bin/sqlite3",
    "/usr/bin/sqlite3",
];

/// `mongosh` (ADR 0054): Homebrew, the `MongoDB` packages / AUR `mongosh-bin` (`/usr/bin`), npm's global folder. The
/// archive's binary in `~/.local/bin` is found too (`detect_client`).
pub const MONGOSH_CANDIDATES: &[&str] = &[
    "/opt/homebrew/bin/mongosh",
    "/usr/local/bin/mongosh",
    "/home/linuxbrew/.linuxbrew/bin/mongosh",
    "/usr/bin/mongosh",
];

/// `redis-cli` (ADR 0054): Homebrew (`redis`), the distribution's `redis-tools`.
pub const REDIS_CLI_CANDIDATES: &[&str] = &[
    "/opt/homebrew/bin/redis-cli",
    "/usr/local/bin/redis-cli",
    "/home/linuxbrew/.linuxbrew/bin/redis-cli",
    "/usr/bin/redis-cli",
];

/// Install command shown when no client was found (Requirements tab).
pub fn install_hint(engine: DatabaseEngine) -> &'static str {
    let mac = std::env::consts::OS == "macos";
    match (engine, mac) {
        (DatabaseEngine::Mysql, true) => "brew install mysql-client",
        // MariaDB's own client (MySQL's lacks MariaDB's ed25519 / PAM logins); Homebrew has it only with the server
        (DatabaseEngine::Mariadb, true) => "brew install mariadb",
        (DatabaseEngine::Postgresql, true) => "brew install libpq",
        (DatabaseEngine::Mysql, false) => "sudo apt install default-mysql-client (or your distribution's mysql client)",
        (DatabaseEngine::Mariadb, false) => "sudo apt install mariadb-client (or your distribution's mariadb client)",
        (DatabaseEngine::Postgresql, false) => "sudo apt install postgresql-client (or your distribution's psql)",
        (DatabaseEngine::Clickhouse, true) => "brew install --cask clickhouse",
        (DatabaseEngine::Clickhouse, false) => {
            "curl https://clickhouse.com/ | sh (or your distribution's clickhouse-client)"
        }
        (DatabaseEngine::Sqlite, true) => "brew install sqlite",
        (DatabaseEngine::Sqlite, false) => "sudo apt install sqlite3 (or your distribution's sqlite3)",
        (DatabaseEngine::Mongodb, true) => "brew install mongosh",
        (DatabaseEngine::Mongodb, false) => "MongoDB's mongosh package (MoleCP → Requirements shows the command)",
        (DatabaseEngine::Redis, true) => "brew install redis",
        (DatabaseEngine::Redis, false) => "sudo apt install redis-tools (or your distribution's redis-cli)",
        (DatabaseEngine::Elasticsearch, true) => "brew install curl",
        (DatabaseEngine::Elasticsearch, false) => "sudo apt install curl (or your distribution's curl)",
    }
}

pub use molecp_platform::fs::is_executable;

/// First installed client of the engine.
pub fn detect_client(engine: DatabaseEngine) -> Option<PathBuf> {
    if engine == DatabaseEngine::Elasticsearch {
        return molecp_platform::tools::first_executable(&molecp_platform::tools::curl_candidates());
    }
    let candidates = match engine {
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => MYSQL_CANDIDATES,
        DatabaseEngine::Postgresql => PSQL_CANDIDATES,
        DatabaseEngine::Clickhouse => CLICKHOUSE_CANDIDATES,
        DatabaseEngine::Sqlite => SQLITE_CANDIDATES,
        DatabaseEngine::Mongodb => MONGOSH_CANDIDATES,
        DatabaseEngine::Redis => REDIS_CLI_CANDIDATES,
        DatabaseEngine::Elasticsearch => &[], // curl, above
    };
    candidates
        .iter()
        .map(PathBuf::from)
        .find(|p| is_executable(p))
        .or_else(|| {
            // Single-binary downloads land in the user's own `~/.local/bin` (Linux): ClickHouse's `curl … | sh`
            // installer writes `./clickhouse` into the current folder – "missing" although installed (user 2026-12-02)
            let names: &[&str] = match engine {
                DatabaseEngine::Clickhouse => &["clickhouse-client", "clickhouse"],
                DatabaseEngine::Mongodb => &["mongosh"],
                _ => &[],
            };
            let bin = molecp_platform::paths::home().join(".local").join("bin");
            names.iter().map(|n| bin.join(n)).find(|p| is_executable(p))
        })
        .or_else(|| {
            // Windows (ADR 0064): the installers' version folders, winget's links, `PATH`; ClickHouse has no
            // native Windows client
            let (vendors, names): (&[&str], &[&str]) = match engine {
                DatabaseEngine::Mysql => (&["MySQL", "MariaDB"], &["mysql", "mariadb"]),
                DatabaseEngine::Mariadb => (&["MariaDB", "MySQL"], &["mariadb", "mysql"]),
                DatabaseEngine::Postgresql => (&["PostgreSQL"], &["psql"]),
                DatabaseEngine::Sqlite => (&["SQLite"], &["sqlite3"]),
                DatabaseEngine::Mongodb => (&["mongosh", "MongoDB"], &["mongosh"]),
                DatabaseEngine::Redis => (&["Redis"], &["redis-cli"]),
                DatabaseEngine::Clickhouse | DatabaseEngine::Elasticsearch => (&[], &[]),
            };
            molecp_platform::tools::first_executable(&molecp_platform::tools::windows_client_candidates(vendors, names))
        })
}

/// The path from the Settings if it is executable, otherwise the detected client.
pub fn client_path(engine: DatabaseEngine, configured: &str) -> Option<PathBuf> {
    let configured = configured.trim();
    if !configured.is_empty() && is_executable(Path::new(configured)) {
        return Some(PathBuf::from(configured));
    }
    detect_client(engine)
}

// MARK: Running a client

/// Hard cap of a client's stdout (the catalog of all servers is ≈ 7 MB, an export of 1,000,000 rows may be large).
/// More output kills the client – the app must not run out of memory on a runaway query.
pub const MAX_CLIENT_STDOUT: usize = 512 * 1024 * 1024;
/// Cap of stderr (error messages).
pub const MAX_CLIENT_STDERR: usize = 1024 * 1024;

pub const MYSQL_TIMEOUT: Duration = Duration::from_secs(120);
pub const PSQL_TIMEOUT: Duration = Duration::from_secs(130);
/// The server stops a query after `max_execution_time` (110 s) – the client gets a little longer.
pub const CLICKHOUSE_TIMEOUT: Duration = Duration::from_secs(130);
/// `mongosh` (ADR 0054): `maxTimeMS` 110 s on the server, plus the shell's start.
pub const MONGOSH_TIMEOUT: Duration = Duration::from_secs(130);
/// `redis-cli` (ADR 0054): commands of the allowlist are quick – a stuck server is not waited for long.
/// `Elasticsearch` (ADR 0084): a search ends on the server when curl hangs up.
pub const ELASTIC_TIMEOUT: Duration = Duration::from_secs(120);
pub const REDIS_TIMEOUT: Duration = Duration::from_secs(60);

/// Everything needed to start one client run. `Debug` never shows the password.
#[derive(Clone)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Inherited environment variables starting with this prefix are removed (`MYSQL`, `PG`): a user's `MYSQL_PWD`,
    /// `PGHOST`, `PGSERVICE` must not redirect or authenticate the app's runs.
    pub env_remove_prefix: &'static str,
    pub env: Vec<(String, String)>,
    /// The password variable (`MYSQL_PWD` / `PGPASSWORD`) – the only place a password goes.
    pub secret_env: Option<(&'static str, Secret)>,
    pub stdin: Option<String>,
    /// A file to read as stdin instead (a `SQLite` copy in a memory file, ADR 0052) – wins over `stdin`.
    pub stdin_file: Option<PathBuf>,
    pub timeout: Duration,
}

impl fmt::Debug for CommandSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandSpec")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env", &self.env)
            .field("secret_env", &self.secret_env.as_ref().map(|(name, _)| (*name, "***")))
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

/// How a client run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientStatus {
    /// Exit code (-1 = ended by a signal).
    Exited(i32),
    TimedOut,
    /// More than [`MAX_CLIENT_STDOUT`] bytes – the client was killed.
    TooMuchOutput,
    /// The program could not be started (message names the program and the cause).
    SpawnFailed(String),
    /// The user stopped the AI assistant's call on the Activity page ([`crate::cancel`]) – the client was killed.
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientOutput {
    pub status: ClientStatus,
    pub stdout: String,
    pub stderr: String,
}

fn read_capped(mut source: impl std::io::Read, cap: usize, overflow: &AtomicBool) -> Vec<u8> {
    let mut data = Vec::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match source.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if data.len() + n > cap {
                    overflow.store(true, Ordering::SeqCst);
                    // keep draining (the client is killed) so it never blocks on a full pipe
                    continue;
                }
                data.extend_from_slice(&buffer[..n]);
            }
        }
    }
    data
}

/// Runs the client: stdout and stderr are read on their own threads (a big result must not block the client on a
/// full pipe), stdin is written on a thread too. Blocking – call off the UI thread.
pub fn run_client(spec: &CommandSpec) -> ClientOutput {
    let name = spec.program.file_name().map_or_else(
        || spec.program.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut command = molecp_platform::command::command(&spec.program);
    command.args(&spec.args);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with(spec.env_remove_prefix) {
            command.env_remove(&key);
        }
    }
    for (key, value) in &spec.env {
        command.env(key, value);
    }
    if let Some((key, value)) = &spec.secret_env {
        command.env(key, value.expose());
    }
    let stdin = match &spec.stdin_file {
        Some(path) => match std::fs::File::open(path) {
            Ok(file) => Stdio::from(file),
            Err(e) => {
                return ClientOutput {
                    status: ClientStatus::SpawnFailed(format!("Could not open the database copy: {e}")),
                    stdout: String::new(),
                    stderr: String::new(),
                };
            }
        },
        None if spec.stdin.is_some() => Stdio::piped(),
        None => Stdio::null(),
    };
    command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            return ClientOutput {
                status: ClientStatus::SpawnFailed(format!("Could not start {name}: {e}")),
                stdout: String::new(),
                stderr: String::new(),
            };
        }
    };
    let overflow = Arc::new(AtomicBool::new(false));
    let stdin_thread = match (child.stdin.take(), spec.stdin.clone()) {
        (Some(mut pipe), Some(input)) => Some(std::thread::spawn(move || {
            // BrokenPipe: the client already exited (it reports its own error)
            let _ = pipe.write_all(input.as_bytes());
        })),
        _ => None,
    };
    let out_thread = child.stdout.take().map(|pipe| {
        let overflow = Arc::clone(&overflow);
        std::thread::spawn(move || read_capped(pipe, MAX_CLIENT_STDOUT, &overflow))
    });
    let err_thread = child.stderr.take().map(|pipe| {
        let ignored = Arc::new(AtomicBool::new(false));
        std::thread::spawn(move || read_capped(pipe, MAX_CLIENT_STDERR, &ignored))
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(exit)) => break ClientStatus::Exited(exit.code().unwrap_or(-1)),
            Ok(None) => {}
            Err(e) => break ClientStatus::SpawnFailed(format!("{name}: {e}")),
        }
        if overflow.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            break ClientStatus::TooMuchOutput;
        }
        if started.elapsed() >= spec.timeout {
            let _ = child.kill();
            let _ = child.wait();
            break ClientStatus::TimedOut;
        }
        if crate::cancel::requested() {
            let _ = child.kill();
            let _ = child.wait();
            break ClientStatus::Cancelled;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let join = |handle: Option<std::thread::JoinHandle<Vec<u8>>>| {
        handle
            .and_then(|h| h.join().ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
    };
    let stdout = join(out_thread);
    let stderr = join(err_thread);
    if let Some(handle) = stdin_thread {
        let _ = handle.join();
    }
    ClientOutput { status, stdout, stderr }
}

// MARK: Connection

/// How requests reach the database (ADR 0052 / 0054 addenda 2026-12-14 – `clickhouse-client` and `redis-cli` have no
/// official Windows build, ADR 0064).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wire {
    /// The engine's client program (`client`).
    Client,
    /// `ClickHouse`'s HTTP interface (`protocol: http`) and `Elasticsearch` (ADR 0084): `client` is curl.
    Http,
    /// The own RESP client (`redis_client`) – `Redis` without TLS; `client` is not used.
    Resp,
}

impl Wire {
    /// The way a source is reached: `protocol: http` for `ClickHouse`, the own client for `Redis` unless TLS is on
    /// (the app has no TLS stack – `redis-cli --tls` stays for those).
    pub fn of(source: &DatabaseSource) -> Self {
        match source.engine {
            DatabaseEngine::Clickhouse if source.protocol == molecp_core::models::DatabaseProtocol::Http => Self::Http,
            DatabaseEngine::Elasticsearch => Self::Http,
            DatabaseEngine::Redis if source.tls == molecp_core::models::DatabaseTls::Prefer => Self::Resp,
            _ => Self::Client,
        }
    }
}

/// Everything needed to run a statement on a server's database through its tunnel (local port).
#[derive(Clone)]
pub struct DatabaseConnection {
    pub engine: DatabaseEngine,
    /// How the requests travel; `client` is the program of [`Wire::Client`] / [`Wire::Http`].
    pub wire: Wire,
    pub client: PathBuf,
    pub port: u16,
    pub user: String,
    pub password: Option<Secret>,
    /// Default database (PostgreSQL: always set)
    pub database: Option<String>,
    /// TLS of the module (ADR 0047).
    pub tls: client::ClientTls,
    /// `SQLite` (ADR 0052): the file and how it is read – no client process of this struct, no tunnel.
    pub sqlite: Option<crate::sqlite::SqliteAccess>,
    /// `MongoDB` (ADR 0054 addendum): the module's tunnel – `mongosh` stays open while it is connected
    /// (`mongo_session`). `None` = one shell per request (CLI, tests).
    pub keep_open: Option<String>,
}

impl fmt::Debug for DatabaseConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabaseConnection")
            .field("engine", &self.engine)
            .field("wire", &self.wire)
            .field("client", &self.client)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("password", &self.password.as_ref().map(|_| "***"))
            .field("database", &self.database)
            .field("tls", &self.tls)
            .field("sqlite", &self.sqlite)
            .field("keep_open", &self.keep_open)
            .finish()
    }
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.is_empty())
}

/// A path that does not exist: libpq skips a missing password/service file silently (`/dev/null` gives "password file
/// is not a plain file" in front of every message).
fn no_pgpass_path() -> String {
    std::env::temp_dir()
        .join(format!("molecp-no-pgpass-{}", molecp_platform::ids::user_key()))
        .to_string_lossy()
        .into_owned()
}

impl DatabaseConnection {
    fn secret_env(&self, name: &'static str) -> Option<(&'static str, Secret)> {
        self.password
            .as_ref()
            .filter(|p| !p.expose().is_empty())
            .map(|p| (name, p.clone()))
    }

    /// `mysql` run: statement via stdin inside the read-only wrapper (`client::mysql_script`).
    pub fn mysql_command(&self, statement: &str, database: Option<&str>, max_rows: i64) -> CommandSpec {
        CommandSpec {
            program: self.client.clone(),
            args: {
                let mut args = client::mysql_arguments(self.port, &self.user, database);
                args.extend(client::mysql_tls_arguments(self.tls.mode, mysql_flavor(&self.client)));
                args
            },
            env_remove_prefix: "MYSQL",
            env: Vec::new(),
            secret_env: self.secret_env("MYSQL_PWD"),
            stdin: Some(client::mysql_script(statement, max_rows)),
            stdin_file: None,
            timeout: MYSQL_TIMEOUT,
        }
    }

    /// `psql` run: `BEGIN TRANSACTION READ ONLY`, cursor for SELECT/WITH, read-only session default and statement
    /// timeout via `PGOPTIONS`, no `~/.pgpass` / service file.
    pub fn psql_command(&self, statement: &str, database: &str, max_rows: i64, structured: bool) -> CommandSpec {
        let none = no_pgpass_path();
        CommandSpec {
            program: self.client.clone(),
            args: client::psql_arguments(
                self.port, &self.user, database, statement, max_rows, structured, &self.tls,
            ),
            env_remove_prefix: "PG",
            env: vec![
                ("PGPASSFILE".into(), none.clone()),
                ("PGSERVICEFILE".into(), none),
                ("PGCONNECT_TIMEOUT".into(), "10".into()),
                ("PGAPPNAME".into(), "MoleCP".into()),
                ("PGOPTIONS".into(), client::PG_OPTIONS.into()),
            ],
            secret_env: self.secret_env("PGPASSWORD"),
            stdin: None,
            stdin_file: None,
            timeout: PSQL_TIMEOUT,
        }
    }

    /// `clickhouse-client` run (ADR 0052): the statement on stdin; `readonly=2` – the server refuses every write while
    /// settings stay changeable (`readonly=1` would also refuse the row limit set here); the row limit breaks the
    /// result instead of failing; NULL printed as `NULL` so the MySQL batch parsers read the output; the password only
    /// in `CLICKHOUSE_PASSWORD`, every other `CLICKHOUSE*` variable of the user removed.
    pub fn clickhouse_command(&self, statement: &str, database: Option<&str>, max_rows: i64) -> CommandSpec {
        let single_binary = self.client.file_name().is_some_and(|n| n == "clickhouse");
        let mut args: Vec<String> = Vec::new();
        if single_binary {
            args.push("client".into());
        }
        args.extend(client::clickhouse_arguments(
            self.port, &self.user, database, max_rows, &self.tls,
        ));
        CommandSpec {
            program: self.client.clone(),
            args,
            env_remove_prefix: "CLICKHOUSE",
            env: Vec::new(),
            secret_env: self.secret_env("CLICKHOUSE_PASSWORD"),
            stdin: Some(format!("{statement}\n")),
            stdin_file: None,
            timeout: CLICKHOUSE_TIMEOUT,
        }
    }

    /// `ClickHouse` over its HTTP interface (`protocol: http`, ADR 0052 addendum 2026-12-14): one curl run, the whole
    /// request – URL with the same settings as the native client (`readonly=2`, row limit, timeout), login headers and
    /// the statement as body – as curl config on stdin, never argv. `wait_end_of_query=1`: an error in the middle of a
    /// result comes back as an HTTP error (`--fail-with-body`), not as text appended to the rows.
    pub fn clickhouse_http_command(&self, statement: &str, database: Option<&str>, max_rows: i64) -> CommandSpec {
        use crate::remote::config_value;
        let url = client::clickhouse_http_url(self.port, database, max_rows, &self.tls);
        let mut lines = vec![
            format!("url = {}", config_value(&url)),
            "request = \"POST\"".to_owned(),
            "proto = \"=http,https\"".to_owned(),
            // no proxy from the environment sees the login or the tunnel's 127.0.0.1
            "noproxy = \"*\"".to_owned(),
            "connect-timeout = 10".to_owned(),
            format!("max-time = {}", CLICKHOUSE_TIMEOUT.as_secs()),
            format!(
                "header = {}",
                config_value(&format!("X-ClickHouse-User: {}", self.user))
            ),
        ];
        if let Some(password) = self.password.as_ref().filter(|p| !p.expose().is_empty()) {
            lines.push(format!(
                "header = {}",
                config_value(&format!("X-ClickHouse-Key: {}", password.expose()))
            ));
        }
        if self.tls.mode != molecp_core::models::DatabaseTls::Prefer {
            // the tunnel's 127.0.0.1 never matches the certificate (like the native client's --accept-invalid-certificate)
            lines.push("insecure".to_owned());
        }
        lines.push(format!("data-binary = {}", config_value(statement)));
        CommandSpec {
            program: self.client.clone(),
            // `-q` first: no `~/.curlrc`
            args: vec![
                "-q".into(),
                "-sS".into(),
                "--fail-with-body".into(),
                "-K".into(),
                "-".into(),
            ],
            env_remove_prefix: "CLICKHOUSE",
            env: Vec::new(),
            secret_env: None,
            stdin: Some(lines.join("\n") + "\n"),
            stdin_file: None,
            timeout: CLICKHOUSE_TIMEOUT,
        }
    }

    /// `mongosh` run (ADR 0054): the fixed script (`mongo::SCRIPT`) – never text from the user. stdin carries the login
    /// line (the password only there, never argv or the environment) and the checked request (`wire`); port and TLS
    /// come from the environment. Its own home folder: no telemetry, no log files, no `~/.mongoshrc.js`.
    pub fn mongo_command(&self, wire: &str) -> CommandSpec {
        let home = crate::mongo_session::shell_home();
        let mut env: Vec<(String, String)> = vec![
            ("MOLECP_MONGO_PORT".into(), self.port.to_string()),
            ("HOME".into(), home.to_string_lossy().into_owned()),
            ("DO_NOT_TRACK".into(), "1".into()),
        ];
        if self.tls.mode != molecp_core::models::DatabaseTls::Prefer {
            env.push(("MOLECP_MONGO_TLS".into(), "1".into()));
        }
        let mut stdin = molecp_sql::mongo::login_line(self.mongo_login());
        stdin.push_str(wire);
        stdin.push('\n');
        CommandSpec {
            program: self.client.clone(),
            args: vec![
                "--nodb".into(),
                "--quiet".into(),
                "--norc".into(),
                "--eval".into(),
                molecp_sql::mongo::SCRIPT.into(),
            ],
            env_remove_prefix: "MOLECP_MONGO",
            env,
            secret_env: None,
            stdin: Some(stdin),
            stdin_file: None,
            timeout: MONGOSH_TIMEOUT,
        }
    }

    /// User, password and authentication database (empty = admin) – only with a saved password; without one the
    /// shell connects without a login.
    fn mongo_login(&self) -> Option<(&str, &str, &str)> {
        let password = self.password.as_ref()?;
        (!self.user.is_empty()).then(|| {
            (
                self.user.as_str(),
                password.expose(),
                self.database.as_deref().unwrap_or(""),
            )
        })
    }

    /// `redis-cli` run (ADR 0054): checked commands on stdin, one per line (`redis::Command::line` – the words that
    /// were checked); the password only in `REDISCLI_AUTH`. `raw_keys`: `--quoted-json` (keys come back byte-exact,
    /// for the key browser) instead of `--json` (readable text).
    pub fn redis_command(&self, database: Option<&str>, lines: &str, raw_keys: bool) -> CommandSpec {
        let mut args: Vec<String> = vec!["-h".into(), "127.0.0.1".into(), "-p".into(), self.port.to_string()];
        if !self.user.is_empty() && self.password.is_some() && self.user != "default" {
            args.extend(["--user".into(), self.user.clone()]);
        }
        if let Some(n) = redis_database(database.or(self.database.as_deref())) {
            args.extend(["-n".into(), n.to_string()]);
        }
        if self.tls.mode != molecp_core::models::DatabaseTls::Prefer {
            args.extend(["--tls".into(), "--insecure".into()]);
        }
        args.push("--no-auth-warning".into());
        args.push(if raw_keys { "--quoted-json" } else { "--json" }.into());
        CommandSpec {
            program: self.client.clone(),
            args,
            env_remove_prefix: "REDISCLI",
            env: Vec::new(),
            secret_env: self.secret_env("REDISCLI_AUTH"),
            stdin: Some(lines.to_owned()),
            stdin_file: None,
            timeout: REDIS_TIMEOUT,
        }
    }

    /// Runs a `MongoDB` request: checked again (the one place every request passes right before the client) and
    /// sent – to the shell kept open for the module's tunnel (`keep_open`), else to a shell of its own. `Err` =
    /// refusal or the shell's error.
    pub fn mongo_documents(
        &self,
        statement: &str,
        database: Option<&str>,
        max_rows: i64,
    ) -> Result<Vec<molecp_sql::mongo::Fields>, String> {
        let request = molecp_sql::mongo::parse(statement).map_err(|r| format!("Refused: {r}"))?;
        let wire = request.wire(database, max_rows).map_err(|r| format!("Refused: {r}"))?;
        if let Some(tunnel) = &self.keep_open {
            let login = self.mongo_login();
            let key = crate::mongo_session::SessionKey {
                tunnel: tunnel.clone(),
                port: self.port,
                client: self.client.clone(),
                tls: self.tls.mode != molecp_core::models::DatabaseTls::Prefer,
                user: login.map(|(u, _, _)| u.to_owned()).unwrap_or_default(),
                auth_db: login.map(|(_, _, a)| a.to_owned()).unwrap_or_default(),
            };
            let password = login.and(self.password.as_ref());
            return crate::mongo_session::run(&key, password, &wire, MONGOSH_TIMEOUT, MAX_CLIENT_STDOUT);
        }
        crate::mongo_session::prepare_home(&crate::mongo_session::shell_home())
            .map_err(|e| format!("Could not prepare mongosh's folder: {e}"))?;
        let output = run_client(&self.mongo_command(&wire));
        let lines: Vec<String> = output.stdout.lines().map(str::to_owned).collect();
        match (&output.status, molecp_sql::mongo::split_reply(&lines)) {
            (ClientStatus::Exited(_), Some((docs, None))) => Ok(docs),
            (ClientStatus::Exited(_), Some((_, Some(error)))) => Err(error),
            (ClientStatus::Exited(code), None) => {
                let error = molecp_sql::mongo::error_text(&output.stderr);
                Err(if error.is_empty() {
                    format!("mongosh exited with code {code}")
                } else {
                    error
                })
            }
            (other, _) => Err(Self::status_error(other.clone(), MONGOSH_TIMEOUT)),
        }
    }

    /// Runs checked `Redis` commands as one pipeline: one reply per command. `Err` = the connection or login failed
    /// (`redis-cli` prints that on stderr and exits 0 without replies).
    pub fn redis_replies(
        &self,
        database: Option<&str>,
        commands: &[molecp_sql::redis::Command],
        raw_keys: bool,
    ) -> Result<Vec<molecp_sql::redis::Reply>, String> {
        use molecp_sql::redis::{self, Reply};
        if commands.is_empty() {
            return Ok(Vec::new());
        }
        for command in commands {
            redis::allowed(command).map_err(|r| format!("Refused: {r}"))?;
        }
        let single = commands.len() == 1;
        if !single && commands.iter().any(redis::Command::is_multiline) {
            return Err("Refused: INFO only on its own".into());
        }
        if self.wire == Wire::Resp {
            let password = self.password.as_ref().filter(|p| !p.expose().is_empty());
            let login = crate::redis_client::Login {
                user: (!self.user.is_empty() && password.is_some() && self.user != "default")
                    .then_some(self.user.as_str()),
                password,
                database: redis_database(database.or(self.database.as_deref())),
            };
            return crate::redis_client::run(self.port, login, commands, raw_keys, REDIS_TIMEOUT, MAX_CLIENT_STDOUT);
        }
        let lines: String = commands.iter().map(|c| c.line() + "\n").collect();
        let output = run_client(&self.redis_command(database, &lines, raw_keys));
        let ClientStatus::Exited(_) = output.status else {
            return Err(Self::status_error(output.status, REDIS_TIMEOUT));
        };
        let replies: Vec<Reply> = if single {
            if output.stdout.trim().is_empty() {
                Vec::new()
            } else {
                vec![Reply::parse_output(&output.stdout)]
            }
        } else {
            output.stdout.lines().map(Reply::parse_line).collect()
        };
        if replies.len() != commands.len() {
            let error = redis::error_text(&output.stderr, &output.stdout);
            return Err(if error.is_empty() {
                format!("redis-cli answered {} of {} commands", replies.len(), commands.len())
            } else {
                error
            });
        }
        // a refused login shows on stderr while the commands get "NOAUTH" – name the login failure
        if let Some(Reply::Error(e)) = replies.first()
            && redis::is_access_denied(e)
        {
            let login = redis::error_text(&output.stderr, "");
            return Err(if login.is_empty() { e.clone() } else { login });
        }
        Ok(replies)
    }

    /// `Elasticsearch` run (ADR 0084): one curl run, URL, login and body as config on stdin – never argv. The path is the one
    /// `elastic::Request::http` built. A redirect is not followed: the login would go along.
    fn elastic_command(&self, request: &molecp_sql::elastic::Http) -> CommandSpec {
        use crate::remote::config_value;
        let tls = self.tls.mode != molecp_core::models::DatabaseTls::Prefer;
        let scheme = if tls { "https" } else { "http" };
        let mut lines = vec![
            format!(
                "url = {}",
                config_value(&format!("{scheme}://127.0.0.1:{}{}", self.port, request.path))
            ),
            format!("request = \"{}\"", request.method),
            format!("proto = \"={scheme}\""),
            // the path as built: curl would resolve `/../`, and `[`, `{` are no ranges
            "path-as-is".to_owned(),
            "globoff".to_owned(),
            "noproxy = \"*\"".to_owned(),
            "connect-timeout = 10".to_owned(),
            format!("max-time = {}", ELASTIC_TIMEOUT.as_secs()),
        ];
        if let Some(password) = self.password.as_ref().filter(|p| !p.expose().is_empty()) {
            let login = if self.user == crate::logins::API_KEY_USER {
                format!("ApiKey {}", password.expose().trim())
            } else {
                let pair = format!("{}:{}", self.user, password.expose());
                format!("Basic {}", molecp_core::text::base64(pair.as_bytes()))
            };
            lines.push(format!("header = {}", config_value(&format!("Authorization: {login}"))));
        }
        if tls {
            // the tunnel's 127.0.0.1 never matches the certificate
            lines.push("insecure".to_owned());
        }
        if let Some(body) = &request.body {
            lines.push("header = \"Content-Type: application/json\"".to_owned());
            lines.push(format!("data-raw = {}", config_value(body)));
        }
        CommandSpec {
            program: self.client.clone(),
            // `-q` first: no `~/.curlrc`
            args: vec![
                "-q".into(),
                "-sS".into(),
                "--fail-with-body".into(),
                "-K".into(),
                "-".into(),
            ],
            env_remove_prefix: "CURL",
            env: Vec::new(),
            secret_env: None,
            stdin: Some(lines.join("\n") + "\n"),
            stdin_file: None,
            timeout: ELASTIC_TIMEOUT + Duration::from_secs(5),
        }
    }

    /// Runs a checked `Elasticsearch` request. `Err` = refusal, the server's error or curl's.
    pub fn elastic(
        &self,
        request: &molecp_sql::elastic::Request,
        max_rows: i64,
    ) -> Result<molecp_sql::mongo::Doc, String> {
        use molecp_sql::{elastic, mongo::Doc};
        let http = request.http(max_rows).map_err(|r| format!("Refused: {r}"))?;
        let output = run_client(&self.elastic_command(&http));
        match output.status {
            ClientStatus::Exited(0) => Doc::parse_plain(&output.stdout)
                .map_err(|_| "The server's answer is no JSON – is this the port of Elasticsearch?".to_owned()),
            // `--fail-with-body`: the error is the body; a missing document is an answer (`"found": false`)
            ClientStatus::Exited(22) if !output.stdout.trim().is_empty() => {
                if matches!(request.op, elastic::Operation::Get { .. })
                    && let Ok(answer) = Doc::parse_plain(&output.stdout)
                    && answer.get("found").is_some()
                {
                    return Ok(answer);
                }
                Err(elastic::error_text(&output.stdout))
            }
            ClientStatus::Exited(code) => {
                let tls = self.tls.mode != molecp_core::models::DatabaseTls::Prefer;
                let error = output.stderr.trim().trim_start_matches("curl: ").to_owned();
                Err(if error.is_empty() {
                    format!("curl exited with code {code}")
                } else {
                    format!("Elasticsearch: {error}{}", elastic::transport_hint(&error, tls))
                })
            }
            other => Err(Self::status_error(other, ELASTIC_TIMEOUT)),
        }
    }

    fn status_error(status: ClientStatus, timeout: Duration) -> String {
        match status {
            ClientStatus::TimedOut => format!("Query timed out after {} s and was aborted.", timeout.as_secs()),
            ClientStatus::TooMuchOutput => format!(
                "The result is larger than {} MB and was aborted – narrow the query.",
                MAX_CLIENT_STDOUT / 1024 / 1024
            ),
            ClientStatus::SpawnFailed(message) => message,
            ClientStatus::Cancelled => crate::cancel::CANCELLED.to_owned(),
            ClientStatus::Exited(code) => format!("exited with code {code}"),
        }
    }

    /// `MongoDB` / `Redis` / `Elasticsearch` (ADR 0054, 0084) as a grid: documents → columns, a reply → rows.
    fn nosql_table(&self, statement: &str, database: Option<&str>, max_rows: i64) -> Result<TabularResult, String> {
        if self.engine == DatabaseEngine::Mongodb {
            let docs = self.mongo_documents(statement, database, max_rows)?;
            return Ok(molecp_sql::mongo::table(&docs));
        }
        if self.engine == DatabaseEngine::Elasticsearch {
            let request = molecp_sql::elastic::parse(statement).map_err(|r| format!("Refused: {r}"))?;
            let mut table = molecp_sql::elastic::table(&request.op, &self.elastic(&request, max_rows)?)?;
            // buckets of aggregations, `_cat` and mappings have no limit of their own
            table.rows.truncate(usize::try_from(max_rows).unwrap_or(usize::MAX));
            return Ok(table);
        }
        let command = molecp_sql::redis::parse(statement).map_err(|r| format!("Refused: {r}"))?;
        let replies = self.redis_replies(database, std::slice::from_ref(&command), false)?;
        let reply = replies.first().ok_or("no reply")?;
        let mut table = molecp_sql::redis::reply_table(&command, reply)?;
        // the row cap like every engine (LRANGE 0 -1 of a big list)
        table.rows.truncate(usize::try_from(max_rows).unwrap_or(usize::MAX));
        Ok(table)
    }

    /// Runs the client; `Err` = error text (already the message the user/AI sees).
    fn execute(&self, spec: &CommandSpec) -> Result<String, String> {
        let output = run_client(spec);
        let program = self.engine.client_name();
        match output.status {
            ClientStatus::Exited(0)
                if molecp_platform::tools::TEXT_MODE_OUTPUT
                    && matches!(
                        self.engine,
                        DatabaseEngine::Mysql | DatabaseEngine::Mariadb | DatabaseEngine::Postgresql
                    ) =>
            {
                Ok(client::undo_text_mode(&output.stdout))
            }
            ClientStatus::Exited(0) => Ok(output.stdout),
            // curl `--fail-with-body`: the server's error text is the body (`Code: 60. DB::Exception: …`)
            ClientStatus::Exited(22) if self.wire == Wire::Http && !output.stdout.trim().is_empty() => {
                Err(trim_ws_nl(&output.stdout).to_owned())
            }
            ClientStatus::Exited(_) if self.wire == Wire::Http => {
                let error = output.stderr.trim().trim_start_matches("curl: ").to_owned();
                Err(if error.is_empty() {
                    "curl could not reach ClickHouse's HTTP port".to_owned()
                } else {
                    format!("ClickHouse HTTP: {error}")
                })
            }
            ClientStatus::Exited(code) => {
                let error = molecp_sql::client::client_error(&output.stderr);
                Err(if error.is_empty() {
                    format!("{program} exited with code {code}")
                } else {
                    error + client::tls_hint(&output.stderr)
                })
            }
            ClientStatus::TimedOut => Err(format!(
                "Query timed out after {} s and was aborted.",
                spec.timeout.as_secs()
            )),
            ClientStatus::TooMuchOutput => Err(format!(
                "The result is larger than {} MB and was aborted – narrow the query (columns, WHERE, LIMIT).",
                MAX_CLIENT_STDOUT / 1024 / 1024
            )),
            ClientStatus::SpawnFailed(message) => Err(message),
            ClientStatus::Cancelled => Err(crate::cancel::CANCELLED.to_owned()),
        }
    }

    /// Text result (MCP format, catalog): tab separated with header, "(no rows)", capped at `max_output` characters,
    /// a note when the row limit was reached. Blocking.
    pub fn run(&self, statement: &str, database: Option<&str>, max_rows: i64, max_output: Option<usize>) -> RunOutput {
        let target = non_empty(database).or(self.database.as_deref());
        let result = match self.engine {
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb => self
                .execute(&self.mysql_command(statement, target, max_rows))
                .map(|out| client::finish_output(&out, max_rows, max_output, true)),
            DatabaseEngine::Postgresql => self
                .execute(&self.psql_command(statement, target.unwrap_or("postgres"), max_rows, false))
                .map(|out| client::finish_output(&out, max_rows, max_output, client::postgres_uses_cursor(statement))),
            DatabaseEngine::Clickhouse => self
                .execute(&if self.wire == Wire::Http {
                    self.clickhouse_http_command(statement, target, max_rows)
                } else {
                    self.clickhouse_command(statement, target, max_rows)
                })
                .map(|out| client::finish_output(&out, max_rows, max_output, true)),
            DatabaseEngine::Sqlite => self.sqlite_access().and_then(|access| {
                let rows = access.query(statement, max_rows)?;
                let text = molecp_sql::sqlite::batch_text(&rows);
                Ok(client::finish_output(&text, max_rows, max_output, true))
            }),
            DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => {
                self.nosql_table(statement, target, max_rows).map(|rows| {
                    let text = molecp_sql::sqlite::batch_text(&rows);
                    client::finish_output(&text, max_rows, max_output, true)
                })
            }
        };
        match result {
            Ok(text) => RunOutput { text, failed: false },
            Err(text) => RunOutput { text, failed: true },
        }
    }

    /// [`Self::run`] for an AI assistant: only a statement that went through the data rules (ADR 0083).
    pub fn run_for_assistant(&self, statement: &AiStatement, database: Option<&str>, max_rows: i64) -> RunOutput {
        self.run(statement.as_str(), database, max_rows, Some(client::MAX_OUTPUT))
    }

    /// One `Redis` command of an assistant whose module has data rules: excluded names are taken out of the answer
    /// (`SCAN`, `HKEYS`) before the row limit. Returns how many – for the activity log only.
    pub fn run_keys_for_assistant(
        &self,
        statement: &AiStatement,
        guard: &KeyGuard,
        database: Option<&str>,
        max_rows: i64,
    ) -> (RunOutput, usize) {
        let mut removed = 0;
        let mut read = || -> Result<TabularResult, String> {
            let command = molecp_sql::redis::parse(statement.as_str()).map_err(|r| format!("Refused: {r}"))?;
            let mut table = self.nosql_table(statement.as_str(), non_empty(database), i64::MAX)?;
            removed = guard.strip(&command, &mut table);
            table.rows.truncate(usize::try_from(max_rows).unwrap_or(usize::MAX));
            Ok(table)
        };
        let output = match read() {
            Ok(table) => RunOutput {
                text: client::finish_output(
                    &molecp_sql::sqlite::batch_text(&table),
                    max_rows,
                    Some(client::MAX_OUTPUT),
                    true,
                ),
                failed: false,
            },
            Err(text) => RunOutput { text, failed: true },
        };
        (output, removed)
    }

    /// A `MongoDB` request of an assistant whose module has data rules: the excluded fields are taken out of the documents
    /// before they become text, server errors lose the documents they print.
    pub fn run_documents_for_assistant(
        &self,
        statement: &AiStatement,
        guard: &DocGuard,
        database: Option<&str>,
        max_rows: i64,
    ) -> RunOutput {
        let database = non_empty(database).or(self.database.as_deref());
        let read = || -> Result<String, String> {
            let mut docs = self
                .mongo_documents(statement.as_str(), database, max_rows)
                .map_err(|e| guard.error_text(statement, database, &e))?;
            let limited = guard.strip(statement, database, &mut docs)?;
            let text = molecp_sql::sqlite::batch_text(&molecp_sql::mongo::table(&docs));
            let mut text = client::finish_output(&text, max_rows, Some(client::MAX_OUTPUT), true);
            if limited {
                // always, not only when something was left out
                text.push_str("\n(Excluded fields of this collection are left out.)");
            }
            Ok(text)
        };
        match read() {
            Ok(text) => RunOutput { text, failed: false },
            Err(text) => RunOutput { text, failed: true },
        }
    }

    /// An `Elasticsearch` request of an assistant whose module has data rules: the excluded fields are taken out of the answer
    /// before it becomes text.
    pub fn run_search_for_assistant(&self, statement: &AiStatement, guard: &ElasticGuard, max_rows: i64) -> RunOutput {
        let read = || -> Result<String, String> {
            let request = molecp_sql::elastic::parse(statement.as_str()).map_err(|r| format!("Refused: {r}"))?;
            let (answer, limited) = guard.strip(&request, &self.elastic(&request, max_rows)?)?;
            let mut table = molecp_sql::elastic::table(&request.op, &answer)?;
            table.rows.truncate(usize::try_from(max_rows).unwrap_or(usize::MAX));
            let text = molecp_sql::sqlite::batch_text(&table);
            let mut text = client::finish_output(&text, max_rows, Some(client::MAX_OUTPUT), true);
            if limited {
                // always, not only when something was left out
                text.push_str("\n(Excluded fields of this index are left out.)");
            }
            Ok(text)
        };
        match read() {
            Ok(text) => RunOutput { text, failed: false },
            Err(text) => RunOutput { text, failed: true },
        }
    }

    /// Rows as a table (Data tab): MySQL batch output (escaped), PostgreSQL structured output (line breaks and tabs in
    /// values stay inside the value, NULL distinct from 'NULL'). `Err` = error text. Blocking.
    pub fn run_table(&self, statement: &str, database: Option<&str>, max_rows: i64) -> Result<TabularResult, String> {
        match self.engine {
            // ClickHouse prints the same escaped batch format (ADR 0052)
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb | DatabaseEngine::Clickhouse => {
                let output = self.run(statement, database, max_rows, None);
                if output.failed {
                    return Err(trim_ws_nl(&output.text).to_owned());
                }
                Ok(TabularResult::parse_mysql_table(&output.text))
            }
            DatabaseEngine::Postgresql => {
                let target = non_empty(database).or(self.database.as_deref()).unwrap_or("postgres");
                let out = self
                    .execute(&self.psql_command(statement, target, max_rows, true))
                    .map_err(|e| trim_ws_nl(&e).to_owned())?;
                Ok(TabularResult::parse_postgres(&out))
            }
            DatabaseEngine::Sqlite => self.sqlite_access()?.query(statement, max_rows),
            DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => {
                let target = non_empty(database).or(self.database.as_deref());
                self.nosql_table(statement, target, max_rows)
            }
        }
    }

    fn sqlite_access(&self) -> Result<&crate::sqlite::SqliteAccess, String> {
        self.sqlite
            .as_ref()
            .ok_or_else(|| "This SQLite module has no file access".to_owned())
    }

    /// Login refused (wrong user/password, no grants) – the server is remembered as "no access".
    pub fn is_access_denied(&self, error: &str) -> bool {
        client::is_access_denied(self.engine, error)
    }

    /// Unknown table or database: the catalog of the server is probably outdated.
    pub fn is_unknown_object(&self, error: &str) -> bool {
        client::is_unknown_object(self.engine, error)
    }
}

/// The `Redis` database number of a schema name (`db3` → 3) or a login's database field (`3`).
pub fn redis_database(name: Option<&str>) -> Option<u32> {
    let name = name?.trim();
    name.strip_prefix("db").unwrap_or(name).parse().ok()
}

// MARK: Resolving the connection of a server

/// A `SQLite` module (ADR 0052): the file sessions of the app, the local `sqlite3` when the copy is read here, the
/// cache key from the secret store (created once; never prompts – a locked store means no cache this time).
fn sqlite_connection(
    app: &dyn TunnelInfo,
    secrets: &dyn SecretAccess,
    server: &ServerEntry,
    source: &DatabaseSource,
    path: &str,
    file: molecp_core::models::SqliteFile,
) -> Result<DatabaseConnection, DatabaseError> {
    use molecp_core::models::SqliteProcess;
    // no host: the file is on this computer – read in place with the local sqlite3, nothing fetched or cached
    let on_this_computer = server.host.is_empty();
    let files = if on_this_computer {
        None
    } else {
        Some(app.files().ok_or_else(|| {
            DatabaseError::new("SQLite files are read through the app's file access – not available here")
        })?)
    };
    let settings = app.settings();
    let local_client = || client_path(DatabaseEngine::Sqlite, settings.client_setting(DatabaseEngine::Sqlite));
    let client = if file.process == SqliteProcess::Auto && !on_this_computer {
        // only needed when the server cannot read the file – the error then names both ways (ADR 0052 addendum)
        local_client()
    } else if on_this_computer || file.process == SqliteProcess::Local {
        Some(local_client().ok_or_else(|| {
            DatabaseError::new(format!(
                "No sqlite3 on this computer – install it with `{}` or set the path in Settings → Tools.",
                install_hint(DatabaseEngine::Sqlite)
            ))
        })?)
    } else {
        None
    };
    // encryption switched off for this database on this device: no key needed (ADR 0052 addendum 2026-12-03)
    let plain = settings.sqlite_cache_plain.contains(&source.id);
    // `auto` before its probe may still read a copy: the key is made then (once, never prompting)
    let may_copy = match file.process {
        SqliteProcess::Local => true,
        SqliteProcess::Server => false,
        SqliteProcess::Auto => crate::sqlite::auto_choice(&source.id).is_none_or(|c| !c.on_server),
    };
    let key = (!on_this_computer && !plain && may_copy && file.cache_hours > 0)
        .then(|| sqlite_cache_key(secrets))
        .flatten();
    let runtime = molecp_platform::paths::app_runtime_dir();
    Ok(DatabaseConnection {
        engine: DatabaseEngine::Sqlite,
        wire: Wire::Client,
        client: client.clone().unwrap_or_default(),
        port: 0,
        user: String::new(),
        password: None,
        database: None,
        tls: client::ClientTls::default(),
        sqlite: Some(crate::sqlite::SqliteAccess {
            source: source.id.clone(),
            server: server.id.clone(),
            path: path.to_owned(),
            file,
            files,
            client,
            cache: crate::sqlite::SqliteCache::new(crate::sqlite::cache_dir()),
            key,
            plain,
            temp_dir: runtime.join("sqlite-read"),
        }),
        keep_open: None,
    })
}

/// The cache key (ADR 0052): read without prompting; made and saved once when none exists.
fn sqlite_cache_key(secrets: &dyn SecretAccess) -> Option<Arc<molecp_ssh::sealed::MasterKey>> {
    use molecp_ssh::sealed::{KEY_LEN, MasterKey};
    match secrets.stored_secret(crate::sqlite::CACHE_KEY_ACCOUNT, false) {
        StoredSecret::Found(value) => MasterKey::parse(value.expose()).ok().map(Arc::new),
        StoredSecret::NotSaved => {
            let key = MasterKey::from_bytes(&molecp_platform::ids::random_bytes(KEY_LEN).ok()?)?;
            secrets.save(crate::sqlite::CACHE_KEY_ACCOUNT, &Secret::new(key.to_text()));
            Some(Arc::new(key))
        }
        _ => None,
    }
}

/// Why no connection could be built – the message names the cause and the next step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseError {
    pub message: String,
}

impl DatabaseError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DatabaseError {}

/// What is wrong with the login of a database that denied the access (ADR 0077) – decides the action the UI offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginIssue {
    /// No database login is assigned.
    Missing,
    /// The assigned login has no saved password.
    NoPassword,
    /// The database refused the assigned login (user, password or its rights).
    Rejected,
}

impl LoginIssue {
    /// `password`: whether the denied connection had one (`None` = unknown).
    pub fn of(settings: &Settings, source: &str, password: Option<bool>) -> Self {
        match (logins::login_for(settings, source), password) {
            (None, _) => Self::Missing,
            (Some(_), Some(false)) => Self::NoPassword,
            (Some(_), _) => Self::Rejected,
        }
    }

    /// Name in the UI contract (`LoginIssue` in api.ts).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::NoPassword => "password",
            Self::Rejected => "rejected",
        }
    }
}

/// A denied login as the Data tab shows it (ADR 0077): cause, short text and the place to fix it, the server's own
/// words apart from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginProblem {
    pub issue: LoginIssue,
    /// Database source id (ADR 0031).
    pub source: String,
    pub title: String,
    pub text: String,
    /// The error of the server or client.
    pub detail: String,
}

/// How a connection without a database login reached the server. `Redis` and `MongoDB` get no user at all then – the
/// message named the SSH user, which was never sent (2026-12-24).
fn without_login(engine: DatabaseEngine, user: &str) -> String {
    match engine {
        DatabaseEngine::Mongodb | DatabaseEngine::Redis | DatabaseEngine::Elasticsearch => {
            "MoleCP connected without a login".to_owned()
        }
        _ => format!(
            "MoleCP used the SSH user “{user}” without password{}",
            if engine.is_mysql() { " (MySQL auth_socket)" } else { "" }
        ),
    }
}

/// The denied login in the UI's words.
pub fn login_problem(
    settings: &Settings,
    source: &DatabaseSource,
    user: &str,
    password: Option<bool>,
    detail: &str,
) -> LoginProblem {
    let issue = LoginIssue::of(settings, &source.id, password);
    let login = logins::login_for(settings, &source.id).map_or_else(String::new, DatabaseLogin::title);
    let (title, text) = match issue {
        LoginIssue::Missing => (
            format!("{} needs a login", source.engine.title()),
            format!(
                "No login is set for {} – {}.",
                source.title(),
                without_login(source.engine, user)
            ),
        ),
        LoginIssue::NoPassword => (
            "The password is missing".to_owned(),
            format!("No password is saved for the login “{login}”."),
        ),
        LoginIssue::Rejected => (
            "The database rejected the login".to_owned(),
            format!("Check user, password and rights of “{login}”, or choose another login."),
        ),
    };
    LoginProblem {
        issue,
        source: source.id.clone(),
        title,
        text,
        detail: detail.to_owned(),
    }
}

/// Which login the denied connection used and where the user changes it, for AI assistants (the colleague who saw
/// "Access denied" for a password user had no idea a database login existed – 2026-11-24).
pub fn access_denied_hint(settings: &Settings, source: &DatabaseSource, user: &str, password: Option<bool>) -> String {
    // the login is set where the database is defined: its module (ADR 0035)
    let place = format!(
        "Connections → {} → module “{}” ({}) → Your settings → Login",
        source.server,
        source.label,
        source.engine.title()
    );
    match logins::login_for(settings, &source.id) {
        None => format!(
            "No database login is set for {} – {}. Choose or create a login in MoleCP: {place}.",
            source.title(),
            without_login(source.engine, user),
        ),
        Some(login) if password == Some(false) => format!(
            "No password is saved for the database login “{}” – set it in MoleCP: Settings → Logins & Keychain → Database logins → Edit.",
            login.title()
        ),
        Some(login) => format!(
            "The database rejected the login “{}” (user {}) – check user and password in MoleCP: Settings → \
             Logins & Keychain → Database logins, or choose another login: {place}.",
            login.title(),
            login.user
        ),
    }
}

/// TLS of a database source (ADR 0047).
fn source_tls(source: &DatabaseSource) -> client::ClientTls {
    client::ClientTls {
        mode: source.tls,
        name: source.tls_name.clone(),
    }
}

/// MySQL or `MariaDB` client – by the resolved file name (`/usr/bin/mysql` links to `mariadb` on many distributions).
fn mysql_flavor(client: &Path) -> client::MysqlFlavor {
    let resolved = std::fs::canonicalize(client).unwrap_or_else(|_| client.to_path_buf());
    let name = resolved
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    client::MysqlFlavor::from_file_name(&name)
}

/// A server's database by source id (ADR 0031) among the selectable servers.
pub fn find_source(app: &dyn TunnelInfo, id: &str) -> Option<(ServerEntry, DatabaseSource)> {
    let catalog = app.servers();
    let server = catalog.database_servers().find(|s| s.id == source_server_id(id))?;
    let source = server.database_source(id)?;
    Some((server.clone(), source))
}

/// A database by the name an AI assistant used for it: the source id or any alias the MCP tools accept
/// (`<name>` / `<name>/<forward>` for every name of the server – `server_list`, `mcp::find_server`), trimmed and
/// case-insensitive. The MCP activity log keeps that name, the Data tab knows only the source id.
pub fn find_source_by_name(app: &dyn TunnelInfo, name: &str) -> Option<(ServerEntry, DatabaseSource)> {
    let name = name.trim();
    if let Some(found) = find_source(app, name) {
        return Some(found);
    }
    let wanted = name.to_lowercase();
    let catalog = app.servers();
    catalog.database_servers().find_map(|server| {
        server
            .database_sources()
            .into_iter()
            .find(|source| {
                let suffix = &source.id[server.id.len()..];
                server
                    .names
                    .iter()
                    .any(|n| format!("{n}{suffix}").to_lowercase() == wanted)
            })
            .map(|source| (server.clone(), source))
    })
}

/// All databases of the selectable servers (servers in file order, then forward order).
pub fn all_sources(app: &dyn TunnelInfo) -> Vec<(ServerEntry, DatabaseSource)> {
    let catalog = app.servers();
    catalog
        .database_servers()
        .flat_map(|server| server.database_sources().into_iter().map(|s| (server.clone(), s)))
        .collect()
}

/// Whether a database can be queried now: its tunnel's state – a `SQLite` file has none and is always "connected"
/// (its ssh login happens with the query, through the file sessions – ADR 0052).
pub fn source_state(app: &dyn TunnelInfo, source: &DatabaseSource) -> TunnelStatus {
    if source.sqlite.is_some() {
        TunnelStatus::Connected
    } else {
        app.tunnel_state(&source.tunnel)
    }
}

/// Local port of the source's forward (`None` = turned off in the Connect tab).
pub fn source_port(app: &dyn TunnelInfo, source: &DatabaseSource) -> Option<u16> {
    app.forward_port(&source.server, source.forward)
}

/// No client program for a source: what to install – and on Windows, where `ClickHouse` and `Redis` (with TLS) have no
/// client, what to change instead (ADR 0064).
fn missing_client_message(engine: DatabaseEngine, tls: molecp_core::models::DatabaseTls) -> String {
    let name = engine.client_name();
    match engine {
        DatabaseEngine::Clickhouse if cfg!(windows) => "clickhouse-client has no Windows build – set the module's \
             protocol to HTTP (Connections → the module → Protocol) and its target to ClickHouse's HTTP port (8123)"
            .to_owned(),
        DatabaseEngine::Redis if cfg!(windows) && tls != molecp_core::models::DatabaseTls::Prefer => {
            "Redis with TLS needs redis-cli, which has no official Windows build – set the path of a redis-cli.exe in \
             Settings → Tools"
                .to_owned()
        }
        _ => format!(
            "No {name} client found – install it with `{}` or set the path in Settings → Tools.",
            install_hint(engine)
        ),
    }
}

/// Client, port and login for one database of a server. `interactive`: a locked saved password may be unlocked
/// (Touch ID / password prompt) – only for actions the user or an AI assistant asked for (ADR 0019).
pub fn database_connection(
    app: &dyn TunnelInfo,
    secrets: &dyn SecretAccess,
    server: &ServerEntry,
    source: &DatabaseSource,
    interactive: bool,
) -> Result<DatabaseConnection, DatabaseError> {
    if let Some((path, file)) = &source.sqlite {
        return sqlite_connection(app, secrets, server, source, path, *file);
    }
    let base = connection_without_login(app, server, source)?;
    let Some(login) = logins::login_for(&app.settings(), &source.id).cloned() else {
        return Ok(base);
    };
    let password = match secrets.stored_secret(&login.secret_account(), interactive) {
        StoredSecret::Found(value) => Some(value),
        StoredSecret::NotSaved => None, // login without password ("empty = no password" in the login sheet)
        StoredSecret::Locked => {
            return Err(DatabaseError::new(if interactive {
                "The saved passwords in MoleCP are locked and were not unlocked (Touch ID / password \
                 prompt cancelled or failed) – ask the user to confirm the prompt, then try again."
            } else {
                "Saved passwords are locked – use “Update Now” to unlock them."
            }));
        }
        StoredSecret::Unreadable => {
            return Err(DatabaseError::new(
                "MoleCP could not read its saved passwords (access to the keychain / secret service \
                 denied or cancelled) – ask the user to allow the access, then try again.",
            ));
        }
    };
    Ok(with_login(base, &login.user, password, &login.database))
}

/// Client and port of a source with the SSH user and no password – what a database without a login gets.
fn connection_without_login(
    app: &dyn TunnelInfo,
    server: &ServerEntry,
    source: &DatabaseSource,
) -> Result<DatabaseConnection, DatabaseError> {
    let engine = source.engine;
    let Some(port) = source_port(app, source) else {
        return Err(DatabaseError::new(format!(
            "{} has no active database forward (local port of “{}” turned off in the Connect tab?)",
            source.title(),
            source.label
        )));
    };
    let settings = app.settings();
    let wire = Wire::of(source);
    let client = match wire {
        Wire::Resp => PathBuf::new(),
        Wire::Http => {
            molecp_platform::tools::first_executable(&molecp_platform::tools::curl_candidates()).ok_or_else(|| {
                DatabaseError::new("curl not found – this database is read over HTTP (MoleCP → Requirements)")
            })?
        }
        Wire::Client => client_path(engine, settings.client_setting(engine))
            .ok_or_else(|| DatabaseError::new(missing_client_message(engine, source.tls)))?,
    };
    let catalog = app.servers();
    Ok(DatabaseConnection {
        engine,
        wire,
        client,
        port,
        user: View::new(&catalog, &settings).ssh_user(server),
        password: None,
        database: (engine == DatabaseEngine::Postgresql).then(|| "postgres".to_owned()),
        tls: source_tls(source),
        sqlite: None,
        keep_open: (engine == DatabaseEngine::Mongodb).then(|| source.tunnel.clone()),
    })
}

/// `database` empty = the engine's default.
fn with_login(base: DatabaseConnection, user: &str, password: Option<Secret>, database: &str) -> DatabaseConnection {
    let database = database.trim();
    DatabaseConnection {
        user: user.to_owned(),
        password,
        database: if database.is_empty() {
            base.database
        } else {
            Some(database.to_owned())
        },
        ..base
    }
}

/// A harmless request that needs a login where the server demands one.
pub fn probe_statement(engine: DatabaseEngine) -> &'static str {
    match engine {
        DatabaseEngine::Redis => "PING",
        // `ping` answers everyone
        DatabaseEngine::Mongodb => "show dbs",
        // its login test asks `_security/_authenticate` instead
        DatabaseEngine::Elasticsearch => "GET _cat/indices",
        _ => "SELECT 1",
    }
}

/// Outcome of "Test Login" (ADR 0077).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginTest {
    Works,
    /// The server refused the login; its error text.
    Rejected(String),
    /// Nothing is known about the login: tunnel down, client missing, timeout, …
    Failed(String),
}

/// Tries login values that need not be saved yet: one harmless request over the module's tunnel. Never repeated on
/// its own – servers may lock an account after a few failures. Blocking.
pub fn test_login(
    app: &dyn TunnelInfo,
    server: &ServerEntry,
    source: &DatabaseSource,
    user: &str,
    password: Option<Secret>,
    database: &str,
) -> LoginTest {
    if source.sqlite.is_some() {
        return LoginTest::Failed("A SQLite file has no login".into());
    }
    if source_state(app, source) != TunnelStatus::Connected {
        return LoginTest::Failed(format!(
            "The tunnel of {} is not connected – connect it in Connect, then test again.",
            source.title()
        ));
    }
    let base = match connection_without_login(app, server, source) {
        Ok(base) => base,
        Err(error) => return LoginTest::Failed(error.message),
    };
    let password = password.filter(|p| !p.expose().is_empty());
    let mut connection = with_login(base, user, password, database);
    if source.engine == DatabaseEngine::Elasticsearch {
        let whoami = molecp_sql::elastic::Request::new(None, molecp_sql::elastic::Operation::Whoami);
        return match connection.elastic(&whoami, 1) {
            Ok(_) => LoginTest::Works,
            Err(error) if connection.is_access_denied(&error) => LoginTest::Rejected(error),
            // security switched off: no login is checked
            Err(error)
                if error.contains("no handler found") || error.contains("Security must be explicitly enabled") =>
            {
                LoginTest::Works
            }
            Err(error) => LoginTest::Failed(error),
        };
    }
    // a shell of its own: the kept mongosh of the tunnel belongs to the saved login
    connection.keep_open = None;
    match connection.run_table(probe_statement(source.engine), None, 1) {
        Ok(_) => LoginTest::Works,
        // the login succeeded, only PING is not among the ACL user's commands
        Err(error) if source.engine == DatabaseEngine::Redis && error.contains("NOPERM") => LoginTest::Works,
        Err(error) if connection.is_access_denied(&error) => LoginTest::Rejected(error),
        Err(error) => LoginTest::Failed(error),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn connection(engine: DatabaseEngine) -> DatabaseConnection {
        DatabaseConnection {
            engine,
            wire: Wire::Client,
            client: PathBuf::from("/usr/bin/false"),
            port: 33238,
            user: "dm".into(),
            password: Some(Secret::new("s3cret-pw".into())),
            database: None,
            tls: client::ClientTls::default(),
            sqlite: None,
            keep_open: None,
        }
    }

    #[test]
    fn denied_hint_names_login_and_place() {
        let servers = molecp_core::connections::servers_of(
            "- name: multi\n  host: h\n  modules:\n    - type: database\n      name: mysql\n      engine: mysql\n\
             \x20     target: db:3306\n    - type: database\n      name: mysql-socket\n      engine: mysql\n\
             \x20     target: /run/mysqld2/mysqld.sock\n",
        )
        .unwrap();
        let sources = servers[0].database_sources();
        let mut settings = Settings::default();
        let hint = access_denied_hint(&settings, &sources[1], "pwuser", Some(false));
        assert!(
            hint.contains("No database login is set for multi · mysql-socket"),
            "{hint}"
        );
        assert!(hint.contains("“pwuser” without password (MySQL auth_socket)"), "{hint}");
        assert!(
            hint.contains("Connections → multi → module “mysql-socket” (MySQL) → Your settings → Login"),
            "{hint}"
        );
        let login = logins::new_login("ro", "reader", "");
        settings
            .database_login_assignments
            .insert("multi".into(), login.id.clone());
        settings.database_logins.push(login);
        let hint = access_denied_hint(&settings, &sources[0], "reader", Some(false));
        assert!(
            hint.starts_with("No password is saved for the database login “ro (reader)”"),
            "{hint}"
        );
        let hint = access_denied_hint(&settings, &sources[0], "reader", Some(true));
        assert!(
            hint.contains("rejected the login “ro (reader)” (user reader)"),
            "{hint}"
        );
        assert!(hint.contains("Settings → Logins & Keychain"), "{hint}");
        // the other database of the server has no login of its own
        assert!(access_denied_hint(&settings, &sources[1], "pwuser", None).starts_with("No database login"));
        let problem =
            |source: &DatabaseSource, password| login_problem(&settings, source, "pwuser", password, "ERROR 1045");
        assert_eq!(problem(&sources[0], Some(false)).issue, LoginIssue::NoPassword);
        assert_eq!(problem(&sources[0], None).issue, LoginIssue::Rejected);
        let missing = problem(&sources[1], Some(false));
        assert_eq!(missing.issue, LoginIssue::Missing);
        assert_eq!(missing.title, "MySQL needs a login");
        assert_eq!(missing.detail, "ERROR 1045");
        assert!(!missing.text.contains("Connections"), "{}", missing.text);
    }

    #[test]
    fn mysql_password_only_in_environment() {
        let spec = connection(DatabaseEngine::Mysql).mysql_command("SELECT 1", Some("db"), 100);
        assert!(spec.args.iter().all(|a| !a.contains("s3cret")));
        assert!(spec.args.contains(&"--no-defaults".to_owned()));
        assert!(spec.args.contains(&"--database=db".to_owned()));
        let (name, value) = spec.secret_env.as_ref().unwrap();
        assert_eq!((*name, value.expose()), ("MYSQL_PWD", "s3cret-pw"));
        assert!(
            spec.stdin
                .as_deref()
                .unwrap()
                .starts_with("SET SESSION TRANSACTION READ ONLY;")
        );
        assert!(!format!("{spec:?}").contains("s3cret"));
        assert!(!format!("{:?}", connection(DatabaseEngine::Mysql)).contains("s3cret"));
        assert_eq!(spec.env_remove_prefix, "MYSQL");
    }

    #[test]
    fn psql_password_only_in_environment() {
        let spec = connection(DatabaseEngine::Postgresql).psql_command("SELECT 1", "dwh", 10, true);
        assert!(spec.args.iter().all(|a| !a.contains("s3cret")));
        assert_eq!(spec.secret_env.as_ref().unwrap().0, "PGPASSWORD");
        assert!(
            spec.env
                .iter()
                .any(|(k, v)| k == "PGOPTIONS" && v.contains("default_transaction_read_only=on"))
        );
        assert!(
            spec.env
                .iter()
                .any(|(k, v)| k == "PGPASSFILE" && v.contains("molecp-no-pgpass-"))
        );
        assert!(spec.args.contains(&"BEGIN TRANSACTION READ ONLY".to_owned()));
        // an empty password is not passed at all
        let mut empty = connection(DatabaseEngine::Postgresql);
        empty.password = Some(Secret::new(String::new()));
        assert!(empty.psql_command("SELECT 1", "x", 1, false).secret_env.is_none());
    }

    #[test]
    fn clickhouse_http_keeps_login_and_statement_on_stdin() {
        let mut ch = connection(DatabaseEngine::Clickhouse);
        ch.wire = Wire::Http;
        let spec = ch.clickhouse_http_command("SELECT \"a\"\n", Some("shop"), 10);
        assert!(spec.args.iter().all(|a| !a.contains("s3cret") && !a.contains("SELECT")));
        assert!(spec.secret_env.is_none());
        let config = spec.stdin.unwrap();
        assert!(config.contains("header = \"X-ClickHouse-Key: s3cret-pw\""), "{config}");
        assert!(config.contains("data-binary = \"SELECT \\\"a\\\"\\n\""), "{config}");
        assert!(
            config.contains("readonly=2") && config.contains("&database=shop"),
            "{config}"
        );
        assert!(!config.contains("insecure"));
    }

    #[cfg(unix)] // /bin/sh children
    #[test]
    fn runner_timeout_errors_and_env() {
        let spec = |program: &str, args: &[&str], timeout: u64| CommandSpec {
            program: PathBuf::from(program),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            env_remove_prefix: "MOLECP_TEST_",
            env: vec![("MOLECP_X".into(), "1".into())],
            secret_env: Some(("MOLECP_SECRET", Secret::new("v".into()))),
            stdin: Some("input\n".into()),
            stdin_file: None,
            timeout: Duration::from_secs(timeout),
        };
        let out = run_client(&spec(
            "/bin/sh",
            &["-c", "cat; printf %s \"$MOLECP_SECRET$MOLECP_X\"; echo err >&2"],
            10,
        ));
        assert_eq!(out.status, ClientStatus::Exited(0));
        assert_eq!(out.stdout, "input\nv1");
        assert_eq!(out.stderr, "err\n");
        let slow = run_client(&spec("/bin/sleep", &["5"], 1));
        assert_eq!(slow.status, ClientStatus::TimedOut);
        let missing = run_client(&spec("/nonexistent/mysql", &[], 1));
        assert!(matches!(missing.status, ClientStatus::SpawnFailed(ref m) if m.starts_with("Could not start mysql")));
        let failing = connection(DatabaseEngine::Mysql).run("SELECT 1", None, 10, None);
        assert_eq!(
            failing,
            RunOutput {
                text: "mysql exited with code 1".into(),
                failed: true
            }
        );
    }
}
