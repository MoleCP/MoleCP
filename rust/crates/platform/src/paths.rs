//! Where the app reads and writes files, per OS (folders and sockets named `molecp` / `molecp-*`).

use std::path::{Path, PathBuf};

/// The user's home folder (`$HOME`; Windows `%USERPROFILE%`, where Win32-OpenSSH looks for `.ssh`).
pub fn home() -> PathBuf {
    #[cfg(windows)]
    let var = "USERPROFILE";
    #[cfg(not(windows))]
    let var = "HOME";
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// Windows (ADR 0064): every app folder lives below `%LOCALAPPDATA%\MoleCP` – never `%APPDATA%` (roaming): a roaming
/// `secrets.bin` would reach a computer whose Credential Manager has no master key.
#[cfg(windows)]
fn windows_base() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map_or_else(|| home().join("AppData").join("Local"), PathBuf::from)
        .join("MoleCP")
}

pub fn ssh_dir() -> PathBuf {
    home().join(".ssh")
}

/// `~/.ssh/conf.d/generated-servers.conf` – the optional SSH export.
pub fn generated_config() -> PathBuf {
    ssh_dir().join("conf.d").join("generated-servers.conf")
}

/// The app's ssh working folder (ADR 0041): `connections.conf`, the `cm-*` control sockets, terminal scripts and
/// short-lived batch / test-login files. It must have no spaces (ssh passes `-F` unquoted to the ProxyJump command)
/// and stay short (a control socket path is ≤ 103 bytes and ssh adds 17 characters while creating it), and it may be
/// volatile – the engine writes `connections.conf` before every ssh start. Linux: the user's runtime folder
/// (`/run/user/<uid>/molecp`, emptied at logout – masters end with the session anyway); macOS:
/// `~/Library/Caches/MoleCP` (`Application Support` has a space, `$TMPDIR` is too long for sockets).
pub fn app_runtime_dir() -> PathBuf {
    #[cfg(windows)]
    {
        windows_base().join("Run")
    }
    #[cfg(target_os = "macos")]
    {
        home().join("Library/Caches/MoleCP")
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let base = crate::peer::user_runtime_dir();
        if base.starts_with("/tmp") {
            base // already the app's own `/tmp/molecp-<uid>`
        } else {
            base.join("molecp")
        }
    }
}

/// The folder of the app's short-lived download folders (`molecp-drag`, `molecp-files-<pid>`). macOS and Windows: the
/// temp folder, which is this user's own there. Linux: `/tmp` is shared by every user – a fixed name there could be
/// created first by another user, who then reads or swaps the downloaded server files (audit 2026-12-15) – so the
/// app runtime folder instead.
pub fn temp_work_dir() -> PathBuf {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        app_runtime_dir()
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        std::env::temp_dir()
    }
}

/// The `-F` argument for ssh. ssh passes it unquoted to the ProxyJump child, so a path with a space breaks every
/// login behind a jump host ("Can't open user config file …\\spike", Win32-OpenSSH 9.5 as on Unix – spike 2026-12-13).
/// Unix paths of the app have no space (ADR 0041). Windows: `%LOCALAPPDATA%\MoleCP\Run` has one when the user name
/// has one – a file in the run folder becomes its bare name (every external tool starts there,
/// `command::command`), any other path its 8.3 short form; without one the path stays and ssh reports the problem.
pub fn ssh_config_arg(config: &Path) -> String {
    #[cfg(windows)]
    if config.to_string_lossy().contains(' ') {
        if config.parent() == Some(app_runtime_dir().as_path())
            && let Some(name) = config.file_name()
        {
            return name.to_string_lossy().into_owned();
        }
        if let Some(short) = crate::ffi::windows::short_path(config) {
            return short.to_string_lossy().into_owned();
        }
    }
    config.to_string_lossy().into_owned()
}

/// Log folder (ADR 0041): macOS `~/Library/Logs/MoleCP` (where Console looks), Linux `$XDG_STATE_HOME/molecp/log`
/// (`~/.local/state`).
pub fn log_dir() -> PathBuf {
    #[cfg(windows)]
    return windows_base().join("Logs");
    #[allow(unreachable_code)]
    if cfg!(target_os = "macos") {
        home().join("Library/Logs/MoleCP")
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .filter(|v| !v.is_empty())
            .map_or_else(|| home().join(".local/state"), PathBuf::from)
            .join("molecp/log")
    }
}

/// `~/.ssh/molecp/` – the folder of builds before 2026-11-29 (config, sockets, logs). Only for the one-time cleanup
/// (`Engine::clean_former_dir`) and the reset; remove when no colleague runs such a build any more.
pub fn former_app_ssh_dir() -> PathBuf {
    ssh_dir().join("molecp")
}

/// Own data folder: connections.yaml, glossary, catalog.
pub fn data_dir() -> PathBuf {
    #[cfg(windows)]
    return windows_base().join("Data");
    #[allow(unreachable_code)]
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/MoleCP")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map_or_else(|| home().join(".local/share"), PathBuf::from)
            .join("molecp")
    }
}

/// Settings file folder.
pub fn config_dir() -> PathBuf {
    if cfg!(any(target_os = "macos", windows)) {
        data_dir()
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map_or_else(|| home().join(".config"), PathBuf::from)
            .join("molecp")
    }
}

/// Where desktop apps keep their per-user settings – the folder below which other apps' config files sit (MCP
/// registration: Claude Desktop, VS Code). macOS `~/Library/Application Support`, Linux `$XDG_CONFIG_HOME` (else
/// `~/.config`), Windows `%APPDATA%` (roaming – where those apps write, not where MoleCP keeps its own files).
pub fn app_settings_root() -> PathBuf {
    #[cfg(windows)]
    return std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .map_or_else(|| home().join("AppData").join("Roaming"), PathBuf::from);
    #[allow(unreachable_code)]
    if cfg!(target_os = "macos") {
        home().join("Library").join("Application Support")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map_or_else(|| home().join(".config"), PathBuf::from)
    }
}

/// Windows: `%LOCALAPPDATA%` (programs installed per user live in `Programs` below it); `None` elsewhere.
pub fn local_app_data() -> Option<PathBuf> {
    #[cfg(windows)]
    return Some(
        std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map_or_else(|| home().join("AppData").join("Local"), PathBuf::from),
    );
    #[allow(unreachable_code)]
    None
}

/// The web view's own folders (storage, caches), named after the bundle id `local.molecp` – removed by the reset's
/// "Clear Cache & Config" (ADR 0039). macOS: `WebKit` data, caches and HTTP storage below `~/Library`; Linux (`WebKitGTK`):
/// `$XDG_DATA_HOME/local.molecp` and `$XDG_CACHE_HOME/local.molecp`.
pub fn webview_dirs() -> Vec<PathBuf> {
    const ID: &str = "local.molecp";
    #[cfg(windows)]
    {
        // WebView2's user data folder (Tauri: the app's local data folder, named after the identifier)
        let local = windows_base()
            .parent()
            .map_or_else(|| home().join("AppData").join("Local"), Path::to_owned);
        return vec![local.join(ID)];
    }
    #[allow(unreachable_code)]
    if cfg!(target_os = "macos") {
        let library = home().join("Library");
        vec![
            library.join("WebKit").join(ID),
            library.join("Caches").join(ID),
            library.join("HTTPStorages").join(ID),
        ]
    } else {
        let xdg = |var: &str, default: &str| {
            std::env::var_os(var)
                .filter(|v| !v.is_empty())
                .map_or_else(|| home().join(default), PathBuf::from)
        };
        vec![
            xdg("XDG_DATA_HOME", ".local/share").join(ID),
            xdg("XDG_CACHE_HOME", ".cache").join(ID),
        ]
    }
}

/// A path as text with `/` separators – Windows paths mix `\\` (from the OS) and `/` (from ssh config lines such as
/// `Include ~/.ssh/conf.d/*.conf`, which Win32-OpenSSH accepts); comparisons and globs run on this form (ADR 0064).
/// Unix: unchanged (a backslash is an ordinary name character there).
pub fn slashes(path: &str) -> String {
    if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    }
}

/// `/Users/x/.ssh/a` → `~/.ssh/a`.
pub fn tilde(path: &Path) -> String {
    let home = home();
    let text = path.to_string_lossy();
    let home_text = home.to_string_lossy();
    if home_text.len() > 1 {
        text.replace(home_text.as_ref(), "~")
    } else {
        text.into_owned()
    }
}

/// `~/x` → `/Users/me/x` (Windows also `~\\x`).
pub fn expand_tilde(path: &str) -> PathBuf {
    match path
        .strip_prefix("~/")
        .or_else(|| if cfg!(windows) { path.strip_prefix("~\\") } else { None })
    {
        Some(rest) => home().join(rest),
        None => PathBuf::from(path),
    }
}
