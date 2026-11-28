//! Where the app reads and writes files, per OS (folders and sockets named `molecp` / `molecp-*`).

use std::path::{Path, PathBuf};

/// The user's home folder (`$HOME`).
pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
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
    #[cfg(target_os = "macos")]
    {
        home().join("Library/Caches/MoleCP")
    }
    #[cfg(not(target_os = "macos"))]
    {
        let base = crate::peer::user_runtime_dir();
        if base.starts_with("/tmp") {
            base // already the app's own `/tmp/molecp-<uid>`
        } else {
            base.join("molecp")
        }
    }
}

/// Log folder (ADR 0041): macOS `~/Library/Logs/MoleCP` (where Console looks), Linux `$XDG_STATE_HOME/molecp/log`
/// (`~/.local/state`).
pub fn log_dir() -> PathBuf {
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
    if cfg!(target_os = "macos") {
        data_dir()
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map_or_else(|| home().join(".config"), PathBuf::from)
            .join("molecp")
    }
}

/// The web view's own folders (storage, caches), named after the bundle id `local.molecp` – removed by the reset's
/// "Clear Cache & Config" (ADR 0039). macOS: `WebKit` data, caches and HTTP storage below `~/Library`; Linux (`WebKitGTK`):
/// `$XDG_DATA_HOME/local.molecp` and `$XDG_CACHE_HOME/local.molecp`.
pub fn webview_dirs() -> Vec<PathBuf> {
    const ID: &str = "local.molecp";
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

/// `~/x` → `/Users/me/x`.
pub fn expand_tilde(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => PathBuf::from(path),
    }
}
