//! One `ssh -N` process per server keeps its `LocalForward`s open. Tunnels are
//! never put on a ControlMaster: forwards of a mux client stay in the master after the client ended (ADR 0020).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use molecp_core::models::{self, ServerEntry};
use molecp_platform::procs::{Pid, ProcessEntry};
use molecp_ssh::ssh_output::{self, LoginPhase};
use serde::Serialize;

use crate::engine::{Engine, Fx, State};
use crate::process::{self, LogBuffer, Proc, is_port_free, spawn_thread};

/// Shown while a login waits for the security key.
pub const WAITING_FOR_KEY: &str = "Waiting for security key – plug it in";
/// Starts every attempt in the tunnel log file.
pub const RUN_MARKER: &str = "=== Connect ";

/// How long an ended ssh's remaining output is waited for before its end is handled. The last lines (the error) can
/// still be on their way when the exit is noticed: the failure then read "ssh exited with code 255" without its
/// hint (seen 2026-11-27 as a test that failed now and then). Limited, because another process can keep the pipe
/// open long after ssh ended (a jump master started by the ProxyJump child inherits ssh's stderr).
const OUTPUT_GRACE: Duration = Duration::from_millis(500);

/// Status of a server's tunnel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum TunnelStatus {
    Idle,
    /// Waits for another login to finish (one security-key touch at a time).
    Queued,
    WaitingForKey,
    Connecting {
        phase: String,
    },
    Connected,
    Failed {
        message: String,
        hint: Option<String>,
    },
}

/// ssh arguments of a tunnel. `end_orphaned_tunnels` matches exactly these – keep [`find_orphans`] in sync.
pub fn tunnel_args(config: &Path, id: &str) -> Vec<String> {
    let mut args = tunnel_options(config);
    args.push(id.to_owned());
    args
}

/// `ControlMaster=no` / `ControlPath=none`: a tunnel never becomes or uses a ControlMaster – forwards of a mux client
/// stay in the master after the client ended (rules/30). Matters since jump hosts (which have `control:` settings)
/// can carry forwards themselves (ADR 0033). The ProxyJump child is not affected (options on the command line do not
/// reach it) and keeps using the jump master.
fn tunnel_options(config: &Path) -> Vec<String> {
    [
        "-v",
        "-F",
        &molecp_platform::paths::ssh_config_arg(config),
        "-N",
        "-o",
        "ExitOnForwardFailure=yes",
        "-o",
        "ControlMaster=no",
        "-o",
        "ControlPath=none",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect()
}

/// Tunnels left over from an app run that did not quit normally (crash, force quit): exactly the tunnel arguments
/// with this config – any ssh binary (the earlier run may have used another one) – and a parent that is no MoleCP
/// app. Tunnels of a running app instance have that app as parent and are never matched.
///
/// The parent is pid 1 (launchd / init) or, on Linux with systemd, the child subreaper that adopted the orphan
/// (`systemd --user`, seen 2026-11-28: a tunnel of a hard-quit AppImage kept its port after the restart). A parent
/// that is not in the table or whose name cannot be read is never taken as "no app" – unclear means keep it.
/// Returns pid → server id.
pub fn find_orphans(table: &[ProcessEntry], config: &Path) -> BTreeMap<Pid, String> {
    let options = tunnel_options(config);
    let adopted = |ppid: Pid| {
        ppid == 1
            || table
                .iter()
                .find(|p| p.pid == ppid)
                .and_then(ProcessEntry::program_name)
                .is_some_and(|name| !is_app_name(name))
    };
    table
        .iter()
        .filter(|e| e.program_name() == Some("ssh") && adopted(e.ppid))
        .filter(|e| e.argv.len() == options.len() + 2 && e.argv[1..=options.len()] == options[..])
        .map(|e| (e.pid, e.argv[options.len() + 1].clone()))
        .collect()
}

/// The app's process name: `molecp` (Linux, dev builds), `MoleCP` (macOS bundle executable).
fn is_app_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("molecp")
}

/// Splits `ssh_output::failure` text into the root cause and the added hint ("… – the server is not reachable. …").
pub fn split_hint(raw: &str, explained: &str) -> (String, Option<String>) {
    match explained.strip_prefix(raw).and_then(|rest| rest.strip_prefix(" – ")) {
        Some(hint) if !raw.is_empty() => (raw.to_owned(), Some(hint.to_owned())),
        _ => (explained.to_owned(), None),
    }
}

#[derive(Debug)]
struct Running {
    proc: Arc<Proc>,
    stopping: bool,
    last_error: Option<String>,
    last_activity: Instant,
    phase: LoginPhase,
    proxy: Option<String>,
    /// The server refused a connection through the tunnel (`open failed: administratively prohibited`): the app
    /// ended the tunnel – it can never carry a connection. Its end is a failure, not a drop (no reconnect).
    forward_refused: bool,
}

#[derive(Debug, Clone)]
struct Queued {
    id: String,
    ports: Vec<u16>,
}

#[derive(Debug, Default)]
pub(crate) struct Tunnels {
    statuses: HashMap<String, TunnelStatus>,
    running: HashMap<String, Running>,
    queue: Vec<Queued>,
    logs: HashMap<String, Arc<LogBuffer>>,
    /// When failures happened / were seen, faded notes (`failures`).
    pub(crate) marks: crate::failures::Marks,
    /// Dropped tunnels that would have come back on their own if the saved values were not locked (ADR 0071 addendum
    /// 2026-12-22). Any later status change of the tunnel ends it (`set`).
    waiting_unlock: BTreeSet<String>,
}

/// Does tunnel `key` belong to `id` – the key itself, or a module tunnel of server `id` (ADR 0033)?
fn belongs(key: &str, id: &str) -> bool {
    key == id || models::split_tunnel_key(key).is_some_and(|(server, _)| server == id)
}

impl Tunnels {
    /// Status of a module tunnel (`<server>+<module>`), or of a server: the summary of its module tunnels –
    /// connecting wins, then connected, then failed, then waiting.
    pub fn status(&self, id: &str) -> TunnelStatus {
        if models::split_tunnel_key(id).is_some() {
            return self.statuses.get(id).cloned().unwrap_or(TunnelStatus::Idle);
        }
        let mut states: Vec<&TunnelStatus> = self
            .statuses
            .iter()
            .filter(|(key, _)| belongs(key, id))
            .map(|(_, s)| s)
            .collect();
        states.sort_by_key(|s| match s {
            TunnelStatus::Connecting { .. } => 0,
            TunnelStatus::Connected => 1,
            TunnelStatus::Failed { .. } => 2,
            TunnelStatus::WaitingForKey => 3,
            TunnelStatus::Queued => 4,
            TunnelStatus::Idle => 5,
        });
        states.first().map_or(TunnelStatus::Idle, |s| (*s).clone())
    }

    /// A module tunnel – or any module tunnel of a server – is running or queued.
    pub fn is_active(&self, id: &str) -> bool {
        self.running.keys().any(|k| belongs(k, id)) || self.queue.iter().any(|q| belongs(&q.id, id))
    }

    pub fn active_count(&self) -> usize {
        self.running.len() + self.queue.len()
    }

    pub fn has_log(&self, id: &str) -> bool {
        self.logs.keys().any(|k| belongs(k, id))
    }

    /// A login is in progress (the next one waits – one security-key touch at a time).
    fn is_connecting(&self) -> bool {
        self.running
            .keys()
            .any(|id| matches!(self.status(id), TunnelStatus::Connecting { .. }))
    }

    /// Failed entries with their text ("message – hint") – `failures` module.
    pub(crate) fn failures(&self) -> Vec<(String, String)> {
        self.statuses
            .iter()
            .filter_map(|(id, s)| match s {
                TunnelStatus::Failed { message, hint } => {
                    Some((id.clone(), crate::failures::failure_text(message, hint.as_ref())))
                }
                _ => None,
            })
            .collect()
    }

    /// The grey note of a faded failure: of the tunnel, or of a server's first module tunnel with one.
    pub fn note(&self, id: &str) -> Option<String> {
        if models::split_tunnel_key(id).is_some() {
            return self.marks.note(id);
        }
        let mut keys: Vec<&String> = self.statuses.keys().filter(|k| belongs(k, id)).collect();
        keys.sort();
        keys.into_iter().find_map(|k| self.marks.note(k))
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

    /// The dropped tunnel only waits for the saved values to be unlocked.
    pub(crate) fn wait_for_unlock(&mut self, id: &str) {
        self.waiting_unlock.insert(id.to_owned());
    }

    pub(crate) fn forget_waiting_for_unlock(&mut self) {
        self.waiting_unlock.clear();
    }

    pub(crate) fn waiting_for_unlock(&self) -> Vec<String> {
        self.waiting_unlock.iter().cloned().collect()
    }

    /// Adds what dropped tunnels share to a failure without a hint. Not over [`Self::set`]: it is still the same
    /// failure (its time, "seen" mark and wait for the unlock stay).
    pub(crate) fn explain_drop(&mut self, fx: &mut Fx, id: &str, text: &str) {
        if let Some(TunnelStatus::Failed { hint: hint @ None, .. }) = self.statuses.get_mut(id) {
            *hint = Some(text.to_owned());
            fx.status(id);
        }
    }

    pub(crate) fn set(&mut self, fx: &mut Fx, id: &str, status: TunnelStatus) {
        if self.statuses.get(id) != Some(&status) {
            if status == TunnelStatus::Connected && models::split_tunnel_key(id).is_some() {
                fx.used.push(id.to_owned());
            }
            self.marks.changed(id, matches!(status, TunnelStatus::Failed { .. }));
            self.waiting_unlock.remove(id);
            self.statuses.insert(id.to_owned(), status);
            fx.status(id);
        }
    }
}

impl Engine {
    /// Starts a module tunnel `<server>+<module>` (ADR 0033: each module connects on its own) – or, for a server id,
    /// every module tunnel of it. Queued while another login runs or the security key is missing. Ignored when
    /// blocked, unknown, the forward is turned off or already active.
    pub fn connect(&self, id: &str) {
        if models::split_tunnel_key(id).is_none() {
            let keys = self
                .lock()
                .catalog
                .server(id)
                .map(ServerEntry::tunnel_keys)
                .unwrap_or_default();
            for key in keys {
                self.connect(&key);
            }
            return;
        }
        self.update(|st, fx| {
            if self.blocker(st).is_some() || st.tunnels.is_active(id) {
                return;
            }
            let Some(server) = st.server(models::server_of(id)) else {
                return;
            };
            let Some(index) = server.forward_of_key(id) else { return };
            let ports: Vec<u16> = st
                .view()
                .forward_port(&server, index)
                .and_then(|p| u16::try_from(p).ok())
                .into_iter()
                .collect();
            if ports.is_empty() {
                return;
            }
            let key_missing = self.key_missing(st, id);
            if st.tunnels.is_connecting() || key_missing {
                st.tunnels.queue.push(Queued {
                    id: id.to_owned(),
                    ports,
                });
                let status = if key_missing {
                    TunnelStatus::WaitingForKey
                } else {
                    TunnelStatus::Queued
                };
                st.tunnels.set(fx, id, status);
                return;
            }
            self.tunnel_start(st, fx, id, &ports);
        });
    }

    /// Connects every server of the list that has a tunnel (favorites).
    pub fn connect_all(&self, ids: &[String]) {
        for id in ids {
            self.connect(id);
        }
    }

    /// Starts the next queued tunnel – also when the security key is plugged in. Logins without the key don't
    /// wait for it.
    pub(crate) fn tunnels_start_next(&self, st: &mut State, fx: &mut Fx) {
        if st.tunnels.is_connecting() || st.tunnels.queue.is_empty() {
            return;
        }
        let waiting: Vec<String> = st
            .tunnels
            .queue
            .iter()
            .filter(|q| self.key_missing(st, &q.id))
            .map(|q| q.id.clone())
            .collect();
        for id in &waiting {
            st.tunnels.set(fx, id, TunnelStatus::WaitingForKey);
        }
        let Some(index) = st.tunnels.queue.iter().position(|q| !waiting.contains(&q.id)) else {
            return;
        };
        let next = st.tunnels.queue.remove(index);
        self.tunnel_start(st, fx, &next.id, &next.ports);
    }

    fn tunnel_start(&self, st: &mut State, fx: &mut Fx, id: &str, ports: &[u16]) {
        let proxy = st.server(models::server_of(id)).and_then(|s| s.proxy);
        if let Some(busy) = ports.iter().find(|p| !is_port_free(**p)) {
            let message = format!("Local port {busy} is already in use");
            st.tunnels.set(
                fx,
                id,
                TunnelStatus::Failed {
                    message,
                    hint: Some(port_hint(*busy)),
                },
            );
            self.tunnels_start_next(st, fx);
            return;
        }
        if let Err(message) = self.write_config(st) {
            st.tunnels.set(fx, id, TunnelStatus::Failed { message, hint: None });
            self.tunnels_start_next(st, fx);
            return;
        }
        let args = tunnel_args(&self.cfg.paths.config_file(), id);
        let log = Arc::new(LogBuffer::appending_to(&self.cfg.paths.tunnel_log(id)));
        let now = molecp_platform::time::local_timestamp(molecp_platform::time::unix_now());
        log.append(&format!(
            "{RUN_MARKER}{now} ===\n{}\n",
            process::command_line(&self.tools().ssh, &args)
        ));
        st.tunnels.logs.insert(id.to_owned(), Arc::clone(&log));
        fx.log(id, "tunnel");
        let mut cmd = process::command(&self.tools().ssh, &args, &self.hooks.child_env());
        cmd.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        let proc = match Proc::spawn(&mut cmd) {
            Ok(p) => p,
            Err(e) => {
                let message = format!("Could not start ssh: {e}");
                st.tunnels.set(fx, id, TunnelStatus::Failed { message, hint: None });
                self.tunnels_start_next(st, fx);
                return;
            }
        };
        let pid = proc.pid();
        let drained = proc.take_stderr().map(|stderr| {
            let weak = self.weak();
            let (id, log) = (id.to_owned(), Arc::clone(&log));
            process::read_text_chunks(stderr, move |text| {
                log.append(text);
                if let Some(engine) = weak.upgrade() {
                    engine.tunnel_output(&id, pid, text);
                }
            })
        });
        let weak = self.weak();
        let ended = id.to_owned();
        proc.watch(move |code| {
            // the message comes from ssh's output: let the reader finish first (a stopped tunnel needs none)
            if let Some(drained) = drained
                && !weak.upgrade().is_some_and(|e| e.tunnel_is_stopping(&ended, pid))
            {
                drained.wait(OUTPUT_GRACE);
            }
            if let Some(engine) = weak.upgrade() {
                engine.tunnel_ended(&ended, pid, code);
            }
        });
        st.tunnels.running.insert(
            id.to_owned(),
            Running {
                proc: Arc::clone(&proc),
                stopping: false,
                last_error: None,
                last_activity: Instant::now(),
                phase: LoginPhase::default(),
                proxy,
                forward_refused: false,
            },
        );
        st.tunnels.set(
            fx,
            id,
            TunnelStatus::Connecting {
                phase: "Connecting…".into(),
            },
        );
        self.watch_ports(id, proc, ports.to_vec());
    }

    /// Connected once ssh holds all local ports (`ExitOnForwardFailure` ends it if one cannot be bound). No output
    /// for 30 s while connecting: ssh most likely waits for a dialog or the security key – say so.
    fn watch_ports(&self, id: &str, proc: Arc<Proc>, ports: Vec<u16>) {
        let weak = self.weak();
        let id = id.to_owned();
        spawn_thread("molecp-tunnel-ports", move || {
            loop {
                std::thread::sleep(Duration::from_millis(300));
                let Some(engine) = weak.upgrade() else { return };
                if !proc.is_running() {
                    return;
                }
                let state = {
                    let st = engine.lock();
                    match st.tunnels.running.get(&id) {
                        Some(r) if r.proc.pid() == proc.pid() => (st.tunnels.status(&id), r.last_activity),
                        _ => return,
                    }
                };
                let TunnelStatus::Connecting { phase } = state.0 else {
                    continue;
                };
                if ports.iter().all(|p| !is_port_free(*p)) {
                    let connected = engine.update(|st, fx| {
                        let current = st.tunnels.running.get(&id).is_some_and(|r| r.proc.pid() == proc.pid());
                        if !current || !matches!(st.tunnels.status(&id), TunnelStatus::Connecting { .. }) {
                            return false;
                        }
                        st.tunnels.set(fx, &id, TunnelStatus::Connected);
                        engine.tunnels_start_next(st, fx);
                        true
                    });
                    if connected {
                        engine.hooks.mark_pins_verified();
                        engine.tunnel_connected(&id);
                    }
                    return;
                }
                let idle = state.1.elapsed().as_secs();
                if idle > 30 {
                    let base = phase.split(" – no response").next().unwrap_or(&phase).to_owned();
                    let text = format!("{base} – no response for {idle} s; check for an open dialog or see the log");
                    engine.update(|st, fx| {
                        if matches!(st.tunnels.status(&id), TunnelStatus::Connecting { .. }) {
                            st.tunnels.set(fx, &id, TunnelStatus::Connecting { phase: text });
                        }
                    });
                }
            }
        });
    }

    fn tunnel_output(&self, id: &str, pid: u32, text: &str) {
        self.hooks.note_output(text, pid);
        self.update(|st, fx| {
            let connecting = matches!(st.tunnels.status(id), TunnelStatus::Connecting { .. });
            let Some(running) = st.tunnels.running.get_mut(id).filter(|r| r.proc.pid() == pid) else {
                return;
            };
            running.last_activity = Instant::now();
            let mut progress = None;
            for line in ssh_output::lines(text) {
                if let Some(p) = running.phase.progress(line) {
                    progress = Some(p);
                }
                // the first message is the root cause; later ones are follow-up noise
                if running.last_error.is_none() && !ssh_output::is_noise(line) {
                    running.last_error = Some(line.to_owned());
                }
                // a login without port forwarding: ssh stays up and the port listens, but every connection is
                // refused – end the tunnel and say why instead of showing it connected
                if ssh_output::is_forward_refused(line) && !running.forward_refused && !running.stopping {
                    running.forward_refused = true;
                    running.proc.terminate();
                }
            }
            if let (Some(phase), true) = (progress, connecting) {
                st.tunnels.set(fx, id, TunnelStatus::Connecting { phase });
            }
            fx.log(id, "tunnel");
        });
    }

    /// The user disconnected this tunnel (its end becomes `Idle`, whatever ssh printed).
    fn tunnel_is_stopping(&self, id: &str, pid: u32) -> bool {
        let st = self.lock();
        st.tunnels
            .running
            .get(id)
            .is_some_and(|r| r.proc.pid() == pid && r.stopping)
    }

    fn tunnel_ended(&self, id: &str, pid: u32, code: i32) {
        let cancelled = self.hooks.login_was_cancelled(pid);
        let output = self.lock().tunnels.logs.get(id).map(|l| l.text()).unwrap_or_default();
        self.hooks.note_output(&output, pid);
        let terminating = self.terminating.load(std::sync::atomic::Ordering::SeqCst);
        self.update(|st, fx| {
            let Some(running) = st.tunnels.running.remove(id) else {
                return;
            };
            if running.proc.pid() != pid {
                st.tunnels.running.insert(id.to_owned(), running);
                return;
            }
            let was_connected = st.tunnels.status(id) == TunnelStatus::Connected;
            let note = if running.stopping {
                ", disconnected in the app"
            } else if running.forward_refused {
                ", ended by the app: the server refused port forwarding"
            } else if was_connected {
                ", connection dropped"
            } else {
                ""
            };
            if let Some(log) = st.tunnels.logs.get(id) {
                log.append(&format!("--- ssh ended (exit code {code}{note})\n"));
            }
            fx.log(id, "tunnel");
            if running.stopping {
                st.tunnels.set(fx, id, TunnelStatus::Idle);
            } else if running.forward_refused {
                let status = TunnelStatus::Failed {
                    message: ssh_output::FORWARD_REFUSED.to_owned(),
                    hint: Some(ssh_output::FORWARD_REFUSED_HINT.to_owned()),
                };
                st.tunnels.set(fx, id, status);
            } else {
                let raw = running
                    .last_error
                    .unwrap_or_else(|| format!("ssh exited with code {code}"));
                let explained = ssh_output::failure(&raw, &output, cancelled);
                let (message, hint) = split_hint(&raw, &explained.message);
                st.tunnels.set(fx, id, TunnelStatus::Failed { message, hint });
                // the shared jump-host connection is broken (jump host restarted): end it, next attempt starts fresh
                if let Some(proxy) = running.proxy.clone()
                    && ssh_output::lines(&output)
                        .iter()
                        .any(|l| ssh_output::is_jump_master_error(l))
                {
                    fx.later(move |e| e.sessions_exit_master(&proxy));
                }
                if was_connected && !terminating {
                    let output = ssh_output::lines(&output);
                    let drop = crate::drops::Drop {
                        key: id.to_owned(),
                        jump_connection_broke: running.proxy.is_some()
                            // only ssh's last words – a line from the login says nothing about the end
                            && output.iter().rev().take(6).any(|l| ssh_output::is_jump_master_error(l)),
                        via: running.proxy,
                    };
                    // the generation of the moment the drop shows (same lock as the status): the drop is handled
                    // after the lock is released, and a network change in between must still win
                    let generation = self.generation.load(std::sync::atomic::Ordering::SeqCst);
                    fx.later(move |e| e.tunnel_dropped(drop, generation));
                }
            }
            self.tunnels_start_next(st, fx);
        });
    }

    /// Stops a module tunnel – or every module tunnel of a server – (or removes it from the queue).
    pub fn disconnect(&self, id: &str) {
        if models::split_tunnel_key(id).is_none() {
            self.tunnels_disconnect_all(&|key| belongs(key, id));
            return;
        }
        self.update(|st, fx| Self::tunnel_disconnect(st, fx, id));
    }

    fn tunnel_disconnect(st: &mut State, fx: &mut Fx, id: &str) {
        if let Some(index) = st.tunnels.queue.iter().position(|q| q.id == id) {
            st.tunnels.queue.remove(index);
            st.tunnels.set(fx, id, TunnelStatus::Idle);
            return;
        }
        match st.tunnels.running.get_mut(id) {
            Some(running) => {
                running.stopping = true;
                running.proc.terminate();
            }
            None => st.tunnels.set(fx, id, TunnelStatus::Idle),
        }
    }

    /// Stops all tunnels (incl. queue) whose key (`<server>+<module>`, also an ssh alias) `matching` accepts.
    pub(crate) fn tunnels_disconnect_all(&self, matching: &dyn Fn(&str) -> bool) {
        self.update(|st, fx| {
            let queued: Vec<String> = st
                .tunnels
                .queue
                .iter()
                .filter(|q| matching(&q.id))
                .map(|q| q.id.clone())
                .collect();
            st.tunnels.queue.retain(|q| !matching(&q.id));
            for id in queued {
                st.tunnels.set(fx, &id, TunnelStatus::Idle);
            }
            let running: Vec<String> = st.tunnels.running.keys().filter(|id| matching(id)).cloned().collect();
            for id in running {
                Self::tunnel_disconnect(st, fx, &id);
            }
        });
    }

    pub fn disconnect_all(&self) {
        self.tunnels_disconnect_all(&|_| true);
    }

    /// App quits: end every tunnel (ending tunnels are no drops then).
    pub(crate) fn tunnels_terminate_all(&self) {
        let procs: Vec<Arc<Proc>> = {
            let mut st = self.lock();
            st.tunnels.queue.clear();
            st.tunnels
                .running
                .values_mut()
                .map(|r| {
                    r.stopping = true;
                    Arc::clone(&r.proc)
                })
                .collect()
        };
        for proc in &procs {
            proc.terminate();
        }
        for proc in &procs {
            let _ = proc.wait_timeout(Duration::from_secs(2));
        }
    }

    /// Ends tunnels orphaned by an earlier app run that did not quit normally (they still hold the local ports →
    /// "Local port … is already in use"). Call once at launch, before any tunnel starts. Returns the server ids.
    pub fn end_orphaned_tunnels(&self) -> Vec<String> {
        let Ok(table) = molecp_platform::procs::list_processes() else {
            return Vec::new();
        };
        let orphans = find_orphans(&table, &self.cfg.paths.config_file());
        if orphans.is_empty() {
            return Vec::new();
        }
        // with their ProxyJump children (ssh ends them itself on SIGTERM, this is only a fallback)
        let mut targets: std::collections::BTreeSet<Pid> = orphans.keys().copied().collect();
        targets.extend(table.iter().filter(|e| orphans.contains_key(&e.ppid)).map(|e| e.pid));
        molecp_platform::procs::terminate(&targets, Duration::from_secs(2));
        for (pid, id) in &orphans {
            LogBuffer::appending_to(&self.cfg.paths.tunnel_log(id)).append(&format!(
                "--- ended ssh {pid}: tunnel left over from an app run that did not quit normally\n"
            ));
        }
        orphans.into_values().collect()
    }

    /// Verbose ssh output of the current/last attempt – after a restart the last attempt from the log file. For a
    /// server id: the logs of all its module tunnels.
    pub(crate) fn tunnel_log(&self, id: &str) -> Option<String> {
        if models::split_tunnel_key(id).is_none() {
            let keys = self
                .lock()
                .catalog
                .server(id)
                .map(ServerEntry::tunnel_keys)
                .unwrap_or_default();
            let parts: Vec<String> = keys
                .iter()
                .filter_map(|k| self.tunnel_log(k).map(|text| format!("### {k}\n{text}")))
                .collect();
            return (!parts.is_empty()).then(|| parts.join("\n\n"));
        }
        if let Some(text) = self.lock().tunnels.logs.get(id).map(|l| l.text()) {
            return Some(text);
        }
        let saved = process::read_text(&self.cfg.paths.tunnel_log(id));
        if saved.is_empty() {
            return None;
        }
        let last = saved.rfind(RUN_MARKER).map_or(saved.as_str(), |i| &saved[i..]);
        Some(format!("(saved before the app was restarted)\n{last}"))
    }
}

/// "Port in use": point to the blocking process, not to changing the port (rules 40-servers-yaml).
fn port_hint(port: u16) -> String {
    format!("find the process holding it: lsof -nP -iTCP:{port} -sTCP:LISTEN")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn entry(pid: Pid, ppid: Pid, argv: &[&str]) -> ProcessEntry {
        ProcessEntry {
            pid,
            ppid,
            argv: argv.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn tunnel_argv() {
        let args = tunnel_args(Path::new("/h/.ssh/molecp/connections.conf"), "srv-x1");
        assert_eq!(
            args,
            [
                "-v",
                "-F",
                "/h/.ssh/molecp/connections.conf",
                "-N",
                "-o",
                "ExitOnForwardFailure=yes",
                "-o",
                "ControlMaster=no",
                "-o",
                "ControlPath=none",
                "srv-x1"
            ]
        );
    }

    #[test]
    fn orphans_adopted_by_a_subreaper() {
        let conf = Path::new("/h/c.conf");
        let tunnel = |pid, ppid, id: &str| {
            let mut argv = vec!["/usr/bin/ssh".to_owned()];
            argv.extend(tunnel_args(conf, id));
            ProcessEntry { pid, ppid, argv }
        };
        let table = vec![
            entry(1750, 1, &["/usr/lib/systemd/systemd", "--user"]),
            entry(2000, 1, &["molecp"]),
            entry(2100, 1, &["/Applications/MoleCP.app/Contents/MacOS/MoleCP"]),
            entry(2200, 1, &[]),   // argv not readable
            tunnel(30, 1750, "a"), // adopted by systemd --user → orphan
            tunnel(31, 2000, "b"), // tunnel of a running Linux instance
            tunnel(32, 2100, "c"), // tunnel of a running macOS instance
            tunnel(33, 2200, "d"), // parent unknown → kept
            tunnel(34, 4242, "e"), // parent not in the table → kept
            tunnel(35, 1, "f"),    // parent 1 → orphan
        ];
        assert_eq!(
            find_orphans(&table, conf).into_iter().collect::<Vec<_>>(),
            vec![(30, "a".to_owned()), (35, "f".to_owned())]
        );
    }

    #[test]
    fn orphans_need_parent_one_and_exact_argv() {
        let conf = Path::new("/h/c.conf");
        let table = vec![
            entry(
                10,
                1,
                &[
                    "/opt/homebrew/bin/ssh",
                    "-v",
                    "-F",
                    "/h/c.conf",
                    "-N",
                    "-o",
                    "ExitOnForwardFailure=yes",
                    "-o",
                    "ControlMaster=no",
                    "-o",
                    "ControlPath=none",
                    "a",
                ],
            ),
            entry(
                11,
                500,
                &[
                    "/opt/homebrew/bin/ssh",
                    "-v",
                    "-F",
                    "/h/c.conf",
                    "-N",
                    "-o",
                    "ExitOnForwardFailure=yes",
                    "-o",
                    "ControlMaster=no",
                    "-o",
                    "ControlPath=none",
                    "b",
                ],
            ),
            entry(
                12,
                1,
                &[
                    "/usr/bin/ssh",
                    "-v",
                    "-F",
                    "/other.conf",
                    "-N",
                    "-o",
                    "ExitOnForwardFailure=yes",
                    "-o",
                    "ControlMaster=no",
                    "-o",
                    "ControlPath=none",
                    "c",
                ],
            ),
            entry(
                13,
                1,
                &[
                    "/usr/bin/ssh",
                    "-v",
                    "-F",
                    "/h/c.conf",
                    "-f",
                    "-N",
                    "-o",
                    "ControlMaster=yes",
                    "d",
                ],
            ),
            entry(
                14,
                1,
                &[
                    "/usr/bin/sshfs",
                    "-v",
                    "-F",
                    "/h/c.conf",
                    "-N",
                    "-o",
                    "ExitOnForwardFailure=yes",
                    "-o",
                    "ControlMaster=no",
                    "-o",
                    "ControlPath=none",
                    "e",
                ],
            ),
            entry(
                15,
                1,
                &[
                    "/usr/bin/ssh",
                    "-v",
                    "-F",
                    "/h/c.conf",
                    "-N",
                    "-o",
                    "ExitOnForwardFailure=yes",
                    "-o",
                    "ControlMaster=no",
                    "-o",
                    "ControlPath=none",
                    "f",
                    "x",
                ],
            ),
            entry(
                16,
                1,
                &[
                    "ssh",
                    "-v",
                    "-F",
                    "/h/c.conf",
                    "-N",
                    "-o",
                    "ExitOnForwardFailure=yes",
                    "g",
                ],
            ),
            entry(
                17,
                1,
                &[
                    "ssh",
                    "-v",
                    "-F",
                    "/h/c.conf",
                    "-N",
                    "-o",
                    "ExitOnForwardFailure=yes",
                    "-o",
                    "ControlMaster=no",
                    "-o",
                    "ControlPath=none",
                    "h",
                ],
            ),
        ];
        let found = find_orphans(&table, conf);
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            vec![(10, "a".to_owned()), (17, "h".to_owned())],
            "exact current tunnel arguments only – `g` lacks the ControlMaster options"
        );
    }

    #[test]
    fn hint_split() {
        let raw = "ssh: connect to host x port 22: Operation timed out";
        let e = ssh_output::failure(raw, raw, false);
        let (message, hint) = split_hint(raw, &e.message);
        assert_eq!(message, raw);
        assert_eq!(
            hint.as_deref(),
            Some("the server is not reachable. Check your network connection (VPN?).")
        );
        assert_eq!(split_hint("x", "x"), ("x".to_owned(), None));
        let c = ssh_output::failure("x", "", true);
        assert_eq!(
            split_hint("x", &c.message),
            (ssh_output::LOGIN_CANCELLED.to_owned(), None)
        );
    }
}
