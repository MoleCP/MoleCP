//! The app is not running (quit or killed) but ssh processes it started still ask – e.g. sshfs reconnecting its
//! mounts after a network change. Several helpers run at the same time, each its own process (ADR 0004, 3.2):
//! - one at a time (file lock on `<socket>.lock`): one dialog, one security-key operation – parallel requests can
//!   leave the key stuck,
//! - while waiting, the app is tried again (it may have been restarted) and then answers instead,
//! - no secret store access: each helper process would trigger its own OS password prompt.

use crate::client::{self, Asked};
use crate::dialog;
use molecp_ssh::askpass::{self, Answer, Kind, NOTE_APP_NOT_RUNNING, WRONG_PASSPHRASE};
use molecp_ssh::secrets::Secret;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Retry interval while another helper holds the lock (0.5 s).
const RETRY: Duration = Duration::from_millis(500);

fn lock_path(socket: Option<&Path>) -> PathBuf {
    match socket {
        Some(socket) => {
            let mut path = socket.as_os_str().to_owned();
            path.push(".lock");
            PathBuf::from(path)
        }
        None => std::env::temp_dir().join("molecp-askpass.lock"),
    }
}

fn open_lock(path: &Path) -> Option<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).ok()
}

/// The app answered after all (restarted while we waited)?
fn ask_app(socket: Option<&Path>, kind: Kind, prompt: &str) -> Option<Answer> {
    match client::ask(socket?, kind, prompt) {
        Asked::Answer(answer) => Some(answer),
        Asked::NoticeEnded => Some(Answer::Ok(None)),
        Asked::Unreachable => None,
    }
}

pub fn respond_without_app(kind: Kind, prompt: &str, socket: Option<&Path>) -> Answer {
    if let Some(file) = open_lock(&lock_path(socket)) {
        // ends when locked – or when no locking is possible (go on without the lock)
        while let Err(TryLockError::WouldBlock) = file.try_lock() {
            if let Some(answer) = ask_app(socket, kind, prompt) {
                return answer;
            }
            std::thread::sleep(RETRY);
        }
        if let Some(answer) = ask_app(socket, kind, prompt) {
            return answer;
        }
        // Held until this process exits (also the touch notice, which ssh kills once the key was touched)
        std::mem::forget(file);
    }
    if kind.is_secret() {
        return ask_secret(prompt).map_or(Answer::Cancel, |v| Answer::Ok(Some(v)));
    }
    match kind {
        Kind::Notice => {
            dialog::touch_notice(prompt);
            Answer::Ok(None)
        }
        Kind::Confirm => {
            if dialog::decide("MoleCP", prompt, "Yes", "No") {
                Answer::Ok(None)
            } else {
                Answer::Cancel
            }
        }
        // No pins in the helper (connections.yaml is the app's) – the plain Accept/Reject dialog
        _ => {
            let accepted = dialog::decide(
                "Unknown host key",
                &askpass::unknown_host_key_text(prompt),
                "Accept",
                "Reject",
            );
            Answer::Ok(Some(Secret::new(if accepted { "yes" } else { "no" }.to_owned())))
        }
    }
}

/// Passphrase/PIN/password/code dialog of the helper itself: no secret store, nothing remembered. A passphrase is
/// still verified against the key file (`ssh-keygen -y` with this helper's value mode).
fn ask_secret(prompt: &str) -> Option<Secret> {
    let is_code = askpass::is_one_time_code_prompt(prompt);
    let key_file = if askpass::fallback_verifies_key_file(prompt) {
        existing_key_file(&askpass::passphrase_account(prompt))
    } else {
        None
    };
    let title = askpass::fallback_dialog_title(prompt);
    let mut message = askpass::with_prompt(NOTE_APP_NOT_RUNNING, prompt);
    loop {
        let value = dialog::ask_text(title, &message, !is_code)?;
        if let Some(key_file) = &key_file
            && !verify_passphrase(&value, key_file)
        {
            message = askpass::with_prompt(WRONG_PASSPHRASE, prompt);
            continue;
        }
        return Some(value);
    }
}

fn existing_key_file(path: &str) -> Option<PathBuf> {
    let expanded = match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    };
    expanded.is_file().then_some(expanded)
}

/// `ssh-keygen -y -f <key>` with this binary as askpass in value mode (secret via environment, never argv).
/// No ssh-keygen found / not startable → true (cannot verify – let ssh decide).
fn verify_passphrase(value: &Secret, key_file: &Path) -> bool {
    const KEYGEN: [&str; 3] = [
        "/opt/homebrew/bin/ssh-keygen",
        "/usr/local/bin/ssh-keygen",
        "/usr/bin/ssh-keygen",
    ];
    let (Some(keygen), Ok(me)) = (
        KEYGEN.iter().map(Path::new).find(|p| p.is_file()),
        std::env::current_exe(),
    ) else {
        return true;
    };
    std::process::Command::new(keygen)
        .arg("-y")
        .arg("-f")
        .arg(key_file)
        .env("SSH_ASKPASS", me)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env(askpass::MARKER, "1")
        .env(askpass::VALUE_VARIABLE, value.expose())
        .env_remove(askpass::SOCKET_VARIABLE)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_or(true, |s| s.success())
}
