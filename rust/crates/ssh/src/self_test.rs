//! Self-test cases of this crate (sections pinErrors, promptKinds, hostKeys incl. knownHostsFile, sftp) – check
//! names are stable, `tests/regression.sh` counts them.

use crate::askpass::{self, Kind};
use crate::host_keys::{
    conflicts_in_texts, fingerprint, fingerprints_in_lookup, first_fingerprint, hash_known_hosts, host_in_prompt,
    is_conflict, known_hosts_name, pin_owner, remove,
};
use crate::sftp::{Attributes, FileKind, RemoteFile, Response, SftpError, Writer, codes, path};
use crate::ssh_output;
use molecp_core::check::Checks;
use molecp_core::connections::servers_of;
use std::collections::BTreeSet;

/// Runs the checks in a fixed order (pinErrors, promptKinds, hostKeys, then sftp).
pub fn run(c: &mut Checks) {
    pin_errors(c);
    prompt_kinds(c);
    host_keys(c);
    sftp(c);
    remote_commands(c);
    askpass_programs(c);
    sealed_file(c);
    password_slot(c);
    cloud_sessions(c);
    shell_checks(c);
    log_commands(c);
}

/// Log modules (ADR 0062): fixed scripts, every value one quoted word, the jq program on stdin.
fn log_commands(c: &mut Checks) {
    use crate::log_cmd::{GrepStep, RunLimits, grep_run, jq_run, list_files, parse_files, tail};
    let limits = RunLimits {
        seconds: 5,
        max_bytes: 100,
    };
    let hostile = "/var/log/a'b $(id) `id`;x.log";
    let base = list_files("/var/log/x.log", true).map(|s| s.command.split(" molecp-log ").next().map(str::to_owned));
    let other = list_files(hostile, true).map(|s| s.command.split(" molecp-log ").next().map(str::to_owned));
    c.expect(
        matches!((&base, &other), (Ok(a), Ok(b)) if a == b)
            && tail(hostile, 5, 100)
                .is_ok_and(|s| s.command.ends_with(r"'/var/log/a'\''b $(id) `id`;x.log' '5' '100'")),
        "logCommands: the script never changes, a path is one quoted word",
    );
    c.expect(
        list_files("/var/log/*/x.log", true).is_err()
            && list_files("/var/log/[ab].log", true).is_err()
            && list_files("/var/log/*", true).is_err()
            && tail("/var/log/*.log", 1, 1).is_err()
            && jq_run(&["/var/log/a?.log".into()], "{}", "inputs", limits).is_err()
            && list_files("/var/log/../../etc/shadow", false).is_err()
            && list_files("/var/log/a\\b.log", true).is_err()
            && tail("/var/log/a\nb.log", 1, 1).is_err()
            && tail("relative.log", 1, 1).is_err(),
        "logCommands: wildcards outside the listing's file name, [ ], \"..\", backslashes, control characters and \
         relative paths are refused",
    );
    let word = |w: &str| GrepStep {
        words: vec![w.to_owned()],
        ignore_case: false,
    };
    c.expect(
        grep_run(&[], &[word("a/b")], true, limits).is_err()
            && grep_run(&[], &[word("$(id)")], true, limits).is_err()
            && grep_run(&[], &[word("GET /x")], true, limits).is_err()
            && grep_run(&[], &[word("status=404")], true, limits).is_ok(),
        "logCommands: grep words hold only plain characters",
    );
    c.expect(
        jq_run(&["/var/log/a.log".into()], "{}", "inputs", limits)
            .is_ok_and(|s| s.stdin == b"inputs" && !s.command.contains("inputs")),
        "logCommands: the jq program travels on stdin",
    );
    let (files, _) = parse_files(
        "1 2 /var/log/a.log\n1 3 /var/log/a.log.d/x\n1 4 /etc/passwd\n",
        "/var/log/a.log",
    );
    c.expect(
        files.len() == 1,
        "logCommands: listed files must lie next to the log and start with its name",
    );
    let (files, _) = parse_files(
        "1 2 /var/log/nginx/a.access.log\n1 3 /var/log/nginx/b.access.log.1\n1 4 /var/log/nginx/error.log\n\
         1 5 /var/log/nginx/x/c.access.log\n",
        "/var/log/nginx/*.access.log",
    );
    c.expect(
        files.len() == 2,
        "logCommands: a wildcard name takes only the matching files of its own folder",
    );
}

/// AWS Session Manager (ADR 0047): the CLI's own errors become a next step; a PIN error stays a PIN error.
fn cloud_sessions(c: &mut Checks) {
    let explain = |line: &str| ssh_output::explain("Connection closed by UNKNOWN port 65535", line).message;
    c.expect(
        explain("SessionManagerPlugin is not found. Please refer to SessionManager Documentation here")
            .contains("plugin is not installed"),
        "cloud: missing Session Manager plugin",
    );
    c.expect(
        explain("Error when retrieving token from sso: Token has expired and refresh failed").contains("aws sso login"),
        "cloud: expired SSO login",
    );
    c.expect(
        explain(
            "An error occurred (TargetNotConnected) when calling the StartSession operation: i-0123abcd is not \
                 connected.",
        )
        .contains("not connected to AWS Systems Manager"),
        "cloud: instance not connected",
    );
    c.expect(
        ssh_output::cloud_session_problem("debug1: Token has expired").is_none()
            && ssh_output::cloud_session_problem("Permission denied (publickey).").is_none(),
        "cloud: debug lines and ssh errors are no cloud problem",
    );
}

/// Shell check before a terminal opens: nologin / `ForceCommand` refuse, ssh errors stay unclear (the terminal opens
/// and shows them), the server's message is one clean line.
fn shell_checks(c: &mut Checks) {
    use ssh_output::{SHELL_MESSAGE_MAX, ShellCheck, shell_check};
    c.expect(
        shell_check(Some(0), "") == ShellCheck::Available && shell_check(Some(0), "Welcome\n") == ShellCheck::Available,
        "shell check: status 0 opens the terminal",
    );
    c.expect(
        shell_check(Some(1), "This account is currently not available.\n")
            == ShellCheck::Refused {
                message: Some("This account is currently not available.".into()),
            }
            && shell_check(Some(1), "This service allows sftp connections only.\n")
                == ShellCheck::Refused {
                    message: Some("This service allows sftp connections only.".into()),
                }
            && shell_check(Some(1), "") == ShellCheck::Refused { message: None },
        "shell check: nologin, false and ForceCommand internal-sftp are refused",
    );
    c.expect(
        shell_check(Some(255), "Control socket connect: No such file or directory") == ShellCheck::Unclear
            && shell_check(None, "") == ShellCheck::Unclear
            && shell_check(Some(-1), "") == ShellCheck::Unclear,
        "shell check: ssh errors and timeouts are unclear",
    );
    c.expect(
        ssh_output::shell_refused("This service allows sftp connections only.")
            && ssh_output::shell_refused("This account is currently not available.")
            && ssh_output::shell_refused("subsystem request failed\nshell request failed on channel 0")
            && !ssh_output::shell_refused("The server did not answer within 2 minutes")
            && !ssh_output::shell_refused("Control socket connect(/x/cm-a): No such file or directory")
            && !ssh_output::shell_refused("ssh: connect to host h port 22: Connection refused"),
        "shell refused: SFTP-only and nologin logins, never ssh or network errors",
    );
    let long = "x".repeat(SHELL_MESSAGE_MAX + 50);
    let refused = |output: &str| match shell_check(Some(1), output) {
        ShellCheck::Refused { message } => message,
        _ => None,
    };
    c.expect(
        refused("debug1: noise\nAuthenticated to host\n\u{1b}[31mNo shell\u{7}\r\nsecond line").as_deref()
            == Some("[31mNo shell")
            && refused(&long).is_some_and(|m| m.chars().count() == SHELL_MESSAGE_MAX + 1 && m.ends_with('…'))
            && refused("\u{202E}evil\n").as_deref() == Some("evil"),
        "shell check: server message is one line without control characters, capped",
    );
}

/// Secrets file (ADR 0043): a wrong key or a changed byte never opens, a typo in the key text is caught.
fn sealed_file(c: &mut Checks) {
    use crate::sealed::{KeyTextError, MasterKey, OpenError, open, seal};
    let (Some(key), Some(other)) = (MasterKey::from_bytes(&[1; 32]), MasterKey::from_bytes(&[2; 32])) else {
        c.expect(false, "sealed: keys");
        return;
    };
    let sealed = seal(&key, &[5; 24], b"{}").unwrap_or_default();
    let mut changed = sealed.clone();
    if let Some(last) = changed.last_mut() {
        *last ^= 1;
    }
    c.expect(
        open(&key, &sealed).as_deref() == Ok(b"{}".as_slice())
            && open(&other, &sealed) == Err(OpenError::WrongKey)
            && open(&key, &changed) == Err(OpenError::Damaged)
            && open(&key, b"{}") == Err(OpenError::NotSealed),
        "sealed: only the right key opens an unchanged file",
    );
    let text = key.to_text();
    let typo = format!(
        "{}{}{}",
        &text[..6],
        if &text[6..7] == "A" { "B" } else { "A" },
        &text[7..]
    );
    c.expect(
        MasterKey::parse(&text).is_ok_and(|k| k == key) && MasterKey::parse(&typo) == Err(KeyTextError::Checksum),
        "sealed: key text round trip, typos are refused",
    );
}

/// Unlock password (ADR 0059): only the right password opens the slot, a changed slot or file never opens, the
/// values' seal covers the slot, a file without a slot stays version 1.
fn password_slot(c: &mut Checks) {
    use crate::sealed::{
        KdfParams, MasterKey, OpenError, PasswordSlot, SlotError, holds_no_values, open, password_problem, read_header,
        seal, seal_with,
    };
    let Some(key) = MasterKey::from_bytes(&[1; 32]) else {
        c.expect(false, "password slot: key");
        return;
    };
    let Some(slot) = PasswordSlot::wrap(&key, b"correct horse battery", KdfParams::MINIMUM, [3; 16], [4; 24]) else {
        c.expect(false, "password slot: wrap");
        return;
    };
    let id = key.key_id();
    c.expect(
        slot.unwrap(b"correct horse battery", &id).is_ok_and(|k| k == key)
            && slot.unwrap(b"correct horse batterY", &id) == Err(SlotError::WrongPassword)
            && slot.unwrap(b"correct horse battery", &[0; 8]) == Err(SlotError::WrongPassword),
        "password slot: only the right password opens it, bound to the file's key id",
    );
    let file = seal_with(&key, Some(&slot), &[5; 24], b"{}").unwrap_or_default();
    let header = read_header(&file);
    let mut changed_slot = file.clone();
    if let Some(b) = changed_slot.get_mut(30) {
        *b ^= 1; // inside the slot's salt
    }
    let changed_slot_opens = read_header(&changed_slot)
        .ok()
        .and_then(|h| h.slot)
        .is_some_and(|s| s.unwrap(b"correct horse battery", &id).is_ok());
    let mut costly = file.clone();
    if let Some(b) = costly.get_mut(21) {
        *b = 0xff; // memory cost far above the bound
    }
    c.expect(
        open(&key, &file).as_deref() == Ok(b"{}".as_slice())
            && header.is_ok_and(|h| h.slot == Some(slot.clone()))
            && !changed_slot_opens
            && open(&key, &changed_slot) == Err(OpenError::Damaged)
            && read_header(&costly).is_err()
            && file.get(6) == Some(&2)
            && seal(&key, &[5; 24], b"{}").is_some_and(|v1| v1.get(6) == Some(&1) && holds_no_values(&v1))
            && holds_no_values(&file),
        "password slot: the header (slot included) is sealed with the values, bounds checked, version 1 without slot",
    );
    c.expect(
        password_problem("short").is_some()
            && password_problem("            ").is_some()
            && password_problem("twelve chars").is_none()
            && password_problem("with\nbreak and more").is_some(),
        "password slot: at least 12 characters, no control characters",
    );
}

/// SCP file sources (ADR 0037): a path reaches the remote shell only single-quoted, never with a line break.
/// Askpass peer check (ADR 0022, Windows ADR 0064): only ssh itself may ask – by file name, never a look-alike.
fn askpass_programs(c: &mut Checks) {
    use crate::askpass::is_ssh_program;
    c.expect(
        is_ssh_program("/opt/homebrew/bin/ssh")
            && is_ssh_program(r"C:\Windows\System32\OpenSSH\ssh.exe")
            && is_ssh_program(r"C:\Program Files\OpenSSH\SSH.EXE"),
        "askpass peer: ssh and ssh.exe (any case, both separators) ask",
    );
    c.expect(
        !is_ssh_program("/usr/bin/ssh-keygen")
            && !is_ssh_program(r"C:\Windows\System32\OpenSSH\ssh-keygen.exe")
            && !is_ssh_program(r"C:\tmp\ssh.exe.bak")
            && !is_ssh_program("/usr/bin/sshfs")
            && !is_ssh_program(r"C:\ssh\evil.exe"),
        "askpass peer: ssh-keygen, sshfs and look-alikes are not ssh",
    );
}

fn remote_commands(c: &mut Checks) {
    use crate::remote_cmd::{list_command, parse_listing, quote};
    c.expect(
        quote("x'; rm -rf ~; '").as_deref() == Ok(r"'x'\''; rm -rf ~; '\'''")
            && quote("a\nb").is_err()
            && list_command("/srv/$(id)").is_ok_and(|cmd| cmd.contains("'/srv/$(id)'")),
        "remote commands: paths are single-quoted, line breaks refused",
    );
    c.expect(
        quote(r"\';id;#").as_deref() == Ok(r"''\\''\'';id;#'") && quote(r"C:\logs").as_deref() == Ok(r"'C:'\\'logs'"),
        "remote commands: a backslash stands outside the quotes (fish reads \\' inside them as an escape)",
    );
    c.expect(
        parse_listing("f\t1\t1\t../evil\nf\t2\t1\tok.txt\n").0.len() == 1,
        "remote commands: unsafe names in a listing are skipped",
    );
}

// MARK: security-key PIN errors (ADR 0014)

pub fn pin_errors(c: &mut Checks) {
    let wrong = "sign_and_send_pubkey: signing failed for ED25519-SK \"/Users/u/.ssh/id_ed25519_sk\": incorrect passphrase supplied to decrypt private key";
    let device = "sign_and_send_pubkey: signing failed for ED25519-SK \"/Users/u/.ssh/id_ed25519_sk\": invalid format";
    c.expect(
        ssh_output::is_pin_error(wrong),
        "pin: incorrect passphrase on -SK key = wrong PIN",
    );
    c.expect(
        !ssh_output::is_pin_error(device) && ssh_output::is_key_error(device),
        "pin: invalid format = key error, PIN kept",
    );
    c.expect(
        !ssh_output::is_pin_error(&format!("debug1: {wrong}")),
        "pin: debug lines never count",
    );
    c.expect(
        ssh_output::is_noise(
            "/bin/fish: /tmp/.mount_MoleCPLeMKbe/usr/lib/libpcre2-8.so.0: no version information available (required by /bin/fish)"
        ) && !ssh_output::is_noise("no such identity: /home/u/.ssh/id_dev: No such file or directory"),
        "output: dynamic linker warnings are noise, real errors are not",
    );
    c.expect(
        !ssh_output::is_pin_error(&wrong.replace("ED25519-SK", "ED25519")),
        "pin: normal key is no PIN error",
    );
    c.expect(
        ssh_output::is_unreachable("ssh: connect to host x port 22: Operation timed out"),
        "ssh: timeout = unreachable",
    );
    c.expect(
        ssh_output::login_failed_server_down("ssh: connect to host 192.0.2.5 port 2222: Connection refused")
            && ssh_output::login_failed_server_down(
                "Authenticated to jump.example.com ([192.0.2.1]:2222) using \"publickey\".\n\
                 channel 0: open failed: connect failed: Connection refused\nstdio forwarding failed\n\
                 Connection closed by UNKNOWN port 65535",
            )
            && ssh_output::login_failed_server_down("kex_exchange_identification: read: Connection reset by peer")
            && ssh_output::login_failed_server_down(
                "banner exchange: Connection to UNKNOWN port -1: Connection refused",
            ),
        "remount: refused / reset / target refused behind the jump host = server down, try again",
    );
    c.expect(
        !ssh_output::login_failed_server_down("dev@192.0.2.5: Permission denied (publickey).")
            && !ssh_output::login_failed_server_down(
                "kex_exchange_identification: read: Connection reset by peer\nNot allowed at this time",
            )
            && !ssh_output::login_failed_server_down(&format!("{wrong}\nConnection closed by 192.0.2.5 port 2222"))
            && !ssh_output::login_failed_server_down(
                "debug1: connect to address 192.0.2.5 port 22: Connection refused",
            )
            && !ssh_output::login_failed_server_down(""),
        "remount: a rejected login, a wrong PIN, penalties and debug lines are never retried",
    );
    c.expect(
        ssh_output::is_jump_master_error("mux_client_request_session: read from master failed"),
        "ssh: mux error = jump master",
    );
    c.expect(
        ssh_output::is_forward_refused("channel 2: open failed: administratively prohibited: open failed"),
        "ssh: refused forward = no port forwarding for this login",
    );
    c.expect(
        !ssh_output::is_forward_refused("debug1: channel 2: open failed: administratively prohibited: open failed")
            && !ssh_output::is_forward_refused("channel 2: open failed: connect failed: Connection refused"),
        "ssh: debug lines and a refused target port are no forwarding ban",
    );
}

// MARK: askpass prompt kinds (which prompts may be saved / sent automatically)

pub fn prompt_kinds(c: &mut Checks) {
    let cases: [(&str, Option<&str>, Kind); 24] = [
        // the own key – the security key's logic must stay exactly as it is
        (
            "Enter PIN for ED25519-SK key /Users/u/.ssh/id_ed25519_sk: ",
            None,
            Kind::Passphrase,
        ),
        (
            "Enter PIN for ECDSA-SK key /Users/u/.ssh/id_ecdsa_sk: ",
            None,
            Kind::Passphrase,
        ),
        (
            "Enter passphrase for key '/Users/u/.ssh/id_ed25519': ",
            None,
            Kind::Passphrase,
        ),
        (
            "Enter passphrase for /Users/u/.ssh/id_token_ed25519: ",
            None,
            Kind::Passphrase,
        ),
        ("Enter PIN for 'OTP token': ", None, Kind::Passphrase), // PKCS#11 token PIN
        (
            "Confirm user presence for key ED25519-SK SHA256:abc",
            Some("none"),
            Kind::Notice,
        ),
        ("Allow use of key?", Some("confirm"), Kind::Confirm),
        (
            "The authenticity of host 'h (1.2.3.4)' can't be established.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ",
            None,
            Kind::HostKey,
        ),
        // server passwords
        ("user@host's password: ", None, Kind::Password),
        ("(user@host) Password: ", None, Kind::Password),
        ("(otp@host) Password: ", None, Kind::Password),
        ("(token.user@host) Password: ", None, Kind::Password),
        // one-time codes
        ("(user@host) Verification code: ", None, Kind::Code),
        ("One-time password (OATH) for `user': ", None, Kind::Code),
        ("Enter PASSCODE: ", None, Kind::Code),
        ("(user@host) OTP: ", None, Kind::Code),
        ("Two-factor authentication code: ", None, Kind::Code),
        ("Token: ", None, Kind::Code),
        ("Password + OTP: ", None, Kind::Code),
        // keyboard-interactive text is chosen by the server: never a key prompt or host key question (ADR 0046)
        (
            "(u@evil.example.com) Enter passphrase for key '/Users/u/.ssh/id_ed25519': ",
            None,
            Kind::Code,
        ),
        (
            "(u@evil.example.com) Enter PIN for ED25519-SK key /Users/u/.ssh/id_ed25519_sk: ",
            None,
            Kind::Code,
        ),
        (
            "(u@evil.example.com) Are you sure you want to continue connecting (yes/no)? ",
            None,
            Kind::Code,
        ),
        ("(u@evil.example.com) Your secret: ", None, Kind::Code),
        ("Please type something: ", None, Kind::Code),
    ];
    for (prompt, askpass_prompt, kind) in cases {
        let got = askpass::kind(prompt, askpass_prompt);
        let short: String = prompt.chars().take(45).collect();
        let got_note = if got == kind {
            String::new()
        } else {
            format!(" (got {})", got.as_str())
        };
        let name = format!("askpass: “{}” → {}{got_note}", short.trim(), kind.as_str());
        c.expect(got == kind, &name);
    }
    c.expect(
        askpass::password_account("(user@host) Password: ") == "password user@host"
            && askpass::password_account("user@host's password: ") == "password user@host",
        "askpass: both password prompts share one Keychain entry",
    );
    c.expect(
        !askpass::is_pin_prompt("(u@evil.example.com) Enter PIN for ED25519-SK key /k: ")
            && askpass::is_pin_prompt("Enter PIN for ED25519-SK key /k: "),
        "askpass: a server's keyboard-interactive text is never a PIN prompt",
    );
    c.expect(
        askpass::fallback_dialog_title("(u@evil.example.com) Enter passphrase for key '/k': ") == "One-time code"
            && !askpass::fallback_verifies_key_file("(u@evil.example.com) Enter passphrase for key '/k': "),
        "askpass: a server's passphrase-like text gets no key dialog",
    );
    c.expect(
        askpass::openssh_version("OpenSSH_9.6p1 Ubuntu-3ubuntu13, OpenSSL 3.0.13 30 Jan 2024") == Some((9, 6))
            && askpass::openssh_version("OpenSSH_8.2p1 Ubuntu-4ubuntu0.11") == Some((8, 2))
            && askpass::openssh_version("OpenSSH_10.0p2, LibreSSL 3.3.6").is_some_and(|v| v >= askpass::MIN_OPENSSH)
            && askpass::openssh_version("ssh: command not found").is_none(),
        "askpass: OpenSSH version from ssh -V",
    );
}

// MARK: host keys

pub fn host_keys(c: &mut Checks) {
    let key = "AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
    let fp = "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU"; // ssh-keygen -lf
    c.expect(
        fingerprint(&format!("ssh-ed25519 {key} comment")).as_deref() == Some(fp),
        "hostkey: public key line → ssh-keygen fingerprint",
    );
    c.expect(
        fingerprint(&format!("[h]:2222 ssh-ed25519 {key}")).as_deref() == Some(fp),
        "hostkey: ssh-keyscan line with host",
    );
    c.expect(
        fingerprint(&format!("|1|abc=|def= ssh-ed25519 {key}")).as_deref() == Some(fp),
        "hostkey: hashed known_hosts line",
    );
    c.expect(
        fingerprint(&format!("{fp}=")).as_deref() == Some(fp),
        "hostkey: fingerprint padding ignored",
    );
    c.expect(fingerprint("nonsense").is_none(), "hostkey: invalid value rejected");
    let prompt = format!(
        "The authenticity of host '[sftp.example.com]:2221 ([1.2.3.4]:2221)' can't be established.\n\
         ED25519 key fingerprint is {fp}.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? "
    );
    c.expect(
        host_in_prompt(&prompt).as_deref() == Some("sftp.example.com"),
        "hostkey: host from prompt with port",
    );
    c.expect(
        first_fingerprint(&prompt).as_deref() == Some(fp),
        "hostkey: fingerprint from prompt",
    );

    c.expect(
        known_hosts_name("H.example", Some(2222)) == "[h.example]:2222"
            && known_hosts_name("h", Some(22)) == "h"
            && known_hosts_name("h", None) == "h",
        "known_hosts: lookup name with port",
    );
    let lookup = format!(
        "# Host [h]:2222 found: line 3\n|1|x=|y= ssh-ed25519 {key}\n@cert-authority *.example ssh-ed25519 {key}\n"
    );
    c.expect(
        fingerprints_in_lookup(&lookup) == [fp],
        "known_hosts: keys from ssh-keygen -F, markers ignored",
    );
    let pinned: BTreeSet<String> = BTreeSet::from([fp.to_owned()]);
    let other_fp = "SHA256:other".to_owned();
    c.expect(
        is_conflict(std::slice::from_ref(&other_fp), &pinned),
        "known_hosts: other key = conflict",
    );
    c.expect(
        !is_conflict(&[other_fp.clone(), fp.to_owned()], &pinned),
        "known_hosts: pinned key present = fine",
    );
    c.expect(
        !is_conflict(&[], &pinned),
        "known_hosts: no entry = fine (ssh asks, pin decides)",
    );
    c.expect(
        !is_conflict(&[other_fp], &BTreeSet::new()),
        "known_hosts: unpinned host never warns",
    );
    known_hosts_file(c, key, fp);
}

/// `conflicts` and `remove` against a `known_hosts` text with hashed names (as ssh's `HashKnownHosts` writes them).
/// The logic works on the text (no `ssh-keygen -H/-F/-R` on a temporary file), so these are text checks (reading
/// and writing through symlinks is the engine's job).
fn known_hosts_file(c: &mut Checks, key: &str, fp: &str) {
    let other = "AAAAC3NzaC1lZDI1NTE5AAAAIOZ1k0I3wNARgwB78SWkXbRPdkSquncHxQUAXZ4ojpih"; // another ed25519 key
    let plain = format!(
        "[pinned.example]:2222 ssh-ed25519 {other}\nok.example ssh-ed25519 {key}\nunrelated.example ssh-ed25519 {other}\n"
    );
    let mut counter = 0u8;
    let hashed = hash_known_hosts(&plain, || {
        counter = counter.wrapping_add(1);
        [counter; 20]
    });
    c.expect(!hashed.contains("pinned.example"), "known_hosts: test file hashed");

    let yaml = format!(
        "- name: pinned\n  host: Pinned.example\n  port: 2222\n  hostkey: \"{fp}\"\n\
         - name: ok\n  host: ok.example\n  port: 22\n  hostkey: ssh-ed25519 {key}\n\
         - name: unrelated\n  host: unrelated.example\n"
    );
    let Ok(servers) = servers_of(&yaml) else {
        c.expect(
            false,
            "known_hosts: hashed entry with other key found, matching and unpinned hosts not",
        );
        return;
    };
    let found = conflicts_in_texts(&servers, &[&hashed]);
    c.expect(
        found.iter().map(|f| f.server_id.as_str()).collect::<Vec<_>>() == ["pinned"]
            && found.first().is_some_and(|f| f.name == "[pinned.example]:2222"),
        "known_hosts: hashed entry with other key found, matching and unpinned hosts not",
    );
    let rest = remove(&hashed, "[pinned.example]:2222").unwrap_or_default();
    c.expect(
        !rest.is_empty() && conflicts_in_texts(&servers, &[&rest]).is_empty(),
        "known_hosts: remove clears the conflict",
    );
    // A symlinked known_hosts must stay a symlink. Pure part of that guarantee: a name that is
    // not (or no longer) in the file yields no new text, so the engine does not write the file at all.
    c.expect(
        remove(&rest, "[pinned.example]:2222").is_none(),
        "known_hosts: symlinked file stays a symlink",
    );
    c.expect(rest.lines().count() == 2, "known_hosts: other entries kept");
    c.expect(
        pin_owner(&servers, "pinned.example") == Some(("pinned".to_owned(), false))
            && pin_owner(&servers, "unrelated.example").is_none()
            && pin_owner(&servers, "elsewhere.example").is_none(),
        "hostkey: a refused host leads to the connection that pinned it (not to unpinned ones)",
    );
}

// MARK: SFTP browser (ADR 0026)

fn name_entry(w: &mut Writer, bytes: &[u8], mode: u32) {
    w.bytes(bytes);
    w.string("longname");
    w.attributes(&Attributes {
        permissions: Some(mode),
        ..Attributes::default()
    });
}

pub fn sftp(c: &mut Checks) {
    let attributes = Attributes {
        size: Some(5_000_000_000),
        permissions: Some(0o100_644),
        atime: Some(1),
        mtime: Some(1_700_000_000),
        ..Attributes::default()
    };
    let mut writer = Writer::default();
    writer.uint32(0xDEAD_BEEF);
    writer.uint64(1 << 40);
    writer.string("Grüße");
    writer.attributes(&attributes);
    let mut reader = crate::sftp::Reader::new(&writer.data);
    let round_trip = reader.uint32().ok() == Some(0xDEAD_BEEF)
        && reader.uint64().ok() == Some(1 << 40)
        && reader.string().ok().flatten().as_deref() == Some("Grüße")
        && reader.attributes().ok() == Some(attributes)
        && reader.is_at_end();
    c.expect(round_trip, "sftp: integers, strings and attributes round trip");

    let packet = Writer::packet(codes::REALPATH, Some(7), |w| w.string("."));
    c.expect(
        packet == [0, 0, 0, 10, 16, 0, 0, 0, 7, 0, 0, 0, 1, 0x2E],
        "sftp: packet = length, type, id, body",
    );

    // NAME response: ".", "..", a folder, a name that is not UTF-8, a symlink
    let mut body = Writer::default();
    body.byte(codes::NAME);
    body.uint32(3);
    body.uint32(5);
    name_entry(&mut body, b".", 0o040_755);
    name_entry(&mut body, b"..", 0o040_755);
    name_entry(&mut body, b"logs", 0o040_750);
    name_entry(&mut body, &[0x66, 0xFF, 0x6F], 0o100_644);
    name_entry(&mut body, b"current", 0o120_777);
    match Response::parse(&body.data) {
        Ok((id, Response::Name(names))) if names.len() == 5 => {
            c.expect(
                id == 3 && names[3].name.is_none(),
                "sftp: NAME parsed, non-UTF-8 name is nil",
            );
            let first = names[0].attributes;
            let files: Vec<RemoteFile> = names
                .iter()
                .filter_map(|n| {
                    n.name.clone().map(|name| RemoteFile {
                        name,
                        attributes: first,
                    })
                })
                .collect();
            c.expect(files.len() == 4, "sftp: non-UTF-8 names are skipped");
            let link = RemoteFile {
                name: "current".to_owned(),
                attributes: names[4].attributes,
            };
            let folder = RemoteFile {
                name: "logs".to_owned(),
                attributes: names[2].attributes,
            };
            c.expect(
                link.kind() == FileKind::Symlink
                    && folder.kind() == FileKind::Directory
                    && folder.permissions_text() == "drwxr-x---"
                    && link.permissions_text() == "lrwxrwxrwx",
                "sftp: kinds and ls-style permissions",
            );
        }
        _ => c.expect(false, "sftp: NAME parsed"),
    }
    let mut status = Writer::default();
    status.byte(codes::STATUS);
    status.uint32(9);
    status.uint32(codes::PERMISSION_DENIED);
    status.string("denied");
    status.string("");
    c.expect(
        Response::parse(&status.data).ok().map(|(_, r)| r)
            == Some(Response::Status {
                code: codes::PERMISSION_DENIED,
                message: "denied".to_owned(),
            }),
        "sftp: STATUS parsed",
    );
    let mut truncated = Writer::default();
    truncated.byte(codes::DATA);
    truncated.uint32(1);
    truncated.uint32(100);
    truncated.byte(1);
    c.expect(
        Response::parse(&truncated.data).is_err(),
        "sftp: truncated packet is rejected",
    );
    let mut huge = Writer::default();
    huge.byte(codes::NAME);
    huge.uint32(1);
    huge.uint32(10_000_000);
    c.expect(
        Response::parse(&huge.data).is_err(),
        "sftp: absurd name count is rejected",
    );
    c.expect(
        SftpError::Status {
            code: codes::NO_SUCH_FILE,
            message: "x".to_owned(),
            path: Some("/a".to_owned()),
        }
        .to_string()
            == "No such file or folder: /a",
        "sftp: readable status errors",
    );

    c.expect(
        path::join("/srv", "a") == "/srv/a" && path::join("/", "a") == "/a" && path::join("/srv/", "a") == "/srv/a",
        "sftp: path join",
    );
    c.expect(
        path::parent("/srv/data") == "/srv"
            && path::parent("/srv") == "/"
            && path::parent("/") == "/"
            && path::parent("/srv/data/") == "/srv",
        "sftp: parent folder",
    );
    c.expect(
        path::last_component("/srv/data/") == "data" && path::last_component("/") == "/",
        "sftp: last component",
    );
    let unsafe_names = [
        "",
        ".",
        "..",
        "a/b",
        "../x",
        "line\nbreak",
        "tab\there",
        "nul\u{0}x",
        "esc\u{1b}[31m",
    ];
    c.expect(
        unsafe_names.iter().all(|n| !path::is_safe_name(n)),
        "sftp: unsafe remote names rejected (.., /, control chars)",
    );
    c.expect(
        ["report.csv", ".hidden", "a b", "Grüße", "x..y", "-dash"]
            .iter()
            .all(|n| path::is_safe_name(n)),
        "sftp: normal names accepted",
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn self_test_passes() {
        let mut c = molecp_core::check::Checks::default();
        super::run(&mut c);
        assert!(c.failures().is_empty(), "{:?}", c.failures());
    }
}
