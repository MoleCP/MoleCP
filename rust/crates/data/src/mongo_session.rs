//! `mongosh` kept open while the module's tunnel is connected (ADR 0054 addendum 2026-12-02): starting the shell
//! costs ≈ 0.6–1 s per request, a running one answers in milliseconds. One process per tunnel + client + login;
//! requests to it run one after another.
//!
//! What stays the same: every request is checked in Rust (`mongo::parse` → `Request::wire`) right before it is
//! written to the shell, which only runs the fixed `mongo::SCRIPT`. The password reaches the shell once, as the
//! first stdin line – never argv or the environment – and the script forgets it after connecting.
//!
//! When a process ends: its tunnel is not connected any more or the saved passwords were locked (`prune`, called by
//! the app every second), the login or its password changed (a request with another one starts a new process and
//! ends the old), a request timed out or overflowed, the shell died, or the app quits (`close_all`; stdin closing
//! also ends the shell's read loop).

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use molecp_sql::mongo::{self, Fields};
use molecp_ssh::secrets::Secret;

/// Which process a request may use: the same tunnel, port, client, TLS and login.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionKey {
    pub tunnel: String,
    pub port: u16,
    pub client: PathBuf,
    pub tls: bool,
    pub user: String,
    pub auth_db: String,
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    stderr: Arc<Mutex<String>>,
    /// The password the process logged in with – a changed one needs a new process.
    password: Option<Secret>,
}

impl Session {
    fn end(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

type Pool = Mutex<HashMap<SessionKey, Arc<Mutex<Option<Session>>>>>;

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

static HOME_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// Tests: another home folder than the app's runtime folder (set once per process).
pub fn use_home(path: PathBuf) {
    let _ = HOME_OVERRIDE.set(path);
}

/// The shell's own private home folder in the app runtime folder (removed by Reset): its config turns telemetry and
/// log files off (`mongo::SHELL_CONFIG`).
pub fn shell_home() -> PathBuf {
    HOME_OVERRIDE
        .get()
        .cloned()
        .unwrap_or_else(|| molecp_platform::paths::app_runtime_dir().join("mongosh-home"))
}

/// Creates the home folder and its config (0700 / 0600) when missing.
pub fn prepare_home(home: &Path) -> std::io::Result<()> {
    let config_dir = home.join(".mongodb").join("mongosh");
    molecp_platform::fs::create_private_dir(home)?;
    molecp_platform::fs::create_private_dir(&home.join(".mongodb"))?;
    molecp_platform::fs::create_private_dir(&config_dir)?;
    let config = config_dir.join("config");
    if std::fs::read_to_string(&config).ok().as_deref() != Some(mongo::SHELL_CONFIG) {
        molecp_platform::fs::write_private(&config, mongo::SHELL_CONFIG.as_bytes())?;
    }
    Ok(())
}

/// The shell's command: the fixed script, port / TLS in the environment, the private home folder, no rc file.
pub fn command(client: &Path, port: u16, tls: bool, home: &Path) -> std::process::Command {
    let mut command = molecp_platform::command::command(client);
    command.args(["--nodb", "--quiet", "--norc", "--eval", mongo::SCRIPT]);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("MOLECP_MONGO") {
            command.env_remove(&key);
        }
    }
    command
        .env("MOLECP_MONGO_PORT", port.to_string())
        .env("HOME", home)
        .env("DO_NOT_TRACK", "1");
    if tls {
        command.env("MOLECP_MONGO_TLS", "1");
    }
    command
}

fn start(key: &SessionKey, password: Option<&Secret>) -> Result<Session, String> {
    let home = shell_home();
    prepare_home(&home).map_err(|e| format!("Could not prepare mongosh's folder: {e}"))?;
    let mut child = command(&key.client, key.port, key.tls, &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start mongosh: {e}"))?;
    let (Some(mut stdin), Some(stdout), Some(mut err)) = (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.kill();
        return Err("mongosh started without pipes".into());
    };
    let (tx, lines) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let stderr = Arc::new(Mutex::new(String::new()));
    let sink = Arc::clone(&stderr);
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        while let Ok(n) = err.read(&mut buffer) {
            if n == 0 {
                break;
            }
            let mut text = lock(&sink);
            text.push_str(&String::from_utf8_lossy(&buffer[..n]));
            // only the end is needed for an error message
            if text.len() > 16 * 1024 {
                let cut = text.len() - 8 * 1024;
                let cut = (cut..text.len()).find(|i| text.is_char_boundary(*i)).unwrap_or(0);
                text.replace_range(..cut, "");
            }
        }
    });
    let login = password.map(|p| (key.user.as_str(), p.expose(), key.auth_db.as_str()));
    let line = mongo::login_line(login.filter(|(user, _, _)| !user.is_empty()));
    if stdin.write_all(line.as_bytes()).is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(stderr_error(&stderr, "mongosh ended right away"));
    }
    Ok(Session {
        child,
        stdin,
        lines,
        stderr,
        password: password.cloned(),
    })
}

fn stderr_error(stderr: &Mutex<String>, fallback: &str) -> String {
    let text = mongo::error_text(&lock(stderr));
    if text.is_empty() { fallback.to_owned() } else { text }
}

/// Why a request failed and whether the process must end.
enum Failure {
    /// The request failed, the process is fine (an error the server reported).
    Request(String),
    /// The process is unusable (timed out, too much output, died).
    Session(String),
}

fn request(session: &mut Session, wire: &str, timeout: Duration, cap: usize) -> Result<Vec<Fields>, Failure> {
    if session
        .stdin
        .write_all(wire.as_bytes())
        .and_then(|()| session.stdin.write_all(b"\n"))
        .and_then(|()| session.stdin.flush())
        .is_err()
    {
        return Err(Failure::Session(stderr_error(&session.stderr, "mongosh ended")));
    }
    let deadline = Instant::now() + timeout;
    let mut lines = Vec::new();
    let mut size = 0usize;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match session.lines.recv_timeout(left) {
            Ok(line) => {
                let end = line.starts_with(mongo::END_MARKER);
                size += line.len() + 1;
                lines.push(line);
                if size > cap {
                    return Err(Failure::Session(format!(
                        "The result is larger than {} MB and was aborted – narrow the request.",
                        cap / 1024 / 1024
                    )));
                }
                if end {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                return Err(Failure::Session(format!(
                    "Query timed out after {} s and was aborted.",
                    timeout.as_secs()
                )));
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Failure::Session(stderr_error(&session.stderr, "mongosh ended")));
            }
        }
    }
    match mongo::split_reply(&lines) {
        Some((docs, None)) => Ok(docs),
        Some((_, Some(error))) if lines.last().is_some_and(|l| l.contains("\"fatal\":true")) => {
            Err(Failure::Session(error))
        }
        Some((_, Some(error))) => Err(Failure::Request(error)),
        None => Err(Failure::Session(stderr_error(&session.stderr, "mongosh ended"))),
    }
}

/// Runs one checked request (`wire`) on the process of `key`, starting it when needed. A login error ends the
/// process (a wrong password would otherwise fail every following request the same way).
pub fn run(
    key: &SessionKey,
    password: Option<&Secret>,
    wire: &str,
    timeout: Duration,
    cap: usize,
) -> Result<Vec<Fields>, String> {
    let slot = {
        let mut sessions = lock(pool());
        Arc::clone(sessions.entry(key.clone()).or_default())
    };
    let mut guard = lock(&slot);
    let same_password = |s: &Session| s.password.as_ref().map(Secret::expose) == password.map(Secret::expose);
    if guard.as_ref().is_some_and(|s| !same_password(s))
        && let Some(old) = guard.take()
    {
        old.end();
    }
    if guard.is_none() {
        *guard = Some(start(key, password)?);
    }
    let Some(session) = guard.as_mut() else {
        return Err("mongosh could not be started".into());
    };
    match request(session, wire, timeout, cap) {
        Ok(docs) => Ok(docs),
        Err(Failure::Request(error)) => {
            if mongo::is_access_denied(&error)
                && let Some(old) = guard.take()
            {
                old.end();
            }
            Err(error)
        }
        Err(Failure::Session(error)) => {
            if let Some(old) = guard.take() {
                old.end();
            }
            Err(error)
        }
    }
}

/// Ends the processes whose tunnel is not connected any more (`connected(tunnel)` false) and – when the saved
/// passwords are locked – every process that logged in with a password. Called by the app every second; a process
/// busy with a request is left alone until the next call.
pub fn prune(connected: &dyn Fn(&str) -> bool, unlocked: bool) {
    let slots: Vec<(SessionKey, Arc<Mutex<Option<Session>>>)> =
        lock(pool()).iter().map(|(k, v)| (k.clone(), Arc::clone(v))).collect();
    for (key, slot) in slots {
        let Ok(mut guard) = slot.try_lock() else {
            continue;
        };
        let alive = guard.as_mut().is_some_and(|s| matches!(s.child.try_wait(), Ok(None)));
        let locked_out = !unlocked && guard.as_ref().is_some_and(|s| s.password.is_some());
        if !alive || locked_out || !connected(&key.tunnel) {
            if let Some(session) = guard.take() {
                session.end();
            }
            drop(guard);
            let mut sessions = lock(pool());
            if sessions.get(&key).is_some_and(|s| Arc::ptr_eq(s, &slot)) && lock(&slot).is_none() {
                sessions.remove(&key);
            }
        }
    }
}

/// Processes currently open (tests, diagnostics).
pub fn open_count() -> usize {
    lock(pool())
        .values()
        .filter(|slot| slot.try_lock().map_or(true, |s| s.is_some()))
        .count()
}

/// App quit: ends every process.
pub fn close_all() {
    let slots: Vec<Arc<Mutex<Option<Session>>>> = lock(pool()).drain().map(|(_, v)| v).collect();
    for slot in slots {
        if let Some(session) = lock(&slot).take() {
            session.end();
        }
    }
}
