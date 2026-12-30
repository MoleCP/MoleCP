//! sshfs mounts over the session master (ADR 0008/0020). Windows (`SessionStrategy::Direct`, ADR 0064 addendum
//! 2026-12-14): SSHFS-Win's sshfs runs the app's Win32-OpenSSH as `ssh_command`, which logs in itself (askpass like
//! every other login there); the mount state comes from the mount folder's reparse point (`molecp_platform::mounts`).
//!
//! sshfs always runs in the foreground (`-f`, FUSE-T / newer macFUSE never daemonize) and writes to a log file
//! (it outlives the app); "mounted" = the path appears in the mount table. **The mount point is never touched**
//! (no stat/exists/canonicalize on it): on a dead connection every file system call blocks – that froze the app
//! after LAN ↔ WLAN (3.2) and deadlocked sshfs' reconnect. Unmounting runs on worker threads with timeouts.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use molecp_platform::mounts::{self as mount_table, UnmountMode};
use molecp_ssh::ssh_output::{self, LoginPhase};
use serde::Serialize;

use crate::config::{SessionStrategy, Tools};
use crate::drops::ReconnectLimiter;
use crate::engine::{Engine, Fx, State};
use crate::process::{self, LogBuffer, Proc, spawn_thread};
use crate::tunnels::split_hint;

const UNMOUNT_TIMEOUT: Duration = Duration::from_secs(10);
/// Reason in the mount log and status when the session master of a mount ended on its own.
const MASTER_LOST: &str = "Connection to the server lost";
/// Automatic remount after a lost connection (ADR 0020 addendum 2026-12-07; Settings → Network & Mounts, `autoRemount`,
/// `remountAttempts`, `remountPauseSeconds`): defaults and the accepted range. Few, slow attempts by default – a
/// firewall that limits new ssh connections per minute (iptables `recent`, fail2ban-like rules) must not lock the user
/// out while the server restarts.
pub const DEFAULT_REMOUNT_ATTEMPTS: u32 = 10;
pub const MAX_REMOUNT_ATTEMPTS: u32 = 1000;
pub const DEFAULT_REMOUNT_PAUSE_SECONDS: u32 = 10;
pub const MAX_REMOUNT_PAUSE_SECONDS: u32 = 3600;

/// What the automatic remount does after an attempt settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemountStep {
    /// Mounted again.
    Done,
    /// The server is still down – try again after the pause.
    Retry,
    /// Still down after the last allowed attempt.
    GiveUp,
    /// Anything else – a rejected or cancelled login, sshfs failed, waiting for the security key, a blocker: never
    /// retried automatically (dialogs, touches, server penalties); the attempt's own status stays.
    Stop,
}

/// `server_down`: the attempt's login output says the server did not answer (`ssh_output::login_failed_server_down`);
/// `attempt` of `max` attempts are done.
pub(crate) fn remount_step(status: &MountStatus, server_down: bool, attempt: u32, max: u32) -> RemountStep {
    match status {
        MountStatus::Mounted => RemountStep::Done,
        _ if server_down && attempt < max => RemountStep::Retry,
        _ if server_down => RemountStep::GiveUp,
        _ => RemountStep::Stop,
    }
}

/// Status of a server's SFTP mount.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum MountStatus {
    Unmounted,
    WaitingForKey,
    Mounting { phase: String },
    Unmounting { phase: String },
    Mounted,
    Failed { message: String, hint: Option<String> },
}

impl MountStatus {
    fn is_mounting(&self) -> bool {
        matches!(self, Self::Mounting { .. })
    }
}

/// Appended to sshfs' ssh when it runs over a master: **only** the master's socket, never an own login. When the
/// master is gone (server restarted, connection lost), ssh would fall back to a direct connection and sshfs'
/// `reconnect` would start one login after another – each with passphrase/PIN dialog and touch, hundreds of attempts
/// that end in the server's `PerSourcePenalties` ("Not allowed at this time") and a security key stuck with an aborted
/// request. `ProxyCommand=false` makes that fallback fail at once and locally (the mux client is tried before any
/// proxy, and a command-line `ProxyCommand` beats `ProxyJump` / a configured `ProxyCommand`); `BatchMode=yes` keeps
/// askpass out in any case. The app notices the lost master and ends the mount (`mounts_master_lost`).
pub const MUX_ONLY: [&str; 4] = ["-o", "ProxyCommand=false", "-o", "BatchMode=yes"];

/// The user's sshfs options without `reconnect`, for a mount whose ssh logs in itself (`SessionStrategy::Direct`,
/// Windows – ADR 0064 addendum 2026-12-14). There `reconnect` is the loop [`MUX_ONLY`] prevents over a master: every
/// lost connection starts an own login of sshfs' ssh, again and again – touches, one-time code dialogs, server
/// penalties – while the app's "Lost mount" rules (attempts, pause, stop on a rejected login) never see it. Without
/// it sshfs ends when the connection is lost, and the app mounts again under those rules
/// ([`Engine::mounts_lost`]). Left out instead of refused: the macOS / Linux default and a synced settings file
/// carry it.
pub fn without_reconnect(extra: &str) -> String {
    extra
        .split(',')
        .map(str::trim)
        .filter(|o| !o.is_empty() && *o != "reconnect")
        .collect::<Vec<_>>()
        .join(",")
}

/// sshfs arguments. sshfs splits `ssh_command` at spaces (quotes allowed) and the `-o` list at commas.
/// `os_options`: `mount_table::sshfs_options` (macOS `volname` – Linux FUSE rejects it). With
/// `mux` (over a master) sshfs' ssh gets [`MUX_ONLY`]. Without a master: [`slave_args`].
pub fn sshfs_args(
    config: &Path,
    remote: &str,
    mount_path: &Path,
    ssh: &Path,
    mux: &[String],
    extra: &str,
    os_options: &[String],
) -> Vec<String> {
    let quoted: Vec<String> = mux
        .iter()
        .map(String::as_str)
        .chain(MUX_ONLY)
        .map(|o| {
            if o.contains(' ') {
                format!("\"{o}\"")
            } else {
                o.to_owned()
            }
        })
        .collect();
    let ssh = mount_table::mount_point_arg(ssh);
    let mut options = vec![format!("ssh_command={ssh} -v {}", quoted.join(" "))];
    options.extend(os_options.iter().cloned());
    options.push("ServerAliveInterval=15".into());
    options.push("ServerAliveCountMax=3".into());
    let extra = extra.trim();
    if !extra.is_empty() {
        options.push(extra.to_owned());
    }
    vec![
        "-f".into(),
        "-F".into(),
        molecp_platform::paths::ssh_config_arg(config),
        remote.to_owned(),
        mount_table::mount_point_arg(mount_path),
        "-o".into(),
        options.join(","),
    ]
}

/// The ssh of a mount without a master (`SessionStrategy::Direct`, Windows – ADR 0064 addendum 2026-12-23): it logs in
/// and carries the SFTP connection, `sshfs` ([`slave_args`]) talks to it over two pipes. sshfs cannot start it itself
/// there: SSHFS-Win hands `ssh_command` a socket as stdin that Win32 programs cannot read ("read: Connection reset by
/// peer"). Keepalives come from the app's config.
pub fn sftp_ssh_args(config: &Path, alias: &str) -> Vec<String> {
    let mut args = vec![
        "-v".to_owned(),
        "-F".to_owned(),
        molecp_platform::paths::ssh_config_arg(config),
    ];
    args.extend(["-o", "ClearAllForwardings=yes", "-s", alias, "sftp"].map(str::to_owned));
    args
}

/// sshfs arguments next to [`sftp_ssh_args`]: SFTP over stdin/stdout (`slave`; SSHFS-Win's 3.5.2 does not know the
/// newer name `passive`). ssh options among the user's options have no effect there, `reconnect` is left out
/// ([`without_reconnect`]).
pub fn slave_args(remote: &str, mount_path: &Path, extra: &str, os_options: &[String]) -> Vec<String> {
    let mut options = vec!["slave".to_owned()];
    options.extend(os_options.iter().cloned());
    let extra = without_reconnect(extra);
    if !extra.is_empty() {
        options.push(extra);
    }
    vec![
        "-f".into(),
        remote.to_owned(),
        mount_table::mount_point_arg(mount_path),
        "-o".into(),
        options.join(","),
    ]
}

/// Waits until one of the two connected processes ended and ends the other one: an sshfs without its ssh is a dead
/// mount, an ssh without its sshfs a login nobody uses. The other one gets a moment to end by itself (its pipe is
/// closed) and to write its last lines. Returns sshfs' exit code, or ssh's when ssh ended first (the cause).
fn wait_for_pair(ssh: &Proc, sshfs: &Proc) -> i32 {
    loop {
        let (code, other) = match (ssh.exit_code(), sshfs.exit_code()) {
            (Some(code), _) => (code, sshfs),
            (None, Some(code)) => (code, ssh),
            (None, None) => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        if other.wait_timeout(Duration::from_secs(2)).is_none() {
            other.kill();
            let _ = other.wait_timeout(Duration::from_secs(5));
        }
        return code;
    }
}

#[derive(Debug, Default)]
pub(crate) struct Mounts {
    statuses: HashMap<String, MountStatus>,
    /// Mount point per server id, for the mount-table poll.
    tracked: HashMap<String, PathBuf>,
    /// The poll must not reset these (mount/unmount in progress, waiting for the key).
    busy: HashSet<String>,
    /// Torn down after a network change – their sshfs ending is expected.
    restarting: HashSet<String>,
    /// Unmount attempts (the sshfs output is in the mount log file).
    logs: HashMap<String, Arc<LogBuffer>>,
    /// Session master per mount.
    masters: HashMap<String, String>,
    /// Mounts whose master still logs in (sshfs not started yet) – value: attempt id.
    logging_in: HashMap<String, u64>,
    attempts: u64,
    /// Waiting for the security key, in request order: (server id, sftp alias).
    waiting_for_key: Vec<(String, String)>,
    starting_waiting: bool,
    /// The process that logs in: sshfs, or its ssh without a master ([`sftp_ssh_args`]).
    procs: HashMap<String, Arc<Proc>>,
    /// Mounts being mounted again after a lost connection – value: the run's id. Unmount/Cancel removes the entry,
    /// which stops the run.
    remounting: HashMap<String, u64>,
    /// The current remount attempt failed because the server is down: its error is not shown (the row would flip
    /// between the waiting text and "Connection refused" every attempt) – the run decides what comes next.
    remount_down: HashSet<String>,
    /// When the next remount attempt starts (unix seconds) while a run waits – the UI counts down to it locally, so
    /// the wait sends no event per second.
    remount_next: HashMap<String, i64>,
    remount_runs: u64,
    /// At most 3 automatic remounts per mount in 10 minutes (a connection that keeps dropping is reported instead).
    remount_limiter: ReconnectLimiter,
    /// When failures happened / were seen, faded notes (`failures`).
    pub(crate) marks: crate::failures::Marks,
}

impl Mounts {
    pub fn status(&self, id: &str) -> MountStatus {
        self.statuses.get(id).cloned().unwrap_or(MountStatus::Unmounted)
    }

    pub fn mounted_count(&self) -> usize {
        self.statuses.values().filter(|s| **s == MountStatus::Mounted).count()
    }

    pub fn has_log(&self, id: &str) -> bool {
        self.logs.contains_key(id)
    }

    /// The mount point of a connection with a mount module.
    pub fn tracked_path(&self, id: &str) -> Option<PathBuf> {
        self.tracked.get(id).cloned()
    }

    /// A mount runs over the master of this alias ("Close terminal" must not end it).
    pub fn uses_master(&self, alias: &str) -> bool {
        self.masters
            .iter()
            .any(|(id, m)| m == alias && (self.status(id) == MountStatus::Mounted || self.procs.contains_key(id)))
    }

    pub fn masters_in_use(&self) -> BTreeSet<String> {
        self.masters.values().filter(|m| self.uses_master(m)).cloned().collect()
    }

    pub fn master_of(&self, id: &str) -> Option<String> {
        self.masters.get(id).cloned()
    }

    /// The mount is being mounted again after a lost connection (the UI offers Cancel).
    pub fn is_remounting(&self, id: &str) -> bool {
        self.remounting.contains_key(id)
    }

    /// Unix seconds of the next remount attempt while a run waits for it.
    pub fn remount_next_at(&self, id: &str) -> Option<i64> {
        self.remount_next.get(id).copied()
    }

    fn is_waiting_for_key(&self, id: &str) -> bool {
        self.waiting_for_key.iter().any(|(i, _)| i == id)
    }

    /// Failed entries with their text ("message – hint") – `failures` module.
    pub(crate) fn failures(&self) -> Vec<(String, String)> {
        self.statuses
            .iter()
            .filter_map(|(id, s)| match s {
                MountStatus::Failed { message, hint } => {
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

    pub(crate) fn set(&mut self, fx: &mut Fx, id: &str, status: MountStatus) {
        if self.statuses.get(id) != Some(&status) {
            if status == MountStatus::Mounted {
                fx.used.push(format!("{id}:mount"));
            }
            self.marks.changed(id, matches!(status, MountStatus::Failed { .. }));
            self.statuses.insert(id.to_owned(), status);
            fx.status(id);
        }
    }

    fn log(&mut self, id: &str) -> Arc<LogBuffer> {
        Arc::clone(self.logs.entry(id.to_owned()).or_default())
    }
}

fn first_message(output: &str) -> Option<String> {
    ssh_output::lines(output)
        .into_iter()
        .find(|l| !ssh_output::is_noise(l))
        .map(str::to_owned)
}

fn failed(raw: &str, output: &str, cancelled: bool) -> MountStatus {
    let explained = ssh_output::failure(raw, output, cancelled);
    let (message, hint) = split_hint(raw, &explained.message);
    MountStatus::Failed { message, hint }
}

impl Engine {
    /// Registers the mount points so external mounts/unmounts (Finder eject) are noticed.
    pub(crate) fn track_mounts(st: &mut State) {
        let tracked: Vec<(String, PathBuf)> = st
            .catalog
            .selectable()
            .filter(|s| s.sftp.is_some())
            .filter_map(|s| st.view().mount_path(s).map(|p| (s.id.clone(), p)))
            .collect();
        for (id, path) in tracked {
            st.mounts.tracked.insert(id, path);
        }
    }

    pub(crate) fn mount_blocker(&self, st: &State) -> Option<String> {
        if let Some(blocker) = self.blocker(st) {
            return Some(blocker);
        }
        Tools::sshfs(&st.settings.sshfs_path).is_none().then(|| {
            if cfg!(windows) {
                "SSHFS-Win not found – install WinFsp + SSHFS-Win (MoleCP → Requirements) or set the path of sshfs.exe \
                 in Settings"
            } else {
                "sshfs not found – install macFUSE + sshfs (or FUSE-T; Linux: sshfs) and set the path in Settings"
            }
            .to_owned()
        })
    }

    /// Mounts the server's SFTP endpoint: logs in over the shared master (`mount_master`), then starts sshfs over
    /// its control socket – a terminal and the mount share one login, and sshfs' own `reconnect` reuses a living
    /// master instead of asking for PIN and touch again.
    pub fn mount(&self, id: &str) {
        self.update(|st, fx| {
            if self.mount_blocker(st).is_some() || st.mounts.busy.contains(id) {
                return;
            }
            // a mount switched off on this device (ADR 0053) stays down – also from a favorite
            let Some(server) = st
                .server(id)
                .filter(|s| s.sftp.is_some() && !st.view().module_off(s, molecp_core::models::MOUNT_MODULE_KEY))
            else {
                return;
            };
            let Some(path) = st.view().mount_path(&server) else {
                return;
            };
            st.mounts.tracked.insert(id.to_owned(), path.clone());
            if mount_table::is_mounted(&path) {
                st.mounts.set(fx, id, MountStatus::Mounted);
                return;
            }
            let alias = server.sftp_alias();
            if self.key_missing(st, &alias) {
                st.mounts.busy.insert(id.to_owned());
                st.mounts.set(fx, id, MountStatus::WaitingForKey);
                if !st.mounts.is_waiting_for_key(id) {
                    st.mounts.waiting_for_key.push((id.to_owned(), alias));
                }
                return;
            }
            let master = st.view().mount_master(&server);
            st.mounts.attempts += 1;
            let attempt = st.mounts.attempts;
            st.mounts.logging_in.insert(id.to_owned(), attempt);
            st.mounts.masters.insert(id.to_owned(), master.clone());
            st.mounts.busy.insert(id.to_owned());
            // an automatic remount keeps its waiting text (no flicker between the attempts)
            if !st.mounts.is_remounting(id) {
                st.mounts.set(
                    fx,
                    id,
                    MountStatus::Mounting {
                        phase: "Connecting…".into(),
                    },
                );
            }
            self.follow_master_progress(id, &master, attempt);
            let mount_id = id.to_owned();
            let login = master.clone();
            fx.later(move |e| {
                e.with_session(
                    &master,
                    Box::new(move |e, result| {
                        let remounting = e.lock().mounts.is_remounting(&mount_id);
                        let server_down = remounting
                            && matches!(result, Err(Some(_)))
                            && ssh_output::login_failed_server_down(&process::read_text(
                                &e.cfg.paths.session_log(&login),
                            ));
                        e.update(|st, fx| {
                            if st.mounts.logging_in.get(&mount_id) != Some(&attempt) {
                                return; // cancelled meanwhile (the login may go on for a terminal)
                            }
                            st.mounts.logging_in.remove(&mount_id);
                            st.mounts.busy.remove(&mount_id);
                            match result {
                                Ok(()) => e.start_sshfs(st, fx, &mount_id),
                                Err(Some(_)) if server_down && st.mounts.is_remounting(&mount_id) => {
                                    st.mounts.remount_down.insert(mount_id.clone());
                                }
                                Err(Some(message)) => {
                                    st.mounts
                                        .set(fx, &mount_id, MountStatus::Failed { message, hint: None });
                                }
                                Err(None) => st.mounts.set(fx, &mount_id, MountStatus::Unmounted),
                            }
                        });
                    }),
                );
            });
        });
    }

    /// Progress of the shared login while the mount waits for it.
    fn follow_master_progress(&self, id: &str, master: &str, attempt: u64) {
        let weak = self.weak();
        let (id, master) = (id.to_owned(), master.to_owned());
        spawn_thread("molecp-mount-login", move || {
            loop {
                std::thread::sleep(Duration::from_millis(300));
                let Some(e) = weak.upgrade() else { return };
                let keep_going = e.update(|st, fx| {
                    if st.mounts.logging_in.get(&id) != Some(&attempt) {
                        return false;
                    }
                    if let crate::sessions::SessionStatus::Connecting { phase } = st.sessions.status(&master) {
                        // a remount shows its waiting text until the server answers (login, touch, …)
                        let connecting = phase.starts_with("Connecting") || phase.starts_with("Checking connection");
                        if !(connecting && st.mounts.is_remounting(&id)) {
                            st.mounts.set(fx, &id, MountStatus::Mounting { phase });
                        }
                    }
                    true
                });
                if !keep_going {
                    return;
                }
            }
        });
    }

    fn start_sshfs(&self, st: &mut State, fx: &mut Fx, id: &str) {
        if st.mounts.busy.contains(id) {
            return;
        }
        let Some(server) = st.server(id) else { return };
        let Some(sftp) = server.sftp.clone() else { return };
        let (Some(path), Some(sshfs)) = (st.view().mount_path(&server), Tools::sshfs(&st.settings.sshfs_path)) else {
            return;
        };
        if mount_table::is_mounted(&path) {
            st.mounts.set(fx, id, MountStatus::Mounted);
            return;
        }
        if let Err(message) = self.write_config(st) {
            st.mounts.set(fx, id, MountStatus::Failed { message, hint: None });
            return;
        }
        // only reached when nothing is mounted there (mount table) – creating the folder touches no live mount
        if let Err(e) = mount_table::prepare_mount_point(&path) {
            let message = format!(
                "Cannot prepare {} ({e}) – check permissions, empty the folder or change the mount folder in Settings",
                path.display()
            );
            st.mounts.set(fx, id, MountStatus::Failed { message, hint: None });
            return;
        }
        let master = st
            .mounts
            .master_of(id)
            .unwrap_or_else(|| st.view().mount_master(&server));
        let config = self.cfg.paths.config_file();
        let alias = server.sftp_alias();
        let remote = format!(
            "{alias}:{}",
            st.view()
                .mount_remote_path(&server)
                .unwrap_or_else(|| sftp.path.clone())
        );
        let (extra, os_options) = (&st.settings.sshfs_options, mount_table::sshfs_options(&path));
        let ssh = &self.tools().ssh;
        // without a master: (ssh's arguments) – sshfs then runs over that ssh
        let own_ssh = (self.strategy() == SessionStrategy::Direct).then(|| sftp_ssh_args(&config, &alias));
        let args = if own_ssh.is_some() {
            slave_args(&remote, &path, extra, &os_options)
        } else {
            sshfs_args(
                &config,
                &remote,
                &path,
                ssh,
                &self.mux_options(&master),
                extra,
                &os_options,
            )
        };
        st.mounts.logs.remove(id);
        let log = self.cfg.paths.mount_log(id);
        let mut header = format!("{}\n", process::command_line(&sshfs, &args));
        if let Some(ssh_args) = &own_ssh {
            header.insert_str(0, &format!("{}\n", process::command_line(ssh, ssh_args)));
        }
        process::reset_log(&log, &header);
        // a file, not a pipe: sshfs keeps running (and writing) after the app quits – the mount stays
        let logged = |program: &Path, args: &[String]| {
            let mut cmd = process::command(program, args, &self.hooks.child_env());
            if process::output_to_file(&mut cmd, &log).is_err() {
                cmd.stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
            }
            cmd
        };
        st.mounts.busy.insert(id.to_owned());
        st.mounts.set(
            fx,
            id,
            MountStatus::Mounting {
                phase: "Mounting…".into(),
            },
        );
        let started = match &own_ssh {
            Some(ssh_args) => process::spawn_connected(logged(ssh, ssh_args), logged(&sshfs, &args))
                .map(|(ssh, sshfs)| (ssh, Some(sshfs))),
            None => Proc::spawn(&mut logged(&sshfs, &args)).map(|p| (p, None)),
        };
        let (proc, over_ssh) = match started {
            Ok(p) => p,
            Err(e) => {
                st.mounts.busy.remove(id);
                st.mounts.set(
                    fx,
                    id,
                    MountStatus::Failed {
                        message: format!("Could not start sshfs: {e}"),
                        hint: None,
                    },
                );
                return;
            }
        };
        let pid = proc.pid();
        st.mounts.procs.insert(id.to_owned(), Arc::clone(&proc));
        let weak = self.weak();
        let (ended, ended_path) = (id.to_owned(), path.clone());
        let login = Arc::clone(&proc);
        spawn_thread("molecp-mount-end", move || {
            let code = over_ssh.map_or_else(|| login.wait(), |sshfs| wait_for_pair(&login, &sshfs));
            if let Some(e) = weak.upgrade() {
                e.mount_process_ended(&ended, &ended_path, code, pid);
            }
        });
        self.watch_mount(id, path, proc);
    }

    /// Mounted as soon as the path shows up in the mount table; progress from the log meanwhile.
    fn watch_mount(&self, id: &str, path: PathBuf, proc: Arc<Proc>) {
        let weak = self.weak();
        let id = id.to_owned();
        let started = Instant::now();
        spawn_thread("molecp-mount-watch", move || {
            loop {
                let Some(e) = weak.upgrade() else { return };
                let current = {
                    let st = e.lock();
                    st.mounts.procs.get(&id).is_some_and(|p| p.pid() == proc.pid())
                        && st.mounts.status(&id).is_mounting()
                };
                if !current || !proc.is_running() {
                    return;
                }
                let output = process::read_text(&e.cfg.paths.mount_log(&id));
                e.hooks.note_output(&output, proc.pid());
                if mount_table::is_mounted(&path) {
                    e.update(|st, fx| {
                        st.mounts.busy.remove(&id);
                        st.mounts.set(fx, &id, MountStatus::Mounted);
                    });
                    e.hooks.mark_pins_verified();
                    return;
                }
                if let Some(progress) = LoginPhase::last(&output) {
                    let waited = started.elapsed().as_secs();
                    let phase = if waited > 45 {
                        format!("{progress} – still waiting ({waited}s), see the log")
                    } else {
                        progress
                    };
                    e.update(|st, fx| {
                        if st.mounts.status(&id).is_mounting() {
                            st.mounts.set(fx, &id, MountStatus::Mounting { phase });
                        }
                    });
                }
                drop(e);
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    }

    /// sshfs ended: after an unmount that is expected; before the mount showed up it is an error. Either way the
    /// mount no longer needs its session master – it is released (ended unless a terminal, a file browser or an AI
    /// file session uses it, like the browser's `session_release`). Not while a tear-down restarts the mount (network
    /// change, key removal: those end the masters themselves, after the mount is gone).
    ///
    /// Without a master (`SessionStrategy::Direct`, Windows) an own ssh carries the connection ([`sftp_ssh_args`])
    /// and this runs when both ended ([`wait_for_pair`]): ending on their own while mounted is the lost connection – the
    /// twin of a lost master ([`Self::mounts_lost`]). A failed remount attempt because the server is still down is
    /// marked like the master login's (`remount_down`, no error shown between the attempts).
    fn mount_process_ended(&self, id: &str, path: &Path, code: i32, pid: u32) {
        let output = process::read_text(&self.cfg.paths.mount_log(id));
        let cancelled = self.hooks.login_was_cancelled(pid);
        let mounted = mount_table::is_mounted(path);
        let direct = self.strategy() == SessionStrategy::Direct;
        let mut lost = false;
        let release = self.update(|st, fx| {
            if st.mounts.procs.get(id).is_some_and(|p| p.pid() == pid) {
                st.mounts.procs.remove(id);
            }
            if st.mounts.restarting.contains(id) {
                return None;
            }
            if !st.mounts.status(id).is_mounting() {
                lost = direct
                    && !mounted
                    && st.mounts.status(id) == MountStatus::Mounted
                    && !st.mounts.busy.contains(id)
                    && !st.mounts.procs.contains_key(id);
                return Self::mount_released_master(st, id);
            }
            st.mounts.busy.remove(id);
            if mounted {
                st.mounts.set(fx, id, MountStatus::Mounted);
                return None;
            }
            if direct && st.mounts.is_remounting(id) && ssh_output::login_failed_server_down(&output) {
                st.mounts.remount_down.insert(id.to_owned());
                return None;
            }
            let raw = first_message(&output).unwrap_or_else(|| format!("sshfs exited with code {code}"));
            st.mounts.set(fx, id, failed(&raw, &output, cancelled));
            fx.log(id, "mount");
            Self::mount_released_master(st, id)
        });
        self.hooks.note_output(&output, pid);
        if let Some(master) = release {
            self.session_release(&master);
        }
        if lost {
            self.lock()
                .mounts
                .log(id)
                .append(&format!("sshfs ended (code {code}) – {MASTER_LOST}\n"));
            self.mounts_lost(vec![id.to_owned()]);
        }
    }

    /// The master of a mount that is no longer mounted (and has no sshfs left) – to be released.
    fn mount_released_master(st: &State, id: &str) -> Option<String> {
        let gone = st.mounts.status(id) != MountStatus::Mounted && !st.mounts.procs.contains_key(id);
        gone.then(|| st.mounts.master_of(id)).flatten()
    }

    /// Starts the mounts that waited for the security key, one after another (each needs the key).
    pub(crate) fn mounts_start_waiting(&self) {
        {
            let mut st = self.lock();
            if st.mounts.starting_waiting || st.mounts.waiting_for_key.is_empty() {
                return;
            }
            st.mounts.starting_waiting = true;
        }
        let Some(me) = self.arc() else { return };
        spawn_thread("molecp-mount-waiting", move || {
            loop {
                let next = {
                    let mut st = me.lock();
                    let index = st
                        .mounts
                        .waiting_for_key
                        .iter()
                        .position(|(_, alias)| !me.key_missing(&st, alias));
                    let Some(index) = index else {
                        st.mounts.starting_waiting = false;
                        return;
                    };
                    let (id, _) = st.mounts.waiting_for_key.remove(index);
                    st.mounts.busy.remove(&id);
                    id
                };
                me.mount(&next);
                me.mounts_wait_until_settled(&next, Duration::from_secs(120));
            }
        });
    }

    /// Unmounts (or cancels a mount waiting for the key / its login). Off the calling thread.
    pub fn unmount(&self, id: &str) {
        let job = self.update(|st, fx| {
            let was_remounting = st.mounts.remounting.remove(id).is_some();
            st.mounts.remount_next.remove(id);
            if let Some(index) = st.mounts.waiting_for_key.iter().position(|(i, _)| i == id) {
                st.mounts.waiting_for_key.remove(index);
                st.mounts.busy.remove(id);
                st.mounts.set(fx, id, MountStatus::Unmounted);
                return None;
            }
            if st.mounts.logging_in.remove(id).is_some() {
                st.mounts.busy.remove(id);
                st.mounts.set(fx, id, MountStatus::Unmounted);
                return None;
            }
            // Cancel during the pause between two remount attempts: nothing runs, nothing is mounted
            if was_remounting
                && !st.mounts.busy.contains(id)
                && !st.mounts.procs.contains_key(id)
                && st.mounts.status(id) != MountStatus::Mounted
            {
                st.mounts.set(fx, id, MountStatus::Unmounted);
                return None;
            }
            let path = st.mounts.tracked.get(id).cloned()?;
            if st.mounts.busy.contains(id) {
                return None;
            }
            st.mounts.busy.insert(id.to_owned());
            st.mounts.set(
                fx,
                id,
                MountStatus::Unmounting {
                    phase: "Unmounting…".into(),
                },
            );
            Some((
                path,
                st.mounts.procs.get(id).map(|p| p.pid()),
                st.mounts.log(id),
                st.mounts.masters.get(id).cloned(),
            ))
        });
        let Some((path, pid, log, master)) = job else { return };
        let Some(me) = self.arc() else { return };
        let id = id.to_owned();
        spawn_thread("molecp-unmount", move || {
            let mut failure = unmount_with_timeout(&path, pid, &log);
            // Refused ("Device or resource busy") although the connection is gone (no master socket): nothing can be
            // written over it any more, and sshfs keeps reconnecting on every access – end sshfs and force it, like
            // a dead connection. With a living connection a refusal stays a refusal (an open file is protected).
            if failure.is_some()
                && master.as_deref().is_some_and(|m| !me.socket_exists(m))
                && mount_table::is_mounted(&path)
            {
                log.append("The connection of the mount is gone – ending sshfs and forcing the unmount\n");
                force_unmount(&path, pid, &log);
                failure =
                    mount_table::is_mounted(&path).then(|| "Unmount failed – the mount does not respond".to_owned());
            }
            let release = me.update(|st, fx| {
                st.mounts.busy.remove(&id);
                let unmounted = failure.is_none();
                let status = failure.map_or(MountStatus::Unmounted, |message| MountStatus::Failed {
                    message,
                    hint: None,
                });
                st.mounts.set(fx, &id, status);
                fx.log(&id, "mount");
                // sshfs may still be ending – then `mount_process_ended` releases the master
                if unmounted {
                    Self::mount_released_master(st, &id)
                } else {
                    None
                }
            });
            if let Some(master) = release {
                me.session_release(&master);
            }
        });
    }

    /// After a network change / key removal the sshfs connection is dead: end sshfs (with its ssh and askpass
    /// children) and force the mount away, so sshfs does not reconnect on its own with unexpected PIN requests.
    /// Blocking (timeouts inside). Returns true when the mount is gone.
    pub(crate) fn mounts_tear_down(&self, id: &str, reason: &str) -> bool {
        let job = self.update(|st, fx| {
            let path = st.mounts.tracked.get(id).cloned()?;
            st.mounts.logging_in.remove(id);
            st.mounts.busy.insert(id.to_owned());
            st.mounts.restarting.insert(id.to_owned());
            st.mounts.set(
                fx,
                id,
                MountStatus::Unmounting {
                    phase: format!("{reason} – unmounting…"),
                },
            );
            let log = st.mounts.log(id);
            log.append(&format!("{reason} – ending sshfs and unmounting {}\n", path.display()));
            Some((path, st.mounts.procs.get(id).map(|p| p.pid()), log))
        });
        let Some((path, pid, log)) = job else { return false };
        force_unmount(&path, pid, &log);
        let gone = !mount_table::is_mounted(&path);
        self.update(|st, fx| {
            st.mounts.procs.remove(id);
            st.mounts.busy.remove(id);
            st.mounts.restarting.remove(id);
            let status = if gone {
                MountStatus::Unmounted
            } else {
                MountStatus::Failed {
                    message: format!("Could not unmount ({})", reason.to_lowercase()),
                    hint: Some("eject it in the file manager".into()),
                }
            };
            st.mounts.set(fx, id, status);
            fx.log(id, "mount");
        });
        gone
    }

    /// Ends every mount `matching` accepts, also mounts being set up or waiting for the key. One after another.
    pub(crate) fn mounts_tear_down_all(&self, reason: &str, matching: &dyn Fn(&str) -> bool) {
        let (pending, active): (Vec<String>, Vec<String>) = {
            let st = self.lock();
            let pending = st
                .mounts
                .waiting_for_key
                .iter()
                .map(|(i, _)| i.clone())
                .chain(st.mounts.logging_in.keys().cloned())
                .filter(|i| matching(i))
                .collect();
            let active = st
                .mounts
                .tracked
                .keys()
                .filter(|i| {
                    (st.mounts.status(i) == MountStatus::Mounted || st.mounts.procs.contains_key(*i)) && matching(i)
                })
                .cloned()
                .collect();
            (pending, active)
        };
        for id in pending {
            self.unmount(&id);
        }
        for id in active {
            self.mounts_tear_down(&id, reason);
        }
    }

    /// The session master of mounts ended on its own – server restarted, connection lost (`poll_masters`). sshfs'
    /// ssh only uses the master ([`MUX_ONLY`]), so the mount stays dead: end it (sshfs with its children, mount
    /// table), then mount it again with a fresh login of the app – saved passphrase/PIN/password, unlock prompt,
    /// dialogs, touch, exactly like a click on Mount (ADR 0020 addendum 2026-12-07, [`Self::mounts_remount`]). A
    /// network change or key removal in between (generation counter) handles the mounts itself.
    pub(crate) fn mounts_master_lost(&self, master: &str) {
        let ids: Vec<String> = {
            let st = self.lock();
            st.mounts
                .masters
                .iter()
                .filter(|(id, m)| {
                    m.as_str() == master
                        && !st.mounts.busy.contains(*id)
                        && !st.mounts.restarting.contains(*id)
                        && (st.mounts.status(id) == MountStatus::Mounted || st.mounts.procs.contains_key(*id))
                })
                .map(|(id, _)| id.clone())
                .collect()
        };
        self.mounts_lost(ids);
    }

    /// The connection of these mounts is gone (their master, or – without a master – sshfs itself): end what is left
    /// of each mount, then mount it again under the "Lost mount" rules ([`Self::mounts_remount`]) or report it.
    pub(crate) fn mounts_lost(&self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let Some(me) = self.arc() else { return };
        let generation = self.generation.load(std::sync::atomic::Ordering::SeqCst);
        spawn_thread("molecp-mount-lost", move || {
            for id in ids {
                if me.generation.load(std::sync::atomic::Ordering::SeqCst) != generation {
                    return;
                }
                if !me.mounts_tear_down(&id, MASTER_LOST) {
                    continue; // tear-down reported why it could not unmount
                }
                let run = me.update(|st, fx| {
                    if st.mounts.status(&id) != MountStatus::Unmounted {
                        return None;
                    }
                    if !st.settings.auto_remount {
                        st.mounts.set(
                            fx,
                            &id,
                            Self::master_lost_status("the server restarted or is unreachable"),
                        );
                        fx.log(&id, "mount");
                        return None;
                    }
                    if st.mounts.remount_limiter.allow(&id, Instant::now()) {
                        st.mounts.remount_runs += 1;
                        let run = st.mounts.remount_runs;
                        st.mounts.remounting.insert(id.clone(), run);
                        return Some(run);
                    }
                    st.mounts
                        .set(fx, &id, Self::master_lost_status("the connection keeps dropping"));
                    fx.log(&id, "mount");
                    None
                });
                if let Some(run) = run {
                    let (me, id) = (Arc::clone(&me), id.clone());
                    spawn_thread("molecp-mount-remount", move || me.mounts_remount(&id, run, generation));
                }
            }
        });
    }

    fn master_lost_status(why: &str) -> MountStatus {
        MountStatus::Failed {
            message: format!("{MASTER_LOST} – unmounted"),
            hint: Some(format!("{why}; mount again when the server is back")),
        }
    }

    /// Mounts again after a lost connection: after a pause (`remountPauseSeconds`) an attempt, again while the login
    /// fails because the server is not up yet (refused, unreachable, reset – `ssh_output::login_failed_server_down`),
    /// at most `remountAttempts` attempts. Each attempt is `mount()` – the app's own login over the session master.
    /// A rejected or cancelled login, a wrong PIN, server penalties or a missing security key end the run with that
    /// attempt's status; Unmount/Cancel, a network change or key removal stop it. Blocking (runs on its own thread).
    fn mounts_remount(&self, id: &str, run: u64, generation: u64) {
        let (max, pause) = {
            let st = self.lock();
            (
                st.settings.remount_attempts.clamp(1, MAX_REMOUNT_ATTEMPTS),
                st.settings.remount_pause_seconds.clamp(1, MAX_REMOUNT_PAUSE_SECONDS),
            )
        };
        let started = Instant::now();
        let mut attempt = 0u32;
        loop {
            // the time until the attempt is not in the text: the UI appends a countdown to `remount_next`
            let phase = if attempt == 0 {
                format!("{MASTER_LOST} – mounting again")
            } else {
                format!("Server not reachable – attempt {} of {max}", attempt + 1)
            };
            let current = self.update(|st, fx| {
                let current = self.remount_current(st, id, run, generation);
                if current {
                    let at = molecp_platform::time::unix_now() + i64::from(pause);
                    st.mounts.remount_next.insert(id.to_owned(), at);
                    st.mounts.set(fx, id, MountStatus::Mounting { phase });
                }
                current
            });
            if !current {
                return self.remount_stopped(id, run);
            }
            std::thread::sleep(Duration::from_secs(u64::from(pause)));
            let current = self.update(|st, fx| {
                st.mounts.remount_next.remove(id);
                let current = self.remount_current(st, id, run, generation);
                if current {
                    let phase = format!("Mounting again – attempt {} of {max}…", attempt + 1);
                    st.mounts.set(fx, id, MountStatus::Mounting { phase });
                }
                current
            });
            if !current {
                return self.remount_stopped(id, run);
            }
            attempt += 1;
            self.mount(id);
            let started_attempt = {
                let st = self.lock();
                st.mounts.busy.contains(id)
                    || st.mounts.remount_down.contains(id)
                    || !st.mounts.status(id).is_mounting()
            };
            if started_attempt {
                self.mounts_wait_until_settled(id, Duration::from_secs(120));
            }
            let (status, marked_down, master) = {
                let mut st = self.lock();
                if !self.remount_current(&st, id, run, generation) {
                    drop(st);
                    return self.remount_stopped(id, run);
                }
                let marked = st.mounts.remount_down.remove(id);
                (st.mounts.status(id), marked, st.mounts.master_of(id))
            };
            // mount() did not start (blocker, module switched off): our waiting text is still there
            let status = if started_attempt {
                status
            } else {
                MountStatus::Unmounted
            };
            // the login's output: the master's session log, or sshfs' own log when its ssh logs in itself
            let login_log = if self.strategy() == SessionStrategy::Direct {
                Some(self.cfg.paths.mount_log(id))
            } else {
                master.map(|m| self.cfg.paths.session_log(&m))
            };
            let down = marked_down
                || (matches!(status, MountStatus::Failed { .. })
                    && login_log.is_some_and(|log| ssh_output::login_failed_server_down(&process::read_text(&log))));
            let step = remount_step(&status, down, attempt, max);
            if step == RemountStep::Retry {
                continue;
            }
            let waited = started.elapsed().as_secs();
            self.update(|st, fx| {
                if st.mounts.remounting.get(id) != Some(&run) {
                    return;
                }
                st.mounts.remounting.remove(id);
                let log = st.mounts.log(id);
                match step {
                    RemountStep::Done => {
                        log.append(&format!(
                            "Mounted again after a lost connection ({attempt} attempt(s), {waited}s)\n"
                        ));
                    }
                    RemountStep::GiveUp => {
                        log.append(&format!(
                            "The server did not come back – {attempt} attempt(s) in {waited}s, giving up\n"
                        ));
                        let why = format!("the server did not come back ({attempt} attempts)");
                        st.mounts.set(fx, id, Self::master_lost_status(&why));
                    }
                    RemountStep::Stop | RemountStep::Retry => {
                        log.append("Mounting again stopped – see the status\n");
                        if !matches!(
                            st.mounts.status(id),
                            MountStatus::Failed { .. } | MountStatus::Mounted | MountStatus::WaitingForKey
                        ) && !st.mounts.busy.contains(id)
                        {
                            let why = self
                                .mount_blocker(st)
                                .unwrap_or_else(|| "the server restarted or is unreachable".to_owned());
                            st.mounts.set(fx, id, Self::master_lost_status(&why));
                        }
                    }
                }
                fx.log(id, "mount");
            });
            return;
        }
    }

    /// The remount run is still wanted: not cancelled (Unmount), no network change / key removal since it started.
    fn remount_current(&self, st: &State, id: &str, run: u64, generation: u64) -> bool {
        st.mounts.remounting.get(id) == Some(&run)
            && self.generation.load(std::sync::atomic::Ordering::SeqCst) == generation
    }

    /// The run was stopped from outside: forget it and leave no remount phase behind (a network change or key
    /// removal ended it; an Unmount already set its status).
    fn remount_stopped(&self, id: &str, run: u64) {
        self.update(|st, fx| {
            if st.mounts.remounting.get(id) == Some(&run) {
                st.mounts.remounting.remove(id);
            }
            st.mounts.remount_down.remove(id);
            st.mounts.remount_next.remove(id);
            let idle = !st.mounts.busy.contains(id) && !st.mounts.procs.contains_key(id);
            if idle && st.mounts.status(id).is_mounting() {
                st.mounts.set(fx, id, MountStatus::Unmounted);
            }
        });
    }

    /// Waits until a mount attempt is finished (mounted, failed or given up).
    pub(crate) fn mounts_wait_until_settled(&self, id: &str, timeout: Duration) {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            let settled = {
                let st = self.lock();
                let s = st.mounts.status(id);
                !(s.is_mounting() || matches!(s, MountStatus::Unmounting { .. }))
                    || st.mounts.is_waiting_for_key(id)
                    || st.mounts.remount_down.contains(id)
            };
            if settled {
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// Mount table poll (off any UI thread): external mounts/unmounts (Finder eject) update the status.
    pub(crate) fn poll_mounts(&self) {
        let tracked: Vec<(String, PathBuf)> = {
            let st = self.lock();
            st.mounts
                .tracked
                .iter()
                .filter(|(id, _)| !st.mounts.busy.contains(*id))
                .map(|(i, p)| (i.clone(), p.clone()))
                .collect()
        };
        if tracked.is_empty() {
            return;
        }
        let direct = self.strategy() == SessionStrategy::Direct;
        let Ok(table) = mount_table::mounts() else { return };
        let mounted: HashSet<String> = tracked
            .iter()
            .filter(|(_, p)| {
                let target = mount_table::mount_table_path(p);
                table.iter().any(|m| Path::new(&m.mount_point) == target)
            })
            .map(|(i, _)| i.clone())
            .collect();
        self.update(|st, fx| {
            for (id, path) in &tracked {
                if st.mounts.busy.contains(id) || st.mounts.tracked.get(id) != Some(path) {
                    continue;
                }
                let is = mounted.contains(id);
                match st.mounts.status(id) {
                    // the mount point goes a moment before `mount_process_ended` runs – that one decides whether the
                    // connection was lost (remount), "Unmounted" here would hide it
                    MountStatus::Mounted if !is && direct && st.mounts.procs.contains_key(id) => {}
                    MountStatus::Mounted if !is => st.mounts.set(fx, id, MountStatus::Unmounted),
                    MountStatus::Unmounted | MountStatus::Failed { .. } if is => {
                        st.mounts.set(fx, id, MountStatus::Mounted);
                    }
                    _ => {}
                }
            }
        });
    }

    /// Shows the mount in the file manager – on a thread and without touching the path (a dead mount blocks).
    pub fn open_in_finder(&self, id: &str) {
        let path = {
            let st = self.lock();
            st.server(id).and_then(|s| st.view().mount_path(&s))
        };
        // collected again: Explorer opens the Documents folder for a path with `/` in it (`…\mnt/reports`)
        let Some(path) = path.map(|p| p.components().collect::<PathBuf>()) else {
            return;
        };
        // belongs into molecp-platform (file manager launcher) – kept here until it exists there
        let program = if cfg!(target_os = "macos") {
            "/usr/bin/open"
        } else if cfg!(windows) {
            "explorer.exe"
        } else {
            "xdg-open"
        };
        spawn_thread("molecp-open-mount", move || {
            let mut cmd = process::command(Path::new(program), &[path.to_string_lossy().into_owned()], &[]);
            cmd.stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            if let Ok(p) = Proc::spawn(&mut cmd) {
                let _ = p.wait_timeout(Duration::from_secs(30));
            }
        });
    }

    /// Output of the last mount (sshfs log file) and of unmount attempts.
    pub(crate) fn mount_log(&self, id: &str) -> Option<String> {
        let file = process::read_text(&self.cfg.paths.mount_log(id));
        let memory = self.lock().mounts.logs.get(id).map(|l| l.text());
        let parts: Vec<String> = [Some(file).filter(|t| !t.is_empty()), memory.filter(|t| !t.is_empty())]
            .into_iter()
            .flatten()
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n"))
    }
}

/// "Unmount": normal tools with a timeout; a tool that hangs means a dead connection → end sshfs and force. A
/// refusal ("Resource busy" – a file is open) is reported and never forced. Returns an error text.
fn unmount_with_timeout(path: &Path, known_pid: Option<u32>, log: &LogBuffer) -> Option<String> {
    // no unmount tool (Windows, `WinFsp`): the mount ends with its sshfs
    if mount_table::unmount_commands(path, UnmountMode::Normal).is_empty() && mount_table::is_mounted(path) {
        force_unmount(path, known_pid, log);
        let deadline = Instant::now() + UNMOUNT_TIMEOUT;
        while mount_table::is_mounted(path) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
        }
        return mount_table::is_mounted(path).then(|| "Unmount failed – sshfs could not be ended".to_owned());
    }
    let report = mount_table::unmount(path, UnmountMode::Normal, UNMOUNT_TIMEOUT);
    for run in &report.runs {
        log.append(&format!("$ {} → {:?}\n{}", run.command, run.outcome, run.output));
    }
    if report.timed_out {
        log.append("Unmount does not respond – the connection is probably dead; ending sshfs and forcing it\n");
        force_unmount(path, known_pid, log);
        return mount_table::is_mounted(path).then(|| "Unmount failed – the mount does not respond".to_owned());
    }
    if !report.still_mounted {
        return None;
    }
    let last = report.runs.last();
    Some(
        last.and_then(|r| first_message(&r.output))
            .unwrap_or_else(|| match last.map(|r| &r.outcome) {
                Some(mount_table::ToolOutcome::Exited(code)) => format!("Unmount failed ({code})"),
                _ => "Unmount failed".to_owned(),
            }),
    )
}

/// Ends the sshfs processes of a mount point (also from earlier app runs) with all descendants (ssh, askpass
/// helpers), then unmounts with force. Blocking.
fn force_unmount(path: &Path, known_pid: Option<u32>, log: &LogBuffer) {
    let text = mount_table::mount_point_arg(path);
    if let Ok(table) = molecp_platform::procs::list_processes() {
        let mut roots: Vec<i32> = table
            .iter()
            .filter(|e| e.program_name().is_some_and(|n| n.contains("sshfs")) && e.argv.contains(&text))
            .map(|e| e.pid)
            .collect();
        roots.extend(known_pid.and_then(|p| i32::try_from(p).ok()));
        let targets = molecp_platform::procs::with_descendants(&table, &roots);
        if !targets.is_empty() {
            molecp_platform::procs::terminate(&targets, Duration::from_secs(2));
            let list: Vec<String> = targets.iter().map(ToString::to_string).collect();
            log.append(&format!("Ended processes: {}\n", list.join(" ")));
        }
    }
    let report = mount_table::unmount(path, UnmountMode::Force, UNMOUNT_TIMEOUT);
    for run in &report.runs {
        log.append(&format!("$ {} → {:?}\n{}", run.command, run.outcome, run.output));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remount_steps() {
        let failed = MountStatus::Failed {
            message: "x".into(),
            hint: None,
        };
        let mounting = MountStatus::Mounting { phase: "x".into() };
        assert_eq!(remount_step(&MountStatus::Mounted, false, 1, 10), RemountStep::Done);
        assert_eq!(remount_step(&failed, true, 1, 10), RemountStep::Retry);
        // a down attempt whose error was not shown (status still the waiting text)
        assert_eq!(remount_step(&mounting, true, 9, 10), RemountStep::Retry);
        assert_eq!(remount_step(&failed, true, 10, 10), RemountStep::GiveUp);
        assert_eq!(remount_step(&mounting, true, 1, 1), RemountStep::GiveUp);
        // a rejected / cancelled login, sshfs failing, waiting for the key, a blocker: never again on its own
        assert_eq!(remount_step(&failed, false, 1, 10), RemountStep::Stop);
        assert_eq!(
            remount_step(&MountStatus::WaitingForKey, false, 1, 10),
            RemountStep::Stop
        );
        assert_eq!(remount_step(&MountStatus::Unmounted, false, 1, 10), RemountStep::Stop);
        assert_eq!(remount_step(&mounting, false, 1, 10), RemountStep::Stop);
    }

    #[test]
    fn sshfs_argv() {
        let mux = crate::sessions::mux_options(crate::config::SessionStrategy::ControlMaster, Path::new("/d/cm-s1"));
        let args = sshfs_args(
            Path::new("/d/connections.conf"),
            "s1-sftp:/mnt/reports",
            Path::new("/Users/me/mnt/reports"),
            Path::new("/opt/homebrew/bin/ssh"),
            &mux,
            " reconnect,umask=0000 ",
            &["volname=reports".to_owned()],
        );
        assert_eq!(
            args,
            [
                "-f",
                "-F",
                "/d/connections.conf",
                "s1-sftp:/mnt/reports",
                "/Users/me/mnt/reports",
                "-o",
                "ssh_command=/opt/homebrew/bin/ssh -v -o ControlMaster=no -o ControlPath=/d/cm-s1 \
                 -o ProxyCommand=false -o BatchMode=yes,volname=reports,\
                 ServerAliveInterval=15,ServerAliveCountMax=3,reconnect,umask=0000",
            ]
        );
        // no master: sshfs over an own ssh – never `ssh_command`, never `reconnect` (it cannot log in again)
        assert_eq!(
            slave_args(
                "a-sftp:/p",
                Path::new("/m/x"),
                " reconnect, idmap=user ,reconnect",
                &["volname=x".to_owned()]
            ),
            ["-f", "a-sftp:/p", "/m/x", "-o", "slave,volname=x,idmap=user"]
        );
        assert_eq!(slave_args("a:/p", Path::new("/m/x"), "", &[])[4], "slave");
        assert_eq!(
            sftp_ssh_args(Path::new("/c"), "a-sftp"),
            [
                "-v",
                "-F",
                "/c",
                "-o",
                "ClearAllForwardings=yes",
                "-s",
                "a-sftp",
                "sftp"
            ]
        );
        assert_eq!(without_reconnect("reconnect"), "");
        assert_eq!(
            without_reconnect("reconnect_delay=5,umask=0077"),
            "reconnect_delay=5,umask=0077"
        );
        let spaced = sshfs_args(
            Path::new("/c"),
            "a:/p",
            Path::new("/m/x"),
            Path::new("/ssh"),
            &["ControlPath=/a b".into()],
            "",
            &[],
        );
        assert!(
            spaced[6].starts_with("ssh_command=/ssh -v \"ControlPath=/a b\" -o ProxyCommand=false -o BatchMode=yes,")
        );
        // no option of the mux-only part may contain a comma (sshfs splits its -o list there)
        assert!(MUX_ONLY.iter().all(|o| !o.contains(',') && !o.contains(' ')));
    }
}
