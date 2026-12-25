//! The real login on every OS (ADR 0064 addendum 2026-12-24): the engine starts the real OpenSSH, ssh starts the real
//! `molecp-askpass`, that asks the real askpass server (Windows: named pipe) with its peer check, and a real `sshd`
//! lets it in. Every unit test of 0.17.0 was green on Windows while no login with a prompt worked.
//!
//! Two servers run as this user on 127.0.0.1 (jump host and target, own host keys, no admin rights): pinned host
//! keys accepted without a dialog, a wrong and the right passphrase, a remembered one, a tunnel through the jump host,
//! Test Login, a wrong pin, a cancelled dialog.
//!
//! Only with `MOLECP_TEST_SSHD=1` (CI): ssh itself writes the accepted host keys to this user's `~/.ssh/known_hosts` –
//! the test removes its entries (random ports of 127.0.0.1) afterwards. With the variable set a missing `sshd` is a
//! failure, never a skip.
#![cfg(any(windows, target_os = "linux"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use molecp_auth::{Auth, AuthOptions, AuthSettings, Presenter, SecretAnswer, SecretPrompt, TouchNotice, UnlockMethod};
use molecp_core::config::GlobalOptions;
use molecp_core::models::ServerEntry;
use molecp_engine::Engine;
use molecp_engine::config::{EngineConfig, SessionStrategy, Tools};
use molecp_engine::events::{Event, EventSink};
use molecp_engine::hooks::AuthHooks;
use molecp_engine::servers::Catalog;
use molecp_engine::settings::Settings;
use molecp_engine::tunnels::TunnelStatus;
use molecp_platform::secrets::MemoryStore;
use molecp_platform::{fs, paths, tools};
use molecp_ssh::askpass::{Kind, WRONG_PASSPHRASE};
use molecp_ssh::host_keys;
use molecp_ssh::secrets::Secret;

const PASSPHRASE: &str = "right horse";
const WAIT: Duration = Duration::from_secs(60);

/// The user of the dialogs: scripted answers, everything asked is noted.
#[derive(Default)]
struct User {
    answers: Mutex<VecDeque<&'static str>>,
    asked: Mutex<Vec<SecretPrompt>>,
    unknown_hosts: Mutex<Vec<String>>,
    mismatches: Mutex<Vec<String>>,
}

impl User {
    fn types(&self, values: &[&'static str]) {
        self.asked.lock().unwrap().clear();
        *self.answers.lock().unwrap() = values.iter().copied().collect();
    }
    fn asked(&self) -> Vec<SecretPrompt> {
        self.asked.lock().unwrap().clone()
    }
}

impl Presenter for User {
    fn ask_secret(&self, prompt: &SecretPrompt) -> SecretAnswer {
        self.asked.lock().unwrap().push(prompt.clone());
        match self.answers.lock().unwrap().pop_front() {
            Some(value) => SecretAnswer::Entered {
                value: Secret::new(value.to_owned()),
                remember: false,
            },
            None => SecretAnswer::Cancelled,
        }
    }
    fn confirm(&self, _text: &str) -> bool {
        false
    }
    fn confirm_host_key(&self, text: &str) -> bool {
        self.unknown_hosts.lock().unwrap().push(text.to_owned());
        false
    }
    fn host_key_mismatch(&self, text: &str) {
        self.mismatches.lock().unwrap().push(text.to_owned());
    }
    fn touch_notice_changed(&self, _notices: &[TouchNotice]) {}
    fn ask_unlock(&self, _reason: &str) -> bool {
        true
    }
}

/// The app's bridge between engine and askpass layer (`molecp-app` `core.rs`).
struct Hooks(Arc<Auth>);

impl AuthHooks for Hooks {
    fn child_env(&self) -> Vec<(String, String)> {
        let set = self.0.child_env().set.into_iter();
        set.map(|(k, v)| (k.to_owned(), v.to_string_lossy().into_owned()))
            .collect()
    }
    fn mark_pins_verified(&self) {
        self.0.mark_pins_verified();
    }
    fn note_output(&self, text: &str, root_pid: u32) {
        self.0.note_output(text, i32::try_from(root_pid).ok());
    }
    fn login_was_cancelled(&self, root_pid: u32) -> bool {
        i32::try_from(root_pid).is_ok_and(|pid| self.0.login_was_cancelled(pid))
    }
    fn secrets_unlocked(&self) -> bool {
        self.0.is_unlocked()
    }
    fn lock_now(&self) {
        self.0.lock_now();
    }
    fn touch_notices(&self) -> Vec<String> {
        Vec::new()
    }
    fn set_testing_servers(&self, servers: Option<&[ServerEntry]>) {
        self.0.set_testing_servers(servers);
    }
}

struct Silent;

impl EventSink for Silent {
    fn emit(&self, _event: Event) {}
}

/// Everything to undo, also when an assertion fails.
struct Cleanup {
    dir: PathBuf,
    servers: Vec<Child>,
    ports: Vec<u16>,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        for server in &mut self.servers {
            let _ = server.kill();
            let _ = server.wait();
        }
        let file = fs::resolve(&paths::home().join(".ssh").join("known_hosts"));
        if let Ok(before) = std::fs::read_to_string(&file) {
            let mut text = before.clone();
            for port in &self.ports {
                let name = host_keys::known_hosts_name("127.0.0.1", Some(i64::from(*port)));
                while let Some(without) = host_keys::remove(&text, &name) {
                    text = without;
                }
            }
            if text != before {
                let _ = fs::write_private(&file, text.as_bytes());
            }
        }
        if std::thread::panicking() {
            eprintln!("logs kept in {}", self.dir.display());
        } else {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + WAIT;
    while Instant::now() < end {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    done()
}

fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

/// A path as `ssh` / `sshd` configuration files take it on every OS.
fn config_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn beside(ssh: &Path, program: &str) -> PathBuf {
    ssh.with_file_name(tools::executable_name(program))
}

fn sshd_program(ssh: &Path) -> PathBuf {
    let mut candidates = vec![beside(ssh, "sshd")];
    candidates.extend(tools::ssh_candidates().iter().map(|c| beside(c, "sshd")));
    candidates.push("/usr/sbin/sshd".into());
    let found = candidates.iter().find(|p| p.is_file()).cloned();
    found.unwrap_or_else(|| panic!("MOLECP_TEST_SSHD is set, but there is no sshd in {candidates:?}"))
}

fn generate_key(ssh: &Path, file: &Path, passphrase: &str) {
    let output = Command::new(beside(ssh, "ssh-keygen"))
        .args(["-q", "-t", "ed25519", "-N", passphrase, "-f"])
        .arg(file)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    fs::set_private_file(file).unwrap();
}

/// `SHA256:…` of a public key file – what `hostkey:` pins.
fn fingerprint(key: &Path) -> String {
    let public = std::fs::read_to_string(key.with_extension("pub")).unwrap();
    host_keys::fingerprint(public.trim()).unwrap()
}

/// `sshd` on 127.0.0.1 as this user; returns its port once it answers.
fn start_sshd(cleanup: &mut Cleanup, sshd: &Path, name: &str) -> u16 {
    let (dir, port) = (cleanup.dir.clone(), free_port());
    let config = dir.join(format!("{name}.conf"));
    let text = format!(
        "Port {port}\nListenAddress 127.0.0.1\nHostKey \"{}\"\nAuthorizedKeysFile \"{}\"\nPidFile none\n\
         StrictModes no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nAllowTcpForwarding yes\n\
         LogLevel DEBUG1\n",
        config_path(&dir.join(name)),
        config_path(&dir.join("authorized")),
    );
    std::fs::write(&config, text).unwrap();
    let log = std::fs::File::create(dir.join(format!("{name}.log"))).unwrap();
    let mut server = Command::new(sshd)
        .args(["-D", "-e", "-f"])
        .arg(&config)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .unwrap();
    let up = wait_for(|| {
        TcpStream::connect(("127.0.0.1", port)).is_ok() || server.try_wait().is_ok_and(|status| status.is_some())
    });
    let ended = server.try_wait().unwrap();
    cleanup.servers.push(server);
    cleanup.ports.push(port);
    assert!(up && ended.is_none(), "sshd {ended:?}: {}", server_logs(&dir));
    port
}

/// The servers' side of a failed login.
fn server_logs(dir: &Path) -> String {
    ["jump", "target"]
        .map(|name| {
            let log = std::fs::read(dir.join(format!("{name}.log"))).unwrap_or_default();
            format!("--- sshd {name}\n{}", String::from_utf8_lossy(&log))
        })
        .join("\n")
}

fn echo_server() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut ping = [0u8; 5];
            if stream.read_exact(&mut ping).is_ok() {
                let _ = stream.write_all(&ping);
            }
        }
    });
    port
}

fn user_name() -> String {
    ["USERNAME", "USER", "LOGNAME"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "root".into()) // cloud containers set none of them
}

fn askpass_endpoint(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        molecp_platform::peer::socket_path(&format!("test-login-{}", std::process::id()))
    } else {
        dir.join("a.sock")
    }
}

#[test]
fn logins_through_the_real_askpass() {
    if std::env::var_os("MOLECP_TEST_SSHD").is_none() {
        eprintln!("skipped: MOLECP_TEST_SSHD is not set");
        return;
    }
    let tools = Tools::detect();
    let (ssh, sshd) = (tools.ssh.clone(), sshd_program(&tools.ssh));
    // resolved: a runner's temp folder is given in its 8.3 form
    let dir = fs::resolve(&std::env::temp_dir()).join(format!("molecp-login-{}", std::process::id()));
    fs::create_private_dir(&dir).unwrap();
    let mut cleanup = Cleanup {
        dir: dir.clone(),
        servers: Vec::new(),
        ports: Vec::new(),
    };
    generate_key(&ssh, &dir.join("jump"), "");
    generate_key(&ssh, &dir.join("target"), "");
    generate_key(&ssh, &dir.join("id"), PASSPHRASE);
    std::fs::copy(dir.join("id.pub"), dir.join("authorized")).unwrap();
    let jump = start_sshd(&mut cleanup, &sshd, "jump");
    let target = start_sshd(&mut cleanup, &sshd, "target");
    let (echo, local, wrong_local) = (echo_server(), free_port(), free_port());

    let (user, key) = (user_name(), config_path(&dir.join("id")));
    let (jump_pin, target_pin) = (fingerprint(&dir.join("jump")), fingerprint(&dir.join("target")));
    let yaml = format!(
        "- name: jump\n  host: 127.0.0.1\n  port: {jump}\n  user: '{user}'\n  key: '{key}'\n  jump-host: yes\n  \
         hostkey: {jump_pin}\n  modules:\n    - type: terminal\n\
         - name: target\n  host: 127.0.0.1\n  port: {target}\n  user: '{user}'\n  key: '{key}'\n  via: jump\n  \
         hostkey: {target_pin}\n  modules:\n    - type: terminal\n    - type: forward\n      name: echo\n      \
         local-port: {local}\n      target: 127.0.0.1:{echo}\n"
    );
    let servers = molecp_core::connections::servers_of(&yaml).unwrap();

    let person = Arc::new(User::default());
    let auth = Auth::new(
        AuthOptions {
            helper: PathBuf::from(env!("CARGO_BIN_EXE_molecp-askpass")),
            socket_path: askpass_endpoint(&dir),
            ssh_keygen: beside(&ssh, "ssh-keygen"),
            settings: AuthSettings::default(),
            unlock: UnlockMethod::PresenterOnly,
        },
        Box::new(MemoryStore::default()),
        person.clone(),
    );
    let mut server = auth.start_server().unwrap();
    auth.update_servers(&servers);
    let mut config = EngineConfig::for_tests(&dir, ssh);
    config.strategy = SessionStrategy::for_this_os();
    let engine = Engine::new(
        config,
        Settings::with_default_login(&user, ""),
        Catalog {
            servers: servers.clone(),
            ..Catalog::default()
        },
        Arc::new(Hooks(auth.clone())),
        Arc::new(Silent),
    );
    let details = || {
        format!(
            "{:?}\nasked: {:?}\nhosts: {:?} {:?}\n{}\n{}",
            engine.tunnel_state("target"),
            person.asked(),
            person.unknown_hosts.lock().unwrap(),
            person.mismatches.lock().unwrap(),
            engine.log_text("target", false),
            server_logs(&dir)
        )
    };
    let settled = || {
        matches!(
            engine.tunnel_state("target"),
            TunnelStatus::Connected | TunnelStatus::Failed { .. }
        )
    };

    // Cancelled dialog: no login, and it does not count as a wrong passphrase
    person.types(&[]);
    engine.connect("target");
    assert!(wait_for(settled), "{}", details());
    assert!(
        matches!(engine.tunnel_state("target"), TunnelStatus::Failed { .. }),
        "{}",
        details()
    );
    assert_eq!(
        person.asked().first().map(|p| p.kind),
        Some(Kind::Passphrase),
        "{}",
        details()
    );

    // A wrong passphrase is noticed on this computer, the right one opens jump host and target (one dialog for both)
    person.types(&["wrong", PASSPHRASE]);
    engine.connect("target");
    assert!(
        wait_for(|| engine.tunnel_state("target") == TunnelStatus::Connected),
        "{}",
        details()
    );
    let asked = person.asked();
    assert_eq!(asked.len(), 2, "{}", details());
    assert_eq!(asked[1].note, Some(WRONG_PASSPHRASE));
    assert!(asked[0].headline.as_deref().is_some_and(|h| h.contains("jump")));
    // both host keys were unknown to ssh and accepted by their pin, without a question
    assert!(person.unknown_hosts.lock().unwrap().is_empty(), "{}", details());
    assert!(person.mismatches.lock().unwrap().is_empty(), "{}", details());

    let mut stream = TcpStream::connect(("127.0.0.1", local)).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    stream.write_all(b"ping\n").unwrap();
    let mut answer = [0u8; 5];
    stream.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"ping\n");
    drop(stream);

    // The next login uses the value of this session
    engine.disconnect("target");
    assert!(wait_for(|| engine.tunnel_state("target") == TunnelStatus::Idle));
    assert!(wait_for(|| TcpListener::bind(("127.0.0.1", local)).is_ok()));
    person.types(&[]);
    engine.connect("target");
    assert!(
        wait_for(|| engine.tunnel_state("target") == TunnelStatus::Connected),
        "{}",
        details()
    );
    assert!(person.asked().is_empty(), "{}", details());

    // Test Login
    let options = GlobalOptions {
        user: user.clone(),
        ..GlobalOptions::default()
    };
    engine.test_login("draft", servers[1].clone(), servers.clone(), options);
    assert!(wait_for(|| {
        let result = engine.login_test_result("draft");
        result.running.is_none() && !result.steps.is_empty()
    }));
    let result = engine.login_test_result("draft");
    assert!(result.steps.iter().all(|s| s.ok), "{:?}\n{}", result.steps, details());
    assert_eq!(result.host_key.as_deref(), Some(target_pin.as_str()));

    // A server with another key than the pinned one: alert, no login, no passphrase asked for
    let other = start_sshd(&mut cleanup, &sshd, "target");
    let wrong = molecp_core::connections::servers_of(&format!(
        "- name: wrong\n  host: 127.0.0.1\n  port: {other}\n  user: '{user}'\n  key: '{key}'\n  \
         hostkey: {jump_pin}\n  modules:\n    - type: forward\n      name: echo\n      \
         local-port: {wrong_local}\n      target: 127.0.0.1:{echo}\n"
    ))
    .unwrap();
    engine.disconnect("target");
    auth.update_servers(&wrong);
    engine.set_catalog(Catalog {
        servers: wrong,
        ..Catalog::default()
    });
    engine.connect("wrong");
    assert!(
        wait_for(|| matches!(engine.tunnel_state("wrong"), TunnelStatus::Failed { .. })),
        "{:?}\n{}",
        engine.tunnel_state("wrong"),
        engine.log_text("wrong", false)
    );
    assert_eq!(person.mismatches.lock().unwrap().len(), 1);
    assert!(person.asked().is_empty());

    engine.terminate_all();
    server.stop();
    drop(engine);
}
