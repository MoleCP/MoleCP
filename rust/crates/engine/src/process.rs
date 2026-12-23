//! Child processes of the engine: argument arrays (never a shell), the askpass environment, log files and reader
//! threads. Rules (`.ai/rules/15-coding.md` → Processes):
//! - processes that may outlive the app (ControlMaster, sshfs) write to a file opened `O_APPEND`, never to a pipe –
//!   after the app quits a pipe breaks;
//! - pipes are only used for processes that end with the app (tunnel stderr, the SFTP browser's ssh) and are read
//!   on their own thread (never read to EOF while children keep the pipe open);
//! - secrets never in argv – the askpass helper gets them over its socket.

use std::io::Read;
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use molecp_platform::procs::{self, Signal};

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A command with arguments and the extra environment (askpass), stdin from /dev/null.
pub fn command(program: &Path, args: &[String], env: &[(String, String)]) -> Command {
    let mut command = molecp_platform::command::command(program);
    command.args(args).stdin(Stdio::null());
    for (key, value) in env {
        command.env(key, value);
    }
    command
}

/// `$ ssh -v -F … alias` – first line of the app's log files (`ssh_output::is_noise` skips it).
pub fn command_line(program: &Path, args: &[String]) -> String {
    let mut line = format!("$ {}", program.display());
    for a in args {
        line.push(' ');
        line.push_str(a);
    }
    line
}

/// Sends stdout and stderr of `command` to `log` (appended, 0600) – for processes that may outlive the app.
pub fn output_to_file(command: &mut Command, log: &Path) -> std::io::Result<()> {
    let file = molecp_platform::fs::open_append(log)?;
    let second = file.try_clone()?;
    command.stdout(Stdio::from(file)).stderr(Stdio::from(second));
    Ok(())
}

/// Starts the log file anew with `text` (0600).
pub fn reset_log(log: &Path, text: &str) {
    let _ = molecp_platform::fs::write_private(log, text.as_bytes());
}

/// Whole file as text (lossy) – logs are small (capped by the janitor). Missing file = empty.
pub fn read_text(path: &Path) -> String {
    std::fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

struct ProcState {
    child: Child,
    exit: Option<i32>,
}

/// A started child. Waiting and signalling go through one mutex, so a signal is never sent to a pid that was
/// already reaped (and possibly reused).
pub struct Proc {
    state: Mutex<ProcState>,
    pid: u32,
}

impl std::fmt::Debug for Proc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proc").field("pid", &self.pid).finish_non_exhaustive()
    }
}

impl Proc {
    pub fn spawn(command: &mut Command) -> std::io::Result<Arc<Self>> {
        let child = command.spawn()?;
        let pid = child.id();
        Ok(Arc::new(Self {
            state: Mutex::new(ProcState { child, exit: None }),
            pid,
        }))
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Exit code once ended (`-1` when ended by a signal).
    pub fn exit_code(&self) -> Option<i32> {
        let mut state = lock(&self.state);
        if state.exit.is_none()
            && let Ok(Some(status)) = state.child.try_wait()
        {
            state.exit = Some(status.code().unwrap_or(-1));
        }
        state.exit
    }

    pub fn is_running(&self) -> bool {
        self.exit_code().is_none()
    }

    /// SIGTERM (ssh ends its ProxyJump child itself); where signals are unsupported, kill.
    pub fn terminate(&self) {
        let mut state = lock(&self.state);
        if state.exit.is_some() || matches!(state.child.try_wait(), Ok(Some(_))) {
            return;
        }
        let sent = i32::try_from(self.pid).is_ok_and(|pid| procs::send_signal(pid, Signal::Term).is_ok());
        if !sent {
            let _ = state.child.kill();
        }
    }

    pub fn kill(&self) {
        let mut state = lock(&self.state);
        if state.exit.is_none() {
            let _ = state.child.kill();
        }
    }

    pub fn take_stdin(&self) -> Option<ChildStdin> {
        lock(&self.state).child.stdin.take()
    }

    pub fn take_stdout(&self) -> Option<ChildStdout> {
        lock(&self.state).child.stdout.take()
    }

    pub fn take_stderr(&self) -> Option<ChildStderr> {
        lock(&self.state).child.stderr.take()
    }

    /// Blocks until the process ended (polling – the mutex stays free for `terminate`).
    pub fn wait(&self) -> i32 {
        loop {
            if let Some(code) = self.exit_code() {
                return code;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits up to `timeout`; `None` = still running.
    pub fn wait_timeout(&self, timeout: Duration) -> Option<i32> {
        let end = Instant::now() + timeout;
        loop {
            if let Some(code) = self.exit_code() {
                return Some(code);
            }
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Calls `on_exit(code)` on a thread once the process ended.
    pub fn watch(self: &Arc<Self>, on_exit: impl FnOnce(i32) + Send + 'static) {
        let me = Arc::clone(self);
        spawn_thread("molecp-proc-watch", move || on_exit(me.wait()));
    }
}

pub(crate) fn spawn_thread(name: &str, f: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
    std::thread::Builder::new().name(name.to_owned()).spawn(f).ok()
}

/// Connects two processes – stdout of each is the stdin of the other – and starts them, `first` first. The app keeps
/// no end of the pipes, so either process sees the end of the other. Takes the commands by value: they hold the pipe
/// ends until they are dropped. When the second one cannot start, the first is ended again.
pub fn spawn_connected(mut first: Command, mut second: Command) -> std::io::Result<(Arc<Proc>, Arc<Proc>)> {
    let (first_in, second_out) = std::io::pipe()?;
    let (second_in, first_out) = std::io::pipe()?;
    first.stdin(first_in).stdout(first_out);
    second.stdin(second_in).stdout(second_out);
    let started = Proc::spawn(&mut first)?;
    match Proc::spawn(&mut second) {
        Ok(other) => Ok((started, other)),
        Err(e) => {
            started.kill();
            let _ = started.wait_timeout(Duration::from_secs(2));
            Err(e)
        }
    }
}

/// Tells when a [`read_text_chunks`] thread has handed over everything it will ever read (EOF or a read error).
#[derive(Debug)]
pub struct Drained(std::sync::mpsc::Receiver<()>);

impl Drained {
    /// Waits until the reader is done, at most `limit`. `false` = still reading: something keeps the pipe open (never
    /// wait for EOF without a limit – children of the process may outlive it, `25-rust.md` → Lessons from the field).
    pub fn wait(&self, limit: Duration) -> bool {
        // nothing is ever sent: the reader thread drops its end when it is done (also when it could not start)
        matches!(
            self.0.recv_timeout(limit),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        )
    }
}

/// Reads `reader` until EOF on a thread and hands the text to `on_text` chunk by chunk. UTF-8 sequences split
/// across reads are joined; invalid bytes become U+FFFD (chunks are never dropped). The result tells when the last
/// chunk was handed over.
pub fn read_text_chunks(
    mut reader: impl Read + Send + 'static,
    mut on_text: impl FnMut(&str) + Send + 'static,
) -> Drained {
    let (done, drained) = std::sync::mpsc::channel::<()>();
    spawn_thread("molecp-read", move || {
        let mut buffer = [0u8; 8192];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buffer[..n]);
                    let (text, rest) = split_utf8(&pending);
                    if !text.is_empty() {
                        on_text(&text);
                    }
                    pending = rest;
                }
            }
        }
        if !pending.is_empty() {
            on_text(&String::from_utf8_lossy(&pending));
        }
        drop(done);
    });
    Drained(drained)
}

/// Complete text of `bytes` plus an incomplete UTF-8 sequence at the end (kept for the next read).
fn split_utf8(bytes: &[u8]) -> (String, Vec<u8>) {
    match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_owned(), Vec::new()),
        Err(e) if e.error_len().is_none() => {
            let valid = e.valid_up_to();
            (
                String::from_utf8_lossy(&bytes[..valid]).into_owned(),
                bytes[valid..].to_vec(),
            )
        }
        Err(_) => (String::from_utf8_lossy(bytes).into_owned(), Vec::new()),
    }
}

/// Log text in memory (capped) plus an appended copy on disk, so the log survives an app restart.
#[derive(Debug)]
pub struct LogBuffer {
    inner: Mutex<(String, Option<std::fs::File>)>,
}

impl LogBuffer {
    const MAX: usize = 300_000;
    const KEEP: usize = 250_000;

    pub fn new() -> Self {
        Self {
            inner: Mutex::new((String::new(), None)),
        }
    }

    pub fn appending_to(path: &Path) -> Self {
        Self {
            inner: Mutex::new((String::new(), molecp_platform::fs::open_append(path).ok())),
        }
    }

    pub fn append(&self, text: &str) {
        use std::io::Write as _;
        let mut guard = lock(&self.inner);
        let (storage, file) = &mut *guard;
        storage.push_str(text);
        if storage.len() > Self::MAX {
            let mut cut = storage.len() - Self::KEEP;
            while !storage.is_char_boundary(cut) {
                cut += 1;
            }
            storage.drain(..cut);
        }
        if let Some(file) = file {
            let _ = file.write_all(text.as_bytes());
        }
    }

    pub fn text(&self) -> String {
        lock(&self.inner).0.clone()
    }
}

impl Default for LogBuffer {
    fn default() -> Self {
        Self::new()
    }
}

/// Result of one ssh/sftp run.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub code: i32,
    pub output: String,
    pub pid: u32,
}

/// Runs a program once with its output in `log` (started anew), waits (at most `timeout`, then SIGTERM) and returns
/// the log text. Blocking – call it on a worker thread.
pub fn run_logged(
    program: &Path,
    args: &[String],
    env: &[(String, String)],
    log: &Path,
    timeout: Option<Duration>,
) -> Outcome {
    reset_log(log, &format!("{}\n", command_line(program, args)));
    let mut cmd = command(program, args, env);
    if output_to_file(&mut cmd, log).is_err() {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    let proc = match Proc::spawn(&mut cmd) {
        Ok(p) => p,
        Err(e) => {
            return Outcome {
                code: -1,
                output: format!("Could not start {}: {e}", program.display()),
                pid: 0,
            };
        }
    };
    let code = match timeout {
        Some(t) => proc.wait_timeout(t).unwrap_or_else(|| {
            proc.terminate();
            proc.wait()
        }),
        None => proc.wait(),
    };
    Outcome {
        code,
        output: read_text(log),
        pid: proc.pid(),
    }
}

/// 127.0.0.1:`port` can be bound – nobody (e.g. the tunnel's ssh) listens on it. std sets `SO_REUSEADDR`, which
/// still refuses a port in LISTEN state on the same address (macOS and Linux).
pub fn is_port_free(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn utf8_split_keeps_incomplete_tail() {
        let bytes = "aä".as_bytes();
        let (text, rest) = split_utf8(&bytes[..2]);
        assert_eq!(text, "a");
        assert_eq!(rest, vec![0xC3]);
        let (text, rest) = split_utf8(bytes);
        assert_eq!(text, "aä");
        assert!(rest.is_empty());
    }

    #[test]
    fn log_buffer_caps_on_char_boundary() {
        let log = LogBuffer::new();
        log.append(&"ä".repeat(200_000));
        assert!(log.text().len() <= LogBuffer::MAX);
        assert!(log.text().starts_with('ä'));
    }

    #[test]
    fn drained_after_the_last_chunk_and_not_while_the_pipe_is_open() {
        use std::io::Write as _;
        let (reader, mut writer) = std::io::pipe().unwrap();
        let text = Arc::new(Mutex::new(String::new()));
        let seen = Arc::clone(&text);
        let drained = read_text_chunks(reader, move |chunk| lock(&seen).push_str(chunk));
        writer
            .write_all(b"ssh: connect to host h1.example port 22: Network is unreachable\n")
            .unwrap();
        assert!(!drained.wait(Duration::from_millis(100)), "the writer is still open");
        drop(writer);
        assert!(drained.wait(Duration::from_secs(5)));
        assert_eq!(
            *lock(&text),
            "ssh: connect to host h1.example port 22: Network is unreachable\n"
        );
    }

    #[cfg(unix)] // a /bin/sh child
    #[test]
    fn proc_terminate_and_exit_code() {
        let mut cmd = command(Path::new("/bin/sh"), &["-c".into(), "sleep 30; :".into()], &[]);
        let proc = Proc::spawn(&mut cmd).unwrap();
        assert!(proc.is_running());
        proc.terminate();
        assert_eq!(proc.wait_timeout(Duration::from_secs(5)), Some(-1));
        let mut cmd = command(Path::new("/bin/sh"), &["-c".into(), "exit 3".into()], &[]);
        assert_eq!(Proc::spawn(&mut cmd).unwrap().wait(), 3);
    }
}
