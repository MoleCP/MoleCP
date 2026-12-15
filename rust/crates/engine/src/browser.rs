//! SFTP file browser, engine part (ADR 0026).
//!
//! One browser per endpoint alias: the server's own login (home folder) or its SFTP endpoint (start folder).
//! It logs in over the shared session master (`with_session`, like mounts and terminals) and talks SFTP itself
//! over `ssh -s <alias> sftp`. Transfers run one after another with progress and cancel. Remote names are untrusted
//! (`path::is_safe_name`), symbolic links inside folders are never followed, a selected link only to a regular
//! file; downloads go to `.<name>.molecp-download` next to the target and are renamed when complete.
//! Dialogs (overwrite, delete confirmation, names) belong to the UI: overwrite questions go through
//! [`OverwritePrompt`], deletes are planned first and confirmed with [`Engine::browser_confirm_delete`].

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use molecp_core::models::{FileModuleEntry, Files, ServerEntry};
use molecp_ssh::sftp::{FileKind, RemoteFile, SftpError, path as rpath};
use molecp_ssh::ssh_output;
use serde::Serialize;

use crate::engine::{Engine, Fx, State};
use crate::events::Event;
use crate::process::{self, lock, spawn_thread};
use crate::sftp_client::{SftpClient, TransferCounter};

/// Connection state of a browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum BrowserState {
    /// not connected yet (logging in may ask for PIN/touch – only after a click)
    Idle,
    Connecting {
        phase: String,
    },
    Ready,
    Disconnected {
        message: String,
    },
}

/// Answer to "… already exists – replace it?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverwriteDecision {
    Replace,
    Skip,
    ReplaceAll,
    Cancel,
}

/// Asked from the transfer thread (blocking) – the UI shows a dialog and returns the choice.
pub trait OverwritePrompt: Send + Sync {
    /// `location`: "on the server" / "in Downloads".
    fn ask(&self, name: &str, location: &str) -> OverwriteDecision;
}

/// Where a browser logs in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    /// host alias in connections.conf (`<id>-sftp` or the server id) – also the browser's key
    pub alias: String,
    /// session master the browser's ssh runs over (shared with terminal and mount)
    pub master: String,
    pub user: String,
    pub host_name: String,
    /// empty = home folder
    pub start_path: String,
    /// The files module says `protocol: scp` – no SFTP subsystem, so no browser (`NO_SFTP`).
    #[serde(skip)]
    pub scp: bool,
}

/// Which endpoint a file browser uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserTarget {
    /// A files module by key (`files` = the unnamed one, else its name – ADR 0048); `files` without such a module =
    /// the server's own SSH login.
    Files(String),
    /// The mount module's SFTP endpoint (falls back to the server's own login).
    Mount,
}

impl BrowserTarget {
    /// The browser's key: the server id (unnamed files module / own login), `<id>-files-<name>` or `<id>-sftp`.
    pub fn key(&self, server: &ServerEntry) -> String {
        match self {
            Self::Mount if server.sftp.is_some() => server.sftp_alias(),
            Self::Files(key) if key != FileModuleEntry::UNNAMED && server.file_module(key).is_some() => {
                server.file_module_alias(key)
            }
            _ => server.id.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserMessage {
    pub text: String,
    pub failed: bool,
    /// "Show in Finder" target after a download
    pub reveal: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transfer {
    pub title: String,
    pub detail: String,
    pub fraction: Option<f64>,
}

/// Browser summary for the snapshot.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserInfo {
    pub key: String,
    pub server: String,
    pub endpoint: Endpoint,
    pub state: BrowserState,
    pub path: String,
    pub busy: bool,
}

/// One listing entry for the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryView {
    pub name: String,
    /// `directory` / `file` / `symlink` / `other`
    pub kind: &'static str,
    pub size: u64,
    /// Unix seconds
    pub modified: Option<u32>,
    pub permissions: String,
    pub hidden: bool,
}

/// Full browser state (window content).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserView {
    pub info: BrowserInfo,
    /// folders first, then by name (case-insensitive)
    pub entries: Vec<EntryView>,
    /// names that are not UTF-8 (not shown)
    pub skipped_names: usize,
    pub loading: bool,
    pub can_go_back: bool,
    pub message: Option<BrowserMessage>,
    pub transfer: Option<Transfer>,
    pub pending_delete: Option<DeletePlan>,
}

/// What a delete would remove – shown for confirmation.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletePlan {
    pub title: String,
    pub text: String,
    pub files: usize,
    pub folders: usize,
    #[serde(skip)]
    order: Vec<(String, bool)>,
    #[serde(skip)]
    directory: String,
}

type PromiseDone = Box<dyn FnOnce(Result<(), String>) + Send>;

enum Job {
    Upload(Vec<PathBuf>, String),
    Download(Vec<RemoteFile>, String, PathBuf),
    /// drag to the file manager: download into a temporary folder, then move to the chosen place
    Promise(RemoteFile, String, PathBuf, PromiseDone),
    /// server to server: download with another browser's connection into a temporary folder, upload here
    Copy(Vec<RemoteFile>, String, String, String),
    Delete(DeletePlan),
}

impl Job {
    fn fail(self, reason: &str) {
        if let Job::Promise(_, _, _, done) = self {
            done(Err(reason.to_owned()));
        }
    }

    /// The remote folder this job changes (refreshed afterwards when shown).
    fn target_dir(&self) -> Option<&str> {
        match self {
            Job::Upload(_, d) | Job::Copy(_, _, _, d) => Some(d),
            Job::Delete(p) => Some(&p.directory),
            _ => None,
        }
    }
}

pub(crate) struct Browser {
    server: String,
    endpoint: Endpoint,
    state: BrowserState,
    client: Option<Arc<SftpClient>>,
    attempt: u64,
    home: String,
    path: String,
    history: Vec<String>,
    entries: Vec<RemoteFile>,
    skipped: usize,
    loading: bool,
    message: Option<BrowserMessage>,
    transfer: Option<Transfer>,
    queue: VecDeque<Job>,
    running: bool,
    counter: Option<Arc<TransferCounter>>,
    pending_delete: Option<DeletePlan>,
}

impl Browser {
    fn is_connecting(&self) -> bool {
        matches!(self.state, BrowserState::Connecting { .. })
    }

    fn info(&self, key: &str) -> BrowserInfo {
        BrowserInfo {
            key: key.to_owned(),
            server: self.server.clone(),
            endpoint: self.endpoint.clone(),
            state: self.state.clone(),
            path: self.path.clone(),
            busy: self.running || !self.queue.is_empty(),
        }
    }

    fn fail_queue(&mut self, reason: &str) {
        for job in self.queue.drain(..) {
            job.fail(reason);
        }
    }
}

#[derive(Default)]
pub(crate) struct Browsers {
    map: BTreeMap<String, Browser>,
    attempts: u64,
}

impl std::fmt::Debug for Browsers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browsers")
            .field("keys", &self.map.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl Browsers {
    /// Connecting or ready browser of this endpoint alias (transfer buttons are green while ready).
    pub fn state_for_alias(&self, alias: &str) -> Option<BrowserState> {
        self.map
            .get(alias)
            .map(|b| b.state.clone())
            .filter(|s| matches!(s, BrowserState::Ready | BrowserState::Connecting { .. }))
    }

    pub fn infos(&self) -> Vec<BrowserInfo> {
        self.map.iter().map(|(k, b)| b.info(k)).collect()
    }

    /// A connected browser runs over the master – "Close terminal" must only stop it (`-O stop`).
    pub fn uses_master(&self, alias: &str) -> bool {
        self.map
            .values()
            .any(|b| b.endpoint.master == alias && b.client.is_some())
    }

    /// A browser is connected or still logging in over the master.
    pub fn needs_master(&self, alias: &str) -> bool {
        self.map
            .values()
            .any(|b| b.endpoint.master == alias && (b.client.is_some() || b.is_connecting()))
    }
}

/// Shown instead of a login when the server's files module says `protocol: scp`: without an SFTP subsystem the
/// browser cannot work, and over a ControlMaster ssh only exits with 255 ("Connection closed", 2026-11-28).
pub const NO_SFTP: &str = "This server has no SFTP (files module with protocol scp) – the file browser needs SFTP. \
     AI assistants read its files over SCP: AI Assistants → Sources → File Sources.";

/// Endpoint of the server's own SSH login (same master as the terminal), home folder.
/// The server's own SSH login as a browser endpoint (`user` = its resolved login user, may be empty).
pub fn server_endpoint(user: &str, server: &ServerEntry) -> Endpoint {
    Endpoint {
        alias: server.id.clone(),
        master: server.id.clone(),
        user: user.to_owned(),
        host_name: server.host.clone(),
        start_path: server.files.browser_start().unwrap_or_default().to_owned(),
        scp: server.files == Files::ScpOnly,
    }
}

/// `ByteCountFormatter` (file style, decimal units) – "512 bytes", "34 KB", "1.2 MB".
pub fn format_bytes(count: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if count == 0 {
        return "Zero KB".into();
    }
    if count < 1000 {
        return if count == 1 {
            "1 byte".into()
        } else {
            format!("{count} bytes")
        };
    }
    #[allow(clippy::cast_precision_loss)]
    let mut value = count as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.5 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        let text = format!("{value:.1}");
        format!("{} {}", text.strip_suffix(".0").unwrap_or(&text), UNITS[unit])
    }
}

fn list_names(names: &[String]) -> String {
    let mut text = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    if names.len() > 3 {
        text.push_str(", …");
    }
    text
}

fn plural(count: usize, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

#[derive(Debug, Clone, Copy)]
struct LocalInfo {
    is_dir: bool,
    is_file: bool,
    is_symlink: bool,
    size: u64,
    mode: Option<u32>,
}

fn local_info(path: &Path) -> Option<LocalInfo> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let ft = meta.file_type();
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt as _;
        Some(meta.permissions().mode() & 0o7777)
    };
    #[cfg(not(unix))]
    let mode = None;
    Some(LocalInfo {
        is_dir: ft.is_dir(),
        is_file: ft.is_file(),
        is_symlink: ft.is_symlink(),
        size: meta.len(),
        mode,
    })
}

struct UploadItem {
    local: PathBuf,
    remote: String,
    is_dir: bool,
    size: u64,
    mode: Option<u32>,
}

struct DownloadItem {
    remote: String,
    local: PathBuf,
    is_dir: bool,
    size: u64,
    mtime: Option<u32>,
}

/// Local tree below the dropped items: a dropped link means its target; links inside folders are skipped, as are
/// names that could not be created remotely in the same way (`is_safe_name`).
fn plan_upload(paths: &[PathBuf], directory: &str, skipped: &mut Vec<String>) -> Vec<UploadItem> {
    fn walk(local: &Path, remote: &str, relative: &str, items: &mut Vec<UploadItem>, skipped: &mut Vec<String>) {
        let Ok(read) = std::fs::read_dir(local) else { return };
        let mut children: Vec<_> = read.flatten().collect();
        children.sort_by_key(std::fs::DirEntry::file_name);
        for child in children {
            let name = child.file_name().to_string_lossy().into_owned();
            let rel = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            let path = child.path();
            let info = local_info(&path);
            let ok = rpath::is_safe_name(&name)
                && child.file_name().to_str().is_some()
                && info.is_some_and(|i| !i.is_symlink && (i.is_dir || i.is_file));
            let Some(info) = info.filter(|_| ok) else {
                skipped.push(rel);
                continue;
            };
            let target = rpath::join(remote, &name);
            items.push(UploadItem {
                local: path.clone(),
                remote: target.clone(),
                is_dir: info.is_dir,
                size: info.size,
                mode: info.mode,
            });
            if info.is_dir {
                walk(&path, &target, &rel, items, skipped);
            }
        }
    }
    let mut items = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        let info = local_info(&resolved);
        let Some(info) = info.filter(|_| rpath::is_safe_name(&name)) else {
            skipped.push(name);
            continue;
        };
        let target = rpath::join(directory, &name);
        if info.is_dir {
            items.push(UploadItem {
                local: resolved.clone(),
                remote: target.clone(),
                is_dir: true,
                size: 0,
                mode: info.mode,
            });
            walk(&resolved, &target, "", &mut items, skipped);
        } else if info.is_file {
            items.push(UploadItem {
                local: resolved,
                remote: target,
                is_dir: false,
                size: info.size,
                mode: info.mode,
            });
        } else {
            skipped.push(name);
        }
    }
    items
}

impl Engine {
    fn browser_set(st: &mut State, fx: &mut Fx, key: &str, state: BrowserState) {
        if let Some(b) = st.browsers.map.get_mut(key)
            && b.state != state
        {
            b.state = state;
            fx.status(key);
        }
    }

    fn browser_changed(fx: &mut Fx, key: &str) {
        fx.events.push(Event::Status {
            server: format!("browser:{key}"),
        });
    }

    fn browser_client(&self, key: &str) -> Option<Arc<SftpClient>> {
        self.lock().browsers.map.get(key).and_then(|b| b.client.clone())
    }

    /// Opens (or reuses) the browser of a server: `sftp` = over its SFTP endpoint (falls back to the server's
    /// own login), else over the server's SSH login. Connects unless connected or connecting. Returns the key.
    pub fn open_browser(&self, id: &str, sftp: bool) -> Option<String> {
        let target = if sftp {
            BrowserTarget::Mount
        } else {
            BrowserTarget::Files(FileModuleEntry::UNNAMED.to_owned())
        };
        self.open_browser_target(id, &target)
    }

    /// Opens (or reuses) the browser of a server's files module, mount endpoint or own login. Returns the key.
    pub fn open_browser_target(&self, id: &str, target: &BrowserTarget) -> Option<String> {
        let key = self.update(|st, fx| {
            if self.blocker(st).is_some() {
                return None;
            }
            let server = st.server(id)?;
            let view = st.view();
            let endpoint = match target {
                BrowserTarget::Mount if server.sftp.is_some() => Endpoint {
                    alias: server.sftp_alias(),
                    master: view.mount_master(&server),
                    user: view.sftp_user(&server),
                    host_name: server.sftp_host_name(),
                    start_path: view.mount_remote_path(&server).unwrap_or_default(),
                    scp: false,
                },
                BrowserTarget::Files(module) => match view.file_endpoint(&server, module) {
                    Some(e) => Endpoint {
                        alias: e.alias,
                        master: e.master,
                        user: e.user,
                        host_name: server.host.clone(),
                        start_path: e.start,
                        scp: e.scp,
                    },
                    None => server_endpoint(&view.login_of(&server).user, &server),
                },
                BrowserTarget::Mount => server_endpoint(&view.login_of(&server).user, &server),
            };
            let key = target.key(&server);
            let reuse = st.browsers.map.get(&key).is_some_and(|b| b.endpoint == endpoint);
            if !reuse {
                if let Some(old) = st.browsers.map.get_mut(&key) {
                    old.fail_queue("Closed");
                    if let Some(c) = old.client.take() {
                        c.terminate();
                    }
                }
                st.browsers.map.insert(
                    key.clone(),
                    Browser {
                        server: server.id.clone(),
                        endpoint,
                        state: BrowserState::Idle,
                        client: None,
                        attempt: 0,
                        home: ".".into(),
                        path: String::new(),
                        history: Vec::new(),
                        entries: Vec::new(),
                        skipped: 0,
                        loading: false,
                        message: None,
                        transfer: None,
                        queue: VecDeque::new(),
                        running: false,
                        counter: None,
                        pending_delete: None,
                    },
                );
                fx.events.push(Event::StateChanged);
            }
            Some(key)
        })?;
        let connect = self
            .lock()
            .browsers
            .map
            .get(&key)
            .is_some_and(|b| b.client.is_none() && !b.is_connecting());
        if connect {
            self.browser_connect(&key);
        }
        Some(key)
    }

    /// (Re)connects a browser: login over the shared master (PIN/touch only after a click), then `ssh -s … sftp`.
    pub fn browser_connect(&self, key: &str) {
        let started = self.update(|st, fx| {
            if self.blocker(st).is_some() {
                return None;
            }
            if st.browsers.map.get(key)?.endpoint.scp {
                let message = NO_SFTP.to_owned();
                Self::browser_set(st, fx, key, BrowserState::Disconnected { message });
                Self::browser_changed(fx, key);
                return None;
            }
            st.browsers.attempts += 1;
            let attempt = st.browsers.attempts;
            let b = st.browsers.map.get_mut(key)?;
            if let Some(c) = b.client.take() {
                c.terminate();
            }
            b.attempt = attempt;
            b.message = None;
            let master = b.endpoint.master.clone();
            Self::browser_set(
                st,
                fx,
                key,
                BrowserState::Connecting {
                    phase: "Connecting…".into(),
                },
            );
            Self::browser_changed(fx, key);
            Some((attempt, master))
        });
        let Some((attempt, master)) = started else { return };
        self.follow_browser_login(key, &master, attempt);
        let key = key.to_owned();
        let master_for_cb = master.clone();
        self.with_session(
            &master,
            Box::new(move |e, result| {
                let current = e.lock().browsers.map.get(&key).is_some_and(|b| b.attempt == attempt);
                if !current {
                    // closed while logging in: the login is not needed any more
                    e.session_release(&master_for_cb);
                    return;
                }
                match result {
                    Ok(()) => {
                        let me = Arc::clone(e);
                        spawn_thread("molecp-browser-start", move || me.browser_start_client(&key, attempt));
                    }
                    Err(message) => e.update(|st, fx| {
                        if let Some(b) = st.browsers.map.get_mut(&key) {
                            b.attempt = 0;
                        }
                        let message = message.unwrap_or_else(|| "Login cancelled".into());
                        Engine::browser_set(st, fx, &key, BrowserState::Disconnected { message });
                    }),
                }
            }),
        );
    }

    /// Progress of the shared login (security key, PIN, jump host).
    fn follow_browser_login(&self, key: &str, master: &str, attempt: u64) {
        let weak = self.weak();
        let (key, master) = (key.to_owned(), master.to_owned());
        spawn_thread("molecp-browser-login", move || {
            loop {
                std::thread::sleep(Duration::from_millis(300));
                let Some(e) = weak.upgrade() else { return };
                let go_on = e.update(|st, fx| {
                    let session = st.sessions.status(&master);
                    let Some(b) = st.browsers.map.get(&key) else {
                        return false;
                    };
                    if b.attempt != attempt || !b.is_connecting() || b.client.is_some() {
                        return false;
                    }
                    if let crate::sessions::SessionStatus::Connecting { phase } = session {
                        Engine::browser_set(st, fx, &key, BrowserState::Connecting { phase });
                    }
                    true
                });
                if !go_on {
                    return;
                }
            }
        });
    }

    fn browser_start_client(&self, key: &str, attempt: u64) {
        let Some((endpoint, server)) = self.update(|st, fx| {
            Self::browser_set(
                st,
                fx,
                key,
                BrowserState::Connecting {
                    phase: "Opening SFTP…".into(),
                },
            );
            st.browsers.map.get(key).map(|b| (b.endpoint.clone(), b.server.clone()))
        }) else {
            return;
        };
        let log = self.cfg.paths.browse_log(&server);
        process::reset_log(
            &log,
            &format!("$ ssh -s {} sftp (over {})\n", endpoint.alias, endpoint.master),
        );
        let mut args = vec!["-v".to_owned(), "-F".to_owned(), self.config_arg()];
        args.extend(self.mux_options(&endpoint.master));
        args.extend(["-o", "ClearAllForwardings=yes", "-s", &endpoint.alias, "sftp"].map(str::to_owned));
        let weak = self.weak();
        let closed_key = key.to_owned();
        let pid_cell = Arc::new(Mutex::new(0u32));
        let pid_for_close = Arc::clone(&pid_cell);
        let started = SftpClient::start(&self.tools().ssh, &args, &self.hooks.child_env(), &log, move |_code| {
            if let Some(e) = weak.upgrade() {
                let pid = *lock(&pid_for_close);
                e.browser_client_closed(&closed_key, pid);
            }
        });
        let client = match started {
            Ok(c) => c,
            Err(err) => {
                self.update(|st, fx| {
                    let message = format!("Could not start ssh: {err}");
                    Self::browser_set(st, fx, key, BrowserState::Disconnected { message });
                });
                return;
            }
        };
        *lock(&pid_cell) = client.pid();
        let result = client.initialize();
        let output = process::read_text(&log);
        self.hooks.note_output(&output, client.pid());
        if let Err(error) = result {
            client.terminate();
            let text = self.browser_failure_text(&error, &log, client.pid());
            let master = self.update(|st, fx| {
                let b = st.browsers.map.get_mut(key).filter(|b| b.attempt == attempt)?;
                b.client = None;
                let master = b.endpoint.master.clone();
                Self::browser_set(st, fx, key, BrowserState::Disconnected { message: text });
                Some(master)
            });
            if let Some(master) = master {
                self.session_release(&master);
            }
            return;
        }
        let current = self.update(|st, _| match st.browsers.map.get_mut(key) {
            Some(b) if b.attempt == attempt => {
                b.client = Some(Arc::clone(&client));
                true
            }
            _ => false,
        });
        if !current {
            client.terminate();
            return;
        }
        let home = client.realpath(".").unwrap_or_else(|_| ".".into());
        let start = endpoint.start_path.trim().to_owned();
        let mut initial = home.clone();
        let mut message = None;
        if !start.is_empty() {
            match client.realpath(&resolve(&start, &home, "")) {
                Ok(p) => initial = p,
                Err(_) => {
                    message = Some(BrowserMessage {
                        text: format!("{start} not found – showing the home folder"),
                        failed: true,
                        reveal: None,
                    });
                }
            }
        }
        self.update(|st, fx| {
            if let Some(b) = st.browsers.map.get_mut(key) {
                b.home = home;
                b.message = message;
            }
            Self::browser_set(st, fx, key, BrowserState::Ready);
            Self::browser_changed(fx, key);
        });
        self.browser_navigate_to(key, &initial, false);
    }

    /// Root cause from the ssh log (login problems), else the SFTP error.
    fn browser_failure_text(&self, error: &SftpError, log: &Path, pid: u32) -> String {
        let output = process::read_text(log);
        self.hooks.note_output(&output, pid);
        match ssh_output::lines(&output)
            .into_iter()
            .find(|l| !ssh_output::is_noise(l))
        {
            Some(first) => ssh_output::failure(first, &output, self.hooks.login_was_cancelled(pid)).message,
            None => error.to_string(),
        }
    }

    fn browser_client_closed(&self, key: &str, pid: u32) {
        let Some((server, master)) = self.update(|st, _| {
            let b = st.browsers.map.get(key)?;
            (b.client.as_ref().is_some_and(|c| c.pid() == pid)).then(|| (b.server.clone(), b.endpoint.master.clone()))
        }) else {
            return;
        };
        let text = self.browser_failure_text(
            &SftpError::Closed("Connection closed".into()),
            &self.cfg.paths.browse_log(&server),
            pid,
        );
        self.update(|st, fx| {
            if let Some(b) = st
                .browsers
                .map
                .get_mut(key)
                .filter(|b| b.client.as_ref().is_some_and(|c| c.pid() == pid))
            {
                b.client = None;
                b.attempt = 0;
                b.fail_queue("Connection closed");
                Self::browser_set(st, fx, key, BrowserState::Disconnected { message: text });
            }
        });
        self.session_release(&master);
    }

    /// Network change, security key removed, window closed, app quits.
    pub fn browser_disconnect(&self, key: &str, reason: &str) {
        let master = self.update(|st, fx| {
            let b = st.browsers.map.get_mut(key)?;
            let had_client = b.client.is_some();
            b.attempt = 0;
            if let Some(c) = &b.counter {
                c.cancel();
            }
            b.fail_queue(reason);
            if let Some(c) = b.client.take() {
                c.terminate();
            }
            let master = b.endpoint.master.clone();
            Self::browser_set(
                st,
                fx,
                key,
                BrowserState::Disconnected {
                    message: reason.to_owned(),
                },
            );
            had_client.then_some(master)
        });
        // the login was for this browser: end it unless a terminal / mount / other browser uses it
        if let Some(master) = master {
            self.session_release(&master);
        }
    }

    /// The window was closed: disconnect and forget the browser.
    pub fn close_browser(&self, key: &str) {
        self.browser_disconnect(key, "Closed");
        self.update(|st, fx| {
            st.browsers.map.remove(key);
            fx.events.push(Event::StateChanged);
        });
    }

    /// `matching`: the browser's login alias (key removal → only browsers that log in with the key).
    pub(crate) fn browsers_disconnect_all(&self, reason: &str, matching: &dyn Fn(&str) -> bool) {
        let keys: Vec<String> = {
            let st = self.lock();
            st.browsers
                .map
                .iter()
                .filter(|(k, b)| matching(k) && (b.client.is_some() || b.is_connecting()))
                .map(|(k, _)| k.clone())
                .collect()
        };
        for key in keys {
            self.browser_disconnect(&key, &format!("{reason} – click Reconnect"));
        }
    }

    pub(crate) fn browsers_disconnect_all_quietly(&self, reason: &str) {
        let keys: Vec<String> = self.lock().browsers.map.keys().cloned().collect();
        for key in keys {
            self.browser_disconnect(&key, reason);
        }
    }

    /// Window content of a browser.
    pub fn browser_view(&self, key: &str) -> Option<BrowserView> {
        let st = self.lock();
        let b = st.browsers.map.get(key)?;
        let mut entries: Vec<&RemoteFile> = b.entries.iter().collect();
        entries.sort_by(|x, y| {
            let (dx, dy) = (x.kind() == FileKind::Directory, y.kind() == FileKind::Directory);
            dy.cmp(&dx)
                .then_with(|| x.name.to_lowercase().cmp(&y.name.to_lowercase()))
        });
        Some(BrowserView {
            info: b.info(key),
            entries: entries
                .into_iter()
                .map(|e| EntryView {
                    name: e.name.clone(),
                    kind: match e.kind() {
                        FileKind::Directory => "directory",
                        FileKind::File => "file",
                        FileKind::Symlink => "symlink",
                        FileKind::Other => "other",
                    },
                    size: e.sort_size(),
                    modified: e.attributes.mtime,
                    permissions: e.permissions_text(),
                    hidden: e.is_hidden(),
                })
                .collect(),
            skipped_names: b.skipped,
            loading: b.loading,
            can_go_back: !b.history.is_empty(),
            message: b.message.clone(),
            transfer: b.transfer.clone(),
            pending_delete: b.pending_delete.clone(),
        })
    }

    // MARK: Navigation (blocking – call from a worker thread)

    fn browser_navigate_to(&self, key: &str, target: &str, record: bool) {
        let Some(client) = self.browser_client(key) else { return };
        self.update(|st, fx| {
            if let Some(b) = st.browsers.map.get_mut(key) {
                b.loading = true;
                Self::browser_changed(fx, key);
            }
        });
        let result = client.list(target);
        self.update(|st, fx| {
            let Some(b) = st.browsers.map.get_mut(key) else { return };
            b.loading = false;
            match result {
                Ok(listing) => {
                    if record && !b.path.is_empty() && b.path != target {
                        b.history.push(b.path.clone());
                    }
                    b.path = target.to_owned();
                    b.entries = listing.entries;
                    b.skipped = listing.skipped;
                }
                Err(e) => {
                    b.message = Some(BrowserMessage {
                        text: e.to_string(),
                        failed: true,
                        reveal: None,
                    });
                }
            }
            Self::browser_changed(fx, key);
        });
    }

    /// Opens a folder (absolute path, `~`, `~/x` or relative to the current folder).
    pub fn browser_go_to(&self, key: &str, text: &str) {
        let text = text.trim();
        let Some(client) = self.browser_client(key) else { return };
        if text.is_empty() {
            return;
        }
        let (home, path) = self
            .lock()
            .browsers
            .map
            .get(key)
            .map(|b| (b.home.clone(), b.path.clone()))
            .unwrap_or_default();
        match client.realpath(&resolve(text, &home, &path)) {
            Ok(target) => self.browser_navigate_to(key, &target, true),
            Err(e) => self.browser_message(key, &e.to_string(), true),
        }
    }

    pub fn browser_go_up(&self, key: &str) {
        let path = self
            .lock()
            .browsers
            .map
            .get(key)
            .map(|b| b.path.clone())
            .unwrap_or_default();
        if path.is_empty() || path == "/" {
            return;
        }
        self.browser_navigate_to(key, &rpath::parent(&path), true);
    }

    pub fn browser_go_back(&self, key: &str) {
        let previous = self.update(|st, _| st.browsers.map.get_mut(key).and_then(|b| b.history.pop()));
        if let Some(previous) = previous {
            self.browser_navigate_to(key, &previous, false);
        }
    }

    pub fn browser_refresh(&self, key: &str) {
        let path = self
            .lock()
            .browsers
            .map
            .get(key)
            .map(|b| b.path.clone())
            .unwrap_or_default();
        if !path.is_empty() {
            self.browser_navigate_to(key, &path, false);
        }
    }

    /// Double-click: a folder (or a link to one) opens; files are downloaded to the downloads folder.
    pub fn browser_open(&self, key: &str, names: &[String]) {
        let Some(client) = self.browser_client(key) else { return };
        let (items, path) = self.browser_items(key, names);
        if items.is_empty() {
            return;
        }
        if let [item] = items.as_slice()
            && item.kind() != FileKind::File
        {
            let target = rpath::join(&path, &item.name);
            let is_folder = item.kind() == FileKind::Directory || client.stat(&target).is_ok_and(|a| a.is_directory());
            if is_folder {
                self.browser_navigate_to(key, &target, true);
                return;
            }
        }
        let downloads = self.cfg.paths.downloads.clone();
        self.browser_enqueue(key, Job::Download(items, path, downloads));
    }

    /// The listed entries with these names (the UI's selection – names it does not show are ignored).
    fn browser_items(&self, key: &str, names: &[String]) -> (Vec<RemoteFile>, String) {
        let st = self.lock();
        let Some(b) = st.browsers.map.get(key) else {
            return (Vec::new(), String::new());
        };
        (
            b.entries.iter().filter(|e| names.contains(&e.name)).cloned().collect(),
            b.path.clone(),
        )
    }

    fn browser_message(&self, key: &str, text: &str, failed: bool) {
        self.update(|st, fx| {
            if let Some(b) = st.browsers.map.get_mut(key) {
                b.message = Some(BrowserMessage {
                    text: text.to_owned(),
                    failed,
                    reveal: None,
                });
                Self::browser_changed(fx, key);
            }
        });
    }

    pub fn browser_dismiss_message(&self, key: &str) {
        self.update(|st, fx| {
            if let Some(b) = st.browsers.map.get_mut(key) {
                b.message = None;
                Self::browser_changed(fx, key);
            }
        });
    }

    // MARK: Actions

    /// Upload local files/folders into `directory` (default: the current folder).
    pub fn browser_upload(&self, key: &str, paths: Vec<PathBuf>, directory: Option<String>) {
        let Some(dir) = self
            .lock()
            .browsers
            .map
            .get(key)
            .filter(|b| b.client.is_some())
            .map(|b| directory.unwrap_or_else(|| b.path.clone()))
        else {
            return;
        };
        if !paths.is_empty() {
            self.browser_enqueue(key, Job::Upload(paths, dir));
        }
    }

    /// Download the named entries of the current folder into `folder`.
    pub fn browser_download(&self, key: &str, names: &[String], folder: PathBuf) {
        let (items, path) = self.browser_items(key, names);
        if !items.is_empty() && self.browser_client(key).is_some() {
            self.browser_enqueue(key, Job::Download(items, path, folder));
        }
    }

    /// Drop of a file promise: downloads the entry (file or folder) to `target` (the file manager's choice).
    pub fn browser_deliver(
        &self,
        key: &str,
        name: &str,
        target: PathBuf,
        done: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) {
        let (items, path) = self.browser_items(key, &[name.to_owned()]);
        match items.into_iter().next() {
            Some(item) if self.browser_client(key).is_some() => {
                self.browser_enqueue(key, Job::Promise(item, path, target, done));
            }
            _ => done(Err("Not connected".into())),
        }
    }

    /// Copies entries of another browser (other server or endpoint) into `target` (default: current folder).
    pub fn browser_copy(&self, key: &str, source_key: &str, names: &[String], target: Option<String>) {
        let (items, directory) = self.browser_items(source_key, names);
        let Some(target) = self
            .lock()
            .browsers
            .map
            .get(key)
            .filter(|b| b.client.is_some())
            .map(|b| target.unwrap_or_else(|| b.path.clone()))
        else {
            return;
        };
        if !items.is_empty() {
            self.browser_enqueue(key, Job::Copy(items, source_key.to_owned(), directory, target));
        }
    }

    /// Lists everything that a delete would remove (folders with contents, links not followed) and keeps the plan
    /// until confirmed. Blocking.
    #[allow(clippy::items_after_statements)]
    pub fn browser_plan_delete(&self, key: &str, names: &[String]) -> Result<DeletePlan, String> {
        let client = self.browser_client(key).ok_or("Not connected")?;
        let (items, directory) = self.browser_items(key, names);
        if items.is_empty() {
            return Err("Nothing selected".into());
        }
        let host = self
            .lock()
            .browsers
            .map
            .get(key)
            .map(|b| b.endpoint.host_name.clone())
            .unwrap_or_default();
        fn scan(client: &SftpClient, remote: &str, order: &mut Vec<(String, bool)>) -> Result<(), SftpError> {
            for entry in client.list(remote)?.entries {
                let child = rpath::join(remote, &entry.name);
                if entry.kind() == FileKind::Directory {
                    scan(client, &child, order)?;
                } else {
                    order.push((child, false));
                }
            }
            order.push((remote.to_owned(), true));
            Ok(())
        }
        let mut order = Vec::new();
        for entry in &items {
            let remote = rpath::join(&directory, &entry.name);
            if entry.kind() == FileKind::Directory {
                scan(&client, &remote, &mut order).map_err(|e| e.to_string())?;
            } else {
                order.push((remote, false));
            }
        }
        let files = order.iter().filter(|(_, d)| !d).count();
        let folders = order.len() - files;
        let mut parts = Vec::new();
        if files > 0 {
            parts.push(plural(files, "file"));
        }
        if folders > 0 {
            parts.push(plural(folders, "folder"));
        }
        let title = if let [one] = items.as_slice() {
            format!("Delete “{}”?", one.name)
        } else {
            format!("Delete {} items?", items.len())
        };
        let plan = DeletePlan {
            title,
            text: format!(
                "{} on {host} will be deleted. This cannot be undone.",
                parts.join(" and ")
            ),
            files,
            folders,
            order,
            directory,
        };
        self.update(|st, fx| {
            if let Some(b) = st.browsers.map.get_mut(key) {
                b.pending_delete = Some(plan.clone());
                Self::browser_changed(fx, key);
            }
        });
        Ok(plan)
    }

    /// Runs the plan of [`Self::browser_plan_delete`] (the only way to delete – no paths from the UI).
    pub fn browser_confirm_delete(&self, key: &str) {
        let plan = self.update(|st, _| st.browsers.map.get_mut(key).and_then(|b| b.pending_delete.take()));
        if let Some(plan) = plan {
            self.browser_enqueue(key, Job::Delete(plan));
        }
    }

    pub fn browser_cancel_delete(&self, key: &str) {
        self.update(|st, fx| {
            if let Some(b) = st.browsers.map.get_mut(key) {
                b.pending_delete = None;
                Self::browser_changed(fx, key);
            }
        });
    }

    /// New folder in the current folder. Blocking.
    pub fn browser_mkdir(&self, key: &str, name: &str) -> Result<(), String> {
        let result = self.browser_mkdir_inner(key, name.trim());
        if let Err(e) = &result {
            self.browser_message(key, e, true);
        }
        result
    }

    fn browser_mkdir_inner(&self, key: &str, name: &str) -> Result<(), String> {
        check_name(name)?;
        let client = self.browser_client(key).ok_or("Not connected")?;
        let dir = self
            .lock()
            .browsers
            .map
            .get(key)
            .map(|b| b.path.clone())
            .unwrap_or_default();
        client.mkdir(&rpath::join(&dir, name)).map_err(|e| e.to_string())?;
        self.browser_navigate_to(key, &dir, false);
        Ok(())
    }

    /// Renames an entry of the current folder (refused when the new name exists). Blocking.
    pub fn browser_rename(&self, key: &str, from: &str, to: &str) -> Result<(), String> {
        let result = self.browser_rename_inner(key, from, to.trim());
        if let Err(e) = &result {
            self.browser_message(key, e, true);
        }
        result
    }

    fn browser_rename_inner(&self, key: &str, from: &str, to: &str) -> Result<(), String> {
        check_name(to)?;
        if from == to {
            return Ok(());
        }
        let client = self.browser_client(key).ok_or("Not connected")?;
        let (items, dir) = self.browser_items(key, &[from.to_owned()]);
        if items.is_empty() {
            return Err(format!("“{from}” not found"));
        }
        let target = rpath::join(&dir, to);
        if client.lstat_if_exists(&target).map_err(|e| e.to_string())?.is_some() {
            return Err(format!("“{to}” already exists"));
        }
        client
            .rename(&rpath::join(&dir, from), &target)
            .map_err(|e| e.to_string())?;
        self.browser_navigate_to(key, &dir, false);
        Ok(())
    }

    /// Cancels the running transfer and drops the queued ones.
    pub fn browser_cancel(&self, key: &str) {
        self.update(|st, _| {
            if let Some(b) = st.browsers.map.get_mut(key) {
                if let Some(c) = &b.counter {
                    c.cancel();
                }
                b.fail_queue("Cancelled");
            }
        });
    }

    // MARK: Queue

    fn browser_enqueue(&self, key: &str, job: Job) {
        let mut job = Some(job);
        let start = self.update(|st, fx| {
            let b = st.browsers.map.get_mut(key)?;
            b.queue.extend(job.take());
            Self::browser_changed(fx, key);
            Some(!std::mem::replace(&mut b.running, true))
        });
        if let Some(job) = job {
            job.fail("Not connected");
            return;
        }
        if start != Some(true) {
            return;
        }
        let Some(me) = self.arc() else { return };
        let key = key.to_owned();
        spawn_thread("molecp-browser-queue", move || {
            loop {
                let job = me.update(|st, fx| {
                    let b = st.browsers.map.get_mut(&key)?;
                    let job = b.queue.pop_front();
                    if job.is_none() {
                        b.running = false;
                        b.transfer = None;
                        Self::browser_changed(fx, &key);
                    }
                    job
                });
                let Some(job) = job else { return };
                me.browser_run(&key, job);
            }
        });
    }

    fn browser_run(&self, key: &str, job: Job) {
        let Some(client) = self.browser_client(key) else {
            job.fail("Not connected");
            return;
        };
        let counter = Arc::new(TransferCounter::default());
        self.update(|st, _| {
            if let Some(b) = st.browsers.map.get_mut(key) {
                b.counter = Some(Arc::clone(&counter));
            }
        });
        let refresh = job.target_dir().map(str::to_owned);
        let result: Result<Option<BrowserMessage>, SftpError> = match job {
            Job::Upload(paths, dir) => self
                .run_upload(key, &paths, &dir, &client, &counter, None)
                .map(|t| Some(msg(t, None))),
            Job::Download(items, source, folder) => self
                .run_download(key, &items, &source, &folder, &client, &counter, None)
                .map(|(t, r)| Some(msg(t, Some(r)))),
            Job::Promise(item, source, target, done) => {
                match self.run_promise(key, &item, &source, &target, &client, &counter) {
                    Ok(()) => {
                        done(Ok(()));
                        let folder = target
                            .parent()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        Ok(Some(msg(
                            format!("Downloaded “{}” to {folder}", item.name),
                            Some(target),
                        )))
                    }
                    Err(e) => {
                        done(Err(e.to_string()));
                        Err(e)
                    }
                }
            }
            Job::Copy(items, source, dir, target) => self
                .run_copy(key, &items, &source, &dir, &target, &client, &counter)
                .map(|t| Some(msg(t, None))),
            Job::Delete(plan) => self
                .run_delete(key, &plan, &client, &counter)
                .map(|t| Some(msg(t, None))),
        };
        let message = match result {
            Ok(m) => m,
            Err(SftpError::Cancelled) => Some(BrowserMessage {
                text: "Cancelled".into(),
                failed: true,
                reveal: None,
            }),
            Err(e) => Some(BrowserMessage {
                text: e.to_string(),
                failed: true,
                reveal: None,
            }),
        };
        let current = self.update(|st, fx| {
            let b = st.browsers.map.get_mut(key)?;
            b.counter = None;
            b.transfer = None;
            if message.is_some() {
                b.message = message;
            }
            Self::browser_changed(fx, key);
            Some(b.path.clone())
        });
        if let (Some(dir), Some(current)) = (refresh, current)
            && dir == current
            && !client.is_closed()
        {
            self.browser_navigate_to(key, &dir, false);
        }
    }

    /// Progress line while `body` runs: bytes (of `total`), current item, speed – ticked every 250 ms.
    fn with_progress<T>(
        &self,
        key: &str,
        title: &str,
        total: u64,
        counter: &Arc<TransferCounter>,
        current: &Arc<Mutex<String>>,
        body: impl FnOnce() -> T,
    ) -> T {
        let set = |transfer: Option<Transfer>| {
            self.update(|st, fx| {
                if let Some(b) = st.browsers.map.get_mut(key) {
                    b.transfer = transfer;
                    Self::browser_changed(fx, key);
                }
            });
        };
        set(Some(Transfer {
            title: title.to_owned(),
            detail: String::new(),
            fraction: (total > 0).then_some(0.0),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (weak, flag, counter_t, current_t) =
            (self.weak(), Arc::clone(&stop), Arc::clone(counter), Arc::clone(current));
        let (key_t, title_t) = (key.to_owned(), title.to_owned());
        let started = Instant::now();
        spawn_thread("molecp-browser-progress", move || {
            while !flag.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(250));
                if flag.load(Ordering::Relaxed) {
                    return;
                }
                let Some(e) = weak.upgrade() else { return };
                let bytes = counter_t.bytes();
                let seconds = started.elapsed().as_secs_f64();
                let mut detail = format_bytes(bytes);
                if total > 0 {
                    detail = format!("{detail} of {}", format_bytes(total));
                }
                if seconds > 1.0 && bytes > 0 {
                    #[allow(
                        clippy::cast_precision_loss,
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss
                    )]
                    let speed = (bytes as f64 / seconds) as u64;
                    detail = format!("{detail} · {}/s", format_bytes(speed));
                }
                let item = lock(&current_t).clone();
                if !item.is_empty() {
                    detail = format!("{item} – {detail}");
                }
                #[allow(clippy::cast_precision_loss)]
                let fraction = (total > 0).then(|| (bytes as f64 / total as f64).min(1.0));
                e.update(|st, fx| {
                    if let Some(b) = st.browsers.map.get_mut(&key_t) {
                        b.transfer = Some(Transfer {
                            title: title_t.clone(),
                            detail,
                            fraction,
                        });
                    }
                    fx.events.push(Event::Progress {
                        id: format!("browser:{key_t}"),
                        done: bytes,
                        total,
                    });
                });
            }
        });
        let result = body();
        stop.store(true, Ordering::Relaxed);
        set(None);
        result
    }

    fn ask_overwrite(&self, name: &str, location: &str) -> OverwriteDecision {
        let prompt = lock(&self.prompt).clone();
        prompt.ask(name, location)
    }

    fn run_upload(
        &self,
        key: &str,
        paths: &[PathBuf],
        directory: &str,
        client: &SftpClient,
        counter: &Arc<TransferCounter>,
        title: Option<String>,
    ) -> Result<String, SftpError> {
        let mut skipped: Vec<String> = Vec::new();
        let items = plan_upload(paths, directory, &mut skipped);
        let files = items.iter().filter(|i| !i.is_dir).count();
        let total: u64 = items.iter().filter(|i| !i.is_dir).map(|i| i.size).sum();
        let title = title.unwrap_or_else(|| match paths {
            [one] => format!(
                "Uploading “{}”",
                one.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ),
            many => format!("Uploading {} items", many.len()),
        });
        let current = Arc::new(Mutex::new(String::new()));
        let mut done = 0usize;
        self.with_progress(key, &title, total, counter, &current, || -> Result<(), SftpError> {
            let mut replace_all = false;
            for item in &items {
                if counter.is_cancelled() {
                    return Err(SftpError::Cancelled);
                }
                let name = rpath::last_component(&item.remote);
                if item.is_dir {
                    match client.lstat_if_exists(&item.remote)? {
                        Some(a) if !a.is_directory() => {
                            return Err(SftpError::Closed(format!(
                                "“{name}” exists on the server and is not a folder"
                            )));
                        }
                        Some(_) => {}
                        None => client.mkdir(&item.remote)?,
                    }
                    continue;
                }
                let existing = client.lstat_if_exists(&item.remote)?;
                if let Some(a) = existing {
                    if a.is_directory() {
                        skipped.push(name);
                        continue;
                    }
                    if !replace_all {
                        match self.ask_overwrite(&name, "on the server") {
                            OverwriteDecision::Replace => {}
                            OverwriteDecision::ReplaceAll => replace_all = true,
                            OverwriteDecision::Skip => {
                                skipped.push(name);
                                counter.add(item.size);
                                continue;
                            }
                            OverwriteDecision::Cancel => return Err(SftpError::Cancelled),
                        }
                    }
                }
                *lock(&current) = if files > 1 {
                    format!("{name} ({} of {files})", done + 1)
                } else {
                    name.clone()
                };
                if let Err(e) = client.upload(&item.local, &item.remote, item.mode.map(|m| m & 0o777), counter) {
                    // a new file that is incomplete is removed; a replaced one is already overwritten
                    if existing.is_none() {
                        let _ = client.remove(&item.remote);
                    }
                    return Err(e);
                }
                done += 1;
            }
            Ok(())
        })?;
        let mut summary = format!(
            "Uploaded {} ({}) to {directory}",
            plural(done, "file"),
            format_bytes(total)
        );
        if !skipped.is_empty() {
            let _ = write!(summary, " – skipped {}: {}", skipped.len(), list_names(&skipped));
        }
        Ok(summary)
    }

    /// Remote tree below the selected entries. Names from the server are untrusted; links inside folders are not
    /// followed (loops, paths outside the folder); a selected link is followed only to a regular file.
    fn plan_download(
        client: &SftpClient,
        items: &[RemoteFile],
        source: &str,
        folder: &Path,
        skipped: &mut Vec<String>,
    ) -> Result<Vec<DownloadItem>, SftpError> {
        fn scan(
            client: &SftpClient,
            remote: &str,
            local: &Path,
            out: &mut Vec<DownloadItem>,
            skipped: &mut Vec<String>,
        ) -> Result<(), SftpError> {
            let listing = client.list(remote)?;
            if listing.skipped > 0 {
                skipped.push(format!("{} non-UTF-8 name(s) in {remote}", listing.skipped));
            }
            for entry in listing.entries {
                if !rpath::is_safe_name(&entry.name) {
                    skipped.push(entry.name);
                    continue;
                }
                let child_remote = rpath::join(remote, &entry.name);
                let child_local = local.join(&entry.name);
                match entry.kind() {
                    FileKind::Directory => {
                        out.push(DownloadItem {
                            remote: child_remote.clone(),
                            local: child_local.clone(),
                            is_dir: true,
                            size: 0,
                            mtime: None,
                        });
                        scan(client, &child_remote, &child_local, out, skipped)?;
                    }
                    FileKind::File => out.push(DownloadItem {
                        remote: child_remote,
                        local: child_local,
                        is_dir: false,
                        size: entry.attributes.size.unwrap_or(0),
                        mtime: entry.attributes.mtime,
                    }),
                    FileKind::Symlink | FileKind::Other => skipped.push(entry.name),
                }
            }
            Ok(())
        }
        let mut out = Vec::new();
        for entry in items {
            if !rpath::is_safe_name(&entry.name) {
                skipped.push(entry.name.clone());
                continue;
            }
            let remote = rpath::join(source, &entry.name);
            let mut attributes = entry.attributes;
            if entry.kind() == FileKind::Symlink {
                attributes = client.stat(&remote)?;
                if !attributes.is_regular_file() {
                    skipped.push(entry.name.clone());
                    continue;
                }
            }
            let local = folder.join(&entry.name);
            if attributes.is_directory() {
                out.push(DownloadItem {
                    remote: remote.clone(),
                    local: local.clone(),
                    is_dir: true,
                    size: 0,
                    mtime: None,
                });
                scan(client, &remote, &local, &mut out, skipped)?;
            } else if attributes.is_regular_file() || attributes.permissions.is_none() {
                out.push(DownloadItem {
                    remote,
                    local,
                    is_dir: false,
                    size: attributes.size.unwrap_or(0),
                    mtime: attributes.mtime,
                });
            } else {
                skipped.push(entry.name.clone());
            }
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_download(
        &self,
        key: &str,
        items: &[RemoteFile],
        source: &str,
        folder: &Path,
        client: &SftpClient,
        counter: &Arc<TransferCounter>,
        title: Option<String>,
    ) -> Result<(String, PathBuf), SftpError> {
        let title = title.unwrap_or_else(|| match items {
            [one] => format!("Downloading “{}”", one.name),
            many => format!("Downloading {} items", many.len()),
        });
        self.update(|st, fx| {
            if let Some(b) = st.browsers.map.get_mut(key) {
                b.transfer = Some(Transfer {
                    title: title.clone(),
                    detail: "Collecting files…".into(),
                    fraction: None,
                });
                Self::browser_changed(fx, key);
            }
        });
        let mut skipped = Vec::new();
        let plan = Self::plan_download(client, items, source, folder, &mut skipped)?;
        if counter.is_cancelled() {
            return Err(SftpError::Cancelled);
        }
        let files = plan.iter().filter(|i| !i.is_dir).count();
        let total: u64 = plan.iter().filter(|i| !i.is_dir).map(|i| i.size).sum();
        let current = Arc::new(Mutex::new(String::new()));
        let mut done = 0usize;
        self.with_progress(key, &title, total, counter, &current, || -> Result<(), SftpError> {
            let mut replace_all = false;
            for item in &plan {
                if counter.is_cancelled() {
                    return Err(SftpError::Cancelled);
                }
                let name = item
                    .local
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let parent = item.local.parent().map(Path::to_path_buf).unwrap_or_default();
                let existing = local_info(&item.local);
                if item.is_dir {
                    match existing {
                        Some(i) if !i.is_dir || i.is_symlink => {
                            return Err(SftpError::Closed(format!(
                                "“{name}” exists in {} and is not a folder",
                                parent.display()
                            )));
                        }
                        Some(_) => {}
                        None => std::fs::create_dir(&item.local)
                            .map_err(|e| SftpError::Closed(format!("Cannot create {}: {e}", item.local.display())))?,
                    }
                    continue;
                }
                if let Some(i) = existing {
                    if i.is_dir {
                        skipped.push(name);
                        continue;
                    }
                    if !replace_all {
                        let location = format!(
                            "in {}",
                            parent
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default()
                        );
                        match self.ask_overwrite(&name, &location) {
                            OverwriteDecision::Replace => {}
                            OverwriteDecision::ReplaceAll => replace_all = true,
                            OverwriteDecision::Skip => {
                                skipped.push(name);
                                counter.add(item.size);
                                continue;
                            }
                            OverwriteDecision::Cancel => return Err(SftpError::Cancelled),
                        }
                    }
                }
                *lock(&current) = if files > 1 {
                    format!("{name} ({} of {files})", done + 1)
                } else {
                    name.clone()
                };
                // into a temporary file next to the target: an aborted download never leaves a half file under the name
                let temporary = parent.join(format!(".{name}.molecp-download"));
                let finish = || -> Result<(), SftpError> {
                    client.download(&item.remote, &temporary, counter)?;
                    let io =
                        |e: std::io::Error| SftpError::Closed(format!("Cannot write {}: {e}", item.local.display()));
                    if existing.is_some() {
                        std::fs::remove_file(&item.local).map_err(io)?;
                    }
                    std::fs::rename(&temporary, &item.local).map_err(io)?;
                    if let Some(mtime) = item.mtime
                        && let Ok(file) = std::fs::File::options().write(true).open(&item.local)
                    {
                        let _ = file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(u64::from(mtime)));
                    }
                    Ok(())
                };
                if let Err(e) = finish() {
                    let _ = std::fs::remove_file(&temporary);
                    return Err(e);
                }
                done += 1;
            }
            Ok(())
        })?;
        let folder_name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut text = format!(
            "Downloaded {} ({}) to {folder_name}",
            plural(done, "file"),
            format_bytes(total)
        );
        if !skipped.is_empty() {
            let _ = write!(text, " – skipped {}: {}", skipped.len(), list_names(&skipped));
        }
        let reveal = match items {
            [one] => folder.join(&one.name),
            _ => folder.to_path_buf(),
        };
        Ok((text, reveal))
    }

    /// Temporary folder (0700) for promised and copied files, removed by the caller.
    fn temporary_folder(&self) -> Result<PathBuf, SftpError> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let folder = self
            .cfg
            .paths
            .drag_dir
            .join(format!("{}-{n}-{nanos}", std::process::id()));
        // the parent has a fixed name: this user's own folder only (audit 2026-12-15)
        molecp_platform::fs::create_owned_private_dir(&self.cfg.paths.drag_dir)
            .and_then(|()| molecp_platform::fs::create_private_dir(&folder))
            .map_err(|e| SftpError::Closed(format!("Cannot create a temporary folder: {e}")))?;
        Ok(folder)
    }

    fn run_promise(
        &self,
        key: &str,
        item: &RemoteFile,
        source: &str,
        target: &Path,
        client: &SftpClient,
        counter: &Arc<TransferCounter>,
    ) -> Result<(), SftpError> {
        let folder = self.temporary_folder()?;
        let result = (|| {
            let (summary, _) =
                self.run_download(key, std::slice::from_ref(item), source, &folder, client, counter, None)?;
            let downloaded = folder.join(&item.name);
            if local_info(&downloaded).is_none() {
                return Err(SftpError::Closed(summary)); // skipped (unsafe name, link)
            }
            std::fs::rename(&downloaded, target)
                .map_err(|e| SftpError::Closed(format!("Cannot move to {}: {e}", target.display())))
        })();
        let _ = std::fs::remove_dir_all(&folder);
        result
    }

    /// Server to server: download with the source browser's connection into a temporary folder, then upload here.
    /// Cancel works in both phases.
    #[allow(clippy::too_many_arguments)]
    fn run_copy(
        &self,
        key: &str,
        items: &[RemoteFile],
        source_key: &str,
        directory: &str,
        target: &str,
        client: &SftpClient,
        counter: &Arc<TransferCounter>,
    ) -> Result<String, SftpError> {
        let (source_client, source_server) = {
            let st = self.lock();
            let b = st.browsers.map.get(source_key);
            (
                b.and_then(|b| b.client.clone()),
                b.map_or_else(|| source_key.to_owned(), |b| b.server.clone()),
            )
        };
        let source_client =
            source_client.ok_or_else(|| SftpError::Closed(format!("{source_server} is not connected")))?;
        let server = self
            .lock()
            .browsers
            .map
            .get(key)
            .map(|b| b.server.clone())
            .unwrap_or_default();
        let folder = self.temporary_folder()?;
        let what = match items {
            [one] => format!("“{}”", one.name),
            many => format!("{} items", many.len()),
        };
        let result = (|| {
            self.run_download(
                key,
                items,
                directory,
                &folder,
                &source_client,
                counter,
                Some(format!("Copying {what} from {source_server} (1/2: download)")),
            )?;
            if counter.is_cancelled() {
                return Err(SftpError::Cancelled);
            }
            let downloaded: Vec<PathBuf> = items
                .iter()
                .map(|i| folder.join(&i.name))
                .filter(|p| local_info(p).is_some())
                .collect();
            if downloaded.is_empty() {
                return Err(SftpError::Closed(
                    "Nothing to copy (unsafe names or links are skipped)".into(),
                ));
            }
            let upload = Arc::new(TransferCounter::default());
            self.update(|st, _| {
                if let Some(b) = st.browsers.map.get_mut(key) {
                    b.counter = Some(Arc::clone(&upload)); // Cancel now stops the upload
                }
            });
            let summary = self.run_upload(
                key,
                &downloaded,
                target,
                client,
                &upload,
                Some(format!("Copying {what} to {server} (2/2: upload)")),
            )?;
            Ok(format!("Copied from {source_server} – {summary}"))
        })();
        let _ = std::fs::remove_dir_all(&folder);
        result
    }

    fn run_delete(
        &self,
        key: &str,
        plan: &DeletePlan,
        client: &SftpClient,
        counter: &TransferCounter,
    ) -> Result<String, SftpError> {
        let total = plan.order.len().max(1);
        for (done, (path, is_dir)) in plan.order.iter().enumerate() {
            if counter.is_cancelled() {
                return Err(SftpError::Cancelled);
            }
            #[allow(clippy::cast_precision_loss)]
            let fraction = done as f64 / total as f64;
            self.update(|st, fx| {
                if let Some(b) = st.browsers.map.get_mut(key) {
                    b.transfer = Some(Transfer {
                        title: "Deleting…".into(),
                        detail: rpath::last_component(path),
                        fraction: Some(fraction),
                    });
                    Self::browser_changed(fx, key);
                }
            });
            if *is_dir {
                client.rmdir(path)?;
            } else {
                client.remove(path)?;
            }
        }
        let mut parts = Vec::new();
        if plan.files > 0 {
            parts.push(plural(plan.files, "file"));
        }
        if plan.folders > 0 {
            parts.push(plural(plan.folders, "folder"));
        }
        Ok(format!("Deleted {}", parts.join(" and ")))
    }
}

fn msg(text: String, reveal: Option<PathBuf>) -> BrowserMessage {
    BrowserMessage {
        text,
        failed: false,
        reveal: reveal.map(|p| p.to_string_lossy().into_owned()),
    }
}

/// A name typed by the user (new folder, rename) must be a safe single name.
fn check_name(name: &str) -> Result<(), String> {
    if rpath::is_safe_name(name) {
        Ok(())
    } else {
        Err("Invalid name – no “/”, line breaks, “.” or “..”".into())
    }
}

/// `~`, `~/x` and paths relative to the current folder.
fn resolve(text: &str, home: &str, current: &str) -> String {
    if text == "~" {
        return home.to_owned();
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return rpath::join(home, rest);
    }
    if text.starts_with('/') || current.is_empty() {
        return text.to_owned();
    }
    rpath::join(current, text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn bytes_like_byte_count_formatter() {
        assert_eq!(format_bytes(0), "Zero KB");
        assert_eq!(format_bytes(1), "1 byte");
        assert_eq!(format_bytes(999), "999 bytes");
        assert_eq!(format_bytes(34_000), "34 KB");
        assert_eq!(format_bytes(1_234_567), "1.2 MB");
        assert_eq!(format_bytes(2_000_000), "2 MB");
        assert_eq!(format_bytes(3_400_000_000), "3.4 GB");
    }

    #[test]
    fn path_resolution() {
        assert_eq!(resolve("~", "/home/u", "/x"), "/home/u");
        assert_eq!(resolve("~/a", "/home/u", "/x"), "/home/u/a");
        assert_eq!(resolve("/etc", "/home/u", "/x"), "/etc");
        assert_eq!(resolve("b", "/home/u", "/x"), "/x/b");
        assert_eq!(resolve("b", "/home/u", ""), "b");
        assert!(check_name("..").is_err() && check_name("a/b").is_err() && check_name("a\nb").is_err());
        assert!(check_name("ok name").is_ok());
    }

    #[test]
    fn upload_plan_skips_links_and_unsafe_names() {
        let dir = std::env::temp_dir().join(format!("molecp-up-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("top/sub")).unwrap();
        std::fs::write(dir.join("top/a.txt"), "a").unwrap();
        std::fs::write(dir.join("top/sub/b.txt"), "bb").unwrap();
        #[cfg(unix)] // Windows refuses such a name already when the file is created
        std::fs::write(dir.join("top/bad\nname"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc", dir.join("top/link")).unwrap();
        let mut skipped = Vec::new();
        let items = plan_upload(&[dir.join("top")], "/remote", &mut skipped);
        let remotes: Vec<&str> = items.iter().map(|i| i.remote.as_str()).collect();
        assert_eq!(
            remotes,
            [
                "/remote/top",
                "/remote/top/a.txt",
                "/remote/top/sub",
                "/remote/top/sub/b.txt"
            ]
        );
        #[cfg(unix)]
        assert!(skipped.contains(&"bad\nname".to_owned()) && skipped.contains(&"link".to_owned()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
