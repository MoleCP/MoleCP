//! File sessions for AI file access (ADR 0037): an accessed SFTP / SCP source logs in like a mount or the file
//! browser (shared session master, PIN / touch only after the user's approval) and then
//! - SFTP: runs the own SFTP v3 client (`ssh -s <alias> sftp`) as a mux client of that master – never the mount,
//! - SCP: lists with a fixed remote command (`molecp_ssh::remote_cmd`, path single-quoted) and reads with `scp -O`
//!   into a private temp file.
//!
//! The calls block (they run on the control socket's / a command's worker thread). A session counts like a browser
//! for the master (`uses_master`), so "close the master" waits for it; network change, key removal and quit end all.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use molecp_ssh::remote_cmd::{self, Listed, ListedKind};
use molecp_ssh::sftp::FileKind;

use crate::engine::Engine;
use crate::process::{self, Proc, lock};
use crate::sftp_client::SftpClient;

/// How long an access waits for the login (jump host, PIN, touch).
const LOGIN_WAIT: Duration = Duration::from_secs(5 * 60);
/// Time limit of one SCP command (listing / download).
const COMMAND_WAIT: Duration = Duration::from_secs(120);
/// Largest listing output read from a remote command.
const MAX_LISTING: usize = 16 * 1024 * 1024;
/// How often a streamed command looks at its stop flag.
const STOP_POLL: Duration = Duration::from_millis(250);

/// How a streamed command ended ([`Engine::files_run_stream`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamEnd {
    /// Exit code (`-1` = killed).
    pub code: i32,
    /// stderr (≤ 64 KB).
    pub stderr: String,
    /// The sink asked to stop.
    pub stopped: bool,
    /// The local time limit ended it.
    pub timed_out: bool,
}

/// What to log in to: a `files` module (the connection's login, or the module's personal login – ADR 0048) or the
/// mount endpoint (`mount` module).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTarget {
    /// Source id (`files:<connection>`, `files:<connection>/<name>`, `files:<connection>/mount`).
    pub key: String,
    pub server: String,
    /// The files module's key (`files` = the unnamed one) – unused for the mount.
    pub module: String,
    pub mount: bool,
    pub scp: bool,
}

/// An open session: the alias ssh/scp use, the master it runs over, the SFTP client (SFTP only), the login folder.
#[derive(Debug)]
struct FileSession {
    alias: String,
    master: String,
    client: Option<Arc<SftpClient>>,
    home: String,
}

#[derive(Debug, Default)]
pub(crate) struct FileSessions {
    map: HashMap<String, FileSession>,
}

impl FileSessions {
    pub fn uses_master(&self, alias: &str) -> bool {
        self.map.values().any(|s| s.master == alias)
    }
}

fn listed(name: String, kind: FileKind, size: Option<u64>, mtime: Option<u32>) -> Listed {
    Listed {
        name,
        kind: match kind {
            FileKind::File => ListedKind::File,
            FileKind::Directory => ListedKind::Dir,
            FileKind::Symlink => ListedKind::Link,
            FileKind::Other => ListedKind::Other,
        },
        size,
        modified: mtime.map(i64::from),
    }
}

impl Engine {
    /// Opens (or reuses) the file session of a source and returns the login folder (absolute). Blocks until the
    /// login is done (≤ 5 minutes) – call it only after the user's approval or click.
    pub fn files_open(&self, target: &FileTarget) -> Result<String, String> {
        if let Some(home) = self.lock().files.map.get(&target.key).map(|s| s.home.clone()) {
            return Ok(home);
        }
        let (alias, master) = self.update(|st, _| {
            if let Some(blocker) = self.blocker(st) {
                return Err(blocker);
            }
            let server = st
                .server(&target.server)
                .ok_or_else(|| format!("Unknown connection {}", target.server))?;
            let view = st.view();
            Ok(if target.mount {
                (server.sftp_alias(), view.mount_master(&server))
            } else {
                match view.file_endpoint(&server, &target.module) {
                    Some(e) => (e.alias, e.master),
                    None => (server.id.clone(), server.id.clone()),
                }
            })
        })?;
        let (tx, rx) = mpsc::channel();
        self.with_session(
            &master,
            Box::new(move |_, result| {
                let _ = tx.send(result);
            }),
        );
        match rx.recv_timeout(LOGIN_WAIT) {
            Ok(Ok(())) => {}
            Ok(Err(message)) => return Err(message.unwrap_or_else(|| "Login cancelled".into())),
            Err(_) => return Err("The login did not finish within 5 minutes".into()),
        }
        let session = if target.scp {
            let home = self
                .files_command(&alias, &master, "pwd")
                .map(|out| out.trim().to_owned())
                .ok()
                .filter(|h| h.starts_with('/'))
                .unwrap_or_else(|| "/".into());
            FileSession {
                alias,
                master: master.clone(),
                client: None,
                home,
            }
        } else {
            match self.files_start_client(&target.server, &alias, &master) {
                Ok(s) => s,
                Err(e) => {
                    self.session_release(&master);
                    return Err(e);
                }
            }
        };
        let home = session.home.clone();
        self.update(|st, fx| {
            if let Some(old) = st.files.map.insert(target.key.clone(), session)
                && let Some(c) = old.client
            {
                c.terminate();
            }
            fx.events.push(crate::events::Event::StateChanged);
        });
        Ok(home)
    }

    fn files_start_client(&self, server: &str, alias: &str, master: &str) -> Result<FileSession, String> {
        let log = self.cfg.paths.log_file(&format!("files-{server}.log"));
        process::reset_log(
            &log,
            &format!("$ ssh -s {alias} sftp (over {master}, AI file access)\n"),
        );
        let mut args = vec!["-v".to_owned(), "-F".to_owned(), self.config_arg()];
        args.extend(self.mux_options(master));
        args.extend(["-o", "ClearAllForwardings=yes", "-s", alias, "sftp"].map(str::to_owned));
        let weak = self.weak();
        let closed_alias = alias.to_owned();
        let client = SftpClient::start(&self.tools().ssh, &args, &self.hooks.child_env(), &log, move |_| {
            if let Some(e) = weak.upgrade() {
                e.files_client_closed(&closed_alias);
            }
        })
        .map_err(|e| format!("Could not start ssh: {e}"))?;
        if let Err(e) = client.initialize() {
            client.terminate();
            let output = process::read_text(&log);
            self.hooks.note_output(&output, client.pid());
            return Err(format!("SFTP did not start: {e}"));
        }
        let home = client.realpath(".").unwrap_or_else(|_| "/".into());
        Ok(FileSession {
            alias: alias.to_owned(),
            master: master.to_owned(),
            client: Some(client),
            home,
        })
    }

    /// The SFTP process ended on its own (network, server): the session is gone.
    fn files_client_closed(&self, alias: &str) {
        let masters: Vec<String> = self.update(|st, fx| {
            let gone: Vec<String> = st
                .files
                .map
                .iter()
                .filter(|(_, s)| s.alias == alias && s.client.as_ref().is_some_and(|c| c.is_closed()))
                .map(|(k, _)| k.clone())
                .collect();
            let mut masters = Vec::new();
            for key in gone {
                if let Some(s) = st.files.map.remove(&key) {
                    masters.push(s.master);
                }
            }
            if !masters.is_empty() {
                fx.events.push(crate::events::Event::StateChanged);
            }
            masters
        });
        for master in masters {
            self.session_release(&master);
        }
    }

    pub fn files_is_open(&self, key: &str) -> bool {
        self.lock().files.map.contains_key(key)
    }

    /// Ends the session of a source ("End access").
    pub fn files_close(&self, key: &str) {
        let removed = self.update(|st, fx| {
            let removed = st.files.map.remove(key);
            if removed.is_some() {
                fx.events.push(crate::events::Event::StateChanged);
            }
            removed
        });
        if let Some(session) = removed {
            if let Some(c) = session.client {
                c.terminate();
            }
            self.session_release(&session.master);
        }
    }

    /// Network change, security key removed, app quits.
    pub(crate) fn files_close_all(&self, matching: &dyn Fn(&str) -> bool) {
        let keys: Vec<String> = {
            let st = self.lock();
            st.files
                .map
                .iter()
                .filter(|(_, s)| matching(&s.master))
                .map(|(k, _)| k.clone())
                .collect()
        };
        for key in keys {
            self.files_close(&key);
        }
    }

    fn files_session(&self, key: &str) -> Result<(String, String, Option<Arc<SftpClient>>), String> {
        let st = self.lock();
        let s = st.files.map.get(key).ok_or_else(|| format!("{key} is not accessed"))?;
        Ok((s.alias.clone(), s.master.clone(), s.client.clone()))
    }

    /// Entries of one remote folder (`.`/`..` and unsafe names left out).
    pub fn files_list(&self, key: &str, path: &str) -> Result<Vec<Listed>, String> {
        let (alias, master, client) = self.files_session(key)?;
        if let Some(client) = client {
            let listing = client.list(path).map_err(|e| e.to_string())?;
            return Ok(listing
                .entries
                .into_iter()
                .filter(|f| molecp_ssh::sftp::path::is_safe_name(&f.name))
                .map(|f| {
                    let kind = f.kind();
                    listed(f.name, kind, f.attributes.size, f.attributes.mtime)
                })
                .collect());
        }
        let output = self.files_command(&alias, &master, &remote_cmd::list_command(path)?)?;
        Ok(remote_cmd::parse_listing(&output).0)
    }

    /// Kind, size and modification time of one remote path (links followed – like `stat`).
    pub fn files_stat(&self, key: &str, path: &str) -> Result<Listed, String> {
        let (alias, master, client) = self.files_session(key)?;
        if let Some(client) = client {
            let a = client.stat(path).map_err(|e| e.to_string())?;
            let kind = if a.is_directory() {
                FileKind::Directory
            } else if a.is_regular_file() || a.permissions.is_none() {
                FileKind::File
            } else {
                FileKind::Other
            };
            return Ok(listed(String::new(), kind, a.size, a.mtime));
        }
        // SCP: list the parent folder and pick the entry (no other command needed on restricted servers)
        let (parent, name) = path.rsplit_once('/').unwrap_or((".", path));
        let parent = if parent.is_empty() { "/" } else { parent };
        let output = self.files_command(&alias, &master, &remote_cmd::list_command(parent)?)?;
        remote_cmd::parse_listing(&output)
            .0
            .into_iter()
            .find(|e| e.name == name)
            .ok_or_else(|| format!("{path}: no such file"))
    }

    /// Streams the content of a remote file to `sink` (stops when `sink` returns `false`).
    pub fn files_read(&self, key: &str, path: &str, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        let (alias, master, client) = self.files_session(key)?;
        if let Some(client) = client {
            return client.read_stream(path, sink).map_err(|e| e.to_string());
        }
        // SCP: download into a private temp folder, then stream that file
        let dir = self.files_temp_dir();
        molecp_platform::fs::create_owned_private_dir(&dir).map_err(|e| format!("No temp folder: {e}"))?;
        // a unique name per call – a timestamp in seconds collided when two reads ran in the same second (parallel
        // MCP calls, ADR 0068): they shared one file, so content could be mixed up or deleted (security check
        // 2026-12-22)
        let local = dir.join(format!("read-{}", molecp_platform::ids::new_uuid()));
        // `-T`: scp's name check compares the server's file name with the request as a glob – a single-quoted path
        // never matches ("filename does not match request", 2026-11-27). Safe here: the target is one fixed file in
        // a private temp folder (no directory the server could pick names in), and `-r` is never passed.
        let mut args = vec![
            "-O".to_owned(),
            "-T".to_owned(),
            "-q".to_owned(),
            "-F".to_owned(),
            self.config_arg(),
        ];
        args.extend(self.mux_options(&master));
        args.extend(["-S".to_owned(), self.tools().ssh.to_string_lossy().into_owned()]);
        args.push(remote_cmd::scp_source(&alias, path)?);
        args.push(local.to_string_lossy().into_owned());
        let result = self.run_tool(&self.tools().scp, &args).and_then(|_| {
            let mut file = std::fs::File::open(&local).map_err(|e| format!("Download failed: {e}"))?;
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
                if n == 0 || !sink(&buffer[..n]) {
                    return Ok(());
                }
            }
        });
        let _ = std::fs::remove_file(&local);
        result
    }

    /// `ssh <alias> -- <command>` over the session's master with `stdin` fed to it – `sqlite3` on the server
    /// (ADR 0052). The command is built by the caller with `remote_cmd::quote` for every value. stdout capped like a
    /// listing; the error is the last stderr line.
    pub fn files_run(&self, key: &str, command: &str, stdin: &[u8]) -> Result<String, String> {
        let (alias, master, _) = self.files_session(key)?;
        let mut args = vec!["-F".to_owned(), self.config_arg()];
        args.extend(self.mux_options(&master));
        args.extend(["-o", "ClearAllForwardings=yes", "-T", &alias, "--", command].map(str::to_owned));
        let mut cmd = process::command(&self.tools().ssh, &args, &self.hooks.child_env());
        cmd.stdin(Stdio::piped());
        Self::run_command(cmd, Some(stdin.to_vec()))
    }

    /// Reads `path` from byte `start` over the session's SFTP client (SFTP sessions only – log modules' SFTP-only
    /// mode, ADR 0062).
    pub fn files_read_from(
        &self,
        key: &str,
        path: &str,
        start: u64,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), String> {
        let (_, _, client) = self.files_session(key)?;
        let client = client.ok_or("This session has no SFTP client")?;
        client.read_stream_from(path, start, sink).map_err(|e| e.to_string())
    }

    /// Runs `command` on the server of an open session and streams its stdout to `sink` (log modules, ADR 0062):
    /// stops the command when `sink` returns `false`, after `limit` or once `stop` is set (the user stopped the AI
    /// assistant's call – a jq evaluation prints nothing until it is done, so the sink alone would not see it);
    /// stderr is collected (capped).
    pub fn files_run_stream(
        &self,
        key: &str,
        command: &str,
        stdin: &[u8],
        limit: Duration,
        stop: Option<Arc<AtomicBool>>,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<StreamEnd, String> {
        let (alias, master, _) = self.files_session(key)?;
        let mut args = vec!["-F".to_owned(), self.config_arg()];
        args.extend(self.mux_options(&master));
        args.extend(["-o", "ClearAllForwardings=yes", "-T", &alias, "--", command].map(str::to_owned));
        let mut cmd = process::command(&self.tools().ssh, &args, &self.hooks.child_env());
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let proc = Proc::spawn(&mut cmd).map_err(|e| format!("Could not start ssh: {e}"))?;
        let stdin_thread = proc.take_stdin().map(|mut pipe| {
            let data = stdin.to_vec();
            std::thread::spawn(move || {
                use std::io::Write as _;
                let _ = pipe.write_all(&data);
            })
        });
        let stderr_thread = proc.take_stderr().map(|stream| {
            std::thread::spawn(move || {
                let mut buffer = Vec::new();
                let _ = stream.take(64 * 1024).read_to_end(&mut buffer);
                String::from_utf8_lossy(&buffer).into_owned()
            })
        });
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let watchdog = {
            let proc = Arc::clone(&proc);
            let stop = stop.clone();
            std::thread::spawn(move || {
                let deadline = std::time::Instant::now() + limit;
                loop {
                    let left = deadline.saturating_duration_since(std::time::Instant::now());
                    if left.is_zero() {
                        proc.terminate();
                        return true;
                    }
                    match done_rx.recv_timeout(left.min(STOP_POLL)) {
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if stop.as_ref().is_some_and(|s| s.load(Ordering::SeqCst)) {
                                proc.terminate();
                                return false;
                            }
                        }
                        _ => return false,
                    }
                }
            })
        };
        let mut stopped = false;
        if let Some(mut out) = proc.take_stdout() {
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                match out.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if !sink(&buffer[..n]) {
                            stopped = true;
                            proc.terminate();
                            break;
                        }
                    }
                }
            }
        }
        let code = proc.wait_timeout(Duration::from_secs(10)).unwrap_or_else(|| {
            proc.kill();
            -1
        });
        let _ = done_tx.send(());
        let timed_out = watchdog.join().unwrap_or(false);
        let stopped = stopped || stop.is_some_and(|s| s.load(Ordering::SeqCst));
        if let Some(t) = stdin_thread {
            let _ = t.join();
        }
        let stderr = stderr_thread.and_then(|t| t.join().ok()).unwrap_or_default();
        Ok(StreamEnd {
            code,
            stderr,
            stopped,
            timed_out,
        })
    }

    /// `ssh <alias> -- <command>` over the master; stdout (capped), error from stderr when it fails.
    fn files_command(&self, alias: &str, master: &str, command: &str) -> Result<String, String> {
        let mut args = vec!["-F".to_owned(), self.config_arg()];
        args.extend(self.mux_options(master));
        args.extend(["-o", "ClearAllForwardings=yes", "-T", alias, "--", command].map(str::to_owned));
        self.run_tool(&self.tools().ssh, &args)
    }

    /// Runs ssh / scp, collects stdout and stderr (capped), waits ≤ 2 minutes.
    fn run_tool(&self, program: &std::path::Path, args: &[String]) -> Result<String, String> {
        Self::run_command(process::command(program, args, &self.hooks.child_env()), None)
    }

    /// [`Self::run_tool`] with an optional stdin written on its own thread (the command's stdin must be piped).
    fn run_command(mut cmd: std::process::Command, stdin: Option<Vec<u8>>) -> Result<String, String> {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let program = cmd.get_program().to_string_lossy().into_owned();
        let proc = Proc::spawn(&mut cmd).map_err(|e| format!("Could not start {program}: {e}"))?;
        let stdin_thread = match (stdin, proc.take_stdin()) {
            (Some(data), Some(mut pipe)) => Some(std::thread::spawn(move || {
                use std::io::Write as _;
                let _ = pipe.write_all(&data);
            })),
            _ => None,
        };
        let read = |stream: Option<Box<dyn std::io::Read + Send>>| {
            let data = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&data);
            let handle = std::thread::spawn(move || {
                if let Some(stream) = stream {
                    let mut limited = stream.take(u64::try_from(MAX_LISTING).unwrap_or(u64::MAX));
                    let mut buffer = Vec::new();
                    let _ = limited.read_to_end(&mut buffer);
                    *lock(&sink) = buffer;
                }
            });
            (data, handle)
        };
        let (out, out_thread) = read(proc.take_stdout().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>));
        let (err, err_thread) = read(proc.take_stderr().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>));
        let code = proc.wait_timeout(COMMAND_WAIT).unwrap_or_else(|| {
            proc.terminate();
            -1
        });
        let _ = out_thread.join();
        let _ = err_thread.join();
        if let Some(handle) = stdin_thread {
            let _ = handle.join();
        }
        let stdout = String::from_utf8_lossy(&lock(&out)).into_owned();
        let stderr = String::from_utf8_lossy(&lock(&err)).into_owned();
        if code == 0 || (code != -1 && !stdout.is_empty() && stderr.trim().is_empty()) {
            return Ok(stdout);
        }
        let reason = stderr
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty())
            .map_or_else(|| format!("exit code {code}"), str::to_owned);
        Err(if code == -1 {
            "The server did not answer within 2 minutes".into()
        } else {
            reason
        })
    }

    /// Temp folder of SCP downloads (removed at quit).
    pub(crate) fn files_temp_dir(&self) -> PathBuf {
        self.cfg
            .paths
            .drag_dir
            .with_file_name(format!("molecp-files-{}", std::process::id()))
    }
}
