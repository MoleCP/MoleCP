//! MoleCP → Requirements (macOS, the Linux packages of ADR 0028, winget on Windows – ADR 0064): which external tools a
//! feature needs, whether they are installed, and the install command to copy. The app never runs a package manager
//! itself (brew/apt may ask for the admin password and take a while).

use std::path::{Path, PathBuf};

use molecp_core::models::{AiAccess, DatabaseEngine, ServerEntry};
use molecp_data::db::Wire;
use molecp_data::registration::{Client, Setup, Status};
use molecp_engine::config::Tools;
use molecp_engine::servers::{Catalog, View};
use molecp_engine::settings::Settings;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Requirement {
    pub id: String,
    pub name: String,
    pub feature: String,
    pub installed: bool,
    pub command: Option<String>,
    pub detail: Option<String>,
    /// Instead of copying a command: a button that sets it up (`requirement_action`).
    pub action_title: Option<String>,
    pub note: Option<String>,
    /// The user ignores this tool (`ignoredRequirements`): listed greyed, no warning anywhere.
    pub ignored: bool,
}

impl Requirement {
    fn new(id: &str, name: &str, feature: &str, installed: bool, command: Option<String>) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            feature: feature.to_owned(),
            installed,
            // no package to install (Windows: ClickHouse, Redis, sshfs – ADR 0064): no command, the note says why
            command: command.filter(|c| !c.is_empty()),
            detail: None,
            action_title: None,
            note: None,
            ignored: false,
        }
    }
}

/// Package manager of the Linux distribution (for the install commands).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distro {
    Apt,
    Dnf,
    /// Arch and derivatives (`CachyOS`, Manjaro, `EndeavourOS`)
    Pacman,
}

impl Distro {
    pub fn detect() -> Self {
        let apt = Path::new("/usr/bin/apt-get").exists();
        if Path::new("/usr/bin/dnf").exists() && !apt {
            Self::Dnf
        } else if Path::new("/usr/bin/pacman").exists() && !apt {
            Self::Pacman
        } else {
            Self::Apt
        }
    }

    fn install(self, apt: &str, dnf: &str, pacman: &str) -> String {
        match self {
            Self::Apt => format!("sudo apt install {apt}"),
            Self::Dnf => format!("sudo dnf install {dnf}"),
            Self::Pacman => format!("sudo pacman -S --needed {pacman}"),
        }
    }
}

/// Windows (ADR 0064): one `winget install` per package, joined with `;` (Windows `PowerShell` 5.1 has no `&&`).
fn winget(ids: &[&str]) -> String {
    ids.iter()
        .map(|id| format!("winget install --exact --id {id}"))
        .collect::<Vec<_>>()
        .join("; ")
}

const WINDOWS: bool = cfg!(windows);

const MAC_BREW_INSTALL: &str =
    r#"/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)""#;
const MAC_OPENSSH: &str = "brew install openssh";
/// Homebrew 6+ refuses casks of third-party taps until they are trusted ("Refusing to load cask … from untrusted
/// tap"). Trust only the two casks, not the whole tap; `brew tap` first auto-updates an older Homebrew, which has
/// no `brew trust` yet.
pub const MAC_SSHFS: &str = concat!(
    "brew tap macos-fuse-t/homebrew-cask",
    " && brew trust --cask macos-fuse-t/cask/fuse-t macos-fuse-t/cask/fuse-t-sshfs",
    " && brew install --cask macos-fuse-t/cask/fuse-t macos-fuse-t/cask/fuse-t-sshfs"
);

/// Install command of sshfs (Settings → Network & Mounts "not found"). Windows has no mounts yet (ADR 0064).
pub fn sshfs_install() -> String {
    if WINDOWS {
        // SSHFS-Win needs WinFsp (ADR 0064 addendum 2026-12-14)
        winget(&["WinFsp.WinFsp", "SSHFS-Win.SSHFS-Win"])
    } else if cfg!(target_os = "macos") {
        MAC_SSHFS.to_owned()
    } else {
        Distro::detect().install("sshfs fuse3", "fuse-sshfs fuse3", "sshfs fuse3")
    }
}

/// Install command of a database client – only the command: Requirements shows it as a command to paste, and a
/// remark in it ("(or your distribution's …)") looked like part of the command (user 2026-12-02). Remarks are
/// `client_install_note`.
pub fn client_install(engine: DatabaseEngine) -> String {
    if cfg!(target_os = "macos") {
        return molecp_data::db::install_hint(engine).to_owned();
    }
    if WINDOWS {
        return windows_client_install(engine).unwrap_or_default();
    }
    let d = Distro::detect();
    match engine {
        DatabaseEngine::Mysql => d.install("default-mysql-client", "mariadb", "mariadb-clients"),
        DatabaseEngine::Mariadb => d.install("mariadb-client", "mariadb", "mariadb-clients"),
        DatabaseEngine::Postgresql => d.install("postgresql-client", "postgresql", "postgresql"),
        // no distribution package – ClickHouse's own installer
        // writes `./clickhouse` into the current folder – run in `~/.local/bin`, where `detect_client` looks
        DatabaseEngine::Clickhouse => {
            "mkdir -p ~/.local/bin && cd ~/.local/bin && curl https://clickhouse.com/ | sh".to_owned()
        }
        // MongoDB's own package (its apt / dnf repository) or the AUR – no npm (user 2026-12-02: npm is often missing)
        DatabaseEngine::Mongodb => match d {
            Distro::Pacman => "paru -S mongosh-bin".to_owned(),
            Distro::Apt | Distro::Dnf => d.install("mongodb-mongosh", "mongodb-mongosh", ""),
        },
        DatabaseEngine::Sqlite => d.install("sqlite3", "sqlite", "sqlite"),
        DatabaseEngine::Redis => d.install("redis-tools", "redis", "redis"),
        // the curl row, shared with the other users of curl
        DatabaseEngine::Elasticsearch => d.install("curl", "curl", "curl"),
    }
}

/// Windows (ADR 0064): the winget package of a database client – `None` where none exists: `ClickHouse` and `Redis`
/// have no native Windows client (planned: their own protocol over HTTP / RESP, plan `2026-12-windows.md`).
fn windows_client_install(engine: DatabaseEngine) -> Option<String> {
    let id = match engine {
        DatabaseEngine::Mysql => "Oracle.MySQL",
        DatabaseEngine::Mariadb => "MariaDB.Server",
        DatabaseEngine::Postgresql => "PostgreSQL.PostgreSQL.17",
        DatabaseEngine::Sqlite => "SQLite.SQLite",
        DatabaseEngine::Mongodb => "MongoDB.Shell",
        DatabaseEngine::Elasticsearch => "cURL.cURL",
        DatabaseEngine::Clickhouse | DatabaseEngine::Redis => return None,
    };
    Some(winget(&[id]))
}

/// What the install command needs besides itself, shown as text next to it (never inside the copied command).
pub fn client_install_note(engine: DatabaseEngine) -> Option<String> {
    if cfg!(target_os = "macos") {
        return None;
    }
    if WINDOWS {
        return match engine {
            // listed only for modules that need the client (ADR 0052 / 0054 addenda 2026-12-14)
            DatabaseEngine::Clickhouse => Some(
                "No Windows client – switch the module to HTTP (Connections → the module → Protocol, target = the \
                 HTTP port 8123); MoleCP then uses curl."
                    .to_owned(),
            ),
            DatabaseEngine::Redis => Some(
                "Only Redis modules with TLS need redis-cli, which has no official Windows build – set the path of a \
                 redis-cli.exe in Settings → Tools."
                    .to_owned(),
            ),
            DatabaseEngine::Mysql | DatabaseEngine::Mariadb | DatabaseEngine::Postgresql => Some(
                "The installer may offer the server too – the command-line client is enough. MoleCP looks in the \
                 installer's folder below Program Files."
                    .to_owned(),
            ),
            DatabaseEngine::Sqlite | DatabaseEngine::Mongodb | DatabaseEngine::Elasticsearch => None,
        };
    }
    match engine {
        DatabaseEngine::Clickhouse => Some(
            "Downloads the single clickhouse binary into ~/.local/bin, where MoleCP finds it. Elsewhere: set its path \
             in Settings → Tools."
                .to_owned(),
        ),
        DatabaseEngine::Mongodb => Some(match Distro::detect() {
            Distro::Pacman => "From the AUR (yay -S mongosh-bin works too). Or MongoDB's archive from \
                               mongodb.com → MongoDB Shell: put bin/mongosh into ~/.local/bin."
                .to_owned(),
            Distro::Apt | Distro::Dnf => "Needs MongoDB's package repository (mongodb.com → Docs → Install \
                                          mongosh). Or MongoDB's archive: put bin/mongosh into ~/.local/bin."
                .to_owned(),
        }),
        _ => None,
    }
}

/// `ssh -V` (prints to stderr) → `(major, minor)`; None when ssh is missing or the output is unknown.
fn openssh_version(ssh: &Path) -> Option<(u32, u32)> {
    let output = molecp_platform::command::command(ssh).arg("-V").output().ok()?;
    let text = String::from_utf8_lossy(&output.stderr).into_owned() + &String::from_utf8_lossy(&output.stdout);
    molecp_ssh::askpass::openssh_version(&text)
}

fn any_exists(paths: &[PathBuf]) -> bool {
    paths.iter().any(|p| p.exists())
}

/// macFUSE or FUSE-T (macOS) / fusermount (Linux) – sshfs needs one of them.
fn fuse_installed() -> bool {
    if WINDOWS {
        any_exists(&molecp_platform::tools::winfsp_candidates())
    } else if cfg!(target_os = "macos") {
        any_exists(&[
            "/Library/Filesystems/macfuse.fs".into(),
            "/Library/Application Support/fuse-t".into(),
            "/usr/local/lib/libfuse-t.dylib".into(),
        ])
    } else {
        any_exists(&[
            "/usr/bin/fusermount3".into(),
            "/bin/fusermount3".into(),
            "/usr/bin/fusermount".into(),
        ])
    }
}

/// udev rules that give the logged-in user access to FIDO devices (systemd's `60-fido-id.rules` or libfido2's).
fn fido_udev_rules() -> bool {
    ["/usr/lib/udev/rules.d", "/lib/udev/rules.d", "/etc/udev/rules.d"]
        .iter()
        .any(|dir| {
            ["60-fido-id.rules", "70-u2f.rules", "70-fido.rules"]
                .iter()
                .any(|f| Path::new(dir).join(f).exists())
        })
}

fn gnome_appindicator() -> bool {
    let home = molecp_platform::paths::home();
    [
        "appindicatorsupport@rgcjonas.gmail.com",
        "ubuntu-appindicators@ubuntu.com",
    ]
    .iter()
    .any(|ext| {
        Path::new("/usr/share/gnome-shell/extensions").join(ext).exists()
            || home.join(".local/share/gnome-shell/extensions").join(ext).exists()
    })
}

/// What the requirements need from the app's state (filled by the command).
#[derive(Debug, Clone)]
pub struct Context {
    pub mcp_binary: String,
    pub secret_store: bool,
    /// Outcome of the last "Add to …" per client id (`registration::Client::id`).
    pub client_messages: std::collections::BTreeMap<&'static str, String>,
}

/// Shown when setting up OpenCode (any model provider can be chosen there): what MoleCP answers goes to that
/// provider. General wording – MoleCP is not only used at work (user, 2026-12-01, translated).
pub const OPENCODE_HINT: &str = "OpenCode works with the model provider you choose there: whatever MoleCP answers \
     (query results, file contents) is sent to that provider – choose one you are fine sharing this data with.";

/// Outdated: the entry points to another app location (the app was moved or replaced).
fn status_text(status: Status) -> Option<String> {
    (status == Status::Outdated).then(|| "outdated (the app moved) – set up again".to_owned())
}

/// What the **active** modules need (user, 2026-12-01, translated: "a module in the connections means: it is in there
/// and active – a switched-off module needs nothing"). Active = a connection ticked for Connect (Settings →
/// Connections) or one of its jump hosts; a forward the user switched off (port 0) or a module switched off
/// (ADR 0053) does not count. Without an active
/// SSH connection MoleCP needs no ssh at all – it may only serve remote MCP servers or local folders.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // one flag per requirement
struct Usage {
    ssh: bool,
    security_key: bool,
    mount: bool,
    mysql: bool,
    /// `MariaDB` modules: the same client row as MySQL, named and installed as `MariaDB`'s when no MySQL needs it.
    mariadb: bool,
    postgresql: bool,
    /// `ClickHouse` modules over the native protocol (`clickhouse-client`).
    clickhouse: bool,
    /// `ClickHouse` modules with `protocol: http` – curl (ADR 0052 addendum 2026-12-14).
    clickhouse_http: bool,
    /// `Elasticsearch` modules (ADR 0085) – curl.
    elasticsearch: bool,
    /// `MongoDB` / `Redis` modules (ADR 0054): `mongosh`; `redis-cli` only for `Redis` with TLS – the app speaks RESP
    /// itself otherwise (addendum 2026-12-14).
    mongodb: bool,
    redis: bool,
    /// A `SQLite` module reads its copy on this computer (ADR 0052) – sqlite3 on the server is the server's business.
    sqlite_local: bool,
    remote_mcp: bool,
    /// API modules (ADR 0060): curl is their HTTP transport; logins live in the secret store.
    api: bool,
    aws_ssm: bool,
}

impl Usage {
    fn of(catalog: &Catalog, settings: &Settings) -> Self {
        let view = View::new(catalog, settings);
        let mut active: Vec<&ServerEntry> = Vec::new();
        let mut pending: Vec<&ServerEntry> = catalog
            .selectable()
            .filter(|s| settings.connect_servers.contains(&s.id))
            .collect();
        // the jump hosts on the way are needed too (`via`, also of a mount endpoint)
        while let Some(s) = pending.pop() {
            if active.iter().any(|a| a.id == s.id) {
                continue;
            }
            for alias in s.proxy.iter().chain(s.sftp.as_ref().and_then(|x| x.proxy.as_ref())) {
                for name in alias.split(',') {
                    if let Some(jump) = catalog.selectable().find(|j| j.names.iter().any(|n| n == name.trim())) {
                        pending.push(jump);
                    }
                }
            }
            active.push(s);
        }
        let is_sk = |key: &str| molecp_platform::fido::is_security_key_identity(key);
        let database_over = |engine: DatabaseEngine, wire: Wire| {
            active.iter().any(|s| {
                s.database_sources().iter().any(|d| {
                    d.engine == engine
                        && Wire::of(d) == wire
                        && (d.data_tab || d.ai != AiAccess::Off)
                        && view.forward_port(s, d.forward).is_some()
                })
            })
        };
        let database = |engine: DatabaseEngine| database_over(engine, Wire::Client);
        let connect_ids: Vec<&str> = active.iter().map(|s| s.id.as_str()).collect();
        Self {
            ssh: !active.is_empty(),
            security_key: active.iter().any(|s| {
                view.uses_security_key(&s.id, &is_sk)
                    || (s.sftp.is_some() && view.uses_security_key(&s.sftp_alias(), &is_sk))
            }),
            mount: active
                .iter()
                .any(|s| s.sftp.is_some() && !view.module_off(s, molecp_core::models::MOUNT_MODULE_KEY)),
            mysql: database(DatabaseEngine::Mysql),
            mariadb: database(DatabaseEngine::Mariadb),
            postgresql: database(DatabaseEngine::Postgresql),
            clickhouse: database(DatabaseEngine::Clickhouse),
            clickhouse_http: database_over(DatabaseEngine::Clickhouse, Wire::Http),
            elasticsearch: database_over(DatabaseEngine::Elasticsearch, Wire::Http),
            mongodb: database(DatabaseEngine::Mongodb),
            redis: database(DatabaseEngine::Redis),
            // SQLite files on this computer (connections without host) count unless switched off (ADR 0053 addendum)
            sqlite_local: active.iter().copied().chain(&catalog.local_databases).any(|s| {
                s.database_sources().iter().any(|d| {
                    (d.data_tab || d.ai != AiAccess::Off)
                        && !view.module_off(s, &d.label)
                        && d.sqlite.as_ref().is_some_and(|(_, f)| {
                            // `auto` only once its probe chose the copy (ADR 0052 addendum 2026-12-15)
                            s.host.is_empty() || molecp_data::sqlite::reads_copy(&d.id, f.process)
                        })
                })
            }),
            // a direct one is always a source (Data tab, gateway); a tunnelled one when its connection is active
            remote_mcp: molecp_data::remote::endpoints(catalog).iter().any(|e| {
                !settings.module_off(&e.connection, &e.module)
                    && e.tunnel
                        .as_ref()
                        .is_none_or(|(server, _, _)| connect_ids.contains(&server.as_str()))
            }),
            // like remote MCP: a direct module is always usable, a tunnelled one when its connection is active
            api: molecp_data::api::endpoints(catalog).iter().any(|e| {
                e.module.ai != AiAccess::Off
                    && !settings.module_off(&e.connection, &e.module.name)
                    && e.tunnel
                        .as_ref()
                        .is_none_or(|(server, _, _)| connect_ids.contains(&server.as_str()))
            }),
            aws_ssm: active.iter().any(|s| s.cloud.is_some()),
        }
    }
}

/// Install command of the AWS CLI v2 and the Session Manager plugin (AWS's own packages – the distributions' `awscli`
/// is often v1 or missing).
fn aws_install(mac: bool, distro: Distro) -> String {
    if mac {
        return "brew install awscli && brew install --cask session-manager-plugin".to_owned();
    }
    if WINDOWS {
        return winget(&["Amazon.AWSCLI", "Amazon.SessionManagerPlugin"]);
    }
    let cli = "curl -fsSL \"https://awscli.amazonaws.com/awscli-exe-linux-$(uname -m).zip\" -o /tmp/awscliv2.zip \
               && unzip -q -o /tmp/awscliv2.zip -d /tmp && sudo /tmp/aws/install --update";
    let arm = std::env::consts::ARCH == "aarch64";
    let plugin = match distro {
        Distro::Apt => format!(
            "curl -fsSL https://s3.amazonaws.com/session-manager-downloads/plugin/latest/{}/session-manager-plugin.deb \
             -o /tmp/session-manager-plugin.deb && sudo dpkg -i /tmp/session-manager-plugin.deb",
            if arm { "ubuntu_arm64" } else { "ubuntu_64bit" }
        ),
        Distro::Dnf => format!(
            "sudo dnf install -y https://s3.amazonaws.com/session-manager-downloads/plugin/latest/{}/\
             session-manager-plugin.rpm",
            if arm { "linux_arm64" } else { "linux_64bit" }
        ),
        // the plugin is in the AUR only
        Distro::Pacman => {
            return "sudo pacman -S --needed aws-cli-v2 && yay -S aws-session-manager-plugin".to_owned();
        }
    };
    format!("{cli} && {plugin}")
}

/// The requirements of what is in use on this OS. A tool no active module needs is not listed at all (it used to be
/// listed grey as "optional", which read like something to install for a broad audience – user, 2026-12-01).
pub fn all(catalog: &Catalog, settings: &Settings, ctx: &Context) -> Vec<Requirement> {
    let mut list = needed(Usage::of(catalog, settings), settings, ctx);
    for r in &mut list {
        r.ignored = !r.installed && settings.ignored_requirements.contains(&r.id);
    }
    list
}

fn needed(usage: Usage, settings: &Settings, ctx: &Context) -> Vec<Requirement> {
    let mac = cfg!(target_os = "macos");
    let distro = Distro::detect();
    let tools = Tools::detect();

    let mut list = Vec::new();
    if mac {
        // Apple's ssh does everything but security keys (it silently ignores `*_sk` keys)
        if usage.security_key {
            list.push(Requirement::new(
                "openssh",
                "OpenSSH (Homebrew)",
                "logins with a security key",
                tools.ssh_supports_security_keys(),
                Some(MAC_OPENSSH.into()),
            ));
        }
    } else {
        if usage.ssh {
            let mut openssh = Requirement::new(
                "openssh",
                "OpenSSH client",
                if WINDOWS {
                    "tunnels, terminal and the file browser"
                } else {
                    "tunnels, terminal, mounts and the file browser"
                },
                tools.ssh.exists(),
                // Windows 10 ships 8.1 (older than MIN_OPENSSH, no security keys) – the Win32-OpenSSH package is
                // current and comes first in `Tools::detect`
                Some(if WINDOWS {
                    winget(&["Microsoft.OpenSSH.Preview"])
                } else {
                    distro.install("openssh-client", "openssh-clients", "openssh")
                }),
            );
            if let Some(version) = openssh_version(&tools.ssh)
                && version < molecp_ssh::askpass::MIN_OPENSSH
            {
                // ADR 0046: without the "(user@host)" mark a server could imitate ssh's own passphrase/password prompt
                openssh.installed = false;
                openssh.detail = Some(format!(
                    "OpenSSH {}.{} is older than {}.{} – a server could imitate its passphrase and password prompts; \
                     update the system",
                    version.0,
                    version.1,
                    molecp_ssh::askpass::MIN_OPENSSH.0,
                    molecp_ssh::askpass::MIN_OPENSSH.1
                ));
            }
            list.push(openssh);
        }
        // Windows: Win32-OpenSSH talks to the key through Windows' own WebAuthn – nothing to install
        if usage.security_key && !WINDOWS {
            let mut udev = Requirement::new(
                "fido",
                "Security key access (libfido2)",
                "logins with a security key and the PIN retry check",
                fido_udev_rules() && super::pin_retries::tool().is_some(),
                Some(distro.install("libfido2-1 fido2-tools", "libfido2 fido2-tools", "libfido2")),
            );
            if fido_udev_rules() && super::pin_retries::tool().is_none() {
                udev.detail = Some("device access works, fido2-token (PIN retries) is missing".into());
            }
            list.push(udev);
        }
    }
    // Windows: SSHFS-Win (a Cygwin sshfs) on WinFsp (ADR 0064 addendum 2026-12-14)
    if usage.mount {
        let sshfs = Tools::sshfs(&settings.sshfs_path).is_some();
        let fuse = fuse_installed();
        let mut sshfs_item = Requirement::new(
            "sshfs",
            if mac {
                "sshfs + FUSE-T"
            } else if WINDOWS {
                "SSHFS-Win + WinFsp"
            } else {
                "sshfs + FUSE 3"
            },
            if mac {
                "SFTP mounts in Finder (the file browser works without)"
            } else if WINDOWS {
                "SFTP mounts in File Explorer (the file browser works without)"
            } else {
                "SFTP mounts (the file browser works without)"
            },
            sshfs && fuse,
            Some(sshfs_install()),
        );
        if sshfs && !fuse {
            sshfs_item.detail = Some(
                if mac {
                    "sshfs found, but neither FUSE-T nor macFUSE"
                } else if WINDOWS {
                    "SSHFS-Win found, but not WinFsp"
                } else {
                    "sshfs found, but no fusermount"
                }
                .into(),
            );
        }
        list.push(sshfs_item);
    }
    if usage.mysql || usage.mariadb {
        // one client for both (ADR 0051) – MariaDB's install command only when no MySQL database needs one
        let (name, feature, engine) = match (usage.mysql, usage.mariadb) {
            (true, true) => (
                "MySQL / MariaDB client",
                "Data tab and MCP: MySQL and MariaDB queries",
                DatabaseEngine::Mysql,
            ),
            (false, _) => (
                "MariaDB client",
                "Data tab and MCP: MariaDB queries",
                DatabaseEngine::Mariadb,
            ),
            (true, false) => ("MySQL client", "Data tab and MCP: MySQL queries", DatabaseEngine::Mysql),
        };
        let mut item = Requirement::new(
            "mysql",
            name,
            feature,
            molecp_data::db::client_path(engine, &settings.mysql_path).is_some(),
            Some(client_install(engine)),
        );
        if !item.installed {
            item.note = client_install_note(engine);
        }
        list.push(item);
    }
    if usage.postgresql {
        let mut item = Requirement::new(
            "psql",
            "PostgreSQL client",
            "Data tab and MCP: PostgreSQL queries",
            molecp_data::db::client_path(DatabaseEngine::Postgresql, &settings.psql_path).is_some(),
            Some(client_install(DatabaseEngine::Postgresql)),
        );
        if !item.installed {
            item.note = client_install_note(DatabaseEngine::Postgresql);
        }
        list.push(item);
    }
    if usage.clickhouse {
        let mut item = Requirement::new(
            "clickhouse",
            "ClickHouse client",
            "Data tab and MCP: ClickHouse queries",
            molecp_data::db::client_path(DatabaseEngine::Clickhouse, &settings.clickhouse_path).is_some(),
            Some(client_install(DatabaseEngine::Clickhouse)),
        );
        if !item.installed {
            item.note = client_install_note(DatabaseEngine::Clickhouse);
        }
        list.push(item);
    }
    if usage.mongodb {
        let mut item = Requirement::new(
            "mongosh",
            "MongoDB Shell",
            "Data tab and MCP: MongoDB requests",
            molecp_data::db::client_path(DatabaseEngine::Mongodb, &settings.mongosh_path).is_some(),
            Some(client_install(DatabaseEngine::Mongodb)),
        );
        if !item.installed {
            item.note = client_install_note(DatabaseEngine::Mongodb);
        }
        list.push(item);
    }
    if usage.redis {
        let mut item = Requirement::new(
            "redis-cli",
            "Redis client",
            "Data tab and MCP: Redis commands with TLS",
            molecp_data::db::client_path(DatabaseEngine::Redis, &settings.redis_cli_path).is_some(),
            Some(client_install(DatabaseEngine::Redis)),
        );
        if !item.installed {
            item.note = client_install_note(DatabaseEngine::Redis);
        }
        list.push(item);
    }
    if usage.sqlite_local {
        list.push(Requirement::new(
            "sqlite",
            "sqlite3",
            "SQLite databases read on this computer",
            molecp_data::db::client_path(DatabaseEngine::Sqlite, &settings.sqlite_path).is_some(),
            Some(client_install(DatabaseEngine::Sqlite)),
        ));
    }
    // remote MCP servers (ADR 0034) and the update check (ADR 0057): curl is the HTTP transport – macOS ships it,
    // Linux has it in most installs
    // and Monitor (ADR 0058)
    let update_check = settings.update_check && crate::commands::update_check_in_build();
    if usage.remote_mcp
        || usage.api
        || usage.clickhouse_http
        || usage.elasticsearch
        || update_check
        || settings.monitor_enabled
    {
        let mut uses = Vec::new();
        if usage.elasticsearch {
            uses.push("Elasticsearch (Data tab and MCP)");
        }
        if usage.clickhouse_http {
            uses.push("ClickHouse over HTTP (Data tab and MCP)");
        }
        if usage.remote_mcp {
            uses.push("remote MCP servers (gateway for AI assistants)");
        }
        if usage.api {
            uses.push("API modules (calls for AI assistants)");
        }
        if settings.monitor_enabled {
            uses.push("Monitor (web page checks)");
        }
        if update_check {
            uses.push(if uses.is_empty() {
                "update check (Settings → General)"
            } else {
                "update check"
            });
        }
        list.push(Requirement::new(
            "curl",
            "curl",
            &uses.join(", "),
            Tools::curl().is_some(),
            Some(if mac {
                "brew install curl".to_owned()
            } else if WINDOWS {
                winget(&["cURL.cURL"])
            } else {
                distro.install("curl", "curl", "curl")
            }),
        ));
    }
    // `cloud: aws-ssm` connections (ADR 0047): the AWS CLI starts the session, it needs the Session Manager plugin
    if usage.aws_ssm {
        let aws = molecp_engine::config::aws_cli().is_some();
        let ssm_plugin = molecp_engine::config::ssm_plugin().is_some();
        let mut aws_item = Requirement::new(
            "aws-ssm",
            "AWS CLI + Session Manager plugin",
            "connections through AWS Session Manager (cloud: aws-ssm)",
            aws && ssm_plugin,
            Some(aws_install(mac, distro)),
        );
        if aws != ssm_plugin {
            aws_item.detail = Some(
                if aws {
                    "AWS CLI found, but not the Session Manager plugin"
                } else {
                    "Session Manager plugin found, but not the AWS CLI"
                }
                .to_owned(),
            );
        }
        aws_item.note =
            Some("Log in once in a terminal (aws sso login / aws configure) – MoleCP uses that login.".into());
        list.push(aws_item);
    }
    // Linux only: Windows has its tray and the Credential Manager built in
    if !mac && !WINDOWS {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_ascii_uppercase();
        if desktop.contains("GNOME") && settings.menu_bar_enabled {
            let mut tray = Requirement::new(
                "appindicator",
                "GNOME AppIndicator extension",
                "the tray icon (the main window works without)",
                gnome_appindicator(),
                Some(distro.install(
                    "gnome-shell-extension-appindicator",
                    "gnome-shell-extension-appindicator",
                    "gnome-shell-extension-appindicator",
                )),
            );
            tray.note = Some("Enable it in the Extensions app afterwards and log in again.".into());
            list.push(tray);
        }
        // passwords, PINs, database logins, OAuth tokens of remote MCP servers and API logins live in it
        if usage.ssh || usage.remote_mcp || usage.api {
            let mut store = Requirement::new(
                "secretService",
                "Secret Service (GNOME Keyring / KWallet)",
                "saving passphrases, PIN and passwords (without it they are kept only until the app quits)",
                ctx.secret_store,
                Some(distro.install("gnome-keyring", "gnome-keyring", "gnome-keyring")),
            );
            store.detail =
                (!ctx.secret_store).then(|| "no Secret Service running – KDE: enable KWallet's Secret Service".into());
            list.push(store);
        }
    }
    list.extend(mcp_clients(settings, ctx));
    // Homebrew only when something above is installed with it and still missing
    if mac
        && list
            .iter()
            .any(|r| !r.installed && r.command.as_deref().is_some_and(|c| c.starts_with("brew ")))
    {
        let brew = any_exists(&["/opt/homebrew/bin/brew".into(), "/usr/local/bin/brew".into()]);
        list.insert(
            0,
            Requirement::new(
                "brew",
                "Homebrew",
                "installs the tools below",
                brew,
                Some(MAC_BREW_INSTALL.into()),
            ),
        );
    }
    list
}

/// MCP registrations: only while MCP is on, and only for assistants installed on this computer – other assistants
/// get the entry to add by hand in AI Assistants → Access.
fn mcp_clients(settings: &Settings, ctx: &Context) -> Vec<Requirement> {
    let mut list = Vec::new();
    if !settings.mcp_enabled {
        return list;
    }
    for client in Client::ALL.into_iter().filter(|c| c.installed()) {
        let status = client.status(&ctx.mcp_binary);
        let command = (client.setup() == Setup::Command)
            .then(|| client.command(&ctx.mcp_binary))
            .flatten();
        let mut item = Requirement::new(
            client.id(),
            &format!("MCP in {}", client.name()),
            &format!("{}: access to this app", client.name()),
            status == Status::Registered,
            command.clone(),
        );
        item.detail = status_text(status);
        if command.is_none() {
            item.action_title = Some(format!("Add to {}", client.name()));
        }
        item.note =
            ctx.client_messages.get(client.id()).cloned().or_else(|| {
                (client == Client::OpenCode && status != Status::Registered).then(|| OPENCODE_HINT.to_owned())
            });
        list.push(item);
    }
    list
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn winget_commands_run_in_windows_powershell() {
        assert_eq!(
            winget(&["Amazon.AWSCLI", "Amazon.SessionManagerPlugin"]),
            "winget install --exact --id Amazon.AWSCLI; winget install --exact --id Amazon.SessionManagerPlugin"
        );
    }

    #[test]
    fn distro_commands() {
        assert_eq!(
            Distro::Apt.install("sshfs fuse3", "x", "y"),
            "sudo apt install sshfs fuse3"
        );
        assert_eq!(
            Distro::Dnf.install("x", "fuse-sshfs fuse3", "y"),
            "sudo dnf install fuse-sshfs fuse3"
        );
        assert_eq!(
            Distro::Pacman.install("x", "y", "sshfs fuse3"),
            "sudo pacman -S --needed sshfs fuse3"
        );
    }

    const YAML: &str = "- name: jump\n  group: g\n  host: jump.example.com\n  jump-host: yes\n  modules:\n    - type: terminal\n\
                        - name: db1\n  group: g\n  host: db1.example.com\n  via: jump\n  modules:\n\
                        \x20   - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33201\n\
                        \x20     target: 127.0.0.1:3306\n\
                        \x20   - type: mount\n      path: /srv\n      mount: srv\n\
                        - name: pg1\n  group: g\n  host: pg1.example.com\n  modules:\n\
                        \x20   - type: database\n      name: pg\n      engine: postgresql\n      local-port: 33202\n\
                        \x20     target: 127.0.0.1:5432\n";

    fn fixture() -> (Catalog, Settings) {
        let catalog = Catalog {
            servers: molecp_core::connections::servers_of(YAML).unwrap(),
            ..Catalog::default()
        };
        (catalog, Settings::with_default_login("me", ""))
    }

    #[test]
    fn nothing_is_needed_without_an_active_connection() {
        let (catalog, settings) = fixture();
        assert_eq!(Usage::of(&catalog, &settings), Usage::default());
    }

    #[test]
    fn active_modules_and_their_jump_host_count() {
        let (catalog, mut settings) = fixture();
        settings.connect_servers.insert("db1".into());
        let usage = Usage::of(&catalog, &settings);
        assert!(usage.ssh && usage.mount && usage.mysql, "{usage:?}");
        assert!(!usage.postgresql && !usage.security_key && !usage.aws_ssm && !usage.remote_mcp);
        // a database forward switched off on this computer needs no client
        settings.port_overrides.insert("db1".into(), 0);
        assert!(!Usage::of(&catalog, &settings).mysql);
        settings.connect_servers.insert("pg1".into());
        assert!(Usage::of(&catalog, &settings).postgresql);
    }

    #[test]
    fn every_item_has_a_way_to_install() {
        let ctx = Context {
            mcp_binary: "/x/molecp-cli".into(),
            secret_store: true,
            client_messages: std::collections::BTreeMap::new(),
        };
        let everything = Usage {
            ssh: true,
            security_key: true,
            mount: true,
            mysql: true,
            mariadb: true,
            postgresql: true,
            clickhouse: true,
            clickhouse_http: true,
            elasticsearch: true,
            mongodb: true,
            redis: true,
            sqlite_local: true,
            remote_mcp: true,
            api: true,
            aws_ssm: true,
        };
        for item in needed(everything, &Settings::default(), &ctx) {
            // Windows: ClickHouse and Redis have no client package – their note says so instead (ADR 0064)
            let explained = WINDOWS && item.note.is_some();
            assert!(
                item.command.is_some() || item.action_title.is_some() || explained,
                "{}",
                item.id
            );
        }
    }
}
