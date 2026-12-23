//! Favorites as work spaces (ADR 0074): one click starts every member from top to bottom and opens the windows the
//! user chose. The run lives here, not in the web view – it also works from the tray and while every window is hidden.
//! The order of steps and windows is decided in `molecp_catalog::favorite_run` (pure).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use molecp_catalog::favorite_run::{Run, Step, StepState};
use molecp_catalog::favorites::{self as fav, FavoriteGroup, FilesMember, OpenWindows, Part};
use molecp_core::models::{FILES_MODULE_KEY, FileModuleEntry, MOUNT_MODULE_KEY, ServerEntry, TERMINAL_MODULE_KEY};
use molecp_engine::Snapshot;
use molecp_engine::browser::{BrowserState, BrowserTarget};
use molecp_engine::events::Event;
use molecp_engine::mounts::MountStatus;
use molecp_engine::servers::View;
use molecp_engine::sessions::SessionStatus;
use molecp_engine::tunnels::TunnelStatus;
use serde::Serialize;
use tauri::{Emitter as _, Manager as _};

use super::overview::{AiSourceView, ai_sources};
use super::{CmdResult, ai, check_blocker, state_changed, windows};
use crate::core::AppCore;

/// How often a run looks at its steps (the engine's events cannot call back into the engine).
const POLL: Duration = Duration::from_millis(250);
const GONE: &str = "This favorite no longer exists";

// MARK: Members

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// `source`: the database's id in the Data tab; `web`: it has an address for the browser.
    Tunnel {
        index: usize,
        source: Option<String>,
        web: bool,
    },
    Mount,
    Terminal,
    Files(BrowserTarget),
    Ai(String),
}

/// One thing a favorite can start: a module of a connection that is not switched off on this device (ADR 0053).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Module {
    server: String,
    entry: String,
    target: Target,
    /// Can start now (a tunnel with a local port, a mount while sshfs is there).
    ready: bool,
}

impl Module {
    fn has_window(&self) -> bool {
        match &self.target {
            Target::Tunnel { source, web, .. } => source.is_some() || *web,
            Target::Ai(_) => false,
            Target::Mount | Target::Terminal | Target::Files(_) => true,
        }
    }
}

fn modules_of(view: &View, server: &ServerEntry, mounts: bool, ai: &[(String, AiSourceView)]) -> Vec<Module> {
    let module = |entry: String, target: Target, ready: bool| Module {
        server: server.id.clone(),
        entry,
        target,
        ready,
    };
    let mut list = Vec::new();
    let sources = server.database_sources();
    for (index, forward) in server.forwards.iter().enumerate() {
        let off = forward.name.as_deref().is_some_and(|n| view.module_off(server, n));
        let Some(key) = server.tunnel_key(index).filter(|_| forward.sqlite.is_none() && !off) else {
            continue;
        };
        let target = Target::Tunnel {
            index,
            source: sources.iter().find(|s| s.forward == index).map(|s| s.id.clone()),
            web: forward.open.is_some(),
        };
        list.push(module(key, target, view.forward_port(server, index).is_some()));
    }
    let mount = server.sftp.is_some() && !view.module_off(server, MOUNT_MODULE_KEY);
    if mount {
        list.push(module(fav::entry(&server.id, Part::Mount), Target::Mount, mounts));
    }
    if server.terminal && !view.module_off(server, TERMINAL_MODULE_KEY) {
        list.push(module(fav::entry(&server.id, Part::Terminal), Target::Terminal, true));
    }
    let mut files = |member: FilesMember, target: BrowserTarget| {
        list.push(module(
            fav::files_entry(&server.id, member),
            Target::Files(target),
            true,
        ));
    };
    if server.files.browser_start().is_some() && !view.module_off(server, FILES_MODULE_KEY) {
        files(
            FilesMember::Own,
            BrowserTarget::Files(FileModuleEntry::UNNAMED.to_owned()),
        );
    }
    for m in server.file_modules.iter().filter(|m| !m.scp) {
        if let Some(name) = m.name.as_deref().filter(|_| !view.module_off(server, &m.device_key())) {
            files(FilesMember::Module(name), BrowserTarget::Files(name.to_owned()));
        }
    }
    if mount {
        files(FilesMember::Endpoint, BrowserTarget::Mount);
    }
    for (_, a) in ai.iter().filter(|(id, _)| *id == server.id) {
        list.push(module(a.entry.clone(), Target::Ai(a.id.clone()), true));
    }
    list
}

/// Modules of the connection an entry belongs to.
fn connection_modules(core: &AppCore, server: &str) -> CmdResult<Vec<Module>> {
    let entry = super::server(core, server)?;
    let (catalog, settings) = (core.catalog(), core.settings());
    Ok(modules_of(
        &View::new(&catalog, &settings),
        &entry,
        true,
        &ai_sources(core),
    ))
}

/// The members that can start, in order – broader entries as the modules they stand for.
fn members_of(core: &AppCore, group: &FavoriteGroup, snapshot: &Snapshot) -> Vec<Module> {
    let (catalog, settings) = (core.catalog(), core.settings());
    let view = View::new(&catalog, &settings);
    let sources = ai_sources(core);
    let mut list: Vec<Module> = Vec::new();
    for entry in &group.server_ids {
        let id = fav::member(entry).0;
        let Some(server) = catalog.selectable().find(|s| s.id == id) else {
            continue;
        };
        for m in modules_of(&view, server, snapshot.mount_blocker.is_none(), &sources) {
            if m.ready && (m.entry == *entry || fav::covers(entry, &m.entry)) && !list.contains(&m) {
                list.push(m);
            }
        }
    }
    list
}

fn find(core: &AppCore, group_id: &str) -> CmdResult<FavoriteGroup> {
    core.settings()
        .favorite_groups
        .into_iter()
        .find(|g| g.id == group_id)
        .ok_or_else(|| GONE.to_owned())
}

/// Changes one favorite and returns it.
fn edit(core: &AppCore, group_id: &str, mut change: impl FnMut(&mut FavoriteGroup)) -> CmdResult<FavoriteGroup> {
    find(core, group_id)?;
    let settings = core.update_settings(|s| {
        if let Some(g) = s.favorite_groups.iter_mut().find(|g| g.id == group_id) {
            change(g);
        }
    });
    settings
        .favorite_groups
        .into_iter()
        .find(|g| g.id == group_id)
        .ok_or_else(|| GONE.to_owned())
}

/// Adds an entry or changes its place / window. The entry must name something the connection has now.
pub fn put(
    core: &AppCore,
    group_id: &str,
    entry: &str,
    open: Option<bool>,
    index: Option<usize>,
) -> CmdResult<FavoriteGroup> {
    let modules = connection_modules(core, fav::member(entry).0)?;
    let known =
        fav::member(entry).0 == entry || modules.iter().any(|m| m.entry == entry || fav::covers(entry, &m.entry));
    if !known && !find(core, group_id)?.server_ids.iter().any(|e| e == entry) {
        return Err(format!(
            "“{}” is not there any more – reload the connections",
            entry.escape_debug()
        ));
    }
    let window = modules.iter().any(|m| m.entry == entry && m.has_window());
    let parts: Vec<String> = modules.into_iter().map(|m| m.entry).collect();
    edit(core, group_id, |g| {
        fav::put(g, entry, &parts, open.map(|o| o && window), index);
    })
}

/// Takes an entry out – also one of a connection that no longer exists.
pub fn remove(core: &AppCore, group_id: &str, entry: &str) -> CmdResult<FavoriteGroup> {
    let parts: Vec<String> = connection_modules(core, fav::member(entry).0)
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.entry)
        .collect();
    edit(core, group_id, |g| fav::remove(g, entry, &parts))
}

/// The entries in a new order (every entry once).
pub fn order(core: &AppCore, group_id: &str, entries: &[String]) -> CmdResult<FavoriteGroup> {
    let mut result = Ok(());
    let group = edit(core, group_id, |g| {
        result = molecp_core::order::reorder(&mut g.server_ids, entries, String::as_str);
    })?;
    result.map(|()| group)
}

pub fn set_windows(core: &AppCore, group_id: &str, windows: OpenWindows) -> CmdResult<FavoriteGroup> {
    edit(core, group_id, |g| g.open_windows = windows)
}

pub fn duplicate(core: &AppCore, group_id: &str) -> CmdResult<FavoriteGroup> {
    find(core, group_id)?;
    let new_id = molecp_platform::ids::new_uuid();
    core.update_settings(|s| super::personal::edit_groups(s, |g| fav::duplicate(g, group_id, &new_id)));
    find(core, &new_id)
}

// MARK: Runs

#[derive(Debug, Default)]
struct RunState {
    cancelled: AtomicBool,
    /// Entries that have not started yet.
    waiting: Mutex<Vec<String>>,
}

/// The favorites that are starting right now (`AppCore::favorite_runs`).
#[derive(Debug, Default)]
pub struct Runs(Mutex<HashMap<String, Arc<RunState>>>);

/// A starting favorite as the UI shows it: these entries wait for their turn.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunView {
    pub group: String,
    pub waiting: Vec<String>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Runs {
    /// `None`: this favorite is starting already.
    fn begin(&self, group: &str) -> Option<Arc<RunState>> {
        let mut runs = lock(&self.0);
        if runs.contains_key(group) {
            return None;
        }
        let run = Arc::new(RunState::default());
        runs.insert(group.to_owned(), Arc::clone(&run));
        Some(run)
    }

    fn end(&self, group: &str, run: &Arc<RunState>) {
        let mut runs = lock(&self.0);
        if runs.get(group).is_some_and(|r| Arc::ptr_eq(r, run)) {
            runs.remove(group);
        }
    }

    fn cancel(&self, group: &str) {
        if let Some(run) = lock(&self.0).remove(group) {
            run.cancelled.store(true, Ordering::SeqCst);
        }
    }

    /// End everything, lock and disconnect, key removed: nothing may start afterwards.
    pub fn cancel_all(&self) {
        for (_, run) in lock(&self.0).drain() {
            run.cancelled.store(true, Ordering::SeqCst);
        }
    }

    pub fn views(&self) -> Vec<RunView> {
        let mut list: Vec<RunView> = lock(&self.0)
            .iter()
            .map(|(group, run)| RunView {
                group: group.clone(),
                waiting: lock(&run.waiting).clone(),
            })
            .collect();
        list.sort_by(|a, b| a.group.cmp(&b.group));
        list
    }
}

fn step_state(core: &AppCore, snapshot: &Snapshot, m: &Module) -> StepState {
    let Some(status) = snapshot.servers.iter().find(|s| s.id == m.server) else {
        return StepState::Down;
    };
    match &m.target {
        Target::Tunnel { .. } => match status.forwards.iter().find(|f| f.key == m.entry).map(|f| &f.tunnel) {
            Some(TunnelStatus::Queued | TunnelStatus::Connecting { .. }) => StepState::Busy,
            Some(TunnelStatus::WaitingForKey) => StepState::WaitingForKey,
            Some(TunnelStatus::Connected) => StepState::Up,
            Some(TunnelStatus::Failed { .. }) => StepState::Failed,
            Some(TunnelStatus::Idle) | None => StepState::Down,
        },
        Target::Mount => match &status.mount {
            Some(MountStatus::Mounting { .. }) => StepState::Busy,
            Some(MountStatus::WaitingForKey) => StepState::WaitingForKey,
            Some(MountStatus::Mounted) => StepState::Up,
            Some(MountStatus::Failed { .. }) => StepState::Failed,
            Some(MountStatus::Unmounted | MountStatus::Unmounting { .. }) | None => StepState::Down,
        },
        Target::Terminal => {
            // the login may be a mount's or a browser's: only one a terminal asked for counts
            let asked = snapshot.sessions.iter().any(|s| s.alias == m.server && s.terminal);
            match &status.terminal {
                _ if status.terminal_ready => StepState::Up,
                SessionStatus::Failed { .. } if status.terminal_failed => StepState::Failed,
                SessionStatus::Connecting { .. } if asked => StepState::Busy,
                SessionStatus::WaitingForKey if asked => StepState::WaitingForKey,
                _ => StepState::Down,
            }
        }
        Target::Files(target) => {
            let state = match target {
                BrowserTarget::Mount => status.sftp_browser.as_ref(),
                BrowserTarget::Files(name) if name == FileModuleEntry::UNNAMED => status.browser.as_ref(),
                BrowserTarget::Files(name) => status.module_browsers.get(name),
            };
            match state {
                Some(BrowserState::Connecting { .. }) => StepState::Busy,
                Some(BrowserState::Ready) => StepState::Up,
                Some(BrowserState::Idle | BrowserState::Disconnected { .. }) | None => StepState::Down,
            }
        }
        Target::Ai(id) => {
            if core.ai_busy().contains_key(id) {
                StepState::Busy
            } else if ai_sources(core).iter().any(|(_, a)| &a.id == id && a.is_open()) {
                StepState::Up
            } else {
                StepState::Down
            }
        }
    }
}

fn step_states(core: &AppCore, modules: &[Module]) -> Vec<StepState> {
    let snapshot = core.engine.snapshot();
    modules.iter().map(|m| step_state(core, &snapshot, m)).collect()
}

fn alert(core: &AppCore, title: String, message: String) {
    let _ = core.app.emit("engine", Event::Alert { title, message });
}

/// Logs one step in – its window comes later.
fn start_step(core: &AppCore, group: &str, m: &Module) {
    match &m.target {
        Target::Tunnel { .. } => core.engine.connect(&m.entry),
        Target::Mount => core.engine.mount(&m.server),
        Target::Terminal => core.engine.login_terminal(&m.server),
        Target::Files(target) => {
            let _ = core.engine.open_browser_target(&m.server, target);
        }
        Target::Ai(id) => {
            // blocks until the source is open: off the run's thread, marked first so the next look sees it busy
            if !core.claim_ai_busy(id, "Logging in…") {
                return;
            }
            let (app, id, group) = (core.app.clone(), id.clone(), group.to_owned());
            std::thread::spawn(move || {
                let Some(core) = app.try_state::<AppCore>() else { return };
                if let Err(message) = ai::access_claimed(&core, &id) {
                    alert(&core, format!("AI access of “{group}” failed"), message);
                }
            });
        }
    }
}

/// The window of a step that is up.
fn open_window(core: &AppCore, m: &Module) -> CmdResult<()> {
    match &m.target {
        Target::Tunnel {
            source: Some(source), ..
        } => {
            let data = core
                .app
                .try_state::<crate::commands::data::Data>()
                .ok_or("The app is still starting")?;
            windows::hide_panel(&core.app);
            crate::commands::data::windows::show_source(&data.0, source).map_err(|e| e.message)
        }
        Target::Tunnel { index, web: true, .. } => super::open_forward(core, &m.server, *index),
        Target::Tunnel { .. } | Target::Ai(_) => Ok(()),
        Target::Mount => {
            core.engine.open_in_finder(&m.server);
            Ok(())
        }
        Target::Terminal => {
            core.engine.open_terminal(&m.server);
            Ok(())
        }
        Target::Files(target) => {
            let (server, sftp) = match target {
                BrowserTarget::Mount => (m.server.clone(), true),
                BrowserTarget::Files(name) if name == FileModuleEntry::UNNAMED => (m.server.clone(), false),
                BrowserTarget::Files(name) => (
                    format!("{}{}{name}", m.server, molecp_core::models::TUNNEL_SEPARATOR),
                    false,
                ),
            };
            windows::open_browser(&core.app, core, &server, sftp)
        }
    }
}

fn open_windows<'a>(core: &AppCore, group: &str, modules: impl Iterator<Item = &'a Module>) {
    let errors: Vec<String> = modules
        .filter_map(|m| open_window(core, m).err().map(|e| format!("{}: {e}", m.server)))
        .collect();
    if !errors.is_empty() {
        alert(
            core,
            format!("Could not open every window of “{group}”"),
            errors.join("\n"),
        );
    }
}

fn waiting_entries(plan: &Run, modules: &[Module]) -> Vec<String> {
    plan.waiting().iter().map(|i| modules[*i].entry.clone()).collect()
}

/// Starts every member that is not up and opens the windows (`OpenWindows`). `rest`: only the windows of what was not
/// up yet. A favorite that is starting already is left alone; one that is up completely only shows its windows –
/// whatever `OpenWindows` says, that click has no other use.
pub fn start(core: &AppCore, group_id: &str, rest: bool) -> CmdResult<()> {
    check_blocker(core)?;
    let group = find(core, group_id)?;
    let modules = members_of(core, &group, &core.engine.snapshot());
    let steps: Vec<Step> = modules
        .iter()
        .map(|m| Step {
            tunnel: matches!(m.target, Target::Tunnel { .. }),
            opens: m.has_window() && group.opens(&m.entry),
        })
        .collect();
    let states = step_states(core, &modules);
    if !rest && states.iter().all(|s| *s == StepState::Up) {
        let opening = modules.iter().zip(&steps).filter(|(_, s)| s.opens);
        open_windows(core, &group.name, opening.map(|(m, _)| m));
        return Ok(());
    }
    for m in &modules {
        if matches!(m.target, Target::Tunnel { .. }) {
            core.user_uses(&m.entry); // also one an AI assistant had opened (ADR 0076)
        }
    }
    let mut plan = Run::new(&steps, &states, group.open_windows, rest);
    let Some(run) = core.favorite_runs.begin(group_id) else {
        return Ok(());
    };
    *lock(&run.waiting) = waiting_entries(&plan, &modules);
    let app = core.app.clone();
    std::thread::spawn(move || {
        let Some(core) = app.try_state::<AppCore>() else { return };
        let had_key = core.engine.snapshot().security_key_present;
        loop {
            let tick = plan.tick(&step_states(&core, &modules));
            if had_key && !core.engine.snapshot().security_key_present {
                // key pulled out = everything ends (`security_key_removed`) – nothing starts after it
                core.favorite_runs.cancel_all();
            }
            if run.cancelled.load(Ordering::SeqCst) {
                break;
            }
            for i in &tick.start {
                start_step(&core, &group.name, &modules[*i]);
            }
            if !tick.start.is_empty() {
                *lock(&run.waiting) = waiting_entries(&plan, &modules);
                state_changed(&core);
            }
            open_windows(&core, &group.name, tick.open.iter().map(|i| &modules[*i]));
            if tick.done {
                break;
            }
            std::thread::sleep(POLL);
        }
        core.favorite_runs.end(&group.id, &run);
        state_changed(&core);
    });
    Ok(())
}

/// Opens (or brings back) the windows of what is up: the favorite's own ones, or the one of `entry`.
pub fn show(core: &AppCore, group_id: &str, entry: Option<&str>) -> CmdResult<()> {
    let group = find(core, group_id)?;
    let snapshot = core.engine.snapshot();
    let up: Vec<Module> = members_of(core, &group, &snapshot)
        .into_iter()
        .filter(|m| entry.map_or_else(|| group.opens(&m.entry), |e| m.entry == e))
        .filter(|m| step_state(core, &snapshot, m) == StepState::Up)
        .collect();
    if entry.is_some() && up.is_empty() {
        return Err("Not connected any more".to_owned());
    }
    open_windows(core, &group.name, up.iter());
    Ok(())
}

/// Connects or ends one member (its row in the tile's list).
pub fn switch(core: &AppCore, group_id: &str, entry: &str, on: bool) -> CmdResult<()> {
    let group = find(core, group_id)?;
    let snapshot = core.engine.snapshot();
    let member = members_of(core, &group, &snapshot)
        .into_iter()
        .find(|m| m.entry == entry)
        .ok_or("This module is not there any more – reload the connections")?;
    if on {
        check_blocker(core)?;
        start_step(core, &group.name, &member);
        return Ok(());
    }
    stop_step(core, &member, step_state(core, &snapshot, &member))
}

fn stop_step(core: &AppCore, m: &Module, state: StepState) -> CmdResult<()> {
    match &m.target {
        Target::Tunnel { .. } => core.engine.disconnect(&m.entry),
        Target::Mount => core.engine.unmount(&m.server),
        Target::Terminal => core.engine.close_terminal(&m.server),
        Target::Files(target) => {
            let server = super::server(core, &m.server)?;
            let key = target.key(&server);
            let window = super::browser::window_label(&key);
            if core.app.get_webview_window(&window).is_some() {
                // the window stays (ADR 0074) and offers Reconnect
                core.engine.browser_disconnect(&key, "Disconnected");
            } else {
                core.engine.close_browser(&key);
            }
        }
        // a running AI login ends on its own
        Target::Ai(id) if state == StepState::Up => return ai::end_access(core, std::slice::from_ref(id)),
        Target::Ai(_) => {}
    }
    Ok(())
}

/// Last member first: ending the running login would otherwise start the one waiting behind it.
fn stop(core: &AppCore, group: &FavoriteGroup, ends: impl Fn(StepState) -> bool) -> CmdResult<()> {
    core.favorite_runs.cancel(&group.id);
    let snapshot = core.engine.snapshot();
    let mut result = Ok(());
    for m in members_of(core, group, &snapshot).iter().rev() {
        let state = step_state(core, &snapshot, m);
        if ends(state) {
            result = result.and(stop_step(core, m, state));
        }
    }
    state_changed(core);
    result
}

/// "Cancel" while it starts: the logins still to come stop, what is up stays.
pub fn cancel(core: &AppCore, group_id: &str) -> CmdResult<()> {
    let pending = |s| matches!(s, StepState::Busy | StepState::WaitingForKey);
    stop(core, &find(core, group_id)?, pending)
}

/// "End connections": tunnels, mounts, logins and AI access of the favorite – its windows stay open.
pub fn end(core: &AppCore, group_id: &str) -> CmdResult<()> {
    let running = |s| matches!(s, StepState::Busy | StepState::WaitingForKey | StepState::Up);
    stop(core, &find(core, group_id)?, running)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use molecp_engine::servers::Catalog;
    use molecp_engine::settings::Settings;

    #[test]
    fn modules_a_favorite_can_start() {
        let catalog = Catalog {
            servers: molecp_core::connections::servers_of(
                "- name: s1\n  group: dep\n  host: h\n  modules:\n    - type: terminal\n\
                 \x20   - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33001\n      target: /x.sock\n\
                 \x20   - type: forward\n      name: web\n      local-port: 48001\n      target: 127.0.0.1:80\n      open: http://127.0.0.1:48001/\n\
                 \x20   - type: files\n    - type: files\n      name: docs\n      path: /docs\n\
                 \x20   - type: mount\n      path: /data\n      mount: data\n",
            )
            .unwrap(),
            ..Catalog::default()
        };
        let mut settings = Settings::with_default_login("u", "");
        let entries = |settings: &Settings, mounts: bool| -> Vec<(String, bool, bool)> {
            modules_of(&View::new(&catalog, settings), &catalog.servers[0], mounts, &[])
                .into_iter()
                .map(|m| (m.entry.clone(), m.ready, m.has_window()))
                .collect()
        };
        let all = |list: &[&str]| list.iter().map(|e| ((*e).to_owned(), true, true)).collect::<Vec<_>>();
        assert_eq!(
            entries(&settings, true),
            all(&[
                "s1+mysql",
                "s1+web",
                "s1:mount",
                "s1:terminal",
                "s1:files",
                "s1:files/docs",
                "s1:files/mount"
            ])
        );
        assert!(entries(&settings, false).contains(&("s1:mount".to_owned(), false, true)));
        // switched off on this device (ADR 0053): not startable by a favorite either
        for key in [":terminal", ":files", ":mount", "docs", "mysql"] {
            settings.disabled_modules.insert(format!("s1/{key}"));
        }
        settings.port_overrides.insert("s1#1".into(), 0);
        assert_eq!(entries(&settings, true), [("s1+web".to_owned(), false, true)]);
    }

    #[test]
    fn one_run_per_favorite() {
        let runs = Runs::default();
        let first = runs.begin("a").unwrap();
        assert!(runs.begin("a").is_none());
        runs.begin("b").unwrap();
        *lock(&first.waiting) = vec!["s:terminal".into()];
        assert_eq!(runs.views()[0].waiting, ["s:terminal"]);
        runs.cancel("a");
        assert!(first.cancelled.load(Ordering::SeqCst));
        let second = runs.begin("a").unwrap();
        runs.end("a", &first);
        assert_eq!(runs.views().len(), 2, "a cancelled run does not end the next one");
        runs.end("a", &second);
        runs.cancel_all();
        assert!(runs.views().is_empty());
    }
}
