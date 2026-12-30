//! Pre-authenticated connections per host alias (ADR 0009/0020).
//!
//! A terminal, mount or file browser first gets a logged-in master: `ssh -f -N -o ControlMaster=yes
//! -o ControlPersist=3m` (askpass via the app). Terminals, sshfs and the browser then run ssh over the control socket
//! and are logged in at once. The master writes to a log **file** (it outlives the app) and closes itself 3 minutes
//! after the last session. With [`SessionStrategy::Direct`] (Windows later) there is no master: every connection
//! logs in itself and `with_session` reports ready right away.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use molecp_core::models::ServerEntry;
use molecp_platform::terminal::{self, TerminalCommand};
use molecp_ssh::ssh_output::{self, LoginPhase, ShellCheck};
use serde::Serialize;

use crate::config::SessionStrategy;
use crate::engine::{Engine, Fx, SessionInfo, State};
use crate::process::{self, Proc, spawn_thread};
use crate::tunnels::split_hint;

pub const PERSIST: &str = "3m";

/// Status of a master connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum SessionStatus {
    Idle,
    WaitingForKey,
    Connecting { phase: String },
    Ready,
    Failed { message: String, hint: Option<String> },
}

impl SessionStatus {
    pub(crate) fn in_progress(&self) -> bool {
        matches!(self, Self::Connecting { .. } | Self::WaitingForKey)
    }
}

/// Outcome for a waiting connection: `Err(None)` = cancelled (no message), `Err(Some)` = failed.
pub(crate) type SessionResult = Result<(), Option<String>>;
pub(crate) type SessionCallback = Box<dyn FnOnce(&Arc<Engine>, SessionResult) + Send>;

/// ssh arguments of a master login (after `-F <config>`).
pub fn master_args(control_path: &Path, alias: &str) -> Vec<String> {
    let cp = format!("ControlPath={}", control_path.display());
    [
        "-v",
        "-f",
        "-N",
        "-o",
        "ControlMaster=yes",
        "-o",
        &format!("ControlPersist={PERSIST}"),
        "-o",
        &cp,
        "-o",
        "ClearAllForwardings=yes",
        alias,
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect()
}

/// ssh options of a client over the master's socket (sshfs' ssh, the browser): falls back to an own login if gone.
pub fn mux_options(strategy: SessionStrategy, control_path: &Path) -> Vec<String> {
    match strategy {
        SessionStrategy::ControlMaster => vec![
            "-o".into(),
            "ControlMaster=no".into(),
            "-o".into(),
            format!("ControlPath={}", control_path.display()),
        ],
        SessionStrategy::Direct => Vec::new(),
    }
}

/// Arguments of the terminal's ssh before the alias: over the control socket, without port forwards (they belong
/// to the tunnels).
pub fn attach_args(strategy: SessionStrategy, config: &Path, control_path: &Path) -> Vec<String> {
    let mut args = vec!["-F".to_owned(), molecp_platform::paths::ssh_config_arg(config)];
    args.extend(mux_options(strategy, control_path));
    args.extend(["-o".to_owned(), "ClearAllForwardings=yes".to_owned()]);
    args
}

#[derive(Default)]
pub(crate) struct Sessions {
    statuses: HashMap<String, SessionStatus>,
    waiting: HashMap<String, Vec<SessionCallback>>,
    authenticating: HashMap<String, Arc<Proc>>,
    restarting: HashSet<String>,
    waiting_for_key: BTreeSet<String>,
    cancelled: HashSet<String>,
    /// Masters a terminal was opened on (or found at launch – unknown, kept). Only these outlive the browser that
    /// logged in: `release` ends the others when nothing uses them any more.
    terminals: BTreeSet<String>,
    failed_terminals: BTreeSet<String>,
    /// Masters the app is closing itself (`-O exit` / `-O stop` running): their socket disappearing is expected –
    /// `-O stop` removes it while a mount keeps using the master, which must not count as a lost master.
    closing: HashSet<String>,
    /// When failures happened / were seen, faded notes (`failures`).
    pub(crate) marks: crate::failures::Marks,
}

impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sessions")
            .field("statuses", &self.statuses)
            .field("terminals", &self.terminals)
            .finish_non_exhaustive()
    }
}

impl Sessions {
    /// Masters from an earlier app run may still be alive (`ControlPersist`).
    pub fn scan(dir: &Path) -> Self {
        let mut sessions = Self::default();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if let Some(alias) = entry.file_name().to_str().and_then(|n| n.strip_prefix("cm-")) {
                    sessions.statuses.insert(alias.to_owned(), SessionStatus::Ready);
                    sessions.terminals.insert(alias.to_owned());
                }
            }
        }
        sessions
    }

    pub fn status(&self, alias: &str) -> SessionStatus {
        self.statuses.get(alias).cloned().unwrap_or(SessionStatus::Idle)
    }

    /// Logged-in master with a terminal on it (a master only a browser or mount uses is not a terminal).
    pub fn terminal_ready(&self, alias: &str) -> bool {
        self.status(alias) == SessionStatus::Ready && self.terminals.contains(alias)
    }

    pub fn failed_terminal(&self, alias: &str) -> bool {
        self.failed_terminals.contains(alias)
    }

    /// Dismissed failures: their terminal row goes too (`failures`).
    pub(crate) fn forget_failed_terminals(&mut self, matches: impl Fn(&str) -> bool) {
        self.failed_terminals.retain(|alias| !matches(alias));
    }

    pub fn all(&self) -> Vec<SessionInfo> {
        let mut list: Vec<SessionInfo> = self
            .statuses
            .iter()
            .filter(|(_, s)| **s != SessionStatus::Idle)
            .map(|(a, s)| SessionInfo {
                alias: a.clone(),
                status: s.clone(),
                terminal: self.terminals.contains(a),
            })
            .collect();
        list.sort_by(|a, b| a.alias.cmp(&b.alias));
        list
    }

    /// Failed entries with their text ("message – hint") – `failures` module.
    pub(crate) fn failures(&self) -> Vec<(String, String)> {
        self.statuses
            .iter()
            .filter_map(|(id, s)| match s {
                SessionStatus::Failed { message, hint } => {
                    Some((id.clone(), crate::failures::failure_text(message, hint.as_ref())))
                }
                _ => None,
            })
            .collect()
    }

    pub(crate) fn failed_ids(&self) -> Vec<String> {
        self.failures().into_iter().map(|(id, _)| id).collect()
    }

    /// Entries showing a faded failure's grey note.
    pub(crate) fn noted_ids(&self) -> Vec<String> {
        self.statuses
            .keys()
            .filter(|id| self.marks.has_note(id))
            .cloned()
            .collect()
    }

    pub(crate) fn set(&mut self, fx: &mut Fx, alias: &str, status: SessionStatus) {
        if self.statuses.get(alias) != Some(&status) {
            self.marks
                .changed(alias, matches!(status, SessionStatus::Failed { .. }));
            self.statuses.insert(alias.to_owned(), status);
            fx.status(alias);
        }
    }
}

impl Engine {
    fn control_path(&self, alias: &str) -> std::path::PathBuf {
        self.cfg.paths.control_path(alias)
    }

    pub(crate) fn socket_exists(&self, alias: &str) -> bool {
        self.control_path(alias).exists()
    }

    pub(crate) fn mux_options(&self, alias: &str) -> Vec<String> {
        mux_options(self.strategy(), &self.control_path(alias))
    }

    /// Ensures a logged-in master for `alias`, then calls `done` (on an engine thread, lock released).
    pub(crate) fn with_session(&self, alias: &str, done: SessionCallback) {
        self.update(|st, fx| {
            if self.strategy() == SessionStrategy::Direct {
                match self.write_config(st) {
                    Ok(()) => fx.later(move |e| done(e, Ok(()))),
                    Err(m) => fx.later(move |e| done(e, Err(Some(m)))),
                }
                return;
            }
            if st.sessions.status(alias).in_progress() {
                st.sessions.waiting.entry(alias.to_owned()).or_default().push(done);
                return;
            }
            st.sessions.set(
                fx,
                alias,
                SessionStatus::Connecting {
                    phase: "Checking connection…".into(),
                },
            );
            st.sessions.failed_terminals.remove(alias);
            if let Err(message) = self.write_config(st) {
                st.sessions.set(
                    fx,
                    alias,
                    SessionStatus::Failed {
                        message: message.clone(),
                        hint: None,
                    },
                );
                fx.later(move |e| done(e, Err(Some(message))));
                return;
            }
            st.sessions.waiting.insert(alias.to_owned(), vec![done]);
            if !self.socket_exists(alias) {
                self.start_master(st, fx, alias);
                return;
            }
            let alias = alias.to_owned();
            fx.later(move |e| {
                let me = Arc::clone(e);
                spawn_thread("molecp-master-check", move || {
                    let cp = format!("ControlPath={}", me.control_path(&alias).display());
                    let code = me.run_ssh_control(&["-O".into(), "check".into(), "-o".into(), cp, alias.clone()]);
                    if code == 0 {
                        me.session_finish(&alias, SessionStatus::Ready);
                    } else {
                        me.update(|st, fx| me.start_master(st, fx, &alias));
                    }
                });
            });
        });
    }

    /// `ssh -F <config> <args>` without output (control commands `-O check/exit/stop`); blocking.
    fn run_ssh_control(&self, args: &[String]) -> i32 {
        let mut all = vec!["-F".to_owned(), self.config_arg()];
        all.extend_from_slice(args);
        let mut cmd = process::command(&self.tools().ssh, &all, &self.hooks.child_env());
        cmd.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        match Proc::spawn(&mut cmd) {
            Ok(p) => p.wait_timeout(Duration::from_secs(20)).unwrap_or_else(|| {
                p.terminate();
                -1
            }),
            Err(_) => -1,
        }
    }

    fn start_master(&self, st: &mut State, fx: &mut Fx, alias: &str) {
        if self.key_missing(st, alias) {
            st.sessions.waiting_for_key.insert(alias.to_owned());
            st.sessions.set(fx, alias, SessionStatus::WaitingForKey);
            return;
        }
        let log = self.cfg.paths.session_log(alias);
        process::reset_log(&log, "");
        st.sessions.set(
            fx,
            alias,
            SessionStatus::Connecting {
                phase: "Connecting…".into(),
            },
        );
        let mut args = vec!["-F".to_owned(), self.config_arg()];
        args.extend(master_args(&self.control_path(alias), alias));
        let mut cmd = process::command(&self.tools().ssh, &args, &self.hooks.child_env());
        if process::output_to_file(&mut cmd, &log).is_err() {
            cmd.stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
        }
        let proc = match Proc::spawn(&mut cmd) {
            Ok(p) => p,
            Err(e) => {
                Self::finish_locked(
                    st,
                    fx,
                    alias,
                    SessionStatus::Failed {
                        message: format!("Could not start ssh: {e}"),
                        hint: None,
                    },
                );
                return;
            }
        };
        let pid = proc.pid();
        st.sessions.authenticating.insert(alias.to_owned(), Arc::clone(&proc));
        let weak = self.weak();
        let ended = alias.to_owned();
        proc.watch(move |code| {
            if let Some(e) = weak.upgrade() {
                e.master_ended(&ended, pid, code);
            }
        });
        // progress from the log file while ssh authenticates
        let weak = self.weak();
        let alias = alias.to_owned();
        spawn_thread("molecp-master-progress", move || {
            while proc.is_running() {
                std::thread::sleep(Duration::from_millis(300));
                let Some(e) = weak.upgrade() else { return };
                if !proc.is_running() {
                    return;
                }
                let output = process::read_text(&e.cfg.paths.session_log(&alias));
                e.hooks.note_output(&output, pid);
                if let Some(phase) = LoginPhase::last(&output) {
                    e.update(|st, fx| {
                        let current = st.sessions.authenticating.get(&alias).is_some_and(|p| p.pid() == pid);
                        if current && matches!(st.sessions.status(&alias), SessionStatus::Connecting { .. }) {
                            st.sessions.set(fx, &alias, SessionStatus::Connecting { phase });
                            fx.log(&alias, "session");
                        }
                    });
                }
            }
        });
    }

    fn master_ended(&self, alias: &str, pid: u32, code: i32) {
        let output = process::read_text(&self.cfg.paths.session_log(alias));
        let cancelled_dialog = self.hooks.login_was_cancelled(pid);
        if code != 0 {
            self.hooks.note_output(&output, pid);
        }
        self.update(|st, fx| {
            if st.sessions.authenticating.get(alias).is_some_and(|p| p.pid() == pid) {
                st.sessions.authenticating.remove(alias);
            }
            if st.sessions.restarting.remove(alias) && code != 0 {
                self.start_master(st, fx, alias);
                return;
            }
            if st.sessions.cancelled.remove(alias) && code != 0 {
                Self::finish_locked(st, fx, alias, SessionStatus::Idle);
                return;
            }
            let status = if code == 0 {
                SessionStatus::Ready
            } else {
                let raw = ssh_output::lines(&output)
                    .into_iter()
                    .find(|l| !ssh_output::is_noise(l))
                    .map_or_else(|| format!("ssh exited with code {code}"), str::to_owned);
                let explained = ssh_output::failure(&raw, &output, cancelled_dialog);
                let (message, hint) = split_hint(&raw, &explained.message);
                SessionStatus::Failed { message, hint }
            };
            Self::finish_locked(st, fx, alias, status);
            fx.log(alias, "session");
        });
    }

    pub(crate) fn session_finish(&self, alias: &str, status: SessionStatus) {
        self.update(|st, fx| Self::finish_locked(st, fx, alias, status));
    }

    fn finish_locked(st: &mut State, fx: &mut Fx, alias: &str, status: SessionStatus) {
        st.sessions.set(fx, alias, status.clone());
        let callbacks = st.sessions.waiting.remove(alias).unwrap_or_default();
        let result: SessionResult = match status {
            SessionStatus::Ready => {
                fx.later(|e| e.hooks.mark_pins_verified());
                Ok(())
            }
            SessionStatus::Failed { message, hint } => {
                if st.sessions.terminals.remove(alias) {
                    st.sessions.failed_terminals.insert(alias.to_owned());
                }
                Err(Some(hint.map_or(message.clone(), |h| format!("{message} – {h}"))))
            }
            _ => {
                st.sessions.terminals.remove(alias);
                Err(None)
            }
        };
        for callback in callbacks {
            let result = result.clone();
            fx.later(move |e| callback(e, result));
        }
    }

    /// Ends a ControlMaster defined in the config (e.g. a jump host's) – after a network change / broken master.
    pub(crate) fn sessions_exit_master(&self, alias: &str) {
        if self.strategy() == SessionStrategy::Direct {
            return;
        }
        let Some(me) = self.arc() else { return };
        let alias = alias.to_owned();
        spawn_thread("molecp-master-exit", move || {
            me.run_ssh_control(&["-O".into(), "exit".into(), alias]);
        });
    }

    /// After a network change a login still trying the old network would only time out: start it again.
    pub(crate) fn sessions_restart_connecting(&self) {
        let mut st = self.lock();
        let list: Vec<(String, Arc<Proc>)> = st
            .sessions
            .authenticating
            .iter()
            .map(|(a, p)| (a.clone(), Arc::clone(p)))
            .collect();
        for (alias, proc) in list {
            st.sessions.restarting.insert(alias);
            proc.terminate();
        }
    }

    /// Ends logins that are still authenticating or waiting for the key (their terminals do not open) – back to idle,
    /// not failed.
    pub(crate) fn sessions_cancel_logins(&self, matching: &dyn Fn(&str) -> bool) {
        self.update(|st, fx| {
            let waiting: Vec<String> = st
                .sessions
                .waiting_for_key
                .iter()
                .filter(|a| matching(a))
                .cloned()
                .collect();
            for alias in &waiting {
                st.sessions.waiting_for_key.remove(alias);
                Self::finish_locked(st, fx, alias, SessionStatus::Idle);
            }
            let list: Vec<(String, Arc<Proc>)> = st
                .sessions
                .authenticating
                .iter()
                .filter(|(a, _)| matching(a))
                .map(|(a, p)| (a.clone(), Arc::clone(p)))
                .collect();
            for (alias, proc) in list {
                st.sessions.restarting.remove(&alias);
                st.sessions.cancelled.insert(alias);
                proc.terminate();
            }
        });
    }

    /// Starts the logins that waited for the security key.
    pub(crate) fn sessions_start_waiting(&self) {
        self.update(|st, fx| {
            let aliases = std::mem::take(&mut st.sessions.waiting_for_key);
            for alias in aliases {
                self.start_master(st, fx, &alias);
            }
        });
    }

    /// Closes the masters `matching` accepts. `keep_mounts`: masters a mount or browser runs over only stop taking
    /// new sessions (`-O stop`, the mount stays) – for "Close terminal".
    pub(crate) fn sessions_close_all(&self, matching: &dyn Fn(&str) -> bool, keep_mounts: bool) {
        let ready: Vec<String> = {
            let st = self.lock();
            st.sessions
                .statuses
                .iter()
                .filter(|(a, s)| **s == SessionStatus::Ready && matching(a))
                .map(|(a, _)| a.clone())
                .collect()
        };
        for alias in ready {
            self.session_close(&alias, keep_mounts);
        }
    }

    /// Closes the master (terminal sessions on it end as well).
    pub(crate) fn session_close(&self, alias: &str, keep_mounts: bool) {
        if self.strategy() == SessionStrategy::Direct {
            return;
        }
        let stop = {
            let mut st = self.lock();
            let stop = keep_mounts && (st.mounts.uses_master(alias) || st.browsers.uses_master(alias));
            if !stop {
                st.sessions.terminals.remove(alias);
            }
            st.sessions.closing.insert(alias.to_owned());
            stop
        };
        let Some(me) = self.arc() else { return };
        let alias = alias.to_owned();
        spawn_thread("molecp-master-close", move || {
            let cp = format!("ControlPath={}", me.control_path(&alias).display());
            me.run_ssh_control(&[
                "-O".into(),
                if stop { "stop" } else { "exit" }.into(),
                "-o".into(),
                cp,
                alias.clone(),
            ]);
            me.update(|st, fx| {
                st.sessions.closing.remove(&alias);
                st.sessions.set(fx, &alias, SessionStatus::Idle);
            });
        });
    }

    /// Reset "Clear Cache & Config" (ADR 0039): everything ends before the app's folders are removed – tunnels,
    /// browsers, file sessions, logins in progress, mounts (torn down via the mount table, never a file system call on
    /// the mount point), then every master the app knows and the jump masters (`-O exit`, waited for: the app quits
    /// right after, so threads would not finish). Open terminal sessions on those masters end too.
    pub fn shutdown_for_reset(&self) {
        self.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.terminate_all();
        self.sessions_cancel_logins(&|_| true);
        self.mounts_tear_down_all("Reset", &|_| true);
        let (masters, jumps) = {
            let st = self.lock();
            let masters: Vec<String> = st.sessions.statuses.keys().cloned().collect();
            let jumps: Vec<String> = st.catalog.jump_proxies().iter().map(|s| s.id.clone()).collect();
            (masters, jumps)
        };
        if self.strategy() == SessionStrategy::Direct {
            return;
        }
        for alias in masters {
            let cp = format!("ControlPath={}", self.control_path(&alias).display());
            self.run_ssh_control(&["-O".into(), "exit".into(), "-o".into(), cp, alias]);
        }
        for jump in jumps {
            self.run_ssh_control(&["-O".into(), "exit".into(), jump]);
        }
    }

    /// One-time cleanup of `~/.ssh/molecp`, the folder of builds before 2026-11-29 (ADR 0041; remove when no colleague
    /// runs such a build any more). Masters of an earlier run that still listen there end (`-O exit`) and the folder
    /// goes – unless an sshfs mount still runs over one of them (ending its master would make sshfs log in again, with
    /// a PIN prompt): then only the logs and the old config go, and the next launch tries again.
    pub fn clean_former_dir(&self, former: &std::path::Path) {
        if !former.is_dir() {
            return;
        }
        let marker = former.to_string_lossy().into_owned();
        let mount_uses_it = molecp_platform::procs::list_processes().map_or(true, |table| {
            table
                .iter()
                .any(|p| p.program_name() == Some("sshfs") && p.argv.iter().any(|a| a.contains(&marker)))
        });
        if mount_uses_it {
            let _ = std::fs::remove_dir_all(former.join("log"));
            let _ = std::fs::remove_file(former.join("connections.conf"));
            return;
        }
        if self.strategy() == SessionStrategy::ControlMaster
            && let Ok(entries) = std::fs::read_dir(former)
        {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with("cm-") {
                    let cp = format!("ControlPath={}", entry.path().display());
                    self.run_ssh_control(&["-O".into(), "exit".into(), "-o".into(), cp, "molecp-former".into()]);
                }
            }
        }
        let _ = std::fs::remove_dir_all(former);
    }

    /// "Close terminal" of a server: its own master and its SFTP endpoint's (mounts/browsers on them stay). A login
    /// still running for a terminal is cancelled.
    pub fn close_terminal(&self, id: &str) {
        let logging_in = {
            let st = self.lock();
            st.sessions.terminals.contains(id) && st.sessions.status(id).in_progress()
        };
        if logging_in {
            self.sessions_cancel_logins(&|alias| alias == id);
        }
        let sftp = self
            .lock()
            .server(id)
            .and_then(|s| s.sftp.as_ref().map(|_| s.sftp_alias()));
        for alias in std::iter::once(id.to_owned()).chain(sftp) {
            if self.lock().sessions.status(&alias) == SessionStatus::Ready {
                self.session_close(&alias, true);
            }
        }
    }

    /// The browser no longer needs the master: end it unless a terminal, a mount or another browser uses it.
    pub(crate) fn session_release(&self, alias: &str) {
        let close = {
            let st = self.lock();
            st.sessions.status(alias) == SessionStatus::Ready
                && !st.sessions.terminals.contains(alias)
                && !st.mounts.uses_master(alias)
                && !st.browsers.needs_master(alias)
                && !st.files.uses_master(alias)
        };
        if close {
            self.session_close(alias, false);
        }
    }

    /// Masters end on their own (idle timeout, network loss, server restart): keep the status in sync with the
    /// socket. A master that ends while a mount runs over it was lost (idle timeout cannot happen while sshfs has a
    /// session on it; the app's own closes are in `closing`, network change and key removal tear the mounts down
    /// first): those mounts are ended with a clear status instead of hanging (`mounts_master_lost`).
    pub(crate) fn poll_masters(&self) {
        let ready: Vec<String> = {
            let st = self.lock();
            st.sessions
                .statuses
                .iter()
                .filter(|(a, s)| **s == SessionStatus::Ready && !st.sessions.closing.contains(*a))
                .map(|(a, _)| a.clone())
                .collect()
        };
        let gone: Vec<String> = ready.into_iter().filter(|a| !self.socket_exists(a)).collect();
        if gone.is_empty() || self.strategy() == SessionStrategy::Direct {
            return;
        }
        let lost = self.update(|st, fx| {
            let mut lost = Vec::new();
            for alias in gone {
                if st.sessions.status(&alias) == SessionStatus::Ready && !st.sessions.closing.contains(&alias) {
                    st.sessions.set(fx, &alias, SessionStatus::Idle);
                    st.sessions.terminals.remove(&alias);
                    if st.mounts.uses_master(&alias) {
                        lost.push(alias);
                    }
                }
            }
            lost
        });
        for alias in lost {
            self.mounts_master_lost(&alias);
        }
    }

    /// Opens an ssh session in the terminal app. The app logs in first (master), so the terminal is logged in at
    /// once; port forwards are left to the tunnels. Before the window opens, the shell check over the master
    /// (`ssh_output::shell_check`) finds logins without a shell (nologin, `ForceCommand internal-sftp`): then no window,
    /// the row says why.
    pub fn open_terminal(&self, id: &str) {
        if !self.claim_terminal(id) {
            return;
        }
        let alias = id.to_owned();
        self.with_session(
            &alias.clone(),
            Box::new(move |e, result| {
                if result.is_err() {
                    return; // the message is shown in the server row (failed terminal)
                }
                if e.strategy() == SessionStrategy::Direct {
                    // no master: the check would be a login of its own (one more touch) – the window's exit line
                    // (`terminal::script_body`) shows the server's message instead
                    e.open_terminal_window(&alias);
                    return;
                }
                let me = Arc::clone(e);
                spawn_thread("molecp-shell-check", move || match me.shell_check(&alias) {
                    ShellCheck::Refused { message } => me.terminal_refused(&alias, message),
                    ShellCheck::Available | ShellCheck::Unclear => me.open_terminal_window(&alias),
                });
            }),
        );
    }

    /// Only the login of a terminal – a favorite opens its windows later (ADR 0074); [`Self::open_terminal`] is then
    /// logged in at once.
    pub fn login_terminal(&self, id: &str) {
        if self.claim_terminal(id) {
            self.with_session(id, Box::new(|_, _| {}));
        }
    }

    /// Marks the master as a terminal's; false = blocked, or the terminal is switched off on this device (ADR 0053).
    fn claim_terminal(&self, id: &str) -> bool {
        let mut st = self.lock();
        let off = st
            .server(id)
            .is_none_or(|s| st.view().module_off(&s, molecp_core::models::TERMINAL_MODULE_KEY));
        if self.blocker(&st).is_some() || off {
            return false;
        }
        st.sessions.terminals.insert(id.to_owned());
        true
    }

    /// `ssh -T <alias> -- exit 0` over the master (blocking, ≤ 20 s). `BatchMode=yes`: if the master went away in
    /// between, ssh must not log in on its own (PIN, touch) – it fails with 255 (unclear), and the terminal logs in
    /// as before.
    fn shell_check(&self, alias: &str) -> ShellCheck {
        let paths = &self.cfg.paths;
        let mut args = attach_args(self.strategy(), &paths.config_file(), &paths.control_path(alias));
        args.extend(
            [
                "-o",
                "BatchMode=yes",
                "-T",
                alias,
                "--",
                ssh_output::SHELL_CHECK_COMMAND,
            ]
            .map(str::to_owned),
        );
        let outcome = process::run_logged(
            &self.tools().ssh,
            &args,
            &[],
            &paths.log_file(&format!("shell-check-{alias}.log")),
            Some(Duration::from_secs(20)),
        );
        let status = (outcome.pid != 0).then_some(outcome.code);
        ssh_output::shell_check(status, &outcome.output)
    }

    /// The login has no shell: no window, the row shows why; the master ends unless a mount, browser or file session
    /// uses it (it was logged in for this terminal).
    fn terminal_refused(&self, alias: &str, server_message: Option<String>) {
        let close = self.update(|st, fx| {
            st.sessions.terminals.remove(alias);
            st.sessions.failed_terminals.insert(alias.to_owned());
            let message = server_message.map_or_else(
                || ssh_output::SHELL_REFUSED.to_owned(),
                |m| format!("{} (\u{201c}{m}\u{201d})", ssh_output::SHELL_REFUSED),
            );
            st.sessions.set(
                fx,
                alias,
                SessionStatus::Failed {
                    message,
                    hint: Some(ssh_output::SHELL_REFUSED_HINT.to_owned()),
                },
            );
            fx.log(alias, "session");
            !st.mounts.uses_master(alias) && !st.browsers.needs_master(alias) && !st.files.uses_master(alias)
        });
        if close {
            let cp = format!("ControlPath={}", self.control_path(alias).display());
            self.run_ssh_control(&["-O".into(), "exit".into(), "-o".into(), cp, alias.to_owned()]);
        }
    }

    /// The terminal window itself: `ssh` over the master in the chosen terminal app.
    fn open_terminal_window(&self, alias: &str) {
        let paths = &self.cfg.paths;
        let mut args = attach_args(self.strategy(), &paths.config_file(), &paths.control_path(alias));
        args.push(alias.to_owned());
        let command = TerminalCommand::Program {
            program: self.tools().ssh.clone(),
            args,
            folder: paths.dir.clone(),
        };
        self.run_in_terminal(&format!("ssh-{alias}"), command);
    }

    /// Opens `command` in the chosen terminal app (Unix: a `<name>.command` / `.sh` script next to the config, 0700).
    fn run_in_terminal(&self, name: &str, command: TerminalCommand) {
        let (terminal, config) = {
            let st = self.lock();
            if self.blocker(&st).is_some() {
                return;
            }
            (st.settings.terminal_app.clone(), self.write_config(&st))
        };
        if let Err(message) = config {
            self.alert("Could not open the terminal", &message);
            return;
        }
        self.open_in_terminal(&terminal, name, command);
    }

    fn open_in_terminal(&self, terminal: &str, name: &str, command: TerminalCommand) {
        let app = terminal::terminal_by_id(terminal).or_else(terminal::default_terminal);
        let Some(app) = app else {
            self.alert("No terminal app found", "Choose a terminal app in Settings → General.");
            return;
        };
        let Some(me) = self.arc() else { return };
        let dir = self.cfg.paths.dir.clone();
        let name = name.to_owned();
        spawn_thread("molecp-terminal", move || {
            if let Err(e) = terminal::open(&app, &dir, &name, &command) {
                me.alert(&format!("Could not open {}", app.name), &e.to_string());
            }
        });
    }

    /// An empty terminal window with the user's login shell – MoleCP → Requirements "Open Terminal": the user pastes
    /// the install command there. The app never runs an install command itself (Requirements, user 2026-12-02: a
    /// "play" button was considered and dropped – it would start package managers with `sudo`). Fixed script text,
    /// no ssh config needed.
    pub fn open_shell_terminal(&self) {
        let terminal = self.lock().settings.terminal_app.clone();
        self.open_in_terminal(&terminal, "shell", TerminalCommand::Shell);
    }

    /// Terminal connection open to the server or its SFTP endpoint.
    pub fn terminal_active(&self, server: &ServerEntry) -> bool {
        let st = self.lock();
        st.sessions.terminal_ready(&server.id)
            || (server.sftp.is_some() && st.sessions.terminal_ready(&server.sftp_alias()))
    }

    pub(crate) fn session_log(&self, alias: &str) -> Option<String> {
        let text = process::read_text(&self.cfg.paths.session_log(alias));
        (!text.is_empty()).then_some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn master_argv() {
        let cp = Path::new("/d/cm-s1");
        assert_eq!(
            master_args(cp, "s1"),
            [
                "-v",
                "-f",
                "-N",
                "-o",
                "ControlMaster=yes",
                "-o",
                "ControlPersist=3m",
                "-o",
                "ControlPath=/d/cm-s1",
                "-o",
                "ClearAllForwardings=yes",
                "s1"
            ]
        );
        assert_eq!(
            mux_options(SessionStrategy::ControlMaster, cp),
            ["-o", "ControlMaster=no", "-o", "ControlPath=/d/cm-s1"]
        );
        assert!(mux_options(SessionStrategy::Direct, cp).is_empty());
        assert_eq!(
            attach_args(SessionStrategy::ControlMaster, Path::new("/d/c.conf"), cp),
            [
                "-F",
                "/d/c.conf",
                "-o",
                "ControlMaster=no",
                "-o",
                "ControlPath=/d/cm-s1",
                "-o",
                "ClearAllForwardings=yes"
            ]
        );
        assert_eq!(
            attach_args(SessionStrategy::Direct, Path::new("/d/c.conf"), cp),
            ["-F", "/d/c.conf", "-o", "ClearAllForwardings=yes"]
        );
    }
}
