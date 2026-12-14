//! End to end: the real `molecp-askpass` binary against the real askpass server (`molecp-auth`) on a TEMP socket
//! (`/tmp/molecp-t-<pid>-<n>.sock` – never the app's `$TMPDIR/molecp-askpass-<uid>.sock`), with a scripted presenter
//! and an in-memory secret store (never the real Keychain item).
//!
//! The peer check requires the helper's parent to be an executable named `ssh` that descends from the app process:
//! a copy of the `fake_ssh` example named `ssh` plays it (`ssh <helper> <prompt>` forks the helper and waits).
#![cfg(unix)] // unix sockets and fake ssh scripts; the Windows twin comes with the pipe server (ADR 0064)
#![allow(clippy::unwrap_used, clippy::expect_used)]

use molecp_auth::{Auth, AuthOptions, AuthSettings, Presenter, SecretAnswer, SecretPrompt, TouchNotice, UnlockMethod};
use molecp_platform::secrets::{MemoryStore, SecretStore, StoreError, StoreRead};
use molecp_ssh::askpass::{NOTE_FOREIGN_PEER, WRONG_PASSPHRASE};
use molecp_ssh::secrets::Secret;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HELPER: &str = env!("CARGO_BIN_EXE_molecp-askpass");
const PIN: &str = "Enter PIN for ED25519-SK key /tmp/nonexistent_sk: ";

#[derive(Debug)]
struct Shared(Arc<MemoryStore>);

impl SecretStore for Shared {
    fn read(&self) -> Result<StoreRead, StoreError> {
        self.0.read()
    }
    fn write(&self, data: &[u8]) -> Result<(), StoreError> {
        self.0.write(data)
    }
    fn delete_all(&self) -> Result<(), StoreError> {
        self.0.delete_all()
    }
    fn delete_item(&self) -> Result<(), StoreError> {
        self.0.delete_item()
    }
    fn exists(&self) -> bool {
        self.0.exists()
    }
}

#[derive(Default)]
struct Script {
    answers: Mutex<VecDeque<SecretAnswer>>,
    asked: Mutex<Vec<SecretPrompt>>,
    notices: Mutex<Vec<TouchNotice>>,
    open: AtomicUsize,
    max_open: AtomicUsize,
    delay: Mutex<Duration>,
}

impl Script {
    fn enter(&self, value: &str, remember: bool) {
        self.answers.lock().unwrap().push_back(SecretAnswer::Entered {
            value: Secret::new(value.to_owned()),
            remember,
        });
    }
    fn asked(&self) -> Vec<SecretPrompt> {
        self.asked.lock().unwrap().clone()
    }
}

impl Presenter for Script {
    fn ask_secret(&self, prompt: &SecretPrompt) -> SecretAnswer {
        let now = self.open.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_open.fetch_max(now, Ordering::SeqCst);
        self.asked.lock().unwrap().push(prompt.clone());
        let delay = *self.delay.lock().unwrap();
        std::thread::sleep(delay);
        let answer = self
            .answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(SecretAnswer::Cancelled);
        self.open.fetch_sub(1, Ordering::SeqCst);
        answer
    }
    fn confirm(&self, _text: &str) -> bool {
        true
    }
    fn confirm_host_key(&self, _text: &str) -> bool {
        true
    }
    fn host_key_mismatch(&self, _text: &str) {}
    fn touch_notice_changed(&self, notices: &[TouchNotice]) {
        *self.notices.lock().unwrap() = notices.to_vec();
    }
    fn ask_unlock(&self, _reason: &str) -> bool {
        true
    }
}

struct Fixture {
    auth: Arc<Auth>,
    script: Arc<Script>,
    store: Arc<MemoryStore>,
    server: molecp_auth::AskpassServer,
    dir: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// `<target>/debug/examples/fake_ssh` next to this test's `deps` folder.
fn fake_ssh() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let profile = exe.parent().and_then(Path::parent).unwrap();
    let path = profile.join("examples").join("fake_ssh");
    assert!(
        path.is_file(),
        "build the example first: cargo test builds it ({})",
        path.display()
    );
    path
}

/// Copies an executable with `cp` instead of `std::fs::copy`: the tests run in parallel threads, and a thread that
/// forks while another one copies inherits the copy's write handle until its child execs – starting the copy in
/// that window fails with "Text file busy" (Linux, seen 2026-11-27, other tests each run). In a child process the
/// write handle never exists in this process, and it is closed when `cp` has exited.
fn copy_executable(from: &Path, to: &Path) {
    let status = Command::new("cp").arg(from).arg(to).status().unwrap();
    assert!(
        status.success(),
        "cp {} {} failed: {status}",
        from.display(),
        to.display()
    );
}

fn fixture(data: Option<&str>) -> Fixture {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let pid = std::process::id();
    let socket = PathBuf::from(format!("/tmp/molecp-t-{pid}-{n}.sock"));
    let dir = std::env::temp_dir().join(format!("molecp-e2e-{pid}-{n}"));
    std::fs::create_dir_all(&dir).unwrap();
    // the fake ssh: the fake_ssh example (built by `cargo test`) copied as "ssh"
    copy_executable(&fake_ssh(), &dir.join("ssh"));
    let store = Arc::new(data.map_or_else(MemoryStore::default, MemoryStore::with_data));
    let script = Arc::new(Script::default());
    let keygen = ["/opt/homebrew/bin/ssh-keygen", "/usr/bin/ssh-keygen"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .unwrap_or("/usr/bin/ssh-keygen");
    let auth = Auth::new(
        AuthOptions {
            helper: PathBuf::from(HELPER),
            socket_path: socket,
            ssh_keygen: PathBuf::from(keygen),
            settings: AuthSettings::default(),
            unlock: UnlockMethod::PresenterOnly,
        },
        Box::new(Shared(store.clone())),
        script.clone(),
    );
    let server = auth.start_server().unwrap();
    Fixture {
        auth,
        script,
        store,
        server,
        dir,
    }
}

impl Fixture {
    /// Runs the helper under the fake ssh (as ssh does) and returns its output.
    fn ssh_command(&self, prompt: &str, askpass_prompt: Option<&str>) -> Command {
        let mut command = Command::new(self.dir.join("ssh"));
        command
            .args([HELPER, prompt])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        self.auth.child_env().apply(&mut command);
        if let Some(value) = askpass_prompt {
            command.env("SSH_ASKPASS_PROMPT", value);
        }
        command
    }

    fn ask(&self, prompt: &str) -> Output {
        self.ssh_command(prompt, None).output().unwrap()
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn pin_asked_once_and_remembered() {
    let f = fixture(None);
    f.script.enter("1234", true);
    let first = f.ask(PIN);
    assert!(first.status.success(), "{first:?}");
    assert_eq!(stdout(&first), "1234\n");
    let second = f.ask(PIN);
    assert_eq!(stdout(&second), "1234\n", "saved PIN sent automatically");
    assert_eq!(f.script.asked().len(), 1, "asked once");
    assert!(f.store.data().unwrap().contains("1234"));
    // the second attempt was automatic and never confirmed: a wrong-PIN line removes it from the store
    f.auth.note_output(
        "sign_and_send_pubkey: signing failed for ED25519-SK \"/tmp/nonexistent_sk\": incorrect passphrase supplied",
        None,
    );
    assert!(f.store.data().is_none(), "rejected PIN removed");
    let third = f.ask(PIN);
    assert_eq!(third.status.code(), Some(1), "dialog cancelled (script empty) → exit 1");
    assert_eq!(f.script.asked().len(), 2);
}

#[test]
fn password_once_per_process_and_codes_never_saved() {
    let f = fixture(Some(r#"{"password u@h":"pw"}"#));
    assert_eq!(stdout(&f.ask("u@h's password: ")), "pw\n");
    assert_eq!(
        stdout(&f.ask("u@h's password: ")),
        "pw\n",
        "another ssh process gets it once, too"
    );
    assert!(f.script.asked().is_empty());
    f.script.enter("424242", true);
    assert_eq!(stdout(&f.ask("(u@h) Verification code: ")), "424242\n");
    assert_eq!(f.store.data().unwrap(), r#"{"password u@h":"pw"}"#, "code never saved");
}

#[test]
fn peer_check_rejects_other_clients() {
    let f = fixture(Some(r#"{"password u@h":"pw"}"#));
    // a raw client claiming our pid as "ssh"
    let mut stream = UnixStream::connect(f.server.path()).unwrap();
    let line = format!("password {} dUBoJ3MgcGFzc3dvcmQ6IA==\n", std::process::id());
    stream.write_all(line.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert_eq!(answer, "CANCEL\n");
    // the real helper, but not started by an ssh
    let mut command = Command::new(HELPER);
    command.arg("u@h's password: ").stdin(Stdio::null());
    f.auth.child_env().apply(&mut command);
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(f.script.asked().is_empty(), "no dialog, nothing sent");
}

#[test]
fn concurrent_requests_are_serialized() {
    let f = fixture(None);
    *f.script.delay.lock().unwrap() = Duration::from_millis(300);
    f.script.enter("1", false);
    f.script.enter("2", false);
    let children: Vec<Child> = (0..2).map(|_| f.ssh_command(PIN, None).spawn().unwrap()).collect();
    let outputs: Vec<Output> = children.into_iter().map(|c| c.wait_with_output().unwrap()).collect();
    let mut values: Vec<String> = outputs.iter().map(stdout).collect();
    values.sort();
    assert_eq!(values, ["1\n", "2\n"]);
    assert_eq!(f.script.max_open.load(Ordering::SeqCst), 1, "one dialog at a time");
}

#[test]
fn touch_notice_and_cancel() {
    let f = fixture(None);
    let child = f
        .ssh_command("Confirm user presence for key ED25519-SK SHA256:x", Some("none"))
        .spawn()
        .unwrap();
    let pid = i32::try_from(child.id()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while f.auth.touch_notices().is_empty() {
        assert!(Instant::now() < deadline, "notice did not arrive");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(f.auth.current_touch().unwrap().pid, pid);
    assert_eq!(f.script.notices.lock().unwrap().len(), 1);
    f.auth.cancel_touch(pid);
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success(), "ssh was ended");
    assert!(f.auth.touch_notices().is_empty() && f.script.notices.lock().unwrap().is_empty());
    assert!(
        f.auth.login_was_cancelled(pid),
        "a failure of this login is not a wrong PIN"
    );
}

#[test]
fn passphrase_verified_with_ssh_keygen() {
    let f = fixture(None);
    let key = f.dir.join("id_test");
    let status = Command::new(if Path::new("/opt/homebrew/bin/ssh-keygen").is_file() {
        "/opt/homebrew/bin/ssh-keygen"
    } else {
        "/usr/bin/ssh-keygen"
    })
    .args(["-q", "-t", "ed25519", "-N", "right horse", "-f"])
    .arg(&key)
    .stdout(Stdio::null())
    .status()
    .unwrap();
    assert!(status.success());
    assert!(f.auth.verify_passphrase(&Secret::new("right horse".to_owned()), &key));
    assert!(!f.auth.verify_passphrase(&Secret::new("wrong".to_owned()), &key));
    f.script.enter("wrong", true);
    f.script.enter("right horse", true);
    let prompt = format!("Enter passphrase for key '{}': ", key.display());
    assert_eq!(stdout(&f.ask(&prompt)), "right horse\n");
    let asked = f.script.asked();
    assert_eq!(asked.len(), 2);
    assert_eq!(
        asked[1].note,
        Some(WRONG_PASSPHRASE),
        "a wrong passphrase never reaches ssh"
    );
    assert_eq!(
        stdout(&f.ask(&prompt)),
        "right horse\n",
        "verified passphrase from the session"
    );
    assert_eq!(f.script.asked().len(), 2);
}

#[test]
fn foreign_ssh_gets_dialog_without_saved_values() {
    let f = fixture(Some(r#"{"password u@h":"pw"}"#));
    f.script.enter("typed", true);
    let out = f.dir.join("out");
    // orphan the fake ssh's parent: the outer shell exits at once → the subshell is re-parented to init/launchd
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg("( \"$1\" \"$2\" \"$3\" > \"$OUT\"; echo $? > \"$OUT.rc\" ) &")
        .arg("sh")
        .arg(f.dir.join("ssh"))
        .arg(HELPER)
        .arg("u@h's password: ")
        .env("OUT", &out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    f.auth.child_env().apply(&mut command);
    assert!(command.status().unwrap().success());
    let rc = out.with_extension("rc");
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::fs::read_to_string(&rc).map_or(true, |s| s.trim().is_empty()) {
        assert!(Instant::now() < deadline, "orphaned helper did not finish");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "typed\n");
    let asked = f.script.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!((asked[0].note, asked[0].remember), (Some(NOTE_FOREIGN_PEER), None));
    assert_eq!((f.store.reads(), f.store.writes()), (0, 0), "store untouched");
}

#[test]
fn second_server_does_not_take_over() {
    let f = fixture(None);
    let other = Auth::new(
        AuthOptions {
            helper: PathBuf::from(HELPER),
            socket_path: f.server.path().to_owned(),
            ssh_keygen: PathBuf::from("/usr/bin/ssh-keygen"),
            settings: AuthSettings::default(),
            unlock: UnlockMethod::PresenterOnly,
        },
        Box::new(MemoryStore::default()),
        f.script.clone(),
    );
    assert!(matches!(
        other.start_server(),
        Err(molecp_auth::BindError::AlreadyServed(_))
    ));
    assert!(f.server.path().exists(), "the running server's socket is untouched");
}

#[test]
fn helper_usage_and_value_mode() {
    let output = Command::new(HELPER).env_remove("MOLECP_ASKPASS").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let output = Command::new(HELPER)
        .arg("Enter passphrase:")
        .env("MOLECP_ASKPASS", "1")
        .env("MOLECP_ASKPASS_VALUE", "v4lue")
        .output()
        .unwrap();
    assert_eq!((output.status.code(), stdout(&output)), (Some(0), "v4lue\n".to_owned()));
}
