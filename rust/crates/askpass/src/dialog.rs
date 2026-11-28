//! Dialogs of the helper itself – only while the app is not reachable. No GUI toolkit (std only): macOS
//! `osascript` (`display dialog`), Linux `zenity` or `kdialog`. Texts go to them as arguments, never into a script
//! or shell (no injection). No dialog tool → the request is cancelled (ssh reports the failed login).
//!
//! Every dialog is watched: if our ssh goes away (parent changes) the dialog process is ended, so no orphaned
//! dialog stays on screen.

use molecp_ssh::secrets::Secret;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Osascript,
    Zenity,
    Kdialog,
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file())
}

fn tool() -> Option<(Tool, PathBuf)> {
    if cfg!(target_os = "macos") {
        let osascript = Path::new("/usr/bin/osascript");
        return osascript.is_file().then(|| (Tool::Osascript, osascript.to_owned()));
    }
    let has_display = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|v| std::env::var_os(v).is_some_and(|d| !d.is_empty()));
    if !has_display {
        return None;
    }
    find_in_path("zenity")
        .map(|p| (Tool::Zenity, p))
        .or_else(|| find_in_path("kdialog").map(|p| (Tool::Kdialog, p)))
}

/// zenity's `--text` is Pango markup.
fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn parent() -> u32 {
    #[cfg(unix)]
    {
        std::os::unix::process::parent_id()
    }
    #[cfg(not(unix))]
    {
        0
    }
}

/// Runs the dialog process; None if it could not start or our ssh went away meanwhile. Returns (success, stdout).
/// The output is tiny (one line), so reading it after the exit cannot block on a full pipe.
fn run_watched(mut command: Command) -> Option<(bool, Vec<u8>)> {
    use std::io::Read;
    let ssh = parent();
    let mut child: Child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if parent() != ssh {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(POLL);
            }
            Err(_) => {
                let _ = child.kill();
                return None;
            }
        }
    };
    let mut output = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_end(&mut output);
    }
    Some((status.success(), output))
}

/// Text input (hidden for passphrases/PINs/passwords). None = cancelled / no dialog tool.
pub fn ask_text(title: &str, message: &str, hidden: bool) -> Option<Secret> {
    let (tool, path) = tool()?;
    let mut command = Command::new(path);
    match tool {
        Tool::Osascript => {
            let hidden = if hidden { " with hidden answer" } else { "" };
            command.args([
                "-e",
                "on run argv",
                "-e",
                &format!(
                    "set r to display dialog (item 1 of argv) with title (item 2 of argv) default answer \"\"{hidden} \
                     buttons {{\"Cancel\", \"OK\"}} default button \"OK\" cancel button \"Cancel\" with icon caution"
                ),
                "-e",
                "return text returned of r",
                "-e",
                "end run",
                "--",
                message,
                title,
            ]);
        }
        Tool::Zenity => {
            command.args(["--entry", "--title", title, "--text", &escape_markup(message)]);
            if hidden {
                command.arg("--hide-text");
            }
        }
        Tool::Kdialog => {
            command.args([
                "--title",
                title,
                if hidden { "--password" } else { "--inputbox" },
                message,
            ]);
        }
    }
    let (ok, mut output) = run_watched(command)?;
    if !ok {
        output.fill(0);
        return None;
    }
    let text = String::from_utf8_lossy(&output);
    let value = text.strip_suffix('\n').unwrap_or(&text).to_owned();
    drop(text);
    output.fill(0);
    Some(Secret::new(value))
}

/// Two-button decision (host key, confirm). No default button and no Escape button on macOS (the user may be
/// typing elsewhere); zenity defaults to the safe answer. False = declined / cancelled / no dialog tool.
pub fn decide(title: &str, message: &str, accept: &str, reject: &str) -> bool {
    let Some((tool, path)) = tool() else {
        return false;
    };
    let mut command = Command::new(path);
    match tool {
        Tool::Osascript => {
            command.args([
                "-e",
                "on run argv",
                "-e",
                "set r to display dialog (item 1 of argv) with title (item 2 of argv) \
                 buttons {(item 4 of argv), (item 3 of argv)} with icon caution",
                "-e",
                "return button returned of r",
                "-e",
                "end run",
                "--",
                message,
                title,
                accept,
                reject,
            ]);
        }
        Tool::Zenity => {
            command.args([
                "--question",
                "--default-cancel",
                "--title",
                title,
                "--text",
                &escape_markup(message),
                "--ok-label",
                accept,
                "--cancel-label",
                reject,
            ]);
        }
        Tool::Kdialog => {
            command.args([
                "--title",
                title,
                "--yes-label",
                accept,
                "--no-label",
                reject,
                "--warningyesno",
                message,
            ]);
        }
    }
    match run_watched(command) {
        Some((ok, output)) => match tool {
            Tool::Osascript => ok && String::from_utf8_lossy(&output).trim_end() == accept,
            Tool::Zenity | Tool::Kdialog => ok,
        },
        None => false,
    }
}

/// "Touch your security key" without the app: a desktop notification (non-blocking), then wait until ssh ends
/// this helper (after the touch) or goes away – the helper keeps holding the lock meanwhile, so no other helper
/// uses the key in parallel.
pub fn touch_notice(prompt: &str) {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("/usr/bin/osascript");
        command.args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 1 of argv) with title (item 2 of argv)",
            "-e",
            "end run",
            "--",
            prompt,
            "Touch your security key",
        ]);
        command
    } else {
        let mut command = Command::new(find_in_path("notify-send").unwrap_or_else(|| PathBuf::from("notify-send")));
        command.args(["Touch your security key", prompt]);
        command
    };
    let _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let ssh = parent();
    while parent() == ssh {
        std::thread::sleep(Duration::from_millis(500));
    }
}
