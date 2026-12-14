//! Pure decision logic of the askpass helper and the app's askpass server:
//! prompt kinds, Keychain accounts from prompts, the socket protocol, dialog texts and the peer decision.
//!
//! The app's helper binary is the `SSH_ASKPASS` program; it forwards every request over a unix socket to the running
//! app, which shows the dialog (ADR 0004). Request format: `<kind> <ssh pid> <base64 prompt>`.

use crate::secrets::Secret;
use crate::text::{contains_ignoring_case, decode_base64, encode_base64, split_max};
use molecp_core::text::trim_blank;
use std::collections::HashSet;

/// Environment variable marking the app binary as askpass helper (`MOLECP_ASKPASS=1`).
pub const MARKER: &str = "MOLECP_ASKPASS";
/// Environment variable with the askpass socket path.
pub const SOCKET_VARIABLE: &str = "MOLECP_ASKPASS_SOCKET";
/// Value mode (passphrase check with `ssh-keygen -y`): the helper prints this variable's value, no dialog.
pub const VALUE_VARIABLE: &str = "MOLECP_ASKPASS_VALUE";
/// Settings key: send a saved passphrase without showing the dialog (default on).
pub const AUTO_FILL_KEY: &str = "askpassAutoFill";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Key passphrase or security-key PIN
    Passphrase,
    /// Server password
    Password,
    /// One-time code of a server (OTP, 2FA, verification code): never saved, never sent automatically (ADR 0024)
    Code,
    Confirm,
    HostKey,
    Notice,
}

impl Kind {
    /// Raw value in the socket protocol.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Passphrase => "passphrase",
            Kind::Password => "password",
            Kind::Code => "code",
            Kind::Confirm => "confirm",
            Kind::HostKey => "hostKey",
            Kind::Notice => "notice",
        }
    }

    pub fn from_raw(value: &str) -> Option<Self> {
        Some(match value {
            "passphrase" => Kind::Passphrase,
            "password" => Kind::Password,
            "code" => Kind::Code,
            "confirm" => Kind::Confirm,
            "hostKey" => Kind::HostKey,
            "notice" => Kind::Notice,
            _ => return None,
        })
    }

    /// Kinds whose answer is a secret typed or saved by the user (only via a dialog for foreign peers, ADR 0022).
    pub fn is_secret(self) -> bool {
        matches!(self, Kind::Passphrase | Kind::Password | Kind::Code)
    }

    /// Kinds whose cancelled dialog ends the asking ssh. ssh takes a failed askpass for an empty answer, sends it
    /// to the server and asks again – up to `NumberOfPasswordPrompts` (3) times per method, for keyboard-interactive
    /// *and* password (Linux test 2026-11-24: the password dialog came back three times after Cancel). Every empty
    /// password is a failed login on the server (lockout risk). Passphrases are not in the list: ssh stops after an
    /// empty passphrase, and a cancelled PIN has its own handling (ADR 0014).
    pub fn ends_login_on_cancel(self) -> bool {
        matches!(self, Kind::Password | Kind::Code)
    }
}

/// Answer to a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Accepted; the value (if any) is printed for ssh
    Ok(Option<Secret>),
    Cancel,
}

/// Kind of a request from ssh's prompt and `SSH_ASKPASS_PROMPT` ("none" = touch notice, "confirm").
///
/// The text of a keyboard-interactive prompt is chosen by the **server**; ssh (≥ 8.4) only puts "(user@host) " in
/// front of it. A server sent `Enter passphrase for key '/Users/u/.ssh/id_ed25519': ` that way and got the saved
/// passphrase of that key (audit 2026-11-30, ADR 0046). So: a keyboard-interactive prompt is never a key prompt or a
/// host key question, and only ssh's own wording ("Enter passphrase for …", "Enter PIN for …") is a passphrase/PIN.
/// Anything else is asked like a one-time code – dialog only, never saved, never sent automatically.
pub fn kind(prompt: &str, askpass_prompt: Option<&str>) -> Kind {
    match askpass_prompt {
        Some("none") => Kind::Notice,
        Some("confirm") => Kind::Confirm,
        _ => {
            let server_text = is_keyboard_interactive(prompt);
            if !server_text && contains_ignoring_case(prompt, "continue connecting") {
                Kind::HostKey
            } else if is_one_time_code_prompt(prompt) {
                Kind::Code
            } else if is_password_prompt(prompt) {
                Kind::Password
            } else if !server_text && is_key_prompt(prompt) {
                Kind::Passphrase
            } else {
                Kind::Code
            }
        }
    }
}

/// A keyboard-interactive prompt: ssh writes it as "(user@host) <server text>" (OpenSSH ≥ 8.4). ssh's own prompts
/// (passphrase, PIN, password, host key) never start with "(".
pub fn is_keyboard_interactive(prompt: &str) -> bool {
    let text = trim_blank(prompt);
    text.starts_with('(') && text.find(") ").is_some_and(|end| text[1..end].contains('@'))
}

/// ssh's own prompt for a key passphrase or a PIN (security key, PKCS#11 token): "Enter passphrase for key '…': ",
/// "Enter passphrase for /path: " (ssh-add), "Enter PIN for ED25519-SK key …: ", "Enter PIN for '<token>': ".
pub fn is_key_prompt(prompt: &str) -> bool {
    let text = trim_blank(prompt);
    text.starts_with("Enter passphrase for ") || text.starts_with("Enter PIN for ")
}

/// Keyboard-interactive prompt for a one-time code ("(user@host) Verification code: ", "One-time password (OATH)
/// for ‹user›:", "Enter PASSCODE:"). Prompts of the own key are never codes: "Enter passphrase for key …" and the
/// security key's "Enter PIN for ED25519-SK key …" keep their PIN logic. The "(user@host)" prefix does not count
/// (a login named "otp" must not turn its password into a code).
pub fn is_one_time_code_prompt(prompt: &str) -> bool {
    const PHRASES: [&str; 9] = [
        "verification code",
        "one-time",
        "one time",
        "two-factor",
        "two factor",
        "security code",
        "authentication code",
        "access code",
        "sms code",
    ];
    const WORDS: [&str; 7] = ["otp", "totp", "hotp", "2fa", "mfa", "passcode", "token"];
    let mut text = trim_blank(prompt);
    if contains_ignoring_case(text, "passphrase") || text.contains("PIN for ") {
        return false;
    }
    if text.starts_with('(')
        && let Some(end) = text.find(')')
    {
        text = &text[end + 1..];
    }
    if contains_ignoring_case(text, "'s password") {
        return false; // "user@host's password:"
    }
    let lower = text.to_lowercase();
    if PHRASES.iter().any(|p| lower.contains(p)) {
        return true;
    }
    let words: HashSet<&str> = lower.split(|c: char| !c.is_alphabetic() && !c.is_numeric()).collect();
    WORDS.iter().any(|w| words.contains(w))
}

/// Server password: "user@host's password: " or keyboard-interactive "(user@host) Password: ".
pub fn is_password_prompt(prompt: &str) -> bool {
    contains_ignoring_case(prompt, "password") && !contains_ignoring_case(prompt, "passphrase")
}

/// Oldest OpenSSH that marks keyboard-interactive prompts with "(user@host) " – older clients pass the server's text
/// unchanged, so a server could imitate ssh's own passphrase or password prompt (ADR 0046).
pub const MIN_OPENSSH: (u32, u32) = (8, 4);

/// `(major, minor)` from `ssh -V` output (`OpenSSH_9.6p1 Ubuntu-3ubuntu13, OpenSSL 3.0.13 30 Jan 2024`).
pub fn openssh_version(text: &str) -> Option<(u32, u32)> {
    let rest = &text[text.find("OpenSSH_")? + "OpenSSH_".len()..];
    let mut numbers = rest.split(|c: char| !c.is_ascii_digit());
    let major = numbers.next()?.parse().ok()?;
    let minor = numbers.next()?.parse().ok()?;
    Some((major, minor))
}

/// A passphrase request is for a security-key / token PIN ("Enter PIN for …" – ssh's own wording only, ADR 0046).
pub fn is_pin_prompt(prompt: &str) -> bool {
    !is_keyboard_interactive(prompt) && trim_blank(prompt).starts_with("Enter PIN")
}

/// Keychain account of a server password: "password user@host" – the same for the password and the
/// keyboard-interactive prompt of a host.
pub fn password_account(prompt: &str) -> String {
    let text = trim_blank(prompt);
    if text.starts_with('(')
        && let Some(end) = text.find(')')
    {
        return format!("password {}", &text[1..end]); // "(user@host) Password: "
    }
    if let Some(index) = text.find("'s password") {
        return format!("password {}", &text[..index]); // "user@host's password: "
    }
    format!("password {text}")
}

/// ssh:     "Enter passphrase for key '/path/`id_ed25519_sk`': " → "/path/`id_ed25519_sk`"
/// ssh-add: "Enter passphrase for /path/`id_ed25519_sk`: "      → "/path/`id_ed25519_sk`"
pub fn key_path(prompt: &str) -> Option<String> {
    if let (Some(start), Some(end)) = (prompt.find('\''), prompt.rfind('\''))
        && start < end
    {
        return Some(prompt[start + 1..end].to_owned());
    }
    let rest = prompt.strip_prefix("Enter passphrase for ")?;
    let mut path = trim_blank(rest);
    if let Some(stripped) = path.strip_suffix(':') {
        path = stripped;
    }
    if let Some(paren) = path.find(" (") {
        path = &path[..paren];
    }
    if path.is_empty() { None } else { Some(path.to_owned()) }
}

/// Keychain / session account of a passphrase or PIN request: the key path, else the whole prompt.
pub fn passphrase_account(prompt: &str) -> String {
    key_path(prompt).unwrap_or_else(|| prompt.to_owned())
}

// MARK: socket protocol

/// One request from the helper: `<kind> <ssh pid> <base64 prompt>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub kind: Kind,
    /// The asking ssh (the helper's parent) – lets the app give one ssh at a time access to the key.
    pub pid: i32,
    pub prompt: String,
}

impl Request {
    /// The line the helper sends (with the trailing newline).
    pub fn encode(&self) -> String {
        format!(
            "{} {} {}\n",
            self.kind.as_str(),
            self.pid,
            encode_base64(self.prompt.as_bytes())
        )
    }

    /// Parses a request line (without newline) on the app side; None = ignore the connection.
    /// A prompt that is not valid base64 / UTF-8 becomes "".
    pub fn parse(line: &str) -> Option<Self> {
        let parts = split_max(line, ' ', 2);
        let [kind, pid, prompt] = parts.as_slice() else {
            return None;
        };
        let kind = Kind::from_raw(kind)?;
        let pid = pid.parse::<i32>().ok()?;
        let prompt = decode_base64(prompt)
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default();
        Some(Self { kind, pid, prompt })
    }
}

/// The line the app answers with: `OK`, `OK <base64 value>` or `CANCEL` (with the trailing newline).
pub fn encode_answer(answer: &Answer) -> String {
    match answer {
        Answer::Ok(Some(value)) => format!("OK {}\n", encode_base64(value.expose().as_bytes())),
        Answer::Ok(None) => "OK\n".to_owned(),
        Answer::Cancel => "CANCEL\n".to_owned(),
    }
}

/// Parses the app's answer line on the helper side; None = the app is not reachable / answered garbage (the helper
/// then falls back to its own dialog). A value that is not base64 or not UTF-8 is `Ok(None)`.
pub fn parse_answer(line: &str) -> Option<Answer> {
    let parts = split_max(line, ' ', 1);
    match parts.first().copied() {
        Some("OK") => Some(Answer::Ok(
            parts
                .get(1)
                .and_then(|v| decode_base64(v))
                .and_then(|b| String::from_utf8(b).ok())
                .map(Secret::new),
        )),
        Some("CANCEL") => Some(Answer::Cancel),
        _ => None,
    }
}

// MARK: dialog texts

/// Title of the secret dialog of the helper itself (app not running / foreign peer).
pub fn fallback_dialog_title(prompt: &str) -> &'static str {
    match kind(prompt, None) {
        Kind::Password => "Password",
        Kind::Passphrase if is_pin_prompt(prompt) => "Security key PIN",
        Kind::Passphrase => "Key passphrase",
        _ => "One-time code",
    }
}

/// The helper's own dialog verifies a passphrase against the key file only for real passphrase prompts.
pub fn fallback_verifies_key_file(prompt: &str) -> bool {
    kind(prompt, None) == Kind::Passphrase && !is_pin_prompt(prompt)
}

pub const NOTE_APP_NOT_RUNNING: &str =
    "MoleCP is not running – start it to use your saved passwords, passphrases and PINs.";
pub const NOTE_FOREIGN_PEER: &str = "This login was not started by the running MoleCP (e.g. a mount from before a \
                                     restart), so saved values are not used.";
pub const PIN_REJECTED: &str = "The saved PIN was rejected and removed. Please enter your PIN.";
pub const PIN_SUSPICIOUS: &str = "The security key rejected a PIN that worked before. Unplug the key and plug it \
                                  back in (unless you just did), then confirm the PIN.";
pub const WRONG_PASSPHRASE: &str = "Wrong passphrase – please try again.";
pub const SAVED_PASSWORD_REJECTED: &str = "The saved password was rejected and removed. Please enter your password.";
pub const WRONG_PASSWORD: &str = "Wrong password – please try again.";
pub const CODES_NEVER_SAVED: &str = "One-time codes are never saved.";
pub const UNLOCK_REASON: &str = "unlock your saved SSH passwords, key passphrases and PINs";
pub const REMEMBER_IN_KEYCHAIN: &str = "Remember in Keychain";

/// "<note>\n\n<prompt>" – the message of the dialogs above (also the retry texts).
pub fn with_prompt(note: &str, prompt: &str) -> String {
    format!("{note}\n\n{prompt}")
}

/// Text of the "Unknown host key" dialog (ssh's prompt without the answer hint).
pub fn unknown_host_key_text(prompt: &str) -> String {
    prompt.replace(" (yes/no/[fingerprint])", "")
}

/// Text of the critical "Host key does not match" alert (only button: "Reject" → answer "no").
pub fn host_key_mismatch_text(prompt: &str, expected: &[String]) -> String {
    let host = crate::host_keys::host_in_prompt(prompt).unwrap_or_else(|| "the server".to_owned());
    let server = crate::host_keys::first_fingerprint(prompt).unwrap_or_else(|| "?".to_owned());
    format!(
        "The host key of {host} does not match the one pinned in its connection, so the connection was refused. \
         Someone may be intercepting it. If the server's key really changed, update the host key in Connections.\n\n\
         Server: {server}\nExpected: {}",
        expected.join("\n")
    )
}

// MARK: peer check (ADR 0022)

/// Who sent an askpass request. The protocol names the asking ssh, but any process of the user can connect to the
/// socket – without this check it could ask for a saved password or passphrase and get it without a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskpassPeer {
    /// The app's own helper binary, started by an ssh that this app run started (directly, via sshfs, sftp or
    /// `ProxyJump`).
    Trusted,
    /// Helper and ssh, but not started by this app run (e.g. sshfs from before a restart reconnecting):
    /// dialogs only, saved values are never used.
    Foreign,
    /// Anything else – answered with CANCEL.
    Rejected,
}

/// Process lookups the peer decision needs (platform: `proc_pidpath` / `/proc/<pid>/exe`, parent pid).
pub trait ProcessLookup {
    fn executable_path(&self, pid: i32) -> Option<String>;
    fn parent(&self, pid: i32) -> Option<i32>;
}

/// `AskpassPeer.check` without the socket: `peer_pid` from `LOCAL_PEERPID` / `SO_PEERCRED` (None if unavailable),
/// `helper_path` the expected helper executable (the bundled `molecp-askpass`),
/// `own_pid` the app process. The helper's parent must be the claimed pid and named `ssh` (ssh forks the askpass
/// program); trusted if that ssh descends from this app process (at most 16 levels).
/// The asking program is ssh: file name `ssh`, or `ssh.exe` in any letter case (Win32-OpenSSH, Windows file names
/// ignore case – ADR 0064). Both separators count, so a Windows path is never read as one long name. Nothing else
/// (`ssh-keygen`, `sshfs`, `ssh.exe.bak`) – those use the value mode.
pub fn is_ssh_program(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name == "ssh" || name.eq_ignore_ascii_case("ssh.exe")
}

pub fn check_peer(
    peer_pid: Option<i32>,
    claimed_pid: i32,
    own_pid: i32,
    helper_path: &str,
    processes: &impl ProcessLookup,
) -> AskpassPeer {
    let Some(peer) = peer_pid.filter(|p| *p > 0) else {
        return AskpassPeer::Rejected;
    };
    if processes.executable_path(peer).as_deref() != Some(helper_path) {
        return AskpassPeer::Rejected;
    }
    if processes.parent(peer) != Some(claimed_pid) {
        return AskpassPeer::Rejected;
    }
    match processes.executable_path(claimed_pid) {
        Some(ssh) if is_ssh_program(&ssh) => {}
        _ => return AskpassPeer::Rejected,
    }
    let mut current = claimed_pid;
    for _ in 0..16 {
        let Some(parent) = processes.parent(current).filter(|p| *p > 1) else {
            return AskpassPeer::Foreign;
        };
        if parent == own_pid {
            return AskpassPeer::Trusted;
        }
        current = parent;
    }
    AskpassPeer::Foreign
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn protocol_round_trip() {
        let request = Request {
            kind: Kind::HostKey,
            pid: 4242,
            prompt: "Grüße host 'x'".to_owned(),
        };
        let line = request.encode();
        assert!(line.starts_with("hostKey 4242 ") && line.ends_with('\n'));
        assert_eq!(Request::parse(line.trim_end_matches('\n')), Some(request));
        assert_eq!(Request::parse("bogus 1 eA=="), None);
        assert_eq!(Request::parse("passphrase x eA=="), None);
        assert_eq!(Request::parse("passphrase 1"), None);
        assert_eq!(
            Request::parse("passphrase 1 !!!").map(|r| r.prompt),
            Some(String::new())
        );
        let answer = Answer::Ok(Some(Secret::new("1234".to_owned())));
        assert_eq!(parse_answer(encode_answer(&answer).trim_end()), Some(answer));
        assert_eq!(parse_answer("OK"), Some(Answer::Ok(None)));
        assert_eq!(parse_answer("OK !!"), Some(Answer::Ok(None)));
        assert_eq!(parse_answer("CANCEL"), Some(Answer::Cancel));
        assert_eq!(parse_answer(""), None);
        assert_eq!(encode_answer(&Answer::Cancel), "CANCEL\n");
    }

    #[test]
    fn key_paths() {
        assert_eq!(
            key_path("Enter passphrase for key '/u/.ssh/id': ").as_deref(),
            Some("/u/.ssh/id")
        );
        assert_eq!(
            key_path("Enter passphrase for /u/.ssh/id: ").as_deref(),
            Some("/u/.ssh/id")
        );
        assert_eq!(
            key_path("Enter passphrase for /u/id (comment): ").as_deref(),
            Some("/u/id")
        );
        assert_eq!(key_path("Enter PIN for ED25519-SK key /u/id_sk: "), None);
        assert_eq!(
            passphrase_account("Enter PIN for ED25519-SK key /u/id_sk: "),
            "Enter PIN for ED25519-SK key /u/id_sk: "
        );
        assert_eq!(
            fallback_dialog_title("Enter PIN for ED25519-SK key /u/id_sk: "),
            "Security key PIN"
        );
        assert_eq!(fallback_dialog_title("Token: "), "One-time code");
        assert!(!fallback_verifies_key_file("user@host's password: "));
        assert!(fallback_verifies_key_file("Enter passphrase for key '/u/id': "));
    }

    #[test]
    fn texts() {
        assert_eq!(
            unknown_host_key_text("continue connecting (yes/no/[fingerprint])? "),
            "continue connecting? "
        );
        let text = host_key_mismatch_text(
            "host 'h (1.2.3.4)' … SHA256:abc.",
            &["SHA256:x".to_owned(), "SHA256:y".to_owned()],
        );
        assert!(
            text.starts_with("The host key of h does not match")
                && text.ends_with("Server: SHA256:abc\nExpected: SHA256:x\nSHA256:y")
        );
    }

    struct Table {
        exe: HashMap<i32, &'static str>,
        parent: HashMap<i32, i32>,
    }

    impl ProcessLookup for Table {
        fn executable_path(&self, pid: i32) -> Option<String> {
            self.exe.get(&pid).map(|s| (*s).to_owned())
        }
        fn parent(&self, pid: i32) -> Option<i32> {
            self.parent.get(&pid).copied()
        }
    }

    #[test]
    fn peer_decision() {
        // app 100 → sshfs 200 → ssh 300 → helper 400; orphan ssh 500 (parent launchd) → helper 600
        let table = Table {
            exe: HashMap::from([
                (100, "/App/app"),
                (200, "/opt/homebrew/bin/sshfs"),
                (300, "/opt/homebrew/bin/ssh"),
                (400, "/App/molecp-askpass"),
                (500, "/opt/homebrew/bin/ssh"),
                (600, "/App/molecp-askpass"),
                (700, "/tmp/evil"),
            ]),
            parent: HashMap::from([(200, 100), (300, 200), (400, 300), (500, 1), (600, 500), (700, 300)]),
        };
        let helper = "/App/molecp-askpass";
        assert_eq!(check_peer(Some(400), 300, 100, helper, &table), AskpassPeer::Trusted);
        assert_eq!(check_peer(Some(600), 500, 100, helper, &table), AskpassPeer::Foreign);
        assert_eq!(
            check_peer(Some(700), 300, 100, helper, &table),
            AskpassPeer::Rejected,
            "not the helper"
        );
        assert_eq!(
            check_peer(Some(400), 200, 100, helper, &table),
            AskpassPeer::Rejected,
            "claimed pid is not the parent"
        );
        assert_eq!(check_peer(None, 300, 100, helper, &table), AskpassPeer::Rejected);
        assert_eq!(check_peer(Some(0), 300, 100, helper, &table), AskpassPeer::Rejected);
    }

    #[test]
    fn windows_peer_decision() {
        // app 100 → ssh.exe 300 → helper 400 (ADR 0064: Win32-OpenSSH, the helper with its .exe name)
        let table = Table {
            exe: HashMap::from([
                (100, r"C:\Program Files\MoleCP\molecp.exe"),
                (300, r"C:\Windows\System32\OpenSSH\SSH.EXE"),
                (400, r"C:\Program Files\MoleCP\molecp-askpass.exe"),
            ]),
            parent: HashMap::from([(300, 100), (400, 300)]),
        };
        let helper = r"C:\Program Files\MoleCP\molecp-askpass.exe";
        assert_eq!(check_peer(Some(400), 300, 100, helper, &table), AskpassPeer::Trusted);
    }
}
