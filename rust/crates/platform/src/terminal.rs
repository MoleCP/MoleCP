//! Opens a terminal running a command script (terminal choice + run-in-terminal).
//!
//! The engine logs in first (pre-authenticated `ControlMaster`), then writes `<runtime folder>/<name>.command`
//! (0700, `#!/bin/zsh` + `clear` + the command) and opens it in the chosen terminal:
//! - macOS: `open -a <Terminal.app|iTerm.app|…> <script>`.
//! - Linux: the script is `<name>.sh` with `#!/bin/sh` (zsh is often missing) and is started as the terminal's
//!   command (`gnome-terminal -- script`, `konsole -e script`, …).
//!
//! - Windows (ADR 0064): no script – Windows Terminal (`wt.exe new-tab -d <folder> -- <program> <args>`) or a new
//!   console window running the program, both from an argument array ([`open`]).
//!
//! The command text is built from [`shell_quote`]d values – never interpolate unquoted input.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum TerminalError {
    /// Script names allow `[A-Za-z0-9._-]`, not starting with `.` or `-` (the name becomes a file name).
    InvalidName(String),
    Io(std::io::Error),
    /// The terminal could not be started / reported an error.
    Launch {
        terminal: String,
        message: String,
    },
    Unsupported,
}

impl fmt::Display for TerminalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(n) => write!(f, "invalid terminal script name {n:?}"),
            Self::Io(e) => write!(f, "could not write the terminal script: {e}"),
            Self::Launch { terminal, message } => write!(f, "Could not open {terminal}: {message}"),
            Self::Unsupported => f.write_str("opening a terminal is not supported on this OS yet"),
        }
    }
}

impl std::error::Error for TerminalError {}

/// How a terminal takes the program to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgumentForm {
    /// `term -e script` (x-terminal-emulator, konsole, alacritty, xterm)
    DashE,
    /// `gnome-terminal -- script`
    DoubleDash,
    /// `xfce4-terminal -x script`
    DashX,
    /// `kitty script`, `foot script`
    Plain,
    /// `wezterm start -- script`
    WeztermStart,
    /// macOS: `open -a <app> script`
    MacOpen,
    /// Windows Terminal: `wt.exe -w new new-tab -d <folder> -- <program> <args>` – keeps the tab open with the exit
    /// code when the program fails (its default `closeOnExit`).
    WindowsTerminal,
    /// Windows: the program in a new console window (the system's default terminal decides how it looks).
    WindowsConsole,
}

/// What a terminal window runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalCommand {
    /// A program with its arguments (ssh to a server), started in `folder` (Windows: ssh finds `connections.conf`
    /// there – `paths::ssh_config_arg`). Unix: quoted into the script.
    Program {
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
    },
    /// The user's shell (Requirements → "Open Terminal": the user pastes an install command there). Windows:
    /// `PowerShell`.
    Shell,
}

/// A terminal the user can pick in Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalApp {
    /// Shown in the picker ("Terminal", "iTerm", "gnome-terminal").
    pub name: String,
    /// macOS: the `.app` path; Linux: the executable path.
    pub path: PathBuf,
    pub form: ArgumentForm,
}

impl TerminalApp {
    /// Stable id for the settings file (macOS: app path, Linux: binary name).
    pub fn id(&self) -> String {
        if self.form == ArgumentForm::MacOpen {
            self.path.to_string_lossy().into_owned()
        } else {
            self.name.clone()
        }
    }
}

/// macOS default.
pub const MACOS_DEFAULT: &str = "/System/Applications/Utilities/Terminal.app";

const MACOS_CANDIDATES: [&str; 7] = [
    MACOS_DEFAULT,
    "/Applications/iTerm.app",
    "/Applications/Ghostty.app",
    "/Applications/Warp.app",
    "/Applications/WezTerm.app",
    "/Applications/kitty.app",
    "/Applications/Alacritty.app",
];

/// Linux terminals in preference order (`x-terminal-emulator` = Debian/Ubuntu's configured default).
const LINUX_CANDIDATES: [(&str, ArgumentForm); 9] = [
    ("x-terminal-emulator", ArgumentForm::DashE),
    ("gnome-terminal", ArgumentForm::DoubleDash),
    ("konsole", ArgumentForm::DashE),
    ("xfce4-terminal", ArgumentForm::DashX),
    ("kitty", ArgumentForm::Plain),
    ("alacritty", ArgumentForm::DashE),
    ("wezterm", ArgumentForm::WeztermStart),
    ("foot", ArgumentForm::Plain),
    ("xterm", ArgumentForm::DashE),
];

/// Name shown for a macOS app path (`/Applications/iTerm.app` → `iTerm`).
pub fn mac_app_name(path: &Path) -> String {
    path.file_stem().map_or_else(
        || path.to_string_lossy().into_owned(),
        |s| s.to_string_lossy().into_owned(),
    )
}

/// Installed terminals for the Settings picker.
pub fn installed_terminals() -> Vec<TerminalApp> {
    if cfg!(target_os = "macos") {
        MACOS_CANDIDATES
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .map(|path| TerminalApp {
                name: mac_app_name(&path),
                path,
                form: ArgumentForm::MacOpen,
            })
            .collect()
    } else if cfg!(target_os = "linux") {
        LINUX_CANDIDATES
            .iter()
            .filter_map(|(name, form)| {
                Some(TerminalApp {
                    name: (*name).to_owned(),
                    path: find_in_path(name)?,
                    form: *form,
                })
            })
            .collect()
    } else if cfg!(windows) {
        let mut found: Vec<TerminalApp> = find_in_path("wt.exe")
            .map(|path| TerminalApp {
                name: "Windows Terminal".to_owned(),
                path,
                form: ArgumentForm::WindowsTerminal,
            })
            .into_iter()
            .collect();
        found.push(TerminalApp {
            name: "Console".to_owned(),
            path: PathBuf::new(),
            form: ArgumentForm::WindowsConsole,
        });
        found
    } else {
        Vec::new()
    }
}

/// The terminal to use when none is chosen: macOS Terminal.app; Linux the desktop's own terminal
/// (`XDG_CURRENT_DESKTOP`), else the first installed one.
pub fn default_terminal() -> Option<TerminalApp> {
    let installed = installed_terminals();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_uppercase();
    let preferred = if desktop.contains("KDE") {
        Some("konsole")
    } else if desktop.contains("XFCE") {
        Some("xfce4-terminal")
    } else if desktop.contains("GNOME") {
        Some("gnome-terminal")
    } else {
        None
    };
    preferred
        .and_then(|p| installed.iter().find(|t| t.name == p).cloned())
        .or_else(|| installed.into_iter().next())
}

/// Finds an installed terminal by its settings id (see [`TerminalApp::id`]).
pub fn terminal_by_id(id: &str) -> Option<TerminalApp> {
    installed_terminals().into_iter().find(|t| t.id() == id)
}

use crate::fs::is_executable;

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into());
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| is_executable(p))
}

/// POSIX single-quote quoting (`it's` → `'it'\''s'`).
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The script text (pure): macOS `#!/bin/zsh`, Linux `#!/bin/sh`; `clear`, then the command. When the command fails
/// the window stays open with its exit status until Return: most Linux terminals close the window when the script
/// ends, so a server's "This account is currently not available" (nologin) or ssh's own error was gone before anyone
/// could read it (2026-12-02). `code`, not `status` – that is read-only in zsh.
pub fn script_body(command: &str) -> String {
    let shell = if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/sh"
    };
    format!(
        "#!{shell}\nclear\n{command}\ncode=$?\nif [ \"$code\" -ne 0 ]; then\n    \
         printf '\\n[MoleCP] Session ended with exit status %s - press Return to close.\\n' \"$code\"\n    \
         read -r _\nfi\n"
    )
}

/// Writes `<dir>/<name>.command` (macOS) / `<name>.sh` (Linux) atomically with mode 0700.
pub fn write_script(dir: &Path, name: &str, command: &str) -> Result<PathBuf, TerminalError> {
    if !valid_name(name) {
        return Err(TerminalError::InvalidName(name.to_owned()));
    }
    let extension = if cfg!(target_os = "macos") { "command" } else { "sh" };
    let path = dir.join(format!("{name}.{extension}"));
    // the script runs as this user: only into this user's own folder (audit 2026-12-15)
    crate::fs::create_owned_private_dir(dir).map_err(TerminalError::Io)?;
    crate::fs::write_private(&path, script_body(command).as_bytes()).map_err(TerminalError::Io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).map_err(TerminalError::Io)?;
    }
    Ok(path)
}

/// `wt.exe` reads `;` in its own arguments as a command separator – `\;` keeps it in the argument.
pub fn wt_escape(arg: &str) -> String {
    arg.replace(';', "\\;")
}

/// Program and arguments of a Windows launch (pure): Windows Terminal gets the program after `--`; a console window
/// runs the program itself.
pub fn windows_launch(
    app: &TerminalApp,
    title: &str,
    program: &Path,
    args: &[String],
    folder: &Path,
) -> (PathBuf, Vec<String>) {
    match app.form {
        ArgumentForm::WindowsTerminal => {
            let mut all = vec![
                "-w".to_owned(),
                "new".to_owned(),
                "new-tab".to_owned(),
                "--title".to_owned(),
                wt_escape(title),
                "-d".to_owned(),
                wt_escape(&folder.to_string_lossy()),
                "--".to_owned(),
                wt_escape(&program.to_string_lossy()),
            ];
            all.extend(args.iter().map(|a| wt_escape(a)));
            (app.path.clone(), all)
        }
        _ => (program.to_owned(), args.to_vec()),
    }
}

/// Program and arguments that open `script` in `app` (pure).
pub fn launch_command(app: &TerminalApp, script: &Path) -> (PathBuf, Vec<String>) {
    let s = script.to_string_lossy().into_owned();
    match app.form {
        ArgumentForm::MacOpen => (
            PathBuf::from("/usr/bin/open"),
            vec!["-a".into(), app.path.to_string_lossy().into_owned(), s],
        ),
        ArgumentForm::DashE => (app.path.clone(), vec!["-e".into(), s]),
        ArgumentForm::DoubleDash => (app.path.clone(), vec!["--".into(), s]),
        ArgumentForm::DashX => (app.path.clone(), vec!["-x".into(), s]),
        // Windows starts programs, never scripts (`open`)
        ArgumentForm::Plain | ArgumentForm::WindowsTerminal | ArgumentForm::WindowsConsole => {
            (app.path.clone(), vec![s])
        }
        ArgumentForm::WeztermStart => (app.path.clone(), vec!["start".into(), "--".into(), s]),
    }
}

/// Opens a terminal window running `command`. Unix: writes `<dir>/<name>.command|.sh` (0700) and opens it; Windows:
/// starts it directly – outside the app's Job Object, so the window outlives the app.
pub fn open(app: &TerminalApp, dir: &Path, name: &str, command: &TerminalCommand) -> Result<(), TerminalError> {
    if !valid_name(name) {
        return Err(TerminalError::InvalidName(name.to_owned()));
    }
    #[cfg(windows)]
    {
        let _ = dir;
        let (program, args, folder) = match command {
            TerminalCommand::Program { program, args, folder } => (program.clone(), args.clone(), folder.clone()),
            TerminalCommand::Shell => (
                PathBuf::from(crate::tools::executable_name("powershell")),
                vec!["-NoLogo".to_owned()],
                crate::paths::home(),
            ),
        };
        let (launch, launch_args) = windows_launch(app, name, &program, &args, &folder);
        open_windows(app, &launch, &launch_args, &folder)
    }
    #[cfg(not(windows))]
    {
        let text = match command {
            TerminalCommand::Program { program, args, .. } => std::iter::once(program.to_string_lossy().into_owned())
                .chain(args.iter().cloned())
                .map(|a| shell_quote(&a))
                .collect::<Vec<_>>()
                .join(" "),
            TerminalCommand::Shell => r#"exec "${SHELL:-/bin/sh}" -l"#.to_owned(),
        };
        let script = write_script(dir, name, &text)?;
        open_script(app, &script)
    }
}

#[cfg(windows)]
fn open_windows(app: &TerminalApp, program: &Path, args: &[String], folder: &Path) -> Result<(), TerminalError> {
    use std::os::windows::process::CommandExt as _;
    use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_CONSOLE};
    let mut command = crate::command::command(program);
    command
        .args(args)
        .current_dir(folder)
        .creation_flags(CREATE_NEW_CONSOLE | CREATE_BREAKAWAY_FROM_JOB);
    let mut child = command.spawn().map_err(|e| TerminalError::Launch {
        terminal: app.name.clone(),
        message: e.to_string(),
    })?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Opens `script` in `app`. Waits up to 3 s for an early failure (`open` reports a missing app; terminals that
/// hand the window to a server process exit right away); a terminal still running after that is left alone and
/// reaped on a background thread.
pub fn open_script(app: &TerminalApp, script: &Path) -> Result<(), TerminalError> {
    if !cfg!(any(target_os = "macos", target_os = "linux")) {
        return Err(TerminalError::Unsupported);
    }
    let (program, args) = launch_command(app, script);
    let launch_error = |message: String| TerminalError::Launch {
        terminal: app.name.clone(),
        message,
    };
    let mut child = crate::command::command(&program)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| launch_error(e.to_string()))?;
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(launch_error(format!("{} exited with {status}", program.display()))),
            Ok(None) if Instant::now() >= end => {
                std::thread::spawn(move || child.wait());
                return Ok(());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(launch_error(e.to_string())),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote("a b"), "'a b'");
    }

    #[test]
    fn script_names() {
        assert!(valid_name("ssh-reports1"));
        assert!(!valid_name("../x"));
        assert!(!valid_name("-x"));
        assert!(!valid_name(".hidden"));
        assert!(!valid_name("a b"));
        assert!(!valid_name(""));
    }

    #[test]
    fn script_body_and_file() {
        let body = script_body("ssh x");
        assert!(body.contains("\nclear\nssh x\ncode=$?\n"));
        assert!(body.ends_with("read -r _\nfi\n"));
        let dir = std::env::temp_dir().join(format!("molecp-term-test-{}", std::process::id()));
        let path = write_script(&dir, "ssh-test", "exec true").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), script_body("exec true"));
        assert!(matches!(
            write_script(&dir, "../evil", "x"),
            Err(TerminalError::InvalidName(_))
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn argument_forms() {
        let script = Path::new("/home/me/.ssh/molecp/ssh-a.sh");
        let s = "/home/me/.ssh/molecp/ssh-a.sh";
        let app = |name: &str, form| TerminalApp {
            name: name.into(),
            path: PathBuf::from("/usr/bin").join(name),
            form,
        };
        let cases = [
            (app("gnome-terminal", ArgumentForm::DoubleDash), vec!["--", s]),
            (app("konsole", ArgumentForm::DashE), vec!["-e", s]),
            (app("xfce4-terminal", ArgumentForm::DashX), vec!["-x", s]),
            (app("kitty", ArgumentForm::Plain), vec![s]),
            (app("wezterm", ArgumentForm::WeztermStart), vec!["start", "--", s]),
        ];
        for (app, expected) in cases {
            let (program, args) = launch_command(&app, script);
            assert_eq!(program, app.path);
            assert_eq!(args, expected);
        }
        let mac = TerminalApp {
            name: "iTerm".into(),
            path: "/Applications/iTerm.app".into(),
            form: ArgumentForm::MacOpen,
        };
        let (program, args) = launch_command(&mac, Path::new("/x/ssh-a.command"));
        assert_eq!(program, PathBuf::from("/usr/bin/open"));
        assert_eq!(args, vec!["-a", "/Applications/iTerm.app", "/x/ssh-a.command"]);
        assert_eq!(mac.id(), "/Applications/iTerm.app");
        assert_eq!(mac_app_name(Path::new(MACOS_DEFAULT)), "Terminal");
    }

    #[test]
    fn windows_launches_are_argument_arrays() {
        let wt = TerminalApp {
            name: "Windows Terminal".into(),
            path: PathBuf::from("wt.exe"),
            form: ArgumentForm::WindowsTerminal,
        };
        let args = vec!["-F".to_owned(), "connections.conf".to_owned(), "a;b".to_owned()];
        let (program, all) = windows_launch(&wt, "ssh-a", Path::new("ssh.exe"), &args, Path::new("Run dir"));
        assert_eq!(program, PathBuf::from("wt.exe"));
        assert_eq!(
            all,
            [
                "-w",
                "new",
                "new-tab",
                "--title",
                "ssh-a",
                "-d",
                "Run dir",
                "--",
                "ssh.exe",
                "-F",
                "connections.conf",
                r"a\;b"
            ]
        );
        let console = TerminalApp {
            name: "Console".into(),
            path: PathBuf::new(),
            form: ArgumentForm::WindowsConsole,
        };
        let (program, all) = windows_launch(&console, "ssh-a", Path::new("ssh.exe"), &args, Path::new("Run dir"));
        assert_eq!(program, PathBuf::from("ssh.exe"));
        assert_eq!(all, args);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn terminal_app_is_listed() {
        assert!(installed_terminals().iter().any(|t| t.name == "Terminal"));
        assert_eq!(default_terminal().unwrap().name, "Terminal");
    }
}
