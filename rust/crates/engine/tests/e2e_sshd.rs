//! End to end against a local sshd started by the test (`/opt/homebrew/sbin/sshd -D` as the user on 127.0.0.1,
//! own host key, key without passphrase, `internal-sftp`, everything in a temp dir – rules 10-workflow): tunnel
//! with a working forward, session master start/stop via the file browser, SFTP list/upload/mkdir/rename/download/
//! delete, `sftp -b` upload and the login test. ssh runs through a wrapper that adds the temp `known_hosts` and key,
//! so nothing reads or writes the user's real `~/.ssh`. Skipped when Homebrew OpenSSH is not installed.
#![cfg(unix)] // a local sshd and fake ssh shell scripts
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use common::{engine, free_port, script, settings, temp_dir, wait_for};
use molecp_engine::browser::BrowserState;
use molecp_engine::config::EngineConfig;
use molecp_engine::hooks::NoAuth;
use molecp_engine::sessions::SessionStatus;
use molecp_engine::tunnels::TunnelStatus;
use molecp_engine::uploads::UploadStatus;

const SSH: &str = "/opt/homebrew/bin/ssh";
const SFTP: &str = "/opt/homebrew/bin/sftp";
const SSHD: &str = "/opt/homebrew/sbin/sshd";
const T: Duration = Duration::from_secs(30);

struct Sshd(std::process::Child);

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn keygen(path: &Path) {
    let ok = Command::new("/opt/homebrew/bin/ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(path)
        .stdout(Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

fn start_sshd(dir: &Path, port: u16) -> Sshd {
    start_sshd_with(dir, port, "")
}

/// `extra`: further `sshd_config` lines (e.g. `ForceCommand`).
fn start_sshd_with(dir: &Path, port: u16, extra: &str) -> Sshd {
    keygen(&dir.join("hostkey"));
    keygen(&dir.join("id"));
    std::fs::copy(dir.join("id.pub"), dir.join("authorized_keys")).unwrap();
    let host_pub = std::fs::read_to_string(dir.join("hostkey.pub")).unwrap();
    let key: Vec<&str> = host_pub.split_whitespace().take(2).collect();
    std::fs::write(
        dir.join("known_hosts"),
        format!("[127.0.0.1]:{port} {}\n", key.join(" ")),
    )
    .unwrap();
    let d = dir.display();
    std::fs::write(
        dir.join("sshd_config"),
        format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/hostkey\nAuthorizedKeysFile {d}/authorized_keys\n\
             UsePAM no\nStrictModes no\nPidFile none\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n\
             AllowTcpForwarding yes\nSubsystem sftp internal-sftp\nLogLevel ERROR\n{extra}"
        ),
    )
    .unwrap();
    let log = std::fs::File::create(dir.join("sshd.log")).unwrap();
    let child = Command::new(SSHD)
        .args(["-D", "-e", "-f"])
        .arg(dir.join("sshd_config"))
        .stderr(log)
        .spawn()
        .unwrap();
    let sshd = Sshd(child);
    assert!(
        wait_for(Duration::from_secs(10), || TcpStream::connect(("127.0.0.1", port))
            .is_ok()),
        "sshd did not start"
    );
    sshd
}

fn echo_server() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok() {
                    let mut s = stream;
                    let _ = s.write_all(line.as_bytes());
                }
            });
        }
    });
    port
}

#[test]
fn tunnel_master_browser_upload_login_test() {
    if !Path::new(SSHD).exists() || !Path::new(SSH).exists() || !Path::new(SFTP).exists() {
        return; // Homebrew OpenSSH missing
    }
    let dir = temp_dir("e2e");
    let port = free_port();
    let _sshd = start_sshd(&dir, port);
    let d = dir.display();
    // wrapper: temp known_hosts + key on top of the engine's arguments (command line wins over the config)
    let ssh = script(
        &dir,
        "ssh",
        &format!(
            "exec {SSH} -o UserKnownHostsFile={d}/known_hosts -o StrictHostKeyChecking=yes -o IdentityFile={d}/id \
             -o IdentitiesOnly=yes \"$@\""
        ),
    );
    script(&dir, "sftp", &format!("exec {SFTP} \"$@\""));
    let remote = dir.join("remote");
    std::fs::create_dir_all(&remote).unwrap();
    let remote = std::fs::canonicalize(&remote).unwrap();
    let echo = echo_server();
    let local_port = free_port();
    let yaml = format!(
        "- name: t1\n  group: test\n  host: 127.0.0.1\n  port: {port}\n  modules:\n    - type: terminal\n\
         \x20   - type: forward\n      name: echo\n      local-port: {local_port}\n      target: 127.0.0.1:{echo}\n\
         \x20   - type: files\n      path: {0}\n    - type: mount\n      path: {0}\n      mount: e2e\n",
        remote.display()
    );
    let user = std::env::var("USER").unwrap();
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings(&user),
        &yaml,
        Arc::new(NoAuth::default()),
    );

    // tunnel: connect → forward works → disconnect frees the port
    e.connect("t1");
    assert!(
        wait_for(T, || e.tunnel_state("t1") == TunnelStatus::Connected),
        "{:?}\n{}",
        e.tunnel_state("t1"),
        e.log_text("t1", false)
    );
    let mut stream = TcpStream::connect(("127.0.0.1", local_port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream.write_all(b"ping\n").unwrap();
    let mut answer = [0u8; 5];
    stream.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"ping\n");
    drop(stream);
    e.disconnect("t1");
    assert!(wait_for(T, || e.tunnel_state("t1") == TunnelStatus::Idle));
    assert!(wait_for(T, || TcpListener::bind(("127.0.0.1", local_port)).is_ok()));

    // file browser over the SFTP endpoint: logs in with the server's master (same login)
    let key = e.open_browser("t1", true).unwrap();
    assert_eq!(key, "t1-sftp");
    assert!(
        wait_for(T, || e.browser_view(&key).is_some_and(|v| v.info.state
            == BrowserState::Ready
            && !v.info.path.is_empty())),
        "{:?}\n{}",
        e.browser_view(&key).map(|v| v.info.state),
        e.log_text("t1", false)
    );
    assert_eq!(e.browser_view(&key).unwrap().info.path, remote.to_string_lossy());
    assert!(dir.join("cm-t1").exists(), "master socket");
    assert!(
        e.snapshot()
            .sessions
            .iter()
            .any(|s| s.alias == "t1" && s.status == SessionStatus::Ready && !s.terminal)
    );

    let names = |e: &molecp_engine::Engine| -> Vec<String> {
        e.browser_view("t1-sftp")
            .map(|v| v.entries.into_iter().map(|x| x.name).collect())
            .unwrap_or_default()
    };
    let idle = |e: &molecp_engine::Engine| e.browser_view("t1-sftp").is_some_and(|v| !v.info.busy && !v.loading);
    let local = dir.join("local");
    std::fs::create_dir_all(local.join("folder")).unwrap();
    std::fs::write(local.join("a.txt"), "hello sftp").unwrap();
    std::fs::write(local.join("folder/inner.txt"), "inner").unwrap();
    e.browser_upload(&key, vec![local.join("a.txt"), local.join("folder")], None);
    assert!(wait_for(T, || idle(&e)
        && names(&e).contains(&"a.txt".to_owned())
        && names(&e).contains(&"folder".to_owned())));
    assert_eq!(
        std::fs::read_to_string(remote.join("folder/inner.txt")).unwrap(),
        "inner"
    );
    assert!(
        e.browser_view(&key)
            .unwrap()
            .message
            .is_some_and(|m| !m.failed && m.text.starts_with("Uploaded 2 files"))
    );

    e.browser_mkdir(&key, "sub").unwrap();
    assert!(e.browser_mkdir(&key, "../x").is_err(), "unsafe name");
    e.browser_rename(&key, "a.txt", "b.txt").unwrap();
    assert!(e.browser_rename(&key, "b.txt", "sub").is_err(), "target exists");
    assert!(names(&e).contains(&"b.txt".to_owned()) && names(&e).contains(&"sub".to_owned()));

    let downloads = dir.join("dl");
    std::fs::create_dir_all(&downloads).unwrap();
    e.browser_download(&key, &["b.txt".to_owned(), "folder".to_owned()], downloads.clone());
    assert!(wait_for(T, || idle(&e)
        && downloads.join("b.txt").exists()
        && downloads.join("folder/inner.txt").exists()));
    assert_eq!(std::fs::read_to_string(downloads.join("b.txt")).unwrap(), "hello sftp");
    assert!(!downloads.join(".b.txt.molecp-download").exists());

    let plan = e
        .browser_plan_delete(&key, &["b.txt".to_owned(), "sub".to_owned(), "folder".to_owned()])
        .unwrap();
    assert_eq!((plan.files, plan.folders), (2, 2));
    e.browser_confirm_delete(&key);
    assert!(wait_for(T, || idle(&e) && names(&e).is_empty()), "{:?}", names(&e));

    // sftp -b upload into the sftp: path
    e.upload("t1", vec![local.join("a.txt")]);
    assert!(
        wait_for(T, || matches!(
            e.snapshot().servers[0].upload,
            Some(UploadStatus::Done { .. })
        )),
        "{:?}",
        e.snapshot().servers[0].upload
    );
    assert!(remote.join("a.txt").exists());

    // closing the browser releases the master it logged in (no terminal, no mount on it)
    e.close_browser(&key);
    assert!(wait_for(T, || !dir.join("cm-t1").exists()), "master still running");
    assert!(wait_for(T, || e.snapshot().sessions.iter().all(|s| s.alias != "t1")));

    // login test with the same entry as an unsaved draft
    let server = e.catalog().servers[0].clone();
    let options = molecp_core::config::GlobalOptions {
        user: user.clone(),
        ..Default::default()
    };
    e.test_login("draft", server.clone(), vec![server], options);
    assert!(wait_for(T, || e.login_test_result("draft").running.is_none()
        && !e.login_test_result("draft").steps.is_empty()));
    let result = e.login_test_result("draft");
    assert_eq!(result.steps.len(), 2, "{:?}", result.steps);
    assert!(result.steps.iter().all(|s| s.ok), "{:?}", result.steps);
    assert!(result.host_key.is_some_and(|k| k.starts_with("SHA256:")));

    // safety net: no master of this test may outlive it
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        if let Some(alias) = entry.file_name().to_str().and_then(|n| n.strip_prefix("cm-")) {
            let _ = Command::new(dir.join("ssh"))
                .args(["-F"])
                .arg(dir.join("connections.conf"))
                .args(["-O", "exit", alias])
                .status();
        }
    }
    drop(e);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// AI file access (ADR 0037): file sessions over the session master – SFTP (own login and mount endpoint) and SCP
/// (shell listing with the `ls` fallback of macOS' BSD find, `scp -O` download of a name with a quote).
#[test]
fn file_sessions_sftp_and_scp() {
    use molecp_engine::files::FileTarget;
    use molecp_ssh::remote_cmd::ListedKind;
    if !Path::new(SSHD).exists() || !Path::new(SSH).exists() || !Path::new("/opt/homebrew/bin/scp").exists() {
        return; // Homebrew OpenSSH missing
    }
    let dir = temp_dir("e2e-files");
    let port = free_port();
    let _sshd = start_sshd(&dir, port);
    let d = dir.display();
    let ssh = script(
        &dir,
        "ssh",
        &format!(
            "exec {SSH} -o UserKnownHostsFile={d}/known_hosts -o StrictHostKeyChecking=yes -o IdentityFile={d}/id \
             -o IdentitiesOnly=yes \"$@\""
        ),
    );
    script(&dir, "sftp", &format!("exec {SFTP} \"$@\""));
    script(&dir, "scp", "exec /opt/homebrew/bin/scp \"$@\"");
    let remote = dir.join("remote");
    std::fs::create_dir_all(remote.join("sub")).unwrap();
    let remote = std::fs::canonicalize(&remote).unwrap();
    std::fs::write(remote.join("a.txt"), "hello files").unwrap();
    std::fs::write(remote.join("it's $(id).txt"), "quoted").unwrap();
    std::fs::write(remote.join("sub/b.csv"), "x,y\n").unwrap();
    let r = remote.to_string_lossy().into_owned();
    let yaml = format!(
        "- name: f1\n  group: test\n  host: 127.0.0.1\n  port: {port}\n  modules:\n    - type: terminal\n\
         \x20   - type: files\n      path: {r}\n    - type: mount\n      path: {r}\n      mount: e2e\n"
    );
    let user = std::env::var("USER").unwrap();
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings(&user),
        &yaml,
        Arc::new(NoAuth::default()),
    );
    let read = |key: &str, path: &str| {
        let mut data = Vec::new();
        e.files_read(key, path, &mut |chunk| {
            data.extend_from_slice(chunk);
            true
        })
        .map(|()| String::from_utf8_lossy(&data).into_owned())
    };
    let names = |list: Vec<molecp_ssh::remote_cmd::Listed>| {
        let mut n: Vec<(String, ListedKind)> = list.into_iter().map(|l| (l.name, l.kind)).collect();
        n.sort_by(|a, b| a.0.cmp(&b.0));
        n
    };

    // SFTP over the connection's own login
    let target = |key: &str, mount: bool, scp: bool| FileTarget {
        key: key.into(),
        server: "f1".into(),
        module: "files".into(),
        mount,
        scp,
    };
    e.files_open(&target("files:f1", false, false)).unwrap();
    assert!(e.files_is_open("files:f1"));
    let listed = names(e.files_list("files:f1", &r).unwrap());
    assert_eq!(
        listed,
        [
            ("a.txt".to_owned(), ListedKind::File),
            ("it's $(id).txt".to_owned(), ListedKind::File),
            ("sub".to_owned(), ListedKind::Dir)
        ]
    );
    assert_eq!(read("files:f1", &format!("{r}/a.txt")).unwrap(), "hello files");
    assert_eq!(e.files_stat("files:f1", &format!("{r}/a.txt")).unwrap().size, Some(11));

    // the mount endpoint (`f1-sftp`) – read over SFTP, nothing is mounted
    e.files_open(&target("files:f1/mount", true, false)).unwrap();
    assert_eq!(read("files:f1/mount", &format!("{r}/sub/b.csv")).unwrap(), "x,y\n");

    // SCP: listing through the remote shell (BSD find → ls fallback), the quoted name survives the remote shell
    e.files_open(&target("scp:f1", false, true)).unwrap();
    let listed = names(e.files_list("scp:f1", &r).unwrap());
    assert!(
        listed.contains(&("it's $(id).txt".to_owned(), ListedKind::File)),
        "{listed:?}"
    );
    assert!(listed.contains(&("sub".to_owned(), ListedKind::Dir)), "{listed:?}");
    assert_eq!(read("scp:f1", &format!("{r}/it's $(id).txt")).unwrap(), "quoted");
    assert_eq!(e.files_stat("scp:f1", &format!("{r}/a.txt")).unwrap().size, Some(11));
    assert!(read("scp:f1", &format!("{r}/missing.txt")).is_err());

    // closing every session releases the master (no terminal / mount / browser on it)
    for key in ["files:f1", "files:f1/mount", "scp:f1"] {
        e.files_close(key);
    }
    assert!(wait_for(T, || !dir.join("cm-f1").exists()), "master still running");
    drop(e);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A login without a shell (here `ForceCommand internal-sftp`; nologin behaves the same – exit status 1 and one
/// line): the terminal is refused before a window opens, the row says why, the master ends, Test Login notes it.
#[test]
fn terminal_refused_without_shell() {
    use molecp_ssh::ssh_output::SHELL_REFUSED;
    if !Path::new(SSHD).exists() || !Path::new(SSH).exists() {
        return; // Homebrew OpenSSH missing
    }
    let dir = temp_dir("e2e-noshell");
    let port = free_port();
    let _sshd = start_sshd_with(&dir, port, "ForceCommand internal-sftp\n");
    let d = dir.display();
    let ssh = script(
        &dir,
        "ssh",
        &format!(
            "exec {SSH} -o UserKnownHostsFile={d}/known_hosts -o StrictHostKeyChecking=yes -o IdentityFile={d}/id \
             -o IdentitiesOnly=yes \"$@\""
        ),
    );
    let yaml =
        format!("- name: t1\n  group: test\n  host: 127.0.0.1\n  port: {port}\n  modules:\n    - type: terminal\n");
    let user = std::env::var("USER").unwrap();
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings(&user),
        &yaml,
        Arc::new(NoAuth::default()),
    );

    e.open_terminal("t1");
    let refused = |e: &molecp_engine::Engine| {
        let server = &e.snapshot().servers[0];
        server.terminal_failed
            && matches!(&server.terminal, SessionStatus::Failed { message, hint }
                if message.starts_with(SHELL_REFUSED)
                    && message.contains("This service allows sftp connections only.")
                    && hint.is_some())
    };
    assert!(
        wait_for(T, || refused(&e)),
        "{:?}\n{}",
        e.snapshot().servers[0].terminal,
        e.log_text("t1", true)
    );
    assert!(wait_for(T, || !dir.join("cm-t1").exists()), "master still running");
    assert!(refused(&e), "status kept after the master ended");
    let scripts: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter_map(|f| f.file_name().to_str().map(str::to_owned))
        .filter(|n| n.starts_with("ssh-t1."))
        .collect();
    assert!(scripts.is_empty(), "no terminal window: {scripts:?}");

    let server = e.catalog().servers[0].clone();
    let options = molecp_core::config::GlobalOptions {
        user: user.clone(),
        ..Default::default()
    };
    e.test_login("draft", server.clone(), vec![server], options);
    assert!(wait_for(T, || e.login_test_result("draft").running.is_none()
        && !e.login_test_result("draft").steps.is_empty()));
    let steps = e.login_test_result("draft").steps;
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert!(steps[0].ok, "{steps:?}");
    assert!(!steps[1].ok && steps[1].text.starts_with("No terminal: "), "{steps:?}");

    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        if let Some(alias) = entry.file_name().to_str().and_then(|n| n.strip_prefix("cm-")) {
            let _ = Command::new(dir.join("ssh"))
                .args(["-F"])
                .arg(dir.join("connections.conf"))
                .args(["-O", "exit", alias])
                .status();
        }
    }
    drop(e);
    std::fs::remove_dir_all(&dir).unwrap();
}
