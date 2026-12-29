//! The engine: owns settings, servers and the connection managers.
//!
//! Concurrency model: all manager state lives in one
//! `Mutex<State>`; every change goes through [`Engine::update`], which collects UI events and follow-up actions
//! ([`Fx`]) and runs them **after** the lock is released. Blocking work (waiting
//! for ssh, unmounting, transfers) runs on worker threads that lock only to apply results. Hooks and the event sink
//! are never called while the lock is held. No async runtime – Tauri calls the engine from `spawn_blocking`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use molecp_core::models::ServerEntry;
use serde::Serialize;

use crate::browser::{Browsers, OverwriteDecision, OverwritePrompt};
use crate::config::{EngineConfig, SessionStrategy, Tools};
use crate::drops::{Drop, DropNotice, DropNotify, Notices, PendingDrops, ReconnectLimiter};
use crate::events::{Event, EventSink};
use crate::hooks::AuthHooks;
use crate::hub::EventHub;
use crate::login_test::LoginTests;
use crate::mounts::{MountStatus, Mounts};
use crate::process::{lock, spawn_thread};
use crate::servers::{Catalog, View};
use crate::sessions::{SessionStatus, Sessions};
use crate::settings::Settings;
use crate::tunnels::{TunnelStatus, Tunnels};
use crate::uploads::{UploadStatus, Uploads};

/// All manager state behind the engine's lock.
#[derive(Debug)]
pub(crate) struct State {
    pub settings: Settings,
    pub catalog: Catalog,
    pub tunnels: Tunnels,
    pub sessions: Sessions,
    pub mounts: Mounts,
    pub browsers: Browsers,
    /// AI file access sessions (ADR 0037).
    pub files: crate::files::FileSessions,
    pub uploads: Uploads,
    pub tests: LoginTests,
    pub drops: Drops,
    /// The reconnect run after a network change (ADR 0071: the panel's progress banner); `None` = none runs.
    pub network_run: Option<NetworkRun>,
}

/// What a network change reconnects – module tunnel keys and mounted server ids, in the order they come back.
#[derive(Debug, Clone, Default)]
pub(crate) struct NetworkRun {
    pub generation: u64,
    pub tunnels: Vec<String>,
    pub mounts: Vec<String>,
    /// The run's thread still works (tear-down, the mounts one after another).
    pub running: bool,
}

/// Progress of the reconnect run after a network change (ADR 0071) – the panel's banner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkRunView {
    /// Tunnels and mounts that are up again.
    pub done: usize,
    pub failed: usize,
    pub total: usize,
    /// The tunnel key / server id that is coming up right now, if any.
    pub current: Option<String>,
}

impl State {
    pub fn view(&self) -> View<'_> {
        View::new(&self.catalog, &self.settings)
    }

    pub fn server(&self, id: &str) -> Option<ServerEntry> {
        self.catalog.selectable().find(|s| s.id == id).cloned()
    }
}

#[derive(Debug, Default)]
pub(crate) struct Drops {
    pub pending: PendingDrops,
    pub limiter: ReconnectLimiter,
    /// Shown in the UI until reconnected / dismissed (the macOS notification fallback has no click).
    pub notices: Notices,
    /// The last network change – only named in the message of drops that follow it (with "reconnect on network
    /// change" off nothing else handles them).
    pub network_changed_at: Option<Instant>,
}

/// Called with the server id when a tunnel is up.
pub type ConnectedListener = Arc<dyn Fn(&str) + Send + Sync>;

/// A follow-up that needs the engine after the lock is released.
pub(crate) type Later = Box<dyn FnOnce(&Arc<Engine>) + Send>;

/// Effects collected while the lock is held.
#[derive(Default)]
pub(crate) struct Fx {
    pub events: Vec<Event>,
    pub later: Vec<Later>,
    /// Module tunnels (`<server>+<module>`) and mounts (`<server>:mount`) that just came up – the recent list.
    pub used: Vec<String>,
}

impl Fx {
    pub fn status(&mut self, key: &str) {
        self.events.push(Event::Status { server: key.to_owned() });
    }

    pub fn log(&mut self, key: &str, channel: &str) {
        self.events.push(Event::Log {
            server: key.to_owned(),
            channel: channel.to_owned(),
        });
    }

    pub fn later(&mut self, f: impl FnOnce(&Arc<Engine>) + Send + 'static) {
        self.later.push(Box::new(f));
    }
}

/// The connection engine. Keep it in an `Arc`; all methods take `&self` and lock internally.
pub struct Engine {
    me: Weak<Engine>,
    pub(crate) cfg: EngineConfig,
    pub(crate) hooks: Arc<dyn AuthHooks>,
    hub: EventHub,
    st: Mutex<State>,
    key_present: AtomicBool,
    pub(crate) terminating: AtomicBool,
    /// Increased per network change and key removal; an older reconnect run stops when a newer one started.
    pub(crate) generation: AtomicU64,
    pub(crate) prompt: Mutex<Arc<dyn OverwritePrompt>>,
    notifier: Mutex<Option<Arc<dyn DropNotify>>>,
    connected_listeners: Mutex<Vec<ConnectedListener>>,
    used_listeners: Mutex<Vec<ConnectedListener>>,
    background: Mutex<Vec<Box<dyn std::any::Any + Send>>>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").field("cfg", &self.cfg).finish_non_exhaustive()
    }
}

/// Overwrite questions without a UI: skip existing files (never replace silently).
#[derive(Debug)]
struct SkipExisting;

impl OverwritePrompt for SkipExisting {
    fn ask(&self, _name: &str, _location: &str) -> OverwriteDecision {
        OverwriteDecision::Skip
    }
}

impl Engine {
    /// Creates the engine and its background loops (master socket check, mount table poll). Masters left from an
    /// earlier app run (`cm-*` sockets) are taken over as terminals (unknown use – kept).
    pub fn new(
        cfg: EngineConfig,
        settings: Settings,
        catalog: Catalog,
        hooks: Arc<dyn AuthHooks>,
        sink: Arc<dyn EventSink>,
    ) -> Arc<Self> {
        let sessions = Sessions::scan(&cfg.paths.dir);
        let engine = Arc::new_cyclic(|me| Self {
            me: me.clone(),
            hooks,
            hub: EventHub::new(sink),
            st: Mutex::new(State {
                settings,
                catalog,
                tunnels: Tunnels::default(),
                sessions,
                mounts: Mounts::default(),
                browsers: Browsers::default(),
                files: crate::files::FileSessions::default(),
                uploads: Uploads::default(),
                tests: LoginTests::default(),
                drops: Drops::default(),
                network_run: None,
            }),
            key_present: AtomicBool::new(true),
            terminating: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            prompt: Mutex::new(Arc::new(SkipExisting)),
            notifier: Mutex::new(None),
            connected_listeners: Mutex::new(Vec::new()),
            used_listeners: Mutex::new(Vec::new()),
            background: Mutex::new(Vec::new()),
            cfg,
        });
        let _ = std::fs::remove_dir_all(&engine.cfg.paths.drag_dir);
        engine.update(|st, _| Self::track_mounts(st));
        Self::start_polling(&engine);
        engine
    }

    fn start_polling(engine: &Arc<Self>) {
        let weak = Arc::downgrade(engine);
        let timings = engine.cfg.timings;
        spawn_thread("molecp-engine-poll", move || {
            let mut next_master = Instant::now() + timings.master_poll;
            let mut next_mount = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(100));
                let Some(engine) = weak.upgrade() else { return };
                let now = Instant::now();
                if now >= next_master {
                    engine.poll_masters();
                    next_master = now + timings.master_poll;
                }
                if now >= next_mount {
                    engine.poll_mounts();
                    next_mount = Instant::now() + timings.mount_poll;
                }
            }
        });
    }

    pub(crate) fn arc(&self) -> Option<Arc<Self>> {
        self.me.upgrade()
    }

    pub(crate) fn weak(&self) -> Weak<Self> {
        self.me.clone()
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.st)
    }

    /// Changes state under the lock; events and follow-ups run afterwards.
    pub(crate) fn update<R>(&self, f: impl FnOnce(&mut State, &mut Fx) -> R) -> R {
        let mut fx = Fx::default();
        let result = {
            let mut st = self.lock();
            f(&mut st, &mut fx)
        };
        self.apply(fx);
        result
    }

    pub(crate) fn apply(&self, fx: Fx) {
        for event in fx.events {
            self.hub.emit(event);
        }
        if !fx.used.is_empty() {
            let listeners: Vec<_> = lock(&self.used_listeners).clone();
            for entry in &fx.used {
                for l in &listeners {
                    l(entry);
                }
            }
        }
        if fx.later.is_empty() {
            return;
        }
        if let Some(me) = self.arc() {
            for f in fx.later {
                f(&me);
            }
        }
    }

    pub(crate) fn emit(&self, event: Event) {
        self.hub.emit(event);
    }

    pub(crate) fn alert(&self, title: &str, message: &str) {
        self.hub.emit(Event::Alert {
            title: title.to_owned(),
            message: message.to_owned(),
        });
    }

    // MARK: Settings, servers, wiring

    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    /// New settings (applied immediately – mount paths are tracked again).
    pub fn set_settings(&self, settings: Settings) {
        self.update(|st, fx| {
            st.settings = settings;
            Self::track_mounts(st);
            fx.events.push(Event::StateChanged);
        });
    }

    pub fn catalog(&self) -> Catalog {
        self.lock().catalog.clone()
    }

    /// connections.yaml (re)loaded: selections of removed servers are dropped, mount points tracked.
    pub fn set_catalog(&self, catalog: Catalog) {
        self.update(|st, fx| {
            catalog.prune_selection(&mut st.settings);
            st.catalog = catalog;
            Self::track_mounts(st);
            fx.events.push(Event::StateChanged);
        });
    }

    pub fn config(&self) -> &EngineConfig {
        &self.cfg
    }

    /// The UI's answer to "… already exists – replace?" during browser transfers (blocking call from the transfer
    /// thread). Default without UI: skip.
    pub fn set_overwrite_prompt(&self, prompt: Arc<dyn OverwritePrompt>) {
        *lock(&self.prompt) = prompt;
    }

    /// Where dropped-tunnel notifications go (default: none until [`Self::start_watchers`]).
    pub fn set_drop_notifier(&self, notifier: Arc<dyn DropNotify>) {
        *lock(&self.notifier) = Some(notifier);
    }

    /// Called (on an engine thread) whenever a tunnel is up – e.g. the data catalog update of `molecp-data`.
    pub fn on_tunnel_connected(&self, listener: ConnectedListener) {
        lock(&self.connected_listeners).push(listener);
    }

    /// Called (after the engine's lock is released) with `<server>+<module>` when a module tunnel is up and with
    /// `<server>:mount` when a mount is – the app keeps the panel's recent list (ADR 0071).
    pub fn on_used(&self, listener: ConnectedListener) {
        lock(&self.used_listeners).push(listener);
    }

    pub(crate) fn tunnel_connected(&self, id: &str) {
        let listeners: Vec<_> = lock(&self.connected_listeners).clone();
        for l in listeners {
            l(id);
        }
        if let Some(n) = lock(&self.notifier).clone() {
            n.clear(id);
        }
        let removed = self.update(|st, _| {
            let shown = &mut st.drops.notices.shown;
            let before = shown.len();
            shown.retain(|n| !n.notice.servers.iter().any(|s| s == id));
            before != shown.len()
        });
        if removed {
            self.emit(Event::StateChanged);
        }
    }

    /// Starts the OS watchers (security key, network), the log janitor and the platform notifier and keeps them
    /// for the engine's lifetime. The app calls this once after creating the engine.
    pub fn start_watchers(&self) {
        let mut background = lock(&self.background);
        if !background.is_empty() {
            return;
        }
        background.push(Box::new(crate::logs::LogJanitor::start(
            self.cfg.paths.dir.clone(),
            self.cfg.paths.log_dir(),
        )));
        let (plugged, removed) = (self.weak(), self.weak());
        let callbacks = molecp_platform::fido::KeyCallbacks {
            on_plugged: Some(Box::new(move || {
                if let Some(e) = plugged.upgrade() {
                    e.security_key_plugged();
                }
            })),
            on_removed: Some(Box::new(move || {
                if let Some(e) = removed.upgrade() {
                    e.security_key_removed();
                }
            })),
        };
        if let Ok(watcher) = molecp_platform::fido::SecurityKeyWatcher::start(callbacks) {
            self.key_present.store(watcher.is_present(), Ordering::Relaxed);
            background.push(Box::new(watcher));
        }
        let net = self.weak();
        if let Ok(watcher) = molecp_platform::net::NetworkWatcher::start(Box::new(move || {
            if let Some(e) = net.upgrade() {
                e.network_changed();
            }
        })) {
            background.push(Box::new(watcher));
        }
        drop(background);
        if lock(&self.notifier).is_none()
            && let Some(n) = crate::drops::PlatformDropNotify::new()
        {
            self.set_drop_notifier(Arc::new(n));
        }
    }

    // MARK: Derived

    /// Why connections cannot be started (connections.yaml broken, user missing, ssh without FIDO support), if any.
    pub fn connection_blocker(&self) -> Option<String> {
        let st = self.lock();
        self.blocker(&st)
    }

    pub(crate) fn blocker(&self, st: &State) -> Option<String> {
        st.view()
            .connection_blocker(self.cfg.tools.ssh_supports_security_keys())
    }

    pub(crate) fn tools(&self) -> &Tools {
        &self.cfg.tools
    }

    pub(crate) fn strategy(&self) -> SessionStrategy {
        self.cfg.strategy
    }

    /// The login to `alias` needs the security key and none is plugged in.
    pub(crate) fn key_missing(&self, st: &State, alias: &str) -> bool {
        !self.key_present.load(Ordering::Relaxed) && self.uses_security_key(st, alias)
    }

    pub(crate) fn uses_security_key(&self, st: &State, alias: &str) -> bool {
        st.view().uses_security_key(alias, &*self.cfg.is_security_key)
    }

    pub fn security_key_present(&self) -> bool {
        self.key_present.load(Ordering::Relaxed)
    }

    /// Initial key state when the app runs its own watcher instead of [`Self::start_watchers`].
    pub fn set_key_present(&self, present: bool) {
        self.key_present.store(present, Ordering::Relaxed);
    }

    /// Renders and writes `connections.conf` (0600, atomic) from the current settings – ADR 0003.
    pub(crate) fn write_config(&self, st: &State) -> Result<(), String> {
        let path = self.cfg.paths.config_file();
        let now = molecp_platform::time::unix_now();
        let text = st.view().connection_config(
            &molecp_platform::paths::tilde(&path),
            &molecp_platform::time::local_timestamp(now),
        );
        // the runtime folder may be a fixed name in `/tmp` (Linux without a runtime folder): only this user's own
        // folder – a swapped config would run any `ProxyCommand` (audit 2026-12-15)
        molecp_platform::fs::create_owned_private_dir(&self.cfg.paths.dir)
            .and_then(|()| molecp_platform::fs::write_private(&path, text.as_bytes()))
            .map_err(|e| format!("Could not write config: {e}"))
    }

    pub(crate) fn config_arg(&self) -> String {
        molecp_platform::paths::ssh_config_arg(&self.cfg.paths.config_file())
    }

    // MARK: Security key, network (key plugged / removed, network change)

    /// A FIDO key was plugged in: start the logins that waited for it – tunnels and mounts one after another,
    /// terminal masters.
    pub fn security_key_plugged(&self) {
        self.key_present.store(true, Ordering::Relaxed);
        self.update(|st, fx| self.tunnels_start_next(st, fx));
        self.mounts_start_waiting();
        self.sessions_start_waiting();
    }

    /// The last FIDO key was removed. Only when the identity is a security key and "Watch the security key" is on:
    /// lock secrets (`keyRemovalLock`, only with the timeout lock), and with `keyRemovalDisconnect` end everything
    /// that logs in with the key – browsers, tunnels (incl. queue), waiting logins, terminal and jump masters; masters
    /// with a mount on them only after the mount is gone (sshfs would reconnect at once with a PIN request).
    pub fn security_key_removed(&self) {
        self.key_present.store(false, Ordering::Relaxed);
        let (watch, lock_secrets, disconnect, required) = {
            let st = self.lock();
            let s = &st.settings;
            let required = st
                .view()
                .identity_file()
                .is_some_and(|f| (self.cfg.is_security_key)(&f));
            (
                s.key_removal_watch,
                s.key_removal_lock && s.secret_lock_enabled,
                s.key_removal_disconnect,
                required,
            )
        };
        if !watch || !required {
            return;
        }
        if lock_secrets {
            self.hooks.lock_now();
        }
        if !disconnect {
            return;
        }
        let st = self.lock();
        let uses_key: BTreeMap<String, bool> = all_aliases(&st)
            .into_iter()
            .map(|a| {
                let v = self.uses_security_key(&st, &a);
                (a, v)
            })
            .collect();
        let mount_uses_key: BTreeMap<String, bool> = st
            .catalog
            .selectable()
            .filter(|s| s.sftp.is_some())
            .map(|s| (s.id.clone(), self.uses_security_key(&st, &s.sftp_alias())))
            .collect();
        drop(st);
        self.end_connections(
            "Security key removed",
            move |alias| uses_key.get(alias).copied().unwrap_or(true),
            move |id| mount_uses_key.get(id).copied().unwrap_or(true),
        );
    }

    /// "Lock and Disconnect": ends every connection the way a pulled security key does, whatever it logged in with –
    /// also file browsers, logins in progress, waiting reconnects and jump masters. Nothing comes back on its own:
    /// dropped tunnels that waited for the unlock are forgotten too. The caller locks the secrets first.
    pub fn disconnect_everything(&self) {
        self.end_connections("Disconnected", |_| true, |_| true);
        self.update(|st, fx| {
            st.tunnels.forget_waiting_for_unlock();
            fx.events.push(Event::StateChanged);
        });
    }

    /// What of a connection is open right now: running or queued tunnels, a mount, logins of terminals and file browsers.
    pub fn open_parts(&self, id: &str) -> OpenParts {
        let st = self.lock();
        let aliases = server_aliases(&st, id);
        OpenParts {
            tunnels: st.catalog.server(id).map_or(0, |s| {
                s.tunnel_keys().iter().filter(|k| st.tunnels.is_active(k)).count()
            }),
            mount: !matches!(
                st.mounts.status(id),
                MountStatus::Unmounted | MountStatus::Failed { .. }
            ),
            logins: aliases
                .iter()
                .filter(|a| {
                    let status = st.sessions.status(a);
                    status == SessionStatus::Ready || status.in_progress()
                })
                .count(),
        }
    }

    /// Ends everything of one connection before it goes (merged into another one, ADR 0086) and waits for it – nothing may
    /// stay behind under a name the app no longer manages. Blocks (unmounting); others stay connected, except those that
    /// use it as their jump host. Returns whether everything ended.
    pub fn end_connection(&self, id: &str, reason: &'static str) -> bool {
        let (aliases, tunnels, jump) = {
            let st = self.lock();
            let Some(server) = st.catalog.server(id) else {
                return true;
            };
            let jump = st.catalog.jump_proxies().iter().any(|j| j.id == id);
            (server_aliases(&st, id), server.tunnel_keys(), jump)
        };
        let own = |a: &str| aliases.iter().any(|x| x == a);
        self.browsers_disconnect_all(reason, &own);
        self.files_close_all(&own);
        self.disconnect(id);
        self.sessions_cancel_logins(&own);
        // the mount table decides, not the status: a refused unmount (an open file) is only "failed" there
        let mounted = || {
            let path = self.lock().mounts.tracked_path(id);
            path.is_some_and(|p: std::path::PathBuf| molecp_platform::mounts::is_mounted(&p))
        };
        // also while nothing is mounted: a waiting remount would mount it again
        if mounted() || self.mount_state(id) != MountStatus::Unmounted {
            self.unmount(id);
        }
        for _ in 0..100 {
            if !matches!(self.mount_state(id), MountStatus::Unmounting { .. }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // never under a living mount: sshfs would lose its master with the user's file open
        self.sessions_close_all(&own, mounted());
        if jump {
            self.sessions_exit_master(id);
        }
        for _ in 0..50 {
            if !tunnels.iter().any(|k| self.is_active(k)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let left = self.open_parts(id);
        left.tunnels == 0 && !left.mount && !mounted()
    }

    /// `key`: which host aliases / tunnel keys end, `mount`: which connections' mounts. Masters with a mount on them
    /// only after the mount is gone (sshfs would reconnect at once with a PIN request).
    fn end_connections(
        &self,
        reason: &'static str,
        key: impl Fn(&str) -> bool + Send + 'static,
        mount: impl Fn(&str) -> bool + Send + 'static,
    ) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let jumps: Vec<String> = {
            let st = self.lock();
            st.catalog.jump_proxies().iter().map(|s| s.id.clone()).collect()
        };
        self.browsers_disconnect_all(reason, &key);
        self.files_close_all(&key);
        self.tunnels_disconnect_all(&key);
        self.sessions_cancel_logins(&key);
        let busy_masters = self.lock().mounts.masters_in_use();
        self.sessions_close_all(&|a: &str| key(a) && !busy_masters.contains(a), false);
        for jump in jumps.iter().filter(|j| key(j)) {
            self.sessions_exit_master(jump);
        }
        let Some(me) = self.arc() else { return };
        spawn_thread("molecp-disconnect", move || {
            me.mounts_tear_down_all(reason, &mount);
            me.sessions_close_all(&key, false);
        });
    }

    /// After a network change every ssh connection is dead: disconnect browsers, end jump masters, restart logins
    /// in progress; with "reconnect" on, close terminal masters (masters with a mount only after the mount is torn
    /// down), tear mounts down and rebuild active tunnels, then the mounts one after another. A newer change (or key
    /// removal) stops an older run (generation counter).
    pub fn network_changed(&self) {
        self.lock().drops.network_changed_at = Some(Instant::now());
        self.browsers_disconnect_all("Network changed", &|_| true);
        self.files_close_all(&|_| true);
        let (jumps, reconnect) = {
            let st = self.lock();
            (
                st.catalog
                    .jump_proxies()
                    .iter()
                    .map(|s| s.id.clone())
                    .collect::<Vec<_>>(),
                st.settings.reconnect_on_network_change,
            )
        };
        for jump in &jumps {
            self.sessions_exit_master(jump);
        }
        self.sessions_restart_connecting();
        if !reconnect {
            self.sessions_close_all(&|_| true, false);
            return;
        }
        let busy_masters = self.lock().mounts.masters_in_use();
        self.sessions_close_all(&|a: &str| !busy_masters.contains(a), false);
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let (active, mounted, mount_masters) = {
            let st = self.lock();
            // the module tunnels that run – reconnected one by one, not the whole server (ADR 0033)
            let active: Vec<String> = st
                .catalog
                .selectable()
                .flat_map(ServerEntry::tunnel_keys)
                .filter(|key| st.tunnels.is_active(key))
                .collect();
            let mounted: Vec<String> = st
                .catalog
                .selectable()
                .filter(|s| s.sftp.is_some() && st.mounts.status(&s.id) == MountStatus::Mounted)
                .map(|s| s.id.clone())
                .collect();
            let masters: Vec<String> = mounted.iter().filter_map(|id| st.mounts.master_of(id)).collect();
            (active, mounted, masters)
        };
        if !active.is_empty() {
            self.tunnels_disconnect_all(&|_| true);
        }
        {
            let mut st = self.lock();
            st.network_run = (!active.is_empty() || !mounted.is_empty()).then(|| NetworkRun {
                generation,
                tunnels: active.clone(),
                mounts: mounted.clone(),
                running: true,
            });
        }
        let Some(me) = self.arc() else { return };
        spawn_thread("molecp-network-change", move || {
            me.network_run_thread(generation, &active, mounted, &mount_masters);
        });
    }

    /// The network change's reconnect run: mounts torn down, tunnels started again, mounts one after another.
    fn network_run_thread(&self, generation: u64, active: &[String], mounted: Vec<String>, mount_masters: &[String]) {
        let remount: Vec<String> = mounted
            .into_iter()
            .filter(|id| self.mounts_tear_down(id, "Network changed"))
            .collect();
        self.sessions_close_all(&|a: &str| mount_masters.iter().any(|m| m == a), false);
        for _ in 0..50 {
            if !active.iter().any(|id| self.is_active(id)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if self.generation.load(Ordering::SeqCst) != generation {
            return; // another change – that run takes over
        }
        for id in active {
            self.connect(id);
        }
        for id in &remount {
            if self.generation.load(Ordering::SeqCst) != generation {
                return;
            }
            self.mount(id);
            self.mounts_wait_until_settled(id, Duration::from_secs(120));
        }
        self.update(|st, fx| {
            if let Some(run) = st.network_run.as_mut().filter(|r| r.generation == generation) {
                run.running = false;
                fx.events.push(Event::StateChanged);
            }
        });
    }

    /// Progress of the reconnect run after a network change (ADR 0071); `None` once everything settled.
    pub fn network_run(&self) -> Option<NetworkRunView> {
        let st = self.lock();
        let run = st.network_run.as_ref()?;
        let mut view = NetworkRunView {
            done: 0,
            failed: 0,
            total: run.tunnels.len() + run.mounts.len(),
            current: None,
        };
        let mut pending = false;
        for key in &run.tunnels {
            match st.tunnels.status(key) {
                TunnelStatus::Connected => view.done += 1,
                TunnelStatus::Failed { .. } => view.failed += 1,
                TunnelStatus::Idle => pending |= run.running,
                _ => {
                    pending = true;
                    if view.current.is_none() {
                        view.current = Some(key.clone());
                    }
                }
            }
        }
        for id in &run.mounts {
            match st.mounts.status(id) {
                MountStatus::Mounted => view.done += 1,
                MountStatus::Failed { .. } => view.failed += 1,
                MountStatus::Unmounted => pending |= run.running,
                _ => {
                    pending = true;
                    if view.current.is_none() {
                        view.current = Some(id.clone());
                    }
                }
            }
        }
        pending.then_some(view)
    }

    /// "Stop" in the panel's banner (ADR 0071): the run ends – tunnels and mounts still coming up are stopped, the
    /// ones already back stay.
    pub fn network_run_stop(&self) {
        let Some(run) = self.update(|st, fx| {
            fx.events.push(Event::StateChanged);
            st.network_run.take()
        }) else {
            return;
        };
        // a newer generation makes the run's thread stop before the next mount
        let _ =
            self.generation
                .compare_exchange(run.generation, run.generation + 1, Ordering::SeqCst, Ordering::SeqCst);
        for key in &run.tunnels {
            if !matches!(
                self.tunnel_state(key),
                TunnelStatus::Connected | TunnelStatus::Failed { .. }
            ) {
                self.disconnect(key);
            }
        }
        for id in &run.mounts {
            let status = self.lock().mounts.status(id);
            if !matches!(
                status,
                MountStatus::Mounted | MountStatus::Unmounted | MountStatus::Failed { .. }
            ) {
                self.unmount(id);
            }
        }
    }

    // MARK: Dropped tunnels (automatic reconnect, ADR 0020)

    /// `generation`: the network generation when the tunnel's end was noted. Reading it here would be too late – this
    /// runs after the status became visible, and a network change handled in between (it reconnects the tunnels
    /// itself) would be taken for older than the drop (seen 2026-11-27 as a test that failed under load).
    pub(crate) fn tunnel_dropped(&self, drop: Drop, generation: u64) {
        let first = self.lock().drops.pending.add(drop);
        if !first {
            return;
        }
        let Some(me) = self.arc() else { return };
        let delay = self.cfg.timings.drop_delay;
        spawn_thread("molecp-drop", move || {
            std::thread::sleep(delay);
            me.handle_drops(generation);
        });
    }

    fn handle_drops(&self, generation: u64) {
        let drops = self.lock().drops.pending.take();
        if generation != self.generation.load(Ordering::SeqCst) {
            return; // the network-change reconnect takes over
        }
        let unlocked = self.hooks.secrets_unlocked();
        let (reconnect, added, notify) = self.update(|st, fx| {
            let mut reconnect = Vec::new();
            let mut down = Vec::new();
            let mut reason = String::new();
            let blocked = self.blocker(st).is_some();
            for drop in drops {
                let id = drop.key.as_str();
                if st.tunnels.is_active(id) || st.server(molecp_core::models::server_of(id)).is_none() {
                    continue;
                }
                let TunnelStatus::Failed { message, hint } = st.tunnels.status(id) else {
                    continue;
                };
                let alone = st.settings.auto_reconnect_tunnels && !self.uses_security_key(st, id) && !blocked;
                if alone && !unlocked {
                    st.tunnels.wait_for_unlock(id);
                    fx.events.push(Event::StateChanged);
                }
                if alone && unlocked && st.drops.limiter.allow(id, Instant::now()) {
                    reconnect.push(drop.key);
                } else {
                    reason = hint.map_or(message.clone(), |h| format!("{message} – {h}"));
                    down.push(drop);
                }
            }
            (
                reconnect,
                Self::note_drops(st, fx, down, &reason),
                st.settings.notify_tunnel_drop,
            )
        });
        for id in &reconnect {
            self.connect(id);
        }
        let Some(added) = added.filter(|_| notify) else { return };
        if let Some(n) = lock(&self.notifier).clone() {
            for id in &added.replaced {
                n.clear(id);
            }
            let weak = self.weak();
            n.show(
                &added.notice,
                Arc::new(move |ids| {
                    if let Some(e) = weak.upgrade() {
                        e.reconnect(&ids);
                    }
                }),
            );
        }
    }

    /// Records the tunnels that stay down as one notice and names what they share in their rows.
    fn note_drops(st: &mut State, fx: &mut Fx, down: Vec<Drop>, reason: &str) -> Option<crate::drops::Added> {
        let now = Instant::now();
        let State { drops, tunnels, .. } = st;
        let network_changed = drops
            .network_changed_at
            .is_some_and(|at| now.saturating_duration_since(at) <= crate::drops::NETWORK_CHANGE_NEARBY);
        let added = drops.notices.add(down, reason, network_changed, now, |id| {
            matches!(tunnels.status(id), TunnelStatus::Failed { .. })
        })?;
        if let Some(hint) = &added.row_hint {
            for id in &added.notice.servers {
                tunnels.explain_drop(fx, id, hint);
            }
        }
        fx.events.push(Event::StateChanged);
        Some(added)
    }

    /// Click on a drop notice: reconnect these servers (the ones not active again).
    pub fn reconnect(&self, ids: &[String]) {
        for id in ids {
            if !self.is_active(id) {
                self.connect(id);
            }
        }
        self.dismiss_drop_notices(ids);
    }

    pub fn dismiss_drop_notices(&self, ids: &[String]) {
        self.update(|st, fx| {
            st.drops
                .notices
                .shown
                .retain(|n| !n.notice.servers.iter().any(|s| ids.contains(s)));
            fx.events.push(Event::StateChanged);
        });
    }

    /// The app quits: end tunnels (they would stay as orphans), disconnect browsers, remove dragged files.
    /// Masters and mounts stay (`ControlPersist`, sshfs outlive the app on purpose).
    pub fn terminate_all(&self) {
        self.terminating.store(true, Ordering::SeqCst);
        self.browsers_disconnect_all_quietly("App quits");
        self.files_close_all(&|_| true);
        self.tunnels_terminate_all();
        let _ = std::fs::remove_dir_all(&self.cfg.paths.drag_dir);
        let _ = std::fs::remove_dir_all(self.files_temp_dir());
    }

    // MARK: Snapshot

    /// Everything the UI shows about connections. Cheap (no file system calls on mount points, no processes).
    pub fn snapshot(&self) -> Snapshot {
        let touch_notices = self.hooks.touch_notices();
        let st = self.lock();
        let view = st.view();
        let servers = st
            .catalog
            .selectable()
            .map(|s| {
                let forwards = s
                    .forwards
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let key = s.tunnel_key(i).unwrap_or_default();
                        ForwardInfo {
                            label: f.label(),
                            target: f.target.clone(),
                            local_port: view.forward_port(s, i).and_then(|p| u16::try_from(p).ok()),
                            engine: f.engine().map(|e| e.as_str().to_owned()),
                            tunnel: st.tunnels.status(&key),
                            note: st.tunnels.note(&key),
                            has_log: st.tunnels.has_log(&key) || self.cfg.paths.tunnel_log(&key).exists(),
                            key,
                        }
                    })
                    .collect();
                let sftp_alias = s.sftp.as_ref().map(|_| s.sftp_alias());
                ServerStatus {
                    id: s.id.clone(),
                    tunnel: st.tunnels.status(&s.id),
                    forwards,
                    terminal: st.sessions.status(&s.id),
                    terminal_ready: st.sessions.terminal_ready(&s.id)
                        || sftp_alias.as_deref().is_some_and(|a| st.sessions.terminal_ready(a)),
                    terminal_failed: st.sessions.failed_terminal(&s.id),
                    mount: s.sftp.as_ref().map(|_| st.mounts.status(&s.id)),
                    mount_reconnecting: st.mounts.is_remounting(&s.id),
                    mount_retry_at: st.mounts.remount_next_at(&s.id),
                    mount_path: s
                        .sftp
                        .as_ref()
                        .and_then(|_| view.mount_path(s))
                        .map(|p| p.to_string_lossy().into()),
                    upload: st.uploads.status(&s.id),
                    browser: st.browsers.state_for_alias(&s.id),
                    sftp_browser: sftp_alias.as_deref().and_then(|a| st.browsers.state_for_alias(a)),
                    module_browsers: s
                        .file_modules
                        .iter()
                        .filter_map(|m| {
                            let name = m.name.as_ref()?;
                            let state = st.browsers.state_for_alias(&s.file_module_alias(name))?;
                            Some((name.clone(), state))
                        })
                        .collect(),
                    logs: LogAvailability {
                        tunnel: st.tunnels.has_log(&s.id)
                            || s.tunnel_keys().iter().any(|k| self.cfg.paths.tunnel_log(k).exists()),
                        session: self.cfg.paths.session_log(&s.id).exists(),
                        mount: self.cfg.paths.mount_log(&s.id).exists() || st.mounts.has_log(&s.id),
                        upload: self.cfg.paths.upload_log(&s.id).exists(),
                    },
                    notes: FailureNotes {
                        tunnel: st.tunnels.note(&s.id),
                        terminal: st.sessions.marks.note(&s.id),
                        mount: st.mounts.marks.note(&s.id),
                    },
                }
            })
            .collect();
        let sessions = st.sessions.all();
        Snapshot {
            servers,
            sessions,
            browsers: st.browsers.infos(),
            touch_notices,
            connection_blocker: self.blocker(&st),
            mount_blocker: self.mount_blocker(&st),
            drop_notices: st.drops.notices.shown.iter().map(|n| n.notice.clone()).collect(),
            waiting_for_unlock: st.tunnels.waiting_for_unlock(),
            security_key_present: self.key_present.load(Ordering::Relaxed),
            security_key_used: st
                .catalog
                .selectable()
                .filter(|s| st.settings.connect_servers.contains(&s.id))
                .any(|s| self.uses_security_key(&st, &s.id)),
            active_tunnels: st.tunnels.active_count(),
            mounted: st.mounts.mounted_count(),
        }
    }

    // MARK: Read-only API for other crates (molecp-data)

    pub fn tunnel_state(&self, id: &str) -> TunnelStatus {
        self.lock().tunnels.status(id)
    }

    pub fn mount_state(&self, id: &str) -> MountStatus {
        self.lock().mounts.status(id)
    }

    /// Tunnel running or queued.
    pub fn is_active(&self, id: &str) -> bool {
        self.lock().tunnels.is_active(id)
    }

    /// Local port of forward `index` of server `id` (`None` = off / unknown).
    pub fn forward_port(&self, id: &str, index: usize) -> Option<u16> {
        let st = self.lock();
        let server = st.catalog.server(id)?;
        st.view()
            .forward_port(server, index)
            .and_then(|p| u16::try_from(p).ok())
    }
}

/// What of a connection is open ([`Engine::open_parts`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenParts {
    pub tunnels: usize,
    pub mount: bool,
    pub logins: usize,
}

/// The host aliases of one connection – exact names, never a prefix (`a-files` may be a connection of its own).
fn server_aliases(st: &State, id: &str) -> Vec<String> {
    let Some(server) = st.catalog.server(id) else {
        return Vec::new();
    };
    let mut list = server.names.clone();
    list.extend(server.sftp.as_ref().map(|_| server.sftp_alias()));
    list.extend(server.file_modules.iter().map(|m| server.file_module_alias(m.key())));
    list
}

/// Every host alias the managers may see (servers, jump hosts, `-sftp` endpoints).
fn all_aliases(st: &State) -> Vec<String> {
    let mut list: Vec<String> = st
        .catalog
        .servers
        .iter()
        .flat_map(|s| s.names.iter().cloned())
        .collect();
    list.extend(
        st.catalog
            .servers
            .iter()
            .filter(|s| s.sftp.is_some())
            .map(ServerEntry::sftp_alias),
    );
    // files modules with a personal login (ADR 0048)
    list.extend(
        st.catalog
            .servers
            .iter()
            .flat_map(|s| s.file_modules.iter().map(|m| s.file_module_alias(m.key()))),
    );
    list
}

/// UI state of all connections.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub servers: Vec<ServerStatus>,
    /// Master connections per host alias (terminal sessions, shared by mounts and browsers).
    pub sessions: Vec<SessionInfo>,
    pub browsers: Vec<crate::browser::BrowserInfo>,
    pub touch_notices: Vec<String>,
    pub connection_blocker: Option<String>,
    pub mount_blocker: Option<String>,
    pub drop_notices: Vec<DropNotice>,
    /// Dropped module tunnels that only wait for the saved values to be unlocked (they would have reconnected on
    /// their own otherwise) – ADR 0071 addendum 2026-12-22.
    pub waiting_for_unlock: Vec<String>,
    pub security_key_present: bool,
    /// A connection ticked for Connect logs in with a security key (its own key or its jump host's) – the panel shows
    /// whether one is plugged in only then (ADR 0071).
    pub security_key_used: bool,
    pub active_tunnels: usize,
    pub mounted: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub id: String,
    pub tunnel: TunnelStatus,
    pub forwards: Vec<ForwardInfo>,
    /// Master of the server's own login.
    pub terminal: SessionStatus,
    /// A terminal was opened on a ready master of the server or its SFTP endpoint (terminal icon).
    pub terminal_ready: bool,
    /// The last terminal login failed (message in `terminal`).
    pub terminal_failed: bool,
    /// `None` = no mount module.
    pub mount: Option<MountStatus>,
    /// The mount is being mounted again after a lost connection (Cancel stops it).
    pub mount_reconnecting: bool,
    /// Unix seconds of the next automatic mount attempt while the remount waits (countdown in the UI).
    pub mount_retry_at: Option<i64>,
    pub mount_path: Option<String>,
    pub upload: Option<UploadStatus>,
    /// Browser over the server's own login (green transfer button while ready).
    pub browser: Option<crate::browser::BrowserState>,
    /// Browser over the SFTP endpoint.
    pub sftp_browser: Option<crate::browser::BrowserState>,
    /// Browsers of named files modules (ADR 0048): module name → state (only while connecting or ready).
    pub module_browsers: BTreeMap<String, crate::browser::BrowserState>,
    pub logs: LogAvailability,
    /// Grey notes of faded failures (`failures`): tunnel (the first module with one), terminal login, mount.
    pub notes: FailureNotes,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureNotes {
    pub tunnel: Option<String>,
    pub terminal: Option<String>,
    pub mount: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardInfo {
    pub label: String,
    pub target: String,
    pub local_port: Option<u16>,
    /// `mysql` / `postgresql` for database forwards.
    pub engine: Option<String>,
    /// Tunnel key `<server>+<module>` (ADR 0033) and its own state.
    pub key: String,
    pub tunnel: TunnelStatus,
    /// The grey note of a faded failure (`failures`).
    pub note: Option<String>,
    pub has_log: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub alias: String,
    pub status: SessionStatus,
    pub terminal: bool,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)]
pub struct LogAvailability {
    pub tunnel: bool,
    pub session: bool,
    pub mount: bool,
    pub upload: bool,
}
