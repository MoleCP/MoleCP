//! Where the engine writes (control sockets, logs, scripts), which binaries it starts and how connections share a
//! login. Everything comes from [`EngineConfig`], so tests can point the engine at a temp dir and a local sshd –
//! they must never touch the user's real runtime / log folders or the running app.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How tunnels, terminals, mounts and browsers log in (ADR 0028, `.ai/rules/25-rust.md`).
///
/// Belongs to `molecp-platform` (`SessionStrategy`) once it exists there – kept here so the engine compiles without
/// editing another crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStrategy {
    /// One pre-authenticated `ControlMaster` per alias (`ssh -f -N`, `ControlPersist`) – macOS and Linux.
    ControlMaster,
    /// Every connection logs in on its own (Win32-OpenSSH has no multiplexing). Code must work without a master.
    Direct,
}

impl SessionStrategy {
    pub fn for_this_os() -> Self {
        if cfg!(windows) {
            Self::Direct
        } else {
            Self::ControlMaster
        }
    }
}

/// Files of the engine (folder and sockets named `molecp` / `molecp-*`, ADR 0041).
#[derive(Debug, Clone)]
pub struct EnginePaths {
    /// `connections.conf`, `cm-*` control sockets, terminal scripts, short-lived batch / test-login files
    /// (`paths::app_runtime_dir`). Must not contain spaces (ssh passes `-F` unquoted to the ProxyJump command, ADR
    /// 0003) and must stay short (control socket paths ≤ 103 bytes; ssh adds a 17-char suffix while creating one).
    pub dir: PathBuf,
    /// Every `*.log` of the engine (`paths::log_dir`, 0700, created by the first log write).
    pub log_dir: PathBuf,
    /// Temporary folder for promised (dragged) and server-to-server copied files.
    pub drag_dir: PathBuf,
    /// Where a double-clicked remote file is downloaded.
    pub downloads: PathBuf,
}

impl Default for EnginePaths {
    fn default() -> Self {
        Self {
            dir: molecp_platform::paths::app_runtime_dir(),
            log_dir: molecp_platform::paths::log_dir(),
            drag_dir: std::env::temp_dir().join("molecp-drag"),
            downloads: molecp_platform::paths::home().join("Downloads"),
        }
    }
}

impl EnginePaths {
    /// All files below `dir` (tests).
    pub fn at(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            log_dir: dir.join("log"),
            drag_dir: dir.join("drag"),
            downloads: dir.join("downloads"),
        }
    }

    /// App-internal ssh config rendered from the current settings before every ssh start (ADR 0003).
    pub fn config_file(&self) -> PathBuf {
        self.dir.join("connections.conf")
    }

    pub fn control_path(&self, alias: &str) -> PathBuf {
        self.dir.join(format!("cm-{alias}"))
    }

    pub fn log_dir(&self) -> PathBuf {
        self.log_dir.clone()
    }

    /// `<log folder>/<name>` – every log file of the engine goes through here.
    pub fn log_file(&self, name: &str) -> PathBuf {
        self.log_dir.join(name)
    }

    pub fn tunnel_log(&self, id: &str) -> PathBuf {
        self.log_file(&format!("tunnel-{id}.log"))
    }

    pub fn session_log(&self, alias: &str) -> PathBuf {
        self.log_file(&format!("session-{alias}.log"))
    }

    pub fn mount_log(&self, id: &str) -> PathBuf {
        self.log_file(&format!("mount-{id}.log"))
    }

    pub fn browse_log(&self, id: &str) -> PathBuf {
        self.log_file(&format!("browse-{id}.log"))
    }

    pub fn upload_log(&self, id: &str) -> PathBuf {
        self.log_file(&format!("upload-{id}.log"))
    }

    /// Any other file next to the config (`upload-<id>.batch`, `test-login.conf`, …) – logs use `log_file`.
    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

/// External programs.
#[derive(Debug, Clone)]
pub struct Tools {
    /// OpenSSH client. macOS: Homebrew first – Apple's `/usr/bin/ssh` silently ignores `*_sk` keys (ADR 0002).
    pub ssh: PathBuf,
    /// `sftp` next to `ssh` (same OpenSSH build).
    pub sftp: PathBuf,
    /// `scp` next to `ssh` – SCP file sources (ADR 0037).
    pub scp: PathBuf,
}

impl Tools {
    /// Detects the tools now – call it again when needed (`brew install openssh` without restarting the app).
    pub fn detect() -> Self {
        let ssh = ["/opt/homebrew/bin/ssh", "/usr/local/bin/ssh", "/usr/bin/ssh"]
            .iter()
            .map(PathBuf::from)
            .find(|p| is_executable(p))
            .unwrap_or_else(|| PathBuf::from("/usr/bin/ssh"));
        Self::with_ssh(ssh)
    }

    pub fn with_ssh(ssh: PathBuf) -> Self {
        let sftp = ssh.with_file_name("sftp");
        let scp = ssh.with_file_name("scp");
        Self { ssh, sftp, scp }
    }

    /// Apple's ssh has no `SecurityKeyProvider`; Linux distributions build OpenSSH with FIDO support.
    pub fn ssh_supports_security_keys(&self) -> bool {
        !(cfg!(target_os = "macos") && self.ssh == Path::new("/usr/bin/ssh"))
    }

    /// `curl` – the HTTP transport of remote MCP servers (ADR 0034; macOS ships it, Linux: distribution package).
    pub fn curl() -> Option<PathBuf> {
        [
            "/usr/bin/curl",
            "/opt/homebrew/opt/curl/bin/curl",
            "/usr/local/bin/curl",
            "/bin/curl",
        ]
        .iter()
        .map(PathBuf::from)
        .find(|p| is_executable(p))
    }

    /// sshfs from the settings, else the usual install locations (macFUSE / FUSE-T / distribution package).
    pub fn sshfs(configured: &str) -> Option<PathBuf> {
        let configured = configured.trim();
        if !configured.is_empty() {
            let path = molecp_platform::paths::expand_tilde(configured);
            return is_executable(&path).then_some(path);
        }
        ["/usr/local/bin/sshfs", "/opt/homebrew/bin/sshfs", "/usr/bin/sshfs"]
            .iter()
            .map(PathBuf::from)
            .find(|p| is_executable(p))
    }
}

pub(crate) fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        std::fs::metadata(path).is_ok_and(|m| m.is_file())
    }
}

/// Intervals of the background loops (shorter in tests).
#[derive(Debug, Clone, Copy)]
pub struct Timings {
    /// A dropped tunnel waits this long before reconnecting/notifying (a network change wins meanwhile, drops of a
    /// sleep become one notification) – 6 s by default (ADR 0020).
    pub drop_delay: Duration,
    /// Masters end on their own (`ControlPersist`, network loss): socket check interval (3 s).
    pub master_poll: Duration,
    /// Mount table poll (3 s).
    pub mount_poll: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Self {
            drop_delay: Duration::from_secs(6),
            master_poll: Duration::from_secs(3),
            mount_poll: Duration::from_secs(3),
        }
    }
}

/// Decides whether a key file is a security key (`.pub` starts with `sk-`, fallback name `*_sk`).
pub type SecurityKeyCheck = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Everything the engine needs besides settings and servers.
#[derive(Clone)]
pub struct EngineConfig {
    pub paths: EnginePaths,
    pub tools: Tools,
    pub strategy: SessionStrategy,
    pub is_security_key: SecurityKeyCheck,
    pub timings: Timings,
}

impl fmt::Debug for EngineConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EngineConfig")
            .field("paths", &self.paths)
            .field("tools", &self.tools)
            .field("strategy", &self.strategy)
            .field("timings", &self.timings)
            .finish_non_exhaustive()
    }
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            paths: EnginePaths::default(),
            tools: Tools::detect(),
            strategy: SessionStrategy::for_this_os(),
            is_security_key: Arc::new(molecp_platform::fido::is_security_key_identity),
            timings: Timings::default(),
        }
    }
}

impl EngineConfig {
    /// Test setup: everything below `dir`, no security keys.
    pub fn for_tests(dir: &Path, ssh: PathBuf) -> Self {
        Self {
            paths: EnginePaths::at(dir),
            tools: Tools::with_ssh(ssh),
            strategy: SessionStrategy::ControlMaster,
            is_security_key: Arc::new(|_| false),
            timings: Timings {
                drop_delay: Duration::from_millis(300),
                master_poll: Duration::from_millis(300),
                mount_poll: Duration::from_millis(300),
            },
        }
    }
}
