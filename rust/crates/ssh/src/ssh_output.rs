//! Interprets `ssh -v` output: progress messages for the UI and the root-cause error.
//!
//! The functions here never change the PIN cache themselves; they return what has to happen
//! ([`AuthenticationNote`], [`Explanation::wrong_pin`]) and the engine applies it to its
//! [`crate::secrets::SecretCache`].

use crate::text::split_nonempty;
use molecp_core::text::{is_newline, trim_blank};

/// Short progress text for a verbose ssh line, if it marks a step worth showing.
pub fn progress(line: &str) -> Option<String> {
    if let Some(index) = line.find("Connecting to ") {
        let rest = &line[index + "Connecting to ".len()..];
        let host = split_nonempty(rest, ' ').next().unwrap_or("");
        return Some(format!("Connecting to {host}…"));
    }
    let text = if line.contains("Authenticating to") {
        "Authenticating…"
    } else if line.contains("Next authentication method: publickey") {
        "Loading key…"
    } else if line.contains("Next authentication method: keyboard-interactive")
        || line.contains("Next authentication method: password")
    {
        "Logging in with password…"
    } else if line.contains("Offering public key") {
        "Offering key…"
    } else if line.contains("Server accepts key") {
        "Key accepted – enter passphrase / touch your security key"
    } else if crate::text::contains_ignoring_case(line, "confirm user presence") {
        "Touch your security key…"
    } else if line.starts_with("Authenticated to") {
        "Authenticated – opening forward…"
    } else {
        return None;
    };
    Some(text.to_owned())
}

/// What a finished (or progressing) login's output means for the PIN cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AuthenticationNote {
    /// A wrong-PIN line appeared (and the login was not cancelled): `SecretCache::forget_pins` – applied first.
    pub forget_pins: bool,
    /// `Authenticated to ` appeared: `SecretCache::mark_pins_verified`.
    pub mark_verified: bool,
}

/// A successful login (jump host or target) proves the PIN entered for it: from then on the cached PIN is
/// answered automatically – also for the next hop of the same connection.
/// `login_cancelled`: the process started by the app had a cancelled dialog (`AskpassCoordinator.loginWasCancelled`)
/// – a PIN error after a cancelled dialog is not a wrong PIN. Pass false when there is no root process.
pub fn note_authentication(text: &str, login_cancelled: bool) -> AuthenticationNote {
    AuthenticationNote {
        forget_pins: lines(text).iter().any(|l| is_pin_error(l)) && !login_cancelled,
        mark_verified: text.contains("Authenticated to "),
    }
}

/// Lines that are informational even without the "debug" prefix.
pub fn is_noise(line: &str) -> bool {
    const PREFIXES: [&str; 11] = [
        "debug",
        "Authenticated to",
        "Transferred:",
        "Bytes per second:",
        "Warning: Permanently added",
        "Pseudo-terminal",
        "OpenSSH_",
        "Confirm user presence",
        "User presence confirmed",
        "$ ",                        // command line at the top of the app's log files
        "fuse: daemonize requested", // FUSE-T / newer macFUSE keep sshfs in the foreground – not an error
    ];
    // the dynamic linker about a library of another build (seen: the user's shell started by ssh for ProxyJump
    // with an AppImage's LD_LIBRARY_PATH, "/bin/fish: …/libpcre2-8.so.0: no version information available")
    PREFIXES.iter().any(|p| line.starts_with(p)) || line.contains(": no version information available (required by ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SigningFailure {
    WrongPin,
    KeyError,
}

/// Classifies "`sign_and_send_pubkey`: signing failed for ED25519-SK …: <reason>" (debug lines never count).
/// OpenSSH maps FIDO errors coarsely: PIN invalid/required (and "operation denied") become
/// "incorrect passphrase supplied …"; every other device error – touch timeout, key busy with an aborted request,
/// PIN blocked until re-plug – becomes "invalid format". Only the first can be a wrong PIN (ADR 0014).
pub fn signing_failure(line: &str) -> Option<SigningFailure> {
    if line.starts_with("debug") || !line.contains("signing failed") || !line.contains("-SK") {
        return None;
    }
    Some(if line.contains("incorrect passphrase") {
        SigningFailure::WrongPin
    } else {
        SigningFailure::KeyError
    })
}

pub fn is_pin_error(line: &str) -> bool {
    signing_failure(line) == Some(SigningFailure::WrongPin)
}

pub fn is_key_error(line: &str) -> bool {
    signing_failure(line) == Some(SigningFailure::KeyError)
}

/// No network path to the host (typically: not connected to the VPN).
pub fn is_unreachable(line: &str) -> bool {
    if line.starts_with("debug") {
        return false;
    }
    (line.starts_with("ssh: connect to host") && (line.contains("timed out") || line.contains("unreachable")))
        || line.contains("Connection timed out during banner exchange")
        || line.contains("Could not resolve hostname")
}

/// The server is not (yet) accepting ssh – down, restarting, or its sshd not listening: the reason a login after a
/// lost connection may be tried again a moment later (automatic remount, ADR 0020 addendum 2026-12-07). Behind a jump
/// host the target's refusal arrives as a failed channel of the jump connection.
pub fn is_server_down(line: &str) -> bool {
    if line.starts_with("debug") {
        return false;
    }
    is_unreachable(line)
        || (line.starts_with("ssh: connect to host")
            && (line.contains("Connection refused") || line.contains("No route to host")))
        || (line.starts_with("channel ")
            && line.contains("open failed: connect failed:")
            && ["Connection refused", "No route to host", "timed out", "unreachable"]
                .iter()
                .any(|n| line.contains(n)))
        // Win32-OpenSSH with `ConnectTimeout`: a refused address counts as connected, the banner exchange fails
        // ("banner exchange: Connection to UNKNOWN port -1: Connection refused", 2026-12-23)
        || (line.starts_with("banner exchange:")
            && ["Connection refused", "No route to host", "timed out", "unreachable"]
                .iter()
                .any(|n| line.contains(n)))
        || line.starts_with("kex_exchange_identification:")
        || line.contains("Connection reset by peer")
}

/// A failed login's output says the server is not up ([`is_server_down`]) and nothing says it answered the login:
/// a rejection (`Permission denied`, a wrong PIN, `PerSourcePenalties`' "Not allowed at this time") is never retried
/// automatically – it would only cost dialogs, touches and penalties.
pub fn login_failed_server_down(output: &str) -> bool {
    let all = lines(output);
    let answered = all.iter().any(|l| {
        !l.starts_with("debug")
            && (l.contains("Permission denied")
                || l.contains("Not allowed at this time")
                || l.contains("Too many authentication failures")
                || is_pin_error(l)
                || is_key_error(l))
    });
    !answered && all.iter().any(|l| is_server_down(l))
}

/// A failure of the AWS CLI that starts a `cloud: aws-ssm` session (ADR 0047) – its stderr reaches ssh's log,
/// followed only by ssh's generic "Connection closed by UNKNOWN port 65535". Returns the next step for the user.
pub fn cloud_session_problem(line: &str) -> Option<&'static str> {
    if line.starts_with("debug") {
        return None;
    }
    let lowered = line.to_lowercase();
    let has = |needle: &str| lowered.contains(needle);
    let hint = if has("sessionmanagerplugin is not found") {
        "the AWS Session Manager plugin is not installed – see MoleCP → Requirements"
    } else if (has("aws:") || has("/aws")) && (has("not found") || has("no such file")) {
        "the AWS CLI is not installed – see MoleCP → Requirements"
    } else if has("token has expired")
        || has("error when retrieving token from sso")
        || has("sso session associated with this profile has expired")
        || has("expiredtoken")
    {
        "your AWS login has expired – run “aws sso login” (with --profile of the connection) in a terminal, then \
         connect again"
    } else if has("unable to locate credentials") || (has("config profile") && has("could not be found")) {
        "the AWS CLI has no login for this profile – run “aws configure sso” or “aws configure” in a terminal"
    } else if has("targetnotconnected") {
        "the instance is not connected to AWS Systems Manager (instance stopped, SSM agent offline or no SSM role)"
    } else if has("accessdeniedexception") || has("not authorized to perform: ssm:startsession") {
        "your AWS role may not start Session Manager sessions on this instance (ssm:StartSession)"
    } else {
        return None;
    };
    Some(hint)
}

/// The shared `ControlMaster` of the jump host failed (e.g. jump host restarted while the master still existed).
pub fn is_jump_master_error(line: &str) -> bool {
    !line.starts_with("debug")
        && (line.starts_with("mux_client")
            || line.contains("Stdio forwarding request failed")
            || line.contains("Control socket")
            || line.contains("master hello exchange failed"))
}

/// The server refused a forward of this login: `channel 2: open failed: administratively prohibited: open failed`
/// (`restrict` / `no-port-forwarding` in `authorized_keys`, `AllowTcpForwarding no`, `AllowStreamLocalForwarding no`,
/// `PermitOpen`; checked 2026-11-24 against a local sshd). ssh keeps running and the local port listens – the
/// refusal only shows per connection, so a tunnel looked connected while every connection through it failed. A jump
/// host without forwarding prints the same line for the ProxyJump's `-W` channel.
pub fn is_forward_refused(line: &str) -> bool {
    !line.starts_with("debug") && line.contains("open failed: administratively prohibited")
}

/// Tunnel status after [`is_forward_refused`] (the engine ends such a tunnel – it can never carry a connection).
pub const FORWARD_REFUSED: &str = "Port forwarding not allowed for this login";
/// Hint shown with [`FORWARD_REFUSED`].
pub const FORWARD_REFUSED_HINT: &str = "the server refused the connection through the tunnel (open failed: \
     administratively prohibited) – the login has no port forwarding (restrict / no-port-forwarding in \
     authorized_keys, AllowTcpForwarding no in sshd_config). Ask the server's admin to allow it.";

/// Remote command of the shell check before a terminal opens: every shell (sh, bash, zsh, fish, csh) knows `exit 0`.
pub const SHELL_CHECK_COMMAND: &str = "exit 0";

/// Outcome of the shell check: `ssh -T <alias> -- exit 0` over the logged-in master, before the terminal window
/// opens. A login whose shell is `/sbin/nologin` / `/bin/false`, or with `ForceCommand internal-sftp`, logs in fine
/// (tunnels and the master need no shell) – the terminal then showed only "This account is currently not available"
/// and closed, on many Linux terminals before anyone could read it, while MoleCP showed the terminal as connected
/// (seen 2026-12-02 in testenv `ssh-nologin`: nologin and `ForceCommand internal-sftp` both end with status 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellCheck {
    /// The command ran (status 0) – open the terminal.
    Available,
    /// The server ran something other than a shell (status other than 0 / 255) – no terminal. `message` is the
    /// server's first output line (untrusted: one line, control characters removed, at most
    /// [`SHELL_MESSAGE_MAX`] characters).
    Refused { message: Option<String> },
    /// ssh itself failed (status 255, not started, timed out) – unclear, so the terminal opens as before and shows
    /// ssh's own error.
    Unclear,
}

/// The server refused to run a command for this login (an SFTP-only account, a `nologin` shell) – the error text of a
/// remote command that failed. Log modules then read with SFTP only (ADR 0062), a `SQLite` module with
/// `process: auto` reads a copy (ADR 0052 addendum). Anything else (ssh failed, timeout, a dropped master) is no such
/// refusal: the caller shows the error instead of switching to another way (audit 2026-12-16 – a short network error
/// copied the whole database file to this computer).
pub fn shell_refused(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    [
        "sftp connections only",
        "only sftp",
        "this service allows sftp",
        "not allowed to execute",
        "shell request failed",
        "account is currently not available",
    ]
    .iter()
    .any(|w| e.contains(w))
}

/// Longest server message [`ShellCheck::Refused`] keeps.
pub const SHELL_MESSAGE_MAX: usize = 160;

/// Status text when [`ShellCheck::Refused`].
pub const SHELL_REFUSED: &str = "The server allows no shell for this login";
/// Hint shown with [`SHELL_REFUSED`].
pub const SHELL_REFUSED_HINT: &str = "the login works (tunnels, files), but its shell is nologin / false or the \
     server forces another command (e.g. ForceCommand internal-sftp). Remove the terminal module of this connection \
     or ask the server's admin for a shell.";

/// Classifies the shell check from ssh's exit status (`None` = not started / timed out) and its output.
pub fn shell_check(status: Option<i32>, output: &str) -> ShellCheck {
    match status {
        Some(0) => ShellCheck::Available,
        Some(code) if code > 0 && code != 255 => ShellCheck::Refused {
            message: lines(output)
                .into_iter()
                .filter(|l| !is_noise(l))
                .map(server_line)
                .find(|l| !l.is_empty()),
        },
        _ => ShellCheck::Unclear,
    }
}

/// One line of server output made safe to show: control characters removed, blanks trimmed, length capped.
fn server_line(line: &str) -> String {
    let clean: String = line.chars().filter(|c| !molecp_core::text::is_control(*c)).collect();
    let clean = trim_blank(&clean);
    if clean.chars().count() <= SHELL_MESSAGE_MAX {
        return clean.to_owned();
    }
    let cut: String = clean.chars().take(SHELL_MESSAGE_MAX).collect();
    format!("{}…", trim_blank(&cut))
}

/// Error text for the user plus what it means for the PIN cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explanation {
    pub message: String,
    /// A wrong PIN was reported: the caller must run `SecretCache::forget_pins`.
    pub wrong_pin: bool,
}

/// Checks the whole output of a failed ssh/sshfs run and adds a hint. A wrong PIN is rejected (never retried
/// automatically); a key error keeps the PIN.
pub fn explain(message: &str, output: &str) -> Explanation {
    let output_lines = lines(output);
    let all: Vec<&str> = std::iter::once(message).chain(output_lines.iter().copied()).collect();
    let (text, wrong_pin) = if all.iter().any(|l| is_pin_error(l)) {
        (
            format!(
                "{message} – probably a wrong security key PIN. If it keeps failing, unplug the key and plug it back in."
            ),
            true,
        )
    } else if let Some(hint) = all.iter().find_map(|l| cloud_session_problem(l)) {
        (format!("{message} – {hint}."), false)
    } else if all.iter().any(|l| is_unreachable(l)) {
        (
            format!("{message} – the server is not reachable. Check your network connection (VPN?)."),
            false,
        )
    } else if all.iter().any(|l| is_forward_refused(l)) {
        (
            format!(
                "{message} – port forwarding is not allowed for this login (restrict / no-port-forwarding, \
                 AllowTcpForwarding no). A jump host needs it too – ask the server's admin to allow it."
            ),
            false,
        )
    } else if all.iter().any(|l| is_key_error(l)) {
        (
            format!(
                "{message} – the security key did not sign (touch timed out, key busy or PIN blocked until re-plug). \
                 Your PIN was kept – unplug the key and plug it back in, then try again."
            ),
            false,
        )
    } else if all.iter().any(|l| l.starts_with("subsystem request failed")) {
        (
            "The server offers no SFTP (subsystem request failed) – the file browser needs SFTP. AI file access \
             works with a files module set to protocol scp."
                .to_owned(),
            false,
        )
    } else {
        (message.to_owned(), false)
    };
    Explanation {
        message: text,
        wrong_pin,
    }
}

/// Text shown when the passphrase/PIN/password dialog of a login was closed.
pub const LOGIN_CANCELLED: &str = "Login cancelled – the login dialog was closed. Try again.";

/// Error text for a failed ssh/sshfs run started by the app: a cancelled passphrase/PIN dialog
/// (`login_cancelled`, from the askpass coordinator) is reported as such (and keeps the cached PIN), otherwise
/// [`explain`].
pub fn failure(message: &str, output: &str, login_cancelled: bool) -> Explanation {
    if login_cancelled {
        return Explanation {
            message: LOGIN_CANCELLED.to_owned(),
            wrong_pin: false,
        };
    }
    explain(message, output)
}

/// Non-empty lines, trimmed of blanks (`SSHOutput.lines`).
pub fn lines(text: &str) -> Vec<&str> {
    text.split(is_newline)
        .map(trim_blank)
        .filter(|l| !l.is_empty())
        .collect()
}

/// Progress of one login from `ssh -v` output, saying which hop it is at: behind a jump host the `ProxyJump`
/// child logs in first ("1/2 Jump host X: touch your security key"), then the server ("2/2 …"). Reused jump
/// masters don't log in again – then there is no step count.
#[derive(Debug, Clone, Default)]
pub struct LoginPhase {
    jump: Option<String>,
    on_jump: bool,
    jump_done: bool,
}

impl LoginPhase {
    pub fn progress(&mut self, line: &str) -> Option<String> {
        if line.contains("Executing proxy command:")
            && let Some(alias) = split_nonempty(line, ' ').next_back()
        {
            self.jump = Some(alias.trim_matches(|c| c == '\'' || c == '"').to_owned());
            return None;
        }
        if let Some(jump) = &self.jump
            && !self.on_jump
            && !self.jump_done
            && line.contains("Connecting to ")
        {
            self.on_jump = true;
            return Some(format!("1/2 Jump host {jump}: connecting…"));
        }
        let jump = self.jump.as_deref().unwrap_or("");
        if self.on_jump && line.starts_with("Authenticated to ") {
            self.on_jump = false;
            self.jump_done = true;
            return Some(format!("2/2 Logged in to jump host {jump} – now the server…"));
        }
        let text = progress(line)?;
        if self.on_jump {
            return Some(format!("1/2 Jump host {jump}: {text}"));
        }
        Some(if self.jump_done { format!("2/2 {text}") } else { text })
    }

    /// Latest progress text of a whole log.
    pub fn last(output: &str) -> Option<String> {
        let mut phase = LoginPhase::default();
        lines(output).into_iter().filter_map(|l| phase.progress(l)).last()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WRONG: &str = "sign_and_send_pubkey: signing failed for ED25519-SK \"/k\": incorrect passphrase supplied";

    #[test]
    fn progress_texts() {
        assert_eq!(
            progress("debug1: Connecting to h.example [1.2.3.4] port 22.").as_deref(),
            Some("Connecting to h.example…")
        );
        assert_eq!(progress("Connecting to ").as_deref(), Some("Connecting to …"));
        assert_eq!(
            progress("CONFIRM USER PRESENCE for key").as_deref(),
            Some("Touch your security key…")
        );
        assert_eq!(progress("debug1: Authenticated to x"), None);
        assert_eq!(
            progress("Authenticated to x ([1.2.3.4]:22).").as_deref(),
            Some("Authenticated – opening forward…")
        );
    }

    #[test]
    fn explain_and_failure() {
        let e = explain("Exit 255", &format!("debug1: x\n  {WRONG}  \n"));
        assert!(e.wrong_pin && e.message.ends_with("unplug the key and plug it back in."));
        let e = explain("Exit 255", "ssh: connect to host x port 22: Network is unreachable");
        assert!(!e.wrong_pin && e.message.ends_with("Check your network connection (VPN?)."));
        let e = explain(
            "Exit 255",
            "sign_and_send_pubkey: signing failed for ECDSA-SK \"/k\": invalid format",
        );
        assert!(!e.wrong_pin && e.message.contains("Your PIN was kept"));
        assert_eq!(explain("x", "").message, "x");
        let e = explain("Exit 255", "subsystem request failed on channel 0");
        assert!(!e.wrong_pin && e.message.starts_with("The server offers no SFTP"));
        let e = explain(
            "channel 0: open failed: administratively prohibited: open failed",
            "stdio forwarding failed",
        );
        assert!(!e.wrong_pin && e.message.contains("port forwarding is not allowed for this login"));
        let f = failure("Exit 255", WRONG, true);
        assert!(!f.wrong_pin && f.message == LOGIN_CANCELLED);
    }

    #[test]
    fn authentication_note() {
        let n = note_authentication(&format!("{WRONG}\nAuthenticated to j ([1.2.3.4]:22)."), false);
        assert!(n.forget_pins && n.mark_verified);
        assert!(!note_authentication(WRONG, true).forget_pins);
        assert_eq!(
            note_authentication("Authenticated to", false),
            AuthenticationNote::default()
        );
    }

    #[test]
    fn login_phase_with_jump_host() {
        let log = "debug1: Executing proxy command: exec ssh -W '[h]:22' 'GatewayJump'\n\
                   debug1: Connecting to jump.example [1.2.3.4] port 2222.\n\
                   debug1: Next authentication method: publickey\n\
                   Authenticated to jump.example ([1.2.3.4]:2222) using \"publickey\".\n\
                   debug1: Server accepts key: x";
        let mut phase = LoginPhase::default();
        let texts: Vec<String> = lines(log).into_iter().filter_map(|l| phase.progress(l)).collect();
        assert_eq!(
            texts,
            vec![
                "1/2 Jump host GatewayJump: connecting…",
                "1/2 Jump host GatewayJump: Loading key…",
                "2/2 Logged in to jump host GatewayJump – now the server…",
                "2/2 Key accepted – enter passphrase / touch your security key",
            ]
        );
        assert_eq!(
            LoginPhase::last("debug1: Offering public key: x").as_deref(),
            Some("Offering key…")
        );
    }
}
