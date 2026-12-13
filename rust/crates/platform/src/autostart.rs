//! "Open at login" (default on for new users).
//!
//! - macOS: a `LaunchAgent` `~/Library/LaunchAgents/local.molecp.autostart.plist` (`RunAtLoad`, Aqua sessions
//!   only) that runs `open -g -a <app>` (app bundle, started hidden in the background) or the program itself.
//!   A `LaunchAgent` instead of `SMAppService.mainApp` (`ObjC` API, Background Task Management entry for the
//!   bundle, approval state "requires approval"): it works without `ObjC`; macOS 13+ still lists it under
//!   System Settings → General → Login Items ("Allow in the Background") and shows a "Background Items Added" notice
//!   when the file appears. The agent is not loaded with `launchctl` (that would start a second instance now) – it
//!   takes effect at the next login.
//! - Linux: `$XDG_CONFIG_HOME/autostart/molecp.desktop` (XDG Autostart, read by GNOME, KDE, XFCE, …).
//! - Windows (ADR 0064): the value `MoleCP` of `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` – no file
//!   (a shortcut in the Startup folder needs COM; a script there opens a console window). Task Manager → Startup
//!   apps lists and can switch it off.

use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};

/// `LaunchAgent` label (bundle id + suffix).
pub const MACOS_LABEL: &str = "local.molecp.autostart";
/// Name of the XDG autostart file.
pub const LINUX_DESKTOP_FILE: &str = "molecp.desktop";
const APP_NAME: &str = "MoleCP";
/// Windows: the Run key and our value in it.
pub const WINDOWS_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const WINDOWS_RUN_VALUE: &str = APP_NAME;

#[derive(Debug)]
pub enum AutostartError {
    /// Paths/arguments with control characters (line breaks would add keys to the entry).
    InvalidTarget(String),
    Io(std::io::Error),
    Unsupported,
}

impl fmt::Display for AutostartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTarget(t) => write!(f, "cannot register {t:?} for login: invalid characters"),
            Self::Io(e) => write!(f, "could not change the login item: {e}"),
            Self::Unsupported => f.write_str("open at login is not supported on this OS yet"),
        }
    }
}

impl std::error::Error for AutostartError {}

/// What to start at login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchTarget {
    /// macOS `.app` bundle – started with `open -g -a <bundle>` (no window, no focus steal).
    AppBundle(PathBuf),
    /// An executable with arguments (Linux binary/AppImage, or a bare macOS binary).
    Program { path: PathBuf, args: Vec<String> },
}

/// State shown in Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutostartStatus {
    Enabled,
    Disabled,
    /// An entry exists but starts something else (app moved/updated elsewhere) – `enable` rewrites it.
    Mismatch,
}

/// The login entry file of this OS.
pub fn entry_path() -> Result<PathBuf, AutostartError> {
    if cfg!(target_os = "macos") {
        Ok(crate::paths::home()
            .join("Library/LaunchAgents")
            .join(format!("{MACOS_LABEL}.plist")))
    } else if cfg!(target_os = "linux") {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map_or_else(|| crate::paths::home().join(".config"), PathBuf::from);
        Ok(config.join("autostart").join(LINUX_DESKTOP_FILE))
    } else {
        Err(AutostartError::Unsupported)
    }
}

fn argv(target: &LaunchTarget) -> Result<Vec<String>, AutostartError> {
    let list = match target {
        LaunchTarget::AppBundle(app) => {
            vec![
                "/usr/bin/open".to_owned(),
                "-g".to_owned(),
                "-a".to_owned(),
                app.to_string_lossy().into_owned(),
            ]
        }
        LaunchTarget::Program { path, args } => std::iter::once(path.to_string_lossy().into_owned())
            .chain(args.iter().cloned())
            .collect(),
    };
    if let Some(bad) = list.iter().find(|a| a.chars().any(char::is_control)) {
        return Err(AutostartError::InvalidTarget(bad.clone()));
    }
    Ok(list)
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The `LaunchAgent` plist (pure).
pub fn render_launch_agent(target: &LaunchTarget) -> Result<String, AutostartError> {
    let args = argv(target)?.iter().fold(String::new(), |mut out, a| {
        let _ = writeln!(out, "        <string>{}</string>", xml_escape(a));
        out
    });
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n    \
         <key>Label</key>\n    <string>{MACOS_LABEL}</string>\n    \
         <key>ProgramArguments</key>\n    <array>\n{args}    </array>\n    \
         <key>RunAtLoad</key>\n    <true/>\n    \
         <key>LimitLoadToSessionType</key>\n    <string>Aqua</string>\n\
         </dict>\n\
         </plist>\n"
    ))
}

/// Quotes one `Exec=` argument per the Desktop Entry spec: always in double quotes, `"` `` ` `` `$` `\` escaped with
/// a backslash, `%` doubled; then the value-level escaping of `\` (`\\`).
pub fn desktop_exec_arg(arg: &str) -> String {
    let mut quoted = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\")
}

/// The XDG autostart desktop entry (pure).
pub fn render_desktop_entry(target: &LaunchTarget) -> Result<String, AutostartError> {
    let exec = argv(target)?
        .iter()
        .map(|a| desktop_exec_arg(a))
        .collect::<Vec<_>>()
        .join(" ");
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName={APP_NAME}\nComment=SSH tunnels, mounts, files and databases for \
         your connections\nExec={exec}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    ))
}

/// The command line of the Windows Run value (pure): every argument in double quotes. A `"` cannot be part of a
/// Windows path, and in an argument it would need escaping rules of its own – refused.
pub fn render_run_command(target: &LaunchTarget) -> Result<String, AutostartError> {
    let list = argv(target)?;
    if let Some(bad) = list.iter().find(|a| a.contains('"')) {
        return Err(AutostartError::InvalidTarget(bad.clone()));
    }
    Ok(list.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" "))
}

/// The entry text for this OS.
pub fn render(target: &LaunchTarget) -> Result<String, AutostartError> {
    if cfg!(target_os = "macos") {
        render_launch_agent(target)
    } else if cfg!(target_os = "linux") {
        render_desktop_entry(target)
    } else {
        Err(AutostartError::Unsupported)
    }
}

/// Status of the entry at `path` for `target`.
pub fn status_at(path: &Path, target: &LaunchTarget) -> Result<AutostartStatus, AutostartError> {
    let expected = render(target)?;
    match std::fs::read_to_string(path) {
        Ok(text) if text == expected => Ok(AutostartStatus::Enabled),
        Ok(_) => Ok(AutostartStatus::Mismatch),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(AutostartStatus::Disabled),
        Err(e) => Err(AutostartError::Io(e)),
    }
}

/// Writes the entry (0600, atomically) when it is missing or different.
pub fn enable_at(path: &Path, target: &LaunchTarget) -> Result<(), AutostartError> {
    if status_at(path, target)? == AutostartStatus::Enabled {
        return Ok(());
    }
    crate::fs::write_private(path, render(target)?.as_bytes()).map_err(AutostartError::Io)
}

/// Removes the entry (only this app's own file).
pub fn disable_at(path: &Path) -> Result<(), AutostartError> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(AutostartError::Io(e)),
        _ => Ok(()),
    }
}

pub fn status(target: &LaunchTarget) -> Result<AutostartStatus, AutostartError> {
    #[cfg(windows)]
    {
        let expected = render_run_command(target)?;
        Ok(
            match crate::ffi::windows::user_registry::get(WINDOWS_RUN_KEY, WINDOWS_RUN_VALUE)
                .map_err(AutostartError::Io)?
            {
                Some(value) if value == expected => AutostartStatus::Enabled,
                Some(_) => AutostartStatus::Mismatch,
                None => AutostartStatus::Disabled,
            },
        )
    }
    #[cfg(not(windows))]
    status_at(&entry_path()?, target)
}

/// Windows: our Run value exists (Reset lists it). Always false elsewhere – there the entry is a file.
pub fn registry_entry_exists() -> bool {
    #[cfg(windows)]
    return crate::ffi::windows::user_registry::get(WINDOWS_RUN_KEY, WINDOWS_RUN_VALUE).is_ok_and(|v| v.is_some());
    #[allow(unreachable_code)]
    false
}

/// Windows: removes our Run value (Reset, "Open at login" off).
pub fn remove_registry_entry() -> Result<(), AutostartError> {
    #[cfg(windows)]
    return crate::ffi::windows::user_registry::delete(WINDOWS_RUN_KEY, WINDOWS_RUN_VALUE).map_err(AutostartError::Io);
    #[allow(unreachable_code)]
    Err(AutostartError::Unsupported)
}

/// Turns "Open at login" on (call with the setting's value).
pub fn apply(enabled: bool, target: &LaunchTarget) -> Result<(), AutostartError> {
    #[cfg(windows)]
    {
        return if enabled {
            let command = render_run_command(target)?;
            crate::ffi::windows::user_registry::set(WINDOWS_RUN_KEY, WINDOWS_RUN_VALUE, &command)
                .map_err(AutostartError::Io)
        } else {
            remove_registry_entry()
        };
    }
    #[allow(unreachable_code)]
    let path = entry_path()?;
    if enabled {
        enable_at(&path, target)
    } else {
        disable_at(&path)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn launch_agent_rendering() {
        let plist = render_launch_agent(&LaunchTarget::AppBundle("/Applications/A & B.app".into())).unwrap();
        assert!(plist.contains("<string>local.molecp.autostart</string>"));
        assert!(plist.contains(
            "<string>/usr/bin/open</string>\n        <string>-g</string>\n        <string>-a</string>\n        \
             <string>/Applications/A &amp; B.app</string>\n"
        ));
        assert!(plist.contains("<key>RunAtLoad</key>\n    <true/>"));
    }

    #[test]
    fn desktop_entry_rendering() {
        assert_eq!(desktop_exec_arg("/opt/my app/bin"), "\"/opt/my app/bin\"");
        assert_eq!(desktop_exec_arg("100%"), "\"100%%\"");
        assert_eq!(desktop_exec_arg("a\"b$c"), "\"a\\\\\"b\\\\$c\"");
        assert_eq!(desktop_exec_arg("back\\slash"), "\"back\\\\\\\\slash\"");
        let entry = render_desktop_entry(&LaunchTarget::Program {
            path: "/usr/bin/molecp".into(),
            args: vec!["--hidden".into()],
        })
        .unwrap();
        assert!(entry.starts_with("[Desktop Entry]\nType=Application\n"));
        assert!(entry.contains("\nExec=\"/usr/bin/molecp\" \"--hidden\"\n"));
    }

    #[test]
    fn rejects_line_breaks() {
        let target = LaunchTarget::Program {
            path: "/x\nExec=evil".into(),
            args: vec![],
        };
        assert!(matches!(
            render_desktop_entry(&target),
            Err(AutostartError::InvalidTarget(_))
        ));
        assert!(matches!(
            render_launch_agent(&target),
            Err(AutostartError::InvalidTarget(_))
        ));
    }

    #[test]
    fn windows_run_command() {
        let target = LaunchTarget::Program {
            path: r"C:\Users\Max Mustermann\AppData\Local\MoleCP\molecp.exe".into(),
            args: vec!["--hidden".into()],
        };
        assert_eq!(
            render_run_command(&target).unwrap(),
            r#""C:\Users\Max Mustermann\AppData\Local\MoleCP\molecp.exe" "--hidden""#
        );
        let quoted = LaunchTarget::Program {
            path: r"C:\a.exe".into(),
            args: vec![r#"x" "--evil"#.into()],
        };
        assert!(matches!(
            render_run_command(&quoted),
            Err(AutostartError::InvalidTarget(_))
        ));
    }

    /// A throwaway value below `HKCU\Software` – never the real Run value (the test must not change the runner's login).
    #[cfg(windows)]
    #[test]
    fn windows_registry_round_trip() {
        use crate::ffi::windows::user_registry;
        let key = r"Software\MoleCP-test";
        let name = format!("autostart-{}", std::process::id());
        assert_eq!(user_registry::get(key, &name).unwrap(), None);
        user_registry::set(key, &name, r#""C:\x y\molecp.exe""#).unwrap();
        assert_eq!(
            user_registry::get(key, &name).unwrap().as_deref(),
            Some(r#""C:\x y\molecp.exe""#)
        );
        user_registry::delete(key, &name).unwrap();
        user_registry::delete(key, &name).unwrap(); // idempotent
        assert_eq!(user_registry::get(key, &name).unwrap(), None);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn enable_status_disable_in_temp_dir() {
        let dir = std::env::temp_dir().join(format!("molecp-autostart-test-{}", std::process::id()));
        let path = dir.join("entry");
        let target = LaunchTarget::Program {
            path: "/opt/app".into(),
            args: vec![],
        };
        assert_eq!(status_at(&path, &target).unwrap(), AutostartStatus::Disabled);
        enable_at(&path, &target).unwrap();
        assert_eq!(status_at(&path, &target).unwrap(), AutostartStatus::Enabled);
        let moved = LaunchTarget::Program {
            path: "/opt/other".into(),
            args: vec![],
        };
        assert_eq!(status_at(&path, &moved).unwrap(), AutostartStatus::Mismatch);
        disable_at(&path).unwrap();
        disable_at(&path).unwrap(); // idempotent
        assert_eq!(status_at(&path, &target).unwrap(), AutostartStatus::Disabled);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn entry_path_is_per_os() {
        let p = entry_path().unwrap();
        if cfg!(target_os = "macos") {
            assert!(p.ends_with("Library/LaunchAgents/local.molecp.autostart.plist"));
        } else {
            assert!(p.ends_with("autostart/molecp.desktop"));
        }
    }
}
