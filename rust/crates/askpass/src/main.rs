//! `SSH_ASKPASS` helper of MoleCP (ADR 0004).
//!
//! ssh starts this binary for every prompt (passphrase/PIN, password, one-time code, host key, confirm, touch
//! notice). It forwards `<kind> <ssh pid> <base64 prompt>` over the app's unix socket (Windows: named pipe, ADR
//! 0064; `MOLECP_ASKPASS_SOCKET`) and prints the answer for ssh. The running app shows the dialog – a background
//! helper cannot bring its own window to the front on current macOS.
//!
//! Exit codes: 0 answered (value on stdout, if any), 1 cancelled, 2 not started as askpass helper (usage).
//!
//! Std only (+ the pure protocol from `molecp-ssh`; Windows: + the pipe client of `molecp-platform`): it starts on
//! every prompt. This helper never touches the secret store – each helper process would cause its own OS password prompt (seen: 6–8 prompts after killing the app with
//! 3 sshfs mounts reconnecting).

mod client;
#[cfg(unix)]
mod dialog;
#[cfg(unix)]
mod fallback;
mod output;

use molecp_ssh::askpass::{self, Answer, MARKER, SOCKET_VARIABLE, VALUE_VARIABLE};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::var_os(MARKER).as_deref() != Some(std::ffi::OsStr::new("1")) {
        eprintln!("molecp-askpass: SSH_ASKPASS helper of MoleCP – started by ssh, not meant to be run directly");
        return ExitCode::from(2);
    }
    // Value mode (passphrase check with `ssh-keygen -y`): answer with the given value, no dialog. The value comes
    // via the environment, never argv (visible in `ps`).
    if let Some(value) = std::env::var_os(VALUE_VARIABLE) {
        return exit(output::print_value(value.as_encoded_bytes()));
    }
    let prompt = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    let askpass_prompt = std::env::var("SSH_ASKPASS_PROMPT").ok();
    let kind = askpass::kind(&prompt, askpass_prompt.as_deref());
    let socket = std::env::var_os(SOCKET_VARIABLE).map(PathBuf::from);

    let answer = match socket.as_deref().map(|s| client::ask(s, kind, &prompt)) {
        Some(client::Asked::Answer(answer)) => answer,
        // The app ended the touch notice ("Cancel" / ssh gone): done – no own dialog
        Some(client::Asked::NoticeEnded) => Answer::Ok(None),
        Some(client::Asked::Unreachable) | None => without_app(kind, &prompt, socket.as_deref()),
    };
    match answer {
        Answer::Ok(Some(value)) => exit(output::print_value(value.expose().as_bytes())),
        Answer::Ok(None) => ExitCode::SUCCESS,
        Answer::Cancel => ExitCode::from(1),
    }
}

/// App not reachable: own serialized dialogs (`fallback`).
#[cfg(unix)]
fn without_app(kind: askpass::Kind, prompt: &str, socket: Option<&std::path::Path>) -> Answer {
    fallback::respond_without_app(kind, prompt, socket)
}

/// App not reachable on Windows: no own dialogs (ADR 0064 addendum 2026-12-13). There is no ControlMaster/sshfs that
/// outlives the app and asks later, so a request without app is unexpected – cancel it instead of a lock file in
/// `%TEMP%` and console dialogs. A touch notice has nothing to answer and nobody to show it: it ends at once.
#[cfg(not(unix))]
fn without_app(kind: askpass::Kind, _prompt: &str, _socket: Option<&std::path::Path>) -> Answer {
    if kind == askpass::Kind::Notice {
        return Answer::Ok(None);
    }
    eprintln!("molecp-askpass: MoleCP is not reachable – start MoleCP and try again");
    Answer::Cancel
}

fn exit(printed: bool) -> ExitCode {
    if printed { ExitCode::SUCCESS } else { ExitCode::from(1) }
}
