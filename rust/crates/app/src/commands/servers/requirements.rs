//! Settings → Requirements (macOS and the Linux packages of ADR 0028): which external tools a
//! feature needs, whether they are installed, and the install command to copy. The app never runs a package manager
//! itself (brew/apt may ask for the admin password and take a while).

use std::path::{Path, PathBuf};

use molecp_core::models::DatabaseEngine;
use molecp_data::registration::{self, Status};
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
    /// Missing, but the feature is not in use (shown grey instead of orange).
    pub optional: bool,
    pub command: Option<String>,
    pub detail: Option<String>,
    /// Instead of copying a command: a button that sets it up (`requirement_action`).
    pub action_title: Option<String>,
    pub note: Option<String>,
}

impl Requirement {
    fn new(id: &str, name: &str, feature: &str, installed: bool, optional: bool, command: Option<String>) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            feature: feature.to_owned(),
            installed,
            optional,
            command,
            detail: None,
            action_title: None,
            note: None,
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
const MAC_CLAUDE: &str = "brew install --cask claude-code";
const LINUX_CLAUDE: &str = "curl -fsSL https://claude.ai/install.sh | bash";

/// Install command of sshfs (Settings → SFTP "not found").
pub fn sshfs_install() -> String {
    if cfg!(target_os = "macos") {
        MAC_SSHFS.to_owned()
    } else {
        Distro::detect().install("sshfs fuse3", "fuse-sshfs fuse3", "sshfs fuse3")
    }
}

/// Install command of a database client.
pub fn client_install(engine: DatabaseEngine) -> String {
    if cfg!(target_os = "macos") {
        molecp_data::db::install_hint(engine).to_owned()
    } else {
        let d = Distro::detect();
        match engine {
            DatabaseEngine::Mysql => d.install("default-mysql-client", "mariadb", "mariadb-clients"),
            DatabaseEngine::Postgresql => d.install("postgresql-client", "postgresql", "postgresql"),
        }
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

fn claude_installed() -> bool {
    let home = molecp_platform::paths::home();
    any_exists(&[
        PathBuf::from("/opt/homebrew/bin/claude"),
        PathBuf::from("/usr/local/bin/claude"),
        PathBuf::from("/usr/bin/claude"),
        home.join(".local/bin/claude"),
        home.join(".claude/local/claude"),
    ])
}

/// macFUSE or FUSE-T (macOS) / fusermount (Linux) – sshfs needs one of them.
fn fuse_installed() -> bool {
    if cfg!(target_os = "macos") {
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
    pub claude_desktop_message: Option<String>,
    pub opencode_message: Option<String>,
}

/// Shown when setting up OpenCode (any model provider can be chosen there): what MoleCP answers goes to that
/// provider. General wording – MoleCP is not only used at work (user, 2026-12-01, translated).
pub const OPENCODE_HINT: &str = "OpenCode works with the model provider you choose there: whatever MoleCP answers \
     (query results, file contents) is sent to that provider – choose one you are fine sharing this data with.";

/// Outdated: the entry points to another app location (the app was moved or replaced).
fn status_text(status: Status) -> Option<String> {
    (status == Status::Outdated).then(|| "outdated (the app moved) – set up again".to_owned())
}

/// A security key is in use: the default identity is one, or a selectable server (or its mount endpoint, or a jump host
/// in between) logs in with one – through its own key, an assigned identity or the default (ADR 0030).
fn uses_security_key(catalog: &Catalog, settings: &Settings) -> bool {
    let view = View::new(catalog, settings);
    let is_sk = |key: &str| molecp_platform::fido::is_security_key_identity(key);
    view.identity_file().is_some_and(|key| is_sk(&key))
        || catalog.selectable().any(|s| {
            view.uses_security_key(&s.id, &is_sk)
                || (s.sftp.is_some() && view.uses_security_key(&s.sftp_alias(), &is_sk))
        })
}

/// Install command of the AWS CLI v2 and the Session Manager plugin (AWS's own packages – the distributions' `awscli`
/// is often v1 or missing).
fn aws_install(mac: bool, distro: Distro) -> String {
    if mac {
        return "brew install awscli && brew install --cask session-manager-plugin".to_owned();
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

/// All requirements for this OS.
pub fn all(catalog: &Catalog, settings: &Settings, ctx: &Context) -> Vec<Requirement> {
    let mac = cfg!(target_os = "macos");
    let distro = Distro::detect();
    let security_key = uses_security_key(catalog, settings);
    let has_sftp = catalog.selectable().any(|s| s.sftp.is_some());
    let has_engine = |e: DatabaseEngine| {
        catalog
            .selectable()
            .any(|s| s.forwards.iter().any(|f| f.engine() == Some(e)))
    };
    let sshfs = Tools::sshfs(&settings.sshfs_path).is_some();
    let fuse = fuse_installed();
    let mysql = molecp_data::db::client_path(DatabaseEngine::Mysql, &settings.mysql_path).is_some();
    let psql = molecp_data::db::client_path(DatabaseEngine::Postgresql, &settings.psql_path).is_some();
    let claude = claude_installed();
    let tools = Tools::detect();

    let mut list = Vec::new();
    if mac {
        let brew = any_exists(&["/opt/homebrew/bin/brew".into(), "/usr/local/bin/brew".into()]);
        list.push(Requirement::new(
            "brew",
            "Homebrew",
            "installs everything below",
            brew,
            false,
            Some(MAC_BREW_INSTALL.into()),
        ));
        list.push(Requirement::new(
            "openssh",
            "OpenSSH (Homebrew)",
            "tunnels, terminal and mounts with a security key",
            tools.ssh_supports_security_keys(),
            !security_key,
            Some(MAC_OPENSSH.into()),
        ));
    } else {
        let mut openssh = Requirement::new(
            "openssh",
            "OpenSSH client",
            "tunnels, terminal, mounts and the file browser",
            tools.ssh.exists(),
            false,
            Some(distro.install("openssh-client", "openssh-clients", "openssh")),
        );
        if let Some(version) = openssh_version(&tools.ssh)
            && version < molecp_ssh::askpass::MIN_OPENSSH
        {
            // ADR 0046: without the "(user@host)" mark a server could imitate ssh's own passphrase/password prompt
            openssh.installed = false;
            openssh.detail = Some(format!(
                "OpenSSH {}.{} is older than {}.{} – a server could imitate its passphrase and password prompts;                  update the system",
                version.0,
                version.1,
                molecp_ssh::askpass::MIN_OPENSSH.0,
                molecp_ssh::askpass::MIN_OPENSSH.1
            ));
        }
        list.push(openssh);
        let mut udev = Requirement::new(
            "fido",
            "Security key access (libfido2)",
            "logins with a security key and the PIN retry check",
            fido_udev_rules() && super::pin_retries::tool().is_some(),
            !security_key,
            Some(distro.install("libfido2-1 fido2-tools", "libfido2 fido2-tools", "libfido2")),
        );
        if fido_udev_rules() && super::pin_retries::tool().is_none() {
            udev.detail = Some("device access works, fido2-token (PIN retries) is missing".into());
        }
        list.push(udev);
    }
    let mut sshfs_item = Requirement::new(
        "sshfs",
        if mac { "sshfs + FUSE-T" } else { "sshfs + FUSE 3" },
        if mac {
            "SFTP mounts in Finder (the file browser works without)"
        } else {
            "SFTP mounts (the file browser works without)"
        },
        sshfs && fuse,
        !has_sftp,
        Some(sshfs_install()),
    );
    if sshfs && !fuse {
        sshfs_item.detail = Some(
            if mac {
                "sshfs found, but neither FUSE-T nor macFUSE"
            } else {
                "sshfs found, but no fusermount"
            }
            .into(),
        );
    }
    list.push(sshfs_item);
    list.push(Requirement::new(
        "mysql",
        "MySQL client",
        "Data tab and MCP: MySQL queries",
        mysql,
        !has_engine(DatabaseEngine::Mysql),
        Some(client_install(DatabaseEngine::Mysql)),
    ));
    list.push(Requirement::new(
        "psql",
        "PostgreSQL client",
        "Data tab and MCP: PostgreSQL queries",
        psql,
        !has_engine(DatabaseEngine::Postgresql),
        Some(client_install(DatabaseEngine::Postgresql)),
    ));
    // remote MCP servers (ADR 0034): curl is the HTTP transport – macOS ships it, Linux has it in most installs
    let has_remote_mcp = !molecp_data::remote::endpoints(catalog).is_empty();
    list.push(Requirement::new(
        "curl",
        "curl",
        "remote MCP servers (gateway for AI assistants)",
        Tools::curl().is_some(),
        !has_remote_mcp,
        Some(if mac {
            "brew install curl".to_owned()
        } else {
            distro.install("curl", "curl", "curl")
        }),
    ));
    // `cloud: aws-ssm` connections (ADR 0047): the AWS CLI starts the session, it needs the Session Manager plugin
    let has_aws_ssm = catalog.selectable().any(|s| s.cloud.is_some());
    let aws = molecp_engine::config::aws_cli().is_some();
    let ssm_plugin = molecp_engine::config::ssm_plugin().is_some();
    let mut aws_item = Requirement::new(
        "aws-ssm",
        "AWS CLI + Session Manager plugin",
        "connections through AWS Session Manager (cloud: aws-ssm)",
        aws && ssm_plugin,
        !has_aws_ssm,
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
    aws_item.note = Some("Log in once in a terminal (aws sso login / aws configure) – MoleCP uses that login.".into());
    list.push(aws_item);
    if !mac {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_ascii_uppercase();
        if desktop.contains("GNOME") {
            let mut tray = Requirement::new(
                "appindicator",
                "GNOME AppIndicator extension",
                "the tray icon (the main window works without)",
                gnome_appindicator(),
                !settings.menu_bar_enabled,
                Some(distro.install(
                    "gnome-shell-extension-appindicator",
                    "gnome-shell-extension-appindicator",
                    "gnome-shell-extension-appindicator",
                )),
            );
            tray.note = Some("Enable it in the Extensions app afterwards and log in again.".into());
            list.push(tray);
        }
        let mut store = Requirement::new(
            "secretService",
            "Secret Service (GNOME Keyring / KWallet)",
            "saving passphrases, PIN and passwords (without it they are kept only until the app quits)",
            ctx.secret_store,
            false,
            Some(distro.install("gnome-keyring", "gnome-keyring", "gnome-keyring")),
        );
        store.detail =
            (!ctx.secret_store).then(|| "no Secret Service running – KDE: enable KWallet's Secret Service".into());
        list.push(store);
    }
    list.push(Requirement::new(
        "claude",
        "Claude Code",
        "MCP: setting up Claude Code",
        claude,
        !settings.mcp_enabled,
        Some(if mac { MAC_CLAUDE } else { LINUX_CLAUDE }.into()),
    ));
    let code_entries = registration::Entries::read(&registration::claude_code_config());
    let code = code_entries.status(&ctx.mcp_binary);
    let mut mcp = Requirement::new(
        "mcp",
        "MCP in Claude Code",
        "Claude Code: access to this app",
        code == Status::Registered,
        !settings.mcp_enabled || !claude,
        Some(registration::command(&ctx.mcp_binary, &code_entries)),
    );
    mcp.detail = status_text(code);
    list.push(mcp);
    if registration::claude_desktop_installed() {
        let status = registration::status_in(&registration::claude_desktop_config(), &ctx.mcp_binary);
        let mut item = Requirement::new(
            "claudeDesktop",
            "MCP in Claude Desktop",
            "Claude chat app: access to this app",
            status == Status::Registered,
            !settings.mcp_enabled,
            None,
        );
        item.detail = (status == Status::Outdated).then(|| "outdated (the app moved) – add again".into());
        item.action_title = Some("Add to Claude Desktop".into());
        item.note.clone_from(&ctx.claude_desktop_message);
        list.push(item);
    }
    if registration::cursor_installed() {
        let status = registration::status_in(&registration::cursor_config(), &ctx.mcp_binary);
        let mut item = Requirement::new(
            "cursor",
            "MCP in Grok Build (Cursor)",
            "Grok Build (Cursor): access to this app",
            status == Status::Registered,
            !settings.mcp_enabled,
            None,
        );
        item.detail = (status == Status::Outdated).then(|| "outdated (the app moved) – add again".into());
        item.action_title = Some("Add to Grok Build".into());
        list.push(item);
    }
    if registration::opencode_installed() {
        let status = registration::opencode_status(&ctx.mcp_binary);
        let mut item = Requirement::new(
            "opencode",
            "MCP in OpenCode",
            "OpenCode: access to this app",
            status == Status::Registered,
            !settings.mcp_enabled,
            None,
        );
        item.detail = (status == Status::Outdated).then(|| "outdated (the app moved) – add again".into());
        item.action_title = Some("Add to OpenCode".into());
        item.note = ctx
            .opencode_message
            .clone()
            .or_else(|| (status != Status::Registered).then(|| OPENCODE_HINT.to_owned()));
        list.push(item);
    }
    list
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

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

    #[test]
    fn every_item_has_a_way_to_install() {
        let ctx = Context {
            mcp_binary: "/x/molecp-cli".into(),
            secret_store: true,
            claude_desktop_message: None,
            opencode_message: None,
        };
        for item in all(&Catalog::default(), &Settings::default(), &ctx) {
            assert!(item.command.is_some() || item.action_title.is_some(), "{}", item.id);
        }
    }
}
