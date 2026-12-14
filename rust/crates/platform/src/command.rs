//! Commands for external tools (ssh, sftp, sshfs, mysql/psql, terminal, ssh-keygen, fido2-token) with an
//! environment that belongs to the system, not to the app bundle.
//!
//! An AppImage runs the app with library and data paths into its own mount (`APPDIR=/tmp/.mount_…`:
//! `LD_LIBRARY_PATH`, `XDG_DATA_DIRS`, `GTK_PATH`, …). Children inherited them: ssh started the user's shell for
//! `ProxyJump` (`$SHELL -c`), and `/bin/fish` loaded the AppImage's `libpcre2` ("no version information
//! available", Linux test 2026-11-24). The app itself keeps them – WebKitGTK's own processes need them. A no-op
//! outside an AppImage (macOS, deb install).

use std::ffi::{OsStr, OsString};
use std::process::Command;

/// Variables only the AppImage runtime sets – meaningless (and misleading) for children.
const RUNTIME_VARS: [&str; 3] = ["APPDIR", "APPIMAGE", "ARGV0"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvChange {
    Remove(OsString),
    Set(OsString, String),
}

/// `std::process::Command::new` for an external tool. Call it first: explicit `env()` calls made afterwards (the
/// askpass helper's path may lie inside the AppImage) are kept.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    let appdir = std::env::var("APPDIR").ok();
    let in_appimage = std::env::var_os("APPIMAGE").is_some();
    if let (Some(appdir), true) = (appdir, in_appimage) {
        for change in without_bundle(std::env::vars_os(), &appdir) {
            match change {
                EnvChange::Remove(key) => {
                    command.env_remove(key);
                }
                EnvChange::Set(key, value) => {
                    command.env(key, value);
                }
            }
        }
    }
    #[cfg(windows)]
    windows_defaults(&mut command);
    command
}

/// Windows (ADR 0064): every external tool is a console program and the app has no console – without
/// `CREATE_NO_WINDOW` each ssh / curl / psql opened a console window (or a Windows Terminal tab, seen in the spike
/// 2026-12-13). Its children (ProxyJump ssh, askpass helper) inherit the hidden console. The working folder is the
/// app's run folder: ssh passes `-F` unquoted to the ProxyJump child, so the app passes the relative name
/// `connections.conf` there when the full path has a space (`paths::ssh_config_arg`; spike 2026-12-13). A caller
/// that needs another window or folder (terminal launcher) sets its own afterwards.
#[cfg(windows)]
fn windows_defaults(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    command.creation_flags(CREATE_NO_WINDOW);
    let run = crate::paths::app_runtime_dir();
    if run.is_dir() {
        command.current_dir(run);
    }
}

/// Changes that drop every path into `appdir` from the inherited environment: list variables (`a:b:c`) keep their
/// other entries, a variable left empty is removed, the runtime's own variables too. Non-UTF-8 values stay as they
/// are (no path written by the AppImage runtime is non-UTF-8).
pub fn without_bundle(vars: impl IntoIterator<Item = (OsString, OsString)>, appdir: &str) -> Vec<EnvChange> {
    let appdir = appdir.trim_end_matches('/');
    if appdir.len() < 2 {
        return Vec::new(); // "" or "/" would match everything
    }
    let inside = |entry: &str| entry == appdir || entry.strip_prefix(appdir).is_some_and(|rest| rest.starts_with('/'));
    let mut changes = Vec::new();
    for (key, value) in vars {
        if key.to_str().is_some_and(|k| RUNTIME_VARS.contains(&k)) {
            changes.push(EnvChange::Remove(key));
            continue;
        }
        let Some(text) = value.to_str() else {
            continue;
        };
        if !text.contains(appdir) {
            continue;
        }
        let kept: Vec<&str> = text.split(':').filter(|e| !inside(e)).collect();
        if kept.iter().all(|e| e.is_empty()) {
            changes.push(EnvChange::Remove(key));
        } else if kept.len() != text.split(':').count() {
            changes.push(EnvChange::Set(key, kept.join(":")));
        }
    }
    changes
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        list.iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect()
    }

    #[test]
    fn drops_bundle_paths_only() {
        let dir = "/tmp/.mount_MoleCPLeMKbe";
        let changes = without_bundle(
            vars(&[
                ("LD_LIBRARY_PATH", "/tmp/.mount_MoleCPLeMKbe/usr/lib"),
                (
                    "XDG_DATA_DIRS",
                    "/tmp/.mount_MoleCPLeMKbe/usr/share:/usr/local/share:/usr/share",
                ),
                ("PATH", "/tmp/.mount_MoleCPLeMKbe/usr/bin:/usr/bin:/bin"),
                ("GTK_PATH", "/tmp/.mount_MoleCPLeMKbe"),
                ("APPIMAGE", "/home/me/MoleCP.AppImage"),
                ("APPDIR", dir),
                ("HOME", "/home/me"),
                ("OTHER", "/tmp/.mount_MoleCPLeMKbeX/lib"), // another mount with the same prefix
                ("SHELL", "/bin/fish"),
            ]),
            dir,
        );
        assert_eq!(
            changes,
            vec![
                EnvChange::Remove("LD_LIBRARY_PATH".into()),
                EnvChange::Set("XDG_DATA_DIRS".into(), "/usr/local/share:/usr/share".into()),
                EnvChange::Set("PATH".into(), "/usr/bin:/bin".into()),
                EnvChange::Remove("GTK_PATH".into()),
                EnvChange::Remove("APPIMAGE".into()),
                EnvChange::Remove("APPDIR".into()),
            ]
        );
    }

    #[test]
    fn root_or_empty_appdir_changes_nothing() {
        let list = vars(&[("PATH", "/usr/bin:/bin")]);
        assert!(without_bundle(list.clone(), "/").is_empty());
        assert!(without_bundle(list, "").is_empty());
    }
}
