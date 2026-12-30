//! Commands: Connect tab, panel, tray actions, tunnels, terminals, mounts, uploads, file browser, logs, favorites, windows.
//!
//! Every command validates its input again (server ids must exist, names pass `SFTPPath.isSafeName`, ports
//! 1–65535) and returns user-facing errors (cause + next step). Engine work runs in `spawn_blocking` (async
//! commands) – never on the main thread, and dialogs (delete confirmation, native panels) never block it either.
//! Nothing here returns a secret.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use molecp_catalog::favorites as fav;
use molecp_core::models::ServerEntry;
use molecp_engine::events::Event;
use molecp_engine::mounts::MountStatus;
use molecp_engine::servers::View;
use molecp_engine::settings::FavoriteGroup;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter as _, Listener as _, Manager as _};
use tauri_plugin_clipboard_manager::ClipboardExt as _;
use tauri_plugin_dialog::DialogExt as _;
use tauri_plugin_opener::OpenerExt as _;

use super::Handler;
use crate::core::AppCore;

pub mod ai;
pub mod browser;
pub mod diagnostics;
pub mod favorites;
pub mod known_hosts;
pub mod overview;
pub mod personal;
pub mod topology;
pub mod windows;

use browser::BrowserRef;

type CmdResult<T> = Result<T, String>;

/// Command names handled by this module (must match `tauri::generate_handler!` below).
pub const COMMANDS: &[&str] = &[
    // app / windows
    "open_settings",
    "open_setup",
    "open_host_key_pin",
    "mount_folder_open",
    "database_test",
    "open_database_login",
    "open_browser",
    "set_file_module_settings",
    "quit_app",
    "panel_set_height",
    "copy_text",
    "forward_open",
    "diagnostics_copy",
    "open_project_page",
    "update_state",
    "update_check_now",
    "open_update",
    "open_update_window",
    "update_popup_get",
    "update_popup_set",
    // overview
    "overview",
    "connect_topology",
    "tunnel_connect",
    "tunnel_disconnect",
    "tunnels_connect",
    "tunnels_disconnect_all",
    "network_run_stop",
    "group_connect",
    "group_disconnect",
    "group_cancel",
    "group_show",
    "group_switch",
    "ai_access",
    "ai_end_access",
    "ai_end_all",
    "ai_end_connection",
    "ai_block",
    "ai_ask_again",
    "end_everything",
    "lock_and_disconnect",
    "unlock_and_reconnect",
    "terminal_open",
    "terminal_close",
    "terminals_close_all",
    "mount",
    "unmount",
    "unmount_all",
    "failures_seen",
    "failures_dismiss",
    "mount_open_folder",
    "upload_choose",
    "upload_paths",
    "activate_first_search_result",
    "set_port",
    "reset_port",
    "set_sftp_user",
    "set_identity",
    "set_mount_text",
    "reset_sftp",
    "set_connect",
    "set_module",
    "log_read",
    "lock_now",
    "known_hosts_remove",
    // favorites
    "favorite_create",
    "favorite_rename",
    "favorite_delete",
    "favorite_order",
    "favorite_put",
    "favorite_remove",
    "favorite_entries_order",
    "favorite_windows",
    "favorite_duplicate",
    // file browser
    "browser_state",
    "browser_connect",
    "browser_disconnect",
    "browser_navigate",
    "browser_up",
    "browser_back",
    "browser_refresh",
    "browser_open",
    "browser_upload_choose",
    "browser_upload_paths",
    "browser_download",
    "browser_rename",
    "browser_mkdir",
    "browser_delete",
    "browser_copy_to",
    "browser_cancel",
    "browser_dismiss_message",
    "browser_reveal",
    "browser_drag_begin",
    "browser_drag_end",
    "browser_drag_drop",
    "browser_set_selection",
];

pub fn handler() -> Handler {
    Box::new(tauri::generate_handler![
        open_settings,
        open_setup,
        open_host_key_pin,
        mount_folder_open,
        database_test,
        open_database_login,
        open_browser,
        set_file_module_settings,
        quit_app,
        panel_set_height,
        copy_text,
        forward_open,
        diagnostics_copy,
        open_project_page,
        update_state,
        update_check_now,
        open_update,
        open_update_window,
        update_popup_get,
        update_popup_set,
        overview,
        connect_topology,
        tunnel_connect,
        tunnel_disconnect,
        tunnels_connect,
        tunnels_disconnect_all,
        network_run_stop,
        group_connect,
        group_disconnect,
        group_cancel,
        group_show,
        group_switch,
        ai_access,
        ai_end_access,
        ai_end_all,
        ai_end_connection,
        ai_block,
        ai_ask_again,
        end_everything,
        lock_and_disconnect,
        unlock_and_reconnect,
        terminal_open,
        terminal_close,
        terminals_close_all,
        mount,
        unmount,
        unmount_all,
        failures_seen,
        failures_dismiss,
        mount_open_folder,
        upload_choose,
        upload_paths,
        activate_first_search_result,
        set_port,
        reset_port,
        set_sftp_user,
        set_identity,
        set_mount_text,
        reset_sftp,
        set_connect,
        set_module,
        log_read,
        lock_now,
        known_hosts_remove,
        favorite_create,
        favorite_rename,
        favorite_delete,
        favorite_order,
        favorite_put,
        favorite_remove,
        favorite_entries_order,
        favorite_windows,
        favorite_duplicate,
        browser_state,
        browser_connect,
        browser_disconnect,
        browser_navigate,
        browser_up,
        browser_back,
        browser_refresh,
        browser_open,
        browser_upload_choose,
        browser_upload_paths,
        browser_download,
        browser_rename,
        browser_mkdir,
        browser_delete,
        browser_copy_to,
        browser_cancel,
        browser_dismiss_message,
        browser_reveal,
        browser_drag_begin,
        browser_drag_end,
        browser_drag_drop,
        browser_set_selection,
    ])
}

/// State of this module (managed by Tauri).
#[derive(Debug, Default)]
pub struct ConnectState {
    /// Selected names per browser key (`browser_set_selection`) – counts for the copy targets / panel.
    selections: Mutex<HashMap<String, Vec<String>>>,
    /// Drag between file browsers (server to server).
    drag: Mutex<DragState>,
}

/// Items dragged out of a file browser. Nothing is downloaded while dragging: a drop into another file browser
/// copies them like "Copy to" (temp folder only during that copy); a drop anywhere else does nothing. Dragging to
/// Finder / the file manager is not offered – files would land on the disk unnoticed (seen with the first Rust
/// builds, which downloaded on drag start); "Download…" is the explicit way.
#[derive(Debug, Clone)]
struct InternalDrag {
    source_key: String,
    names: Vec<String>,
}

#[derive(Debug, Default)]
struct DragState {
    /// Started (`browser_drag_begin`), not dropped yet.
    pending: Option<InternalDrag>,
    /// Dropped into this window (label) – recorded from the window event on the main thread, before the source's
    /// `dragend` can clear `pending`, and taken by that window's `browser_drag_drop`.
    dropped: Option<(String, InternalDrag)>,
}

/// A drop without file paths (an in-app drag, the web view itself gets no drop events from Tauri) landed in the
/// window `label`. Called from `main.rs` for every window – a drop outside a file browser just ends the drag.
pub fn note_internal_drop(app: &AppHandle, label: &str) {
    let Some(state) = app.try_state::<ConnectState>() else {
        return;
    };
    let mut drag = state.drag.lock().unwrap_or_else(PoisonError::into_inner);
    drag.dropped = drag.pending.take().map(|d| (label.to_owned(), d));
}

/// Called once in `setup` after `AppCore` is managed.
pub fn init(app: &AppHandle) {
    app.manage(ConnectState::default());
    // The engine reports browser changes as `status { server: "browser:<key>" }` / `status { server: "<id>-sftp" }`;
    // a browser window listens for its server id (BrowserView.vue). Re-send those under the server id too. Each
    // re-sent id is shorter (prefix/suffix removed), so this never loops; the engine throttles the originals.
    let handle = app.clone();
    app.listen("engine", move |event| {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(event.payload()) else {
            return;
        };
        if value.get("kind").and_then(serde_json::Value::as_str) != Some("status") {
            return;
        }
        let Some(server) = value.get("server").and_then(serde_json::Value::as_str) else {
            return;
        };
        for id in browser_event_aliases(server) {
            let _ = handle.emit("engine", Event::Status { server: id });
        }
    });
}

/// Server ids a browser status event must also be announced under (`browser:x-sftp` → `x-sftp`, `x`). A named files
/// module's browser (`browser:x-files-logs`, ADR 0048) is also announced as `x+logs` – the `server` its window
/// was opened with. Ids may contain `-files-` themselves; an extra name nobody listens to is harmless.
fn browser_event_aliases(server: &str) -> Vec<String> {
    const MARK: &str = "-files-";
    let mut out = Vec::new();
    let key = server.strip_prefix("browser:");
    if let Some(key) = key {
        out.push(key.to_owned());
        for (at, _) in key.match_indices(MARK) {
            let (id, name) = (&key[..at], &key[at + MARK.len()..]);
            if !id.is_empty() && !name.is_empty() {
                out.push(format!("{id}{}{name}", molecp_core::models::TUNNEL_SEPARATOR));
            }
        }
    }
    if let Some(id) = key.unwrap_or(server).strip_suffix("-sftp")
        && !id.is_empty()
    {
        out.push(id.to_owned());
    }
    out
}

/// Runs `f` with the app core on a blocking worker thread (engine calls may wait for locks, ssh or the network).
async fn blocking<T, F>(app: AppHandle, f: F) -> CmdResult<T>
where
    T: Send + 'static,
    F: FnOnce(&AppCore) -> CmdResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let core = app
            .try_state::<AppCore>()
            .ok_or_else(|| "The app is still starting – try again.".to_owned())?;
        f(&core)
    })
    .await
    .map_err(|e| format!("Internal error: {e}"))?
}

/// A server of the Connect tab (no jump host) by id.
/// A connection by name – a module tunnel key `<server>+<module>` (ADR 0033) names its server; the module must exist.
fn server(core: &AppCore, id: &str) -> CmdResult<ServerEntry> {
    let entry = server_by_name(core, molecp_core::models::server_of(id))?;
    if molecp_core::models::split_tunnel_key(id).is_some() && entry.forward_of_key(id).is_none() {
        return Err(format!(
            "Unknown module “{}” – reload the connections",
            id.escape_debug()
        ));
    }
    Ok(entry)
}

fn server_by_name(core: &AppCore, id: &str) -> CmdResult<ServerEntry> {
    core.catalog()
        .selectable()
        .find(|s| s.id == id)
        .cloned()
        .ok_or_else(|| format!("Unknown server “{}” – reload the connections", id.escape_debug()))
}

fn servers(core: &AppCore, ids: &[String]) -> CmdResult<Vec<ServerEntry>> {
    ids.iter().map(|id| server(core, id)).collect()
}

/// Connections cannot start while connections.yaml / user / ssh are broken – say why instead of doing nothing.
fn check_blocker(core: &AppCore) -> CmdResult<()> {
    match core.engine.connection_blocker() {
        Some(b) => Err(format!("{b} – fix it in Settings first")),
        None => Ok(()),
    }
}

fn mount_status(core: &AppCore, id: &str) -> Option<MountStatus> {
    core.engine
        .snapshot()
        .servers
        .into_iter()
        .find(|s| s.id == id)
        .and_then(|s| s.mount)
}

fn state_changed(core: &AppCore) {
    let _ = core.app.emit("engine", Event::StateChanged);
}

// MARK: Actions shared with the tray

/// One click on a server (panel search Return, tray group item): the tunnel if it has one, else the mount.
pub fn toggle_server(core: &AppCore, id: &str) -> CmdResult<()> {
    let entry = server(core, id)?;
    let has_tunnel = {
        let (catalog, settings) = (core.catalog(), core.settings());
        View::new(&catalog, &settings).has_tunnel(&entry)
    };
    if has_tunnel {
        if core.engine.is_active(id) {
            core.engine.disconnect(id);
        } else {
            check_blocker(core)?;
            core.user_uses(id);
            core.engine.connect(id);
        }
    } else if entry.sftp.is_some() {
        match mount_status(core, id) {
            Some(MountStatus::Mounted) => core.engine.unmount(id),
            None | Some(MountStatus::Unmounted | MountStatus::Failed { .. }) => {
                check_blocker(core)?;
                core.engine.mount(id);
            }
            Some(_) => {} // busy – the row shows it
        }
    }
    Ok(())
}

fn unmount_everything(core: &AppCore) {
    for s in core.engine.snapshot().servers {
        if s.mount.is_some_and(|m| m != MountStatus::Unmounted) {
            core.engine.unmount(&s.id);
        }
    }
}

fn close_terminals(core: &AppCore) {
    for s in core.engine.snapshot().servers.iter().filter(|s| s.terminal_ready) {
        core.engine.close_terminal(&s.id);
    }
}

/// "End everything" of the panel's Running now and the tray menus (ADR 0071 addendum 2026-12-22): tunnels, mounts,
/// terminals and AI access – file browser windows stay, like with the four single actions.
pub fn end_all(core: &AppCore) {
    core.favorite_runs.cancel_all();
    core.engine.disconnect_all();
    unmount_everything(core);
    close_terminals(core);
    ai::end_all(core);
}

/// Unlocks the saved values and reconnects the dropped tunnels that waited for it (ADR 0071 addendum 2026-12-22).
/// Blocks for the prompt – never on the main thread. An error = not unlocked, nothing was reconnected.
pub fn unlock_waiting(core: &AppCore) -> CmdResult<()> {
    let waiting = core.engine.snapshot().waiting_for_unlock;
    let names = waiting
        .iter()
        .map(|id| id.replacen(molecp_core::models::TUNNEL_SEPARATOR, " · ", 1))
        .collect::<Vec<_>>()
        .join(", ");
    core.auth.unlock_saved_values(&if names.is_empty() {
        "Unlock your saved passwords, passphrases and PINs".to_owned()
    } else {
        format!("Reconnect {names}")
    })?;
    core.engine.reconnect(&waiting);
    state_changed(core);
    Ok(())
}

/// Lock in the tray menus and the panel.
pub fn lock(core: &AppCore) {
    core.auth.lock_now();
    state_changed(core);
}

/// "Lock and Disconnect" of the panel, the Connect page and the tray menus: like pulling the security key, but for
/// every connection whatever it logs in with – and AI access, else an assistant would ask for a new login at once.
pub fn lock_disconnect(core: &AppCore) {
    core.favorite_runs.cancel_all();
    core.auth.lock_now();
    ai::end_all(core);
    core.engine.disconnect_everything();
    state_changed(core);
}

/// Quit from the panel / tray: tunnels end with the app, masters and mounts stay (ADR 0009/0020).
pub fn quit(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(core) = app.try_state::<AppCore>() {
            core.shutdown();
        }
        app.exit(0);
    });
}

// MARK: App / windows

#[tauri::command]
async fn open_settings(app: AppHandle, tab: Option<String>) -> CmdResult<()> {
    windows::open_settings(&app, tab.as_deref())
}

/// Settings → General → "Run Setup Again".
#[tauri::command]
async fn open_setup(app: AppHandle) -> CmdResult<()> {
    windows::open_setup(&app)
}

/// A refused host key / `known_hosts` conflict → the connection's host key field (the dialog window may call it).
#[tauri::command]
async fn open_host_key_pin(
    app: AppHandle,
    host: Option<String>,
    server: Option<String>,
    sftp: Option<bool>,
) -> CmdResult<()> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        windows::open_host_key_pin(&handle, host.as_deref(), server.as_deref(), sftp.unwrap_or(false))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Open in Connections" of a denied database login (ADR 0077); `source` = database source id.
#[tauri::command]
async fn open_database_login(app: AppHandle, source: String) -> CmdResult<()> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || windows::open_database_login(&handle, &source))
        .await
        .map_err(|e| e.to_string())?
}

/// "Test" of a saved database module in Connections (ADR 0052, `SQLite` first): connects the way the Data
/// tab does and counts the tables – the message names what is missing (sqlite3 on the server, the file, a login).
#[tauri::command]
async fn database_test(app: AppHandle, server: String, module: String) -> CmdResult<String> {
    let core = app.try_state::<AppCore>().ok_or("The app is still starting")?;
    let data = Arc::clone(&core.data);
    tauri::async_runtime::spawn_blocking(move || {
        let catalog = data.app.servers();
        let entry = catalog
            .database_servers()
            .find(|s| s.id == server)
            .ok_or_else(|| format!("Unknown connection “{}” – save it first", server.escape_debug()))?;
        let source = entry
            .database_sources()
            .into_iter()
            .find(|s| s.label == module)
            .ok_or_else(|| format!("No saved database module “{}” – save first", module.escape_debug()))?;
        // `process: auto`: ask the server again – the user may just have installed sqlite3 there
        molecp_data::sqlite::forget_choice(&source.id);
        let connection =
            molecp_data::db::database_connection(data.app.as_ref(), data.secrets.as_ref(), entry, &source, true)
                .map_err(|e| e.to_string())?;
        if source.sqlite.is_none()
            && molecp_data::db::source_state(data.app.as_ref(), &source) != molecp_data::TunnelStatus::Connected
        {
            return Err("Connect the module's tunnel first (Connect tab), then test again".to_owned());
        }
        let statement = match source.engine {
            molecp_core::models::DatabaseEngine::Sqlite => {
                "SELECT count(*) FROM sqlite_master WHERE type IN ('table', 'view')"
            }
            engine => molecp_data::db::probe_statement(engine),
        };
        let rows = connection.run_table(statement, None, 1)?;
        let count = rows
            .rows
            .first()
            .and_then(|r| r.first().cloned().flatten())
            .unwrap_or_default();
        let auto = source
            .sqlite
            .as_ref()
            .filter(|(_, f)| f.process == molecp_core::models::SqliteProcess::Auto && !entry.host.is_empty())
            .and_then(|_| molecp_data::sqlite::auto_choice(&source.id));
        Ok(match source.sqlite {
            Some(_) if auto.as_ref().is_some_and(|c| c.on_server) => format!(
                "Works – {count} tables and views (read on the server – chosen automatically, {})",
                auto.as_ref().map(|c| c.reason.as_str()).unwrap_or_default()
            ),
            Some((_, file)) if !entry.host.is_empty() && molecp_data::sqlite::reads_copy(&source.id, file.process) => {
                format!(
                    "Works – {count} tables and views (a copy read on this computer{}{})",
                    auto.as_ref()
                        .map(|c| format!(" – chosen automatically, {}", c.reason))
                        .unwrap_or_default(),
                    if file.cache_hours > 0 {
                        let plain = data.app.settings().sqlite_cache_plain.contains(&source.id);
                        format!(
                            ", cached {} h{}",
                            file.cache_hours,
                            if plain { ", not encrypted" } else { ", encrypted" }
                        )
                    } else {
                        String::new()
                    }
                )
            }
            Some(_) if entry.host.is_empty() => format!("Works – {count} tables and views (file on this computer)"),
            Some(_) => format!("Works – {count} tables and views (read on the server)"),
            None => "Works – the database answered".to_owned(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Settings → Network & Mounts → "Show in Finder": the mount folder itself (never a mount point below it – the Finder lists
/// them, the app does not touch them).
#[tauri::command]
async fn mount_folder_open(app: AppHandle) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt as _;
    let core = app.try_state::<AppCore>().ok_or("The app is still starting")?;
    let base = core.settings().mount_base;
    let path = molecp_platform::paths::expand_tilde(molecp_core::text::trim_blank(&base));
    if !path.is_dir() {
        return Err(format!(
            "{} does not exist yet – it is created with the first mount",
            path.display()
        ));
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| format!("Could not open {}: {e}", path.display()))
}

/// Settings → General → "GitHub": the project page in the system browser. The address is fixed here – the web view
/// never hands in a URL to open.
#[tauri::command]
async fn open_project_page(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core| {
        core.app
            .opener()
            .open_url(crate::commands::PROJECT_URL, None::<&str>)
            .map_err(|e| format!("Could not open the browser: {e}"))
    })
    .await
}

/// Update check (ADR 0057): the state Settings → General and the panel show; changes come as event `app-update`.
#[tauri::command]
fn update_state(app: AppHandle) -> Option<molecp_data::app_update::UpdateView> {
    app.try_state::<AppCore>().map(|core| core.app_update.view())
}

/// "Check Now" – also when the automatic check is off (the user asked; nothing else is sent than at the daily check).
#[tauri::command]
fn update_check_now(app: AppHandle) {
    if let Some(core) = app.try_state::<AppCore>() {
        core.app_update.request();
    }
}

/// Opens the download of the newer release (`download`) or its release page (`release`) in the browser. The URL
/// comes from the check's own state – the web view never hands one over.
#[tauri::command]
async fn open_update(app: AppHandle, target: String) -> CmdResult<()> {
    use molecp_data::app_update::Link;
    let link = match target.as_str() {
        "download" => Link::Download,
        "release" => Link::ReleasePage,
        _ => return Err(format!("Unknown link: {target}")),
    };
    blocking(app, move |core| {
        let url = core
            .app_update
            .link(link)
            .ok_or_else(|| "No newer version known – check again in Settings → General.".to_owned())?;
        core.app
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|e| format!("Could not open the browser: {e}"))
    })
    .await
}

/// The What's new window, opened by the user (panel link, Settings → General) – with focus.
#[tauri::command]
async fn open_update_window(app: AppHandle) -> CmdResult<()> {
    if !crate::commands::update_check_in_build() {
        return Err("This build has no update check.".to_owned());
    }
    let handle = app.clone();
    blocking(app, move |_| windows::open_update_window(&handle, true)).await
}

/// Is the What's new window at app start on (`updatePopup`)? The window shows its checkbox from it.
#[tauri::command]
fn update_popup_get(app: AppHandle) -> bool {
    app.try_state::<AppCore>()
        .is_none_or(|core| core.settings().update_popup)
}

/// The What's new window's "Don't show update notices in a popup" (and Settings → General): only this one setting –
/// the window may not call `settings_patch` (`UPDATE_COMMANDS` in main.rs).
#[tauri::command]
async fn update_popup_set(app: AppHandle, on: bool) -> CmdResult<()> {
    blocking(app, move |core| {
        core.update_settings(|s| s.update_popup = on);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn open_browser(app: AppHandle, server: String, sftp: bool) -> CmdResult<()> {
    let handle = app.clone();
    blocking(app, move |core| windows::open_browser(&handle, core, &server, sftp)).await
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    quit(&app);
}

#[tauri::command]
fn panel_set_height(app: AppHandle, height: f64) -> CmdResult<()> {
    windows::panel_set_height(&app, height)
}

#[tauri::command]
fn copy_text(app: AppHandle, text: String) -> CmdResult<()> {
    if text.len() > 16 * 1024 * 1024 {
        return Err("Too much text for the clipboard".to_owned());
    }
    app.clipboard()
        .write_text(text)
        .map_err(|e| format!("Could not copy to the clipboard: {e}"))
}

#[tauri::command]
async fn diagnostics_copy(app: AppHandle) -> CmdResult<String> {
    blocking(app, |core| {
        let text = diagnostics::collect(core);
        core.app
            .clipboard()
            .write_text(text)
            .map_err(|e| format!("Could not copy to the clipboard: {e}"))?;
        Ok("Copied – paste it into your support request".to_owned())
    })
    .await
}

// MARK: Overview, tunnels, terminals, mounts

#[tauri::command]
async fn overview(app: AppHandle) -> CmdResult<overview::Overview> {
    blocking(app, |core| Ok(overview::collect(core))).await
}

/// Connection map (plan `2026-12-connection-map.md`): the route of every login – status comes from `overview`.
#[tauri::command]
async fn connect_topology(app: AppHandle) -> CmdResult<topology::TopologyView> {
    blocking(app, |core| Ok(topology::collect(core))).await
}

#[tauri::command]
async fn tunnel_connect(app: AppHandle, server: String) -> CmdResult<()> {
    blocking(app, move |core| {
        self::server(core, &server)?;
        check_blocker(core)?;
        core.user_uses(&server);
        core.engine.connect(&server);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn tunnel_disconnect(app: AppHandle, server: String) -> CmdResult<()> {
    blocking(app, move |core| {
        self::server(core, &server)?;
        core.engine.disconnect(&server);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn tunnels_connect(app: AppHandle, servers: Vec<String>) -> CmdResult<()> {
    blocking(app, move |core| {
        self::servers(core, &servers)?;
        check_blocker(core)?;
        for server in &servers {
            core.user_uses(server);
        }
        core.engine.connect_all(&servers);
        Ok(())
    })
    .await
}

/// "Stop" in the panel's network banner (ADR 0071): what is still coming back after a network change stops.
#[tauri::command]
async fn network_run_stop(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core| {
        core.engine.network_run_stop();
        Ok(())
    })
    .await
}

#[tauri::command]
async fn tunnels_disconnect_all(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core| {
        core.favorite_runs.cancel_all();
        core.engine.disconnect_all();
        Ok(())
    })
    .await
}

#[tauri::command]
async fn group_connect(app: AppHandle, group: String, rest: Option<bool>) -> CmdResult<()> {
    blocking(app, move |core| favorites::start(core, &group, rest.unwrap_or(false))).await
}

#[tauri::command]
async fn group_disconnect(app: AppHandle, group: String) -> CmdResult<()> {
    blocking(app, move |core| favorites::end(core, &group)).await
}

/// "Cancel" of a starting favorite: what is up stays.
#[tauri::command]
async fn group_cancel(app: AppHandle, group: String) -> CmdResult<()> {
    blocking(app, move |core| favorites::cancel(core, &group)).await
}

/// Opens the windows of a favorite again, or the one of `entry`.
#[tauri::command]
async fn group_show(app: AppHandle, group: String, entry: Option<String>) -> CmdResult<()> {
    blocking(app, move |core| favorites::show(core, &group, entry.as_deref())).await
}

/// Connects / ends one member of a favorite.
#[tauri::command]
async fn group_switch(app: AppHandle, group: String, entry: String, on: bool) -> CmdResult<()> {
    blocking(app, move |core| favorites::switch(core, &group, &entry, on)).await
}

/// "Access" / "Access all" of AI sources in Connect and the menu bar (ADR 0066).
#[tauri::command]
async fn ai_access(app: AppHandle, ids: Vec<String>) -> CmdResult<()> {
    let ids = ai_ids(ids)?;
    blocking(app, move |core| ai::access(core, &ids)).await
}

#[tauri::command]
async fn ai_end_access(app: AppHandle, ids: Vec<String>) -> CmdResult<()> {
    let ids = ai_ids(ids)?;
    blocking(app, move |core| ai::end_access(core, &ids)).await
}

/// "End AI Access" of a connection (ADR 0076): assistants ask again; what they opened for a task is closed.
#[tauri::command]
async fn ai_end_connection(app: AppHandle, connection: String) -> CmdResult<()> {
    blocking(app, move |core| {
        let connection = known_connection(core, &connection)?;
        core.control_handler.end_ai_access(&connection);
        Ok(())
    })
    .await
}

/// "Block for AI Assistants" / "Allow Again" (ADR 0076) – this computer only.
#[tauri::command]
async fn ai_block(app: AppHandle, connection: String, blocked: bool) -> CmdResult<()> {
    blocking(app, move |core| {
        let connection = known_connection(core, &connection)?;
        core.control_handler.set_ai_blocked(&connection, blocked);
        state_changed(core);
        Ok(())
    })
    .await
}

/// "Let It Ask Again" on the Activity page (ADR 0087): the refusals of a connection are forgotten.
#[tauri::command]
async fn ai_ask_again(app: AppHandle, connection: String) -> CmdResult<()> {
    blocking(app, move |core| {
        let connection = known_connection(core, &connection)?;
        core.control_handler.let_ask_again(&connection);
        Ok(())
    })
    .await
}

/// The connection's name now: an entry of the Activity page may hold one it had before a merge, which stays as a further
/// name (ADR 0086).
fn known_connection(core: &AppCore, name: &str) -> CmdResult<String> {
    let catalog = core.catalog();
    let all = &catalog.file.connections;
    all.iter()
        .find(|c| c.name() == name)
        .or_else(|| all.iter().find(|c| c.names.iter().any(|n| n == name)))
        .map(|c| c.name().to_owned())
        .ok_or_else(|| format!("Unknown connection “{}”", name.escape_debug()))
}

#[tauri::command]
async fn ai_end_all(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core| {
        ai::end_all(core);
        Ok(())
    })
    .await
}

/// Source ids from the web view: a short list of plain ids (`log:…`, `files:…`).
fn ai_ids(ids: Vec<String>) -> CmdResult<Vec<String>> {
    if ids.is_empty() || ids.len() > 200 {
        return Err("No sources to access".into());
    }
    for id in &ids {
        if id.is_empty() || id.len() > 300 || molecp_core::text::has_control_characters(id) {
            return Err("Invalid source id".into());
        }
    }
    Ok(ids)
}

#[tauri::command]
async fn terminal_open(app: AppHandle, server: String) -> CmdResult<()> {
    blocking(app, move |core| {
        self::server(core, &server)?;
        check_blocker(core)?;
        core.engine.open_terminal(&server);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn terminal_close(app: AppHandle, server: String) -> CmdResult<()> {
    blocking(app, move |core| {
        self::server(core, &server)?;
        core.engine.close_terminal(&server);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn terminals_close_all(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core| {
        close_terminals(core);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn end_everything(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core| {
        end_all(core);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn lock_and_disconnect(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core| {
        lock_disconnect(core);
        Ok(())
    })
    .await
}

/// "Unlock" in the panel's Attention: tunnels that dropped while the saved values were locked come back.
#[tauri::command]
async fn unlock_and_reconnect(app: AppHandle) -> CmdResult<()> {
    blocking(app, unlock_waiting).await
}

#[tauri::command]
async fn mount(app: AppHandle, server: String) -> CmdResult<()> {
    blocking(app, move |core| {
        let entry = self::server(core, &server)?;
        if entry.sftp.is_none() {
            return Err(format!("{server} has no SFTP endpoint"));
        }
        check_blocker(core)?;
        core.engine.mount(&server);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn unmount(app: AppHandle, server: String) -> CmdResult<()> {
    blocking(app, move |core| {
        self::server(core, &server)?;
        core.engine.unmount(&server);
        Ok(())
    })
    .await
}

/// Connect or the panel shows the connections: failures on screen start their time to fade (`molecp_engine::failures`).
#[tauri::command]
async fn failures_seen(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core| {
        core.engine.failures_seen();
        Ok(())
    })
    .await
}

/// ✕ on a row (`server`) or "Clear Errors" (none): failures and grey notes go back to "not connected".
#[tauri::command]
async fn failures_dismiss(app: AppHandle, server: Option<String>) -> CmdResult<()> {
    blocking(app, move |core| {
        match server.as_deref() {
            Some(id) => {
                self::server(core, id)?;
                core.engine.failures_dismiss(molecp_engine::failures::Scope::Server(id));
            }
            None => core.engine.failures_dismiss(molecp_engine::failures::Scope::All),
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn unmount_all(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core| {
        unmount_everything(core);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn mount_open_folder(app: AppHandle, server: String) -> CmdResult<()> {
    blocking(app, move |core| {
        self::server(core, &server)?;
        core.engine.open_in_finder(&server);
        Ok(())
    })
    .await
}

/// Native open panel (in Rust – the web view never sees the file system), then upload to the mount path.
#[tauri::command]
async fn upload_choose(app: AppHandle, server: String) -> CmdResult<()> {
    blocking(app, move |core| {
        let entry = self::server(core, &server)?;
        let path = entry
            .sftp
            .as_ref()
            .map(|s| s.path.clone())
            .ok_or(format!("{server} has no SFTP endpoint"))?;
        check_blocker(core)?;
        let Some(files) = core
            .app
            .dialog()
            .file()
            .set_title(format!("Upload to {path} on {server}"))
            .blocking_pick_files()
        else {
            return Ok(()); // cancelled
        };
        let paths: Vec<PathBuf> = files.into_iter().filter_map(|f| f.into_path().ok()).collect();
        core.engine.upload(&server, paths);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn upload_paths(app: AppHandle, server: String, paths: Vec<String>) -> CmdResult<()> {
    blocking(app, move |core| {
        let entry = self::server(core, &server)?;
        if entry.sftp.is_none() {
            return Err(format!("{server} has no SFTP endpoint"));
        }
        let paths = browser::check_local_paths(&paths)?;
        check_blocker(core)?;
        core.engine.upload(&server, paths);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn activate_first_search_result(app: AppHandle, query: String) -> CmdResult<()> {
    if query.len() > 200 {
        return Err("Search text too long".to_owned());
    }
    blocking(app, move |core| {
        let first = core.catalog().search(&query).first().map(|s| s.id.clone());
        match first {
            Some(id) => toggle_server(core, &id),
            None => Ok(()),
        }
    })
    .await
}

// MARK: Personal values (ADR 0021)

/// "Open" of a forward module (ADR 0033): the URL comes from the loaded connections (checked there: http/https only),
/// never from the web view – a page can't make the app open anything else.
#[tauri::command]
async fn forward_open(app: AppHandle, server: String, index: usize) -> CmdResult<()> {
    blocking(app, move |core| open_forward(core, &server, index)).await
}

fn open_forward(core: &AppCore, server: &str, index: usize) -> CmdResult<()> {
    let entry = self::server(core, server)?;
    let url = entry
        .forwards
        .get(index)
        .and_then(|f| f.open.clone())
        .ok_or_else(|| format!("{server}: this forward has no address to open"))?;
    if !molecp_core::connections::is_web_url(&url) {
        return Err(format!("{server}: only http:// or https:// addresses are opened"));
    }
    core.app
        .opener()
        .open_url(url, None::<&str>)
        .map_err(|e| format!("Could not open the address: {e}"))
}

#[tauri::command]
async fn set_port(app: AppHandle, server: String, index: usize, text: String) -> CmdResult<()> {
    blocking(app, move |core| {
        let entry = self::server(core, &server)?;
        let change = personal::parse_port(&entry, index, &text)?;
        let key = entry.forward_key(index);
        core.update_settings(|s| personal::apply_port(s, &key, change));
        Ok(())
    })
    .await
}

#[tauri::command]
async fn reset_port(app: AppHandle, server: String, index: usize) -> CmdResult<()> {
    blocking(app, move |core| {
        let entry = self::server(core, &server)?;
        if index >= entry.forwards.len() {
            return Err(format!("{server} has no forward {}", index + 1));
        }
        let key = entry.forward_key(index);
        core.update_settings(|s| {
            s.port_overrides.remove(&key);
        });
        Ok(())
    })
    .await
}

#[tauri::command]
async fn set_sftp_user(app: AppHandle, server: String, text: String) -> CmdResult<()> {
    blocking(app, move |core| {
        let entry = self::server(core, &server)?;
        if entry.sftp.is_none() {
            return Err(format!("{server} has no SFTP endpoint"));
        }
        let user = personal::parse_sftp_user(&text)?;
        core.update_settings(|s| match &user {
            Some(u) => {
                s.sftp_user_overrides.insert(server.clone(), u.clone());
            }
            None => {
                s.sftp_user_overrides.remove(&server);
            }
        });
        Ok(())
    })
    .await
}

/// Personal SSH identity of a server (ADR 0030); `None` = connection login / default identity.
#[tauri::command]
async fn set_identity(app: AppHandle, server: String, identity: Option<String>) -> CmdResult<()> {
    blocking(app, move |core| {
        self::server(core, &server)?;
        if let Some(id) = &identity
            && !core.settings().ssh_identities.iter().any(|i| &i.id == id)
        {
            return Err("Unknown identity".to_owned());
        }
        core.update_settings(|s| match &identity {
            Some(id) => {
                s.identity_assignments.insert(server.clone(), id.clone());
            }
            None => {
                s.identity_assignments.remove(&server);
            }
        });
        Ok(())
    })
    .await
}

/// Your settings of a files module (`files` or its name) or the mount module (`mount`) – ADR 0048. Sets all three at
/// once: empty identity / path / AI = the connection's.
#[tauri::command]
async fn set_file_module_settings(
    app: AppHandle,
    server: String,
    module: String,
    identity: String,
    path: String,
    ai: String,
) -> CmdResult<()> {
    blocking(app, move |core| {
        let entry = server_by_name(core, &server)?;
        let is_mount = module == molecp_engine::settings::FileModuleSettings::MOUNT;
        if (is_mount && entry.sftp.is_none()) || (!is_mount && entry.file_module(&module).is_none()) {
            return Err(format!("{server} has no module “{}”", module.escape_debug()));
        }
        let identity = molecp_core::text::trim_blank(&identity).to_owned();
        if !identity.is_empty() && !core.settings().ssh_identities.iter().any(|i| i.id == identity) {
            return Err("Unknown identity".to_owned());
        }
        let wanted = molecp_engine::settings::FileModuleSettings {
            identity,
            path: personal::parse_module_path(&path)?,
            ai: personal::parse_module_ai(&ai)?,
        };
        let key = molecp_engine::settings::FileModuleSettings::key(&entry.id, &module);
        core.update_settings(|s| {
            if wanted.is_empty() {
                s.file_module_settings.remove(&key);
            } else {
                s.file_module_settings.insert(key.clone(), wanted.clone());
            }
        });
        Ok(())
    })
    .await
}

#[tauri::command]
async fn set_mount_text(app: AppHandle, server: String, text: String) -> CmdResult<()> {
    blocking(app, move |core| {
        let entry = self::server(core, &server)?;
        if entry.sftp.is_none() {
            return Err(format!("{server} has no SFTP endpoint"));
        }
        let mount = personal::parse_mount_text(&text)?;
        core.update_settings(|s| match &mount {
            Some(m) => {
                s.mount_overrides.insert(server.clone(), m.clone());
            }
            None => {
                s.mount_overrides.remove(&server);
            }
        });
        Ok(())
    })
    .await
}

#[tauri::command]
async fn reset_sftp(app: AppHandle, server: String) -> CmdResult<()> {
    blocking(app, move |core| {
        self::server(core, &server)?;
        core.update_settings(|s| {
            s.sftp_user_overrides.remove(&server);
            s.mount_overrides.remove(&server);
        });
        Ok(())
    })
    .await
}

#[tauri::command]
async fn set_connect(app: AppHandle, servers: Vec<String>, on: bool) -> CmdResult<()> {
    blocking(app, move |core| {
        self::servers(core, &servers)?;
        core.update_settings(|s| {
            for id in &servers {
                s.set_connect(id, on);
            }
        });
        Ok(())
    })
    .await
}

/// Switches one module of a connection on this device (ADR 0053) – `module` is its device key
/// (`ModuleKind::device_key`). Connections without host (MCP by URL, APIs, local folders, `SQLite` files) are
/// switched per module without a Connect selection (ADR 0053 addendum 2026-12-15).
#[tauri::command]
async fn set_module(app: AppHandle, server: String, module: String, on: bool) -> CmdResult<()> {
    blocking(app, move |core| {
        let (name, ssh, all) = {
            let catalog = core.catalog();
            let connection = catalog
                .file
                .connections
                .iter()
                .find(|c| c.name() == server)
                .ok_or_else(|| format!("Unknown server “{}” – reload the connections", server.escape_debug()))?;
            let all: Vec<String> = connection.modules.iter().map(|m| m.kind.device_key()).collect();
            (connection.name().to_owned(), connection.has_ssh(), all)
        };
        if !all.contains(&module) {
            return Err(format!(
                "Unknown module “{}” – reload the connections",
                module.escape_debug()
            ));
        }
        if ssh {
            let entry = server_by_name(core, &name)?;
            core.update_settings(|s| s.set_module(&entry.id, &module, on, &all));
        } else {
            core.update_settings(|s| s.set_local_module(&name, &module, on));
        }
        Ok(())
    })
    .await
}

/// `LogChannel` of the UI.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum LogChannel {
    Tunnel,
    Mount,
    Session,
    Browse,
}

#[derive(Debug, Serialize)]
struct LogText {
    title: String,
    text: String,
}

#[tauri::command]
async fn log_read(app: AppHandle, server: String, channel: LogChannel) -> CmdResult<LogText> {
    blocking(app, move |core| {
        self::server(core, &server)?;
        let (title, text) = match channel {
            LogChannel::Tunnel => ("SSH log", core.engine.log_text(&server, false)),
            LogChannel::Session => ("Terminal log", core.engine.log_text(&server, false)),
            LogChannel::Mount => ("SFTP log", core.engine.log_text(&server, true)),
            LogChannel::Browse => (
                "File browser log",
                core.engine
                    .browse_log_text(&server)
                    .unwrap_or_else(|| "No log yet.".into()),
            ),
        };
        Ok(LogText {
            title: format!("{title} – {server}"),
            text,
        })
    })
    .await
}

#[tauri::command]
fn lock_now(core: tauri::State<'_, AppCore>) {
    lock(&core);
}

/// "Remove from `known_hosts`" (ADR 0023): only the `known_hosts` name of a pinned endpoint of that server.
#[tauri::command]
async fn known_hosts_remove(app: AppHandle, server: String, sftp: bool, name: String) -> CmdResult<()> {
    blocking(app, move |core| {
        // jump hosts too: their conflicts are shown in the rows of the servers behind them
        let entry = core
            .catalog()
            .servers
            .iter()
            .find(|s| s.id == server)
            .cloned()
            .ok_or_else(|| format!("Unknown server “{}”", server.escape_debug()))?;
        let expected = known_hosts::endpoint_name(&entry, sftp).ok_or("This endpoint has no own host name")?;
        if !expected.eq_ignore_ascii_case(&name) {
            return Err(format!("{} is not a host of {server}", name.escape_debug()));
        }
        known_hosts::remove(&known_hosts::user_files(), &expected)?;
        state_changed(core);
        Ok(())
    })
    .await
}

// MARK: Favorites

#[tauri::command]
async fn favorite_create(app: AppHandle, name: String, server: Option<String>) -> CmdResult<FavoriteGroup> {
    blocking(app, move |core| {
        let name = personal::parse_group_name(&name)?;
        // a member entry: `<id>`, `<id>:tunnel` or `<id>:mount` (ADR 0033)
        if let Some(entry) = &server {
            self::server(core, fav::member(entry).0)?;
        }
        let new_id = molecp_platform::ids::new_uuid();
        let mode = fav::GroupNameMode::Create {
            server_id: server,
            new_id: new_id.clone(),
        };
        let settings = core.update_settings(|s| {
            personal::edit_groups(s, |g| fav::confirm_group_name(g, mode.clone(), &name));
        });
        settings
            .favorite_groups
            .into_iter()
            .find(|g| g.id == new_id)
            .ok_or_else(|| "The group could not be created".to_owned())
    })
    .await
}

fn check_group(core: &AppCore, group: &str) -> CmdResult<()> {
    if core.settings().favorite_groups.iter().any(|g| g.id == group) {
        Ok(())
    } else {
        Err("This favorites group no longer exists".to_owned())
    }
}

#[tauri::command]
async fn favorite_rename(app: AppHandle, group: String, name: String) -> CmdResult<()> {
    blocking(app, move |core| {
        let name = personal::parse_group_name(&name)?;
        check_group(core, &group)?;
        let mode = fav::GroupNameMode::Rename { group_id: group };
        core.update_settings(|s| personal::edit_groups(s, |g| fav::confirm_group_name(g, mode.clone(), &name)));
        Ok(())
    })
    .await
}

/// Favorites groups in a new order (drag and drop on the Connect page): `groups` = every group id once.
#[tauri::command]
async fn favorite_order(app: AppHandle, groups: Vec<String>) -> CmdResult<()> {
    blocking(app, move |core| {
        let mut result = Ok(());
        core.update_settings(|s| {
            result = molecp_core::order::reorder(&mut s.favorite_groups, &groups, |g| g.id.as_str());
        });
        result
    })
    .await
}

#[tauri::command]
async fn favorite_delete(app: AppHandle, group: String) -> CmdResult<()> {
    blocking(app, move |core| {
        check_group(core, &group)?;
        core.update_settings(|s| personal::edit_groups(s, |g| fav::delete_group(g, &group)));
        Ok(())
    })
    .await
}

/// Adds a member entry (`<id>`, `<id>+<module>`, `<id>:mount`, `<id>:terminal`, … – ADR 0033, 0066, 0074) or changes
/// its place (`index` = the gap in the current list) and window.
#[tauri::command]
async fn favorite_put(
    app: AppHandle,
    group: String,
    entry: String,
    open: Option<bool>,
    index: Option<usize>,
) -> CmdResult<FavoriteGroup> {
    blocking(app, move |core| favorites::put(core, &group, &entry, open, index)).await
}

#[tauri::command]
async fn favorite_remove(app: AppHandle, group: String, entry: String) -> CmdResult<FavoriteGroup> {
    blocking(app, move |core| favorites::remove(core, &group, &entry)).await
}

/// The members in a new order: `entries` = every entry once.
#[tauri::command]
async fn favorite_entries_order(app: AppHandle, group: String, entries: Vec<String>) -> CmdResult<FavoriteGroup> {
    blocking(app, move |core| favorites::order(core, &group, &entries)).await
}

#[tauri::command]
async fn favorite_windows(app: AppHandle, group: String, windows: fav::OpenWindows) -> CmdResult<FavoriteGroup> {
    blocking(app, move |core| favorites::set_windows(core, &group, windows)).await
}

#[tauri::command]
async fn favorite_duplicate(app: AppHandle, group: String) -> CmdResult<FavoriteGroup> {
    blocking(app, move |core| favorites::duplicate(core, &group)).await
}

// MARK: File browser

/// Runs `f` with the engine's browser key of `{server, sftp}`.
async fn with_browser<T, F>(app: AppHandle, server: String, sftp: bool, f: F) -> CmdResult<T>
where
    T: Send + 'static,
    F: FnOnce(&AppCore, &str) -> CmdResult<T> + Send + 'static,
{
    blocking(app, move |core| {
        let key = browser::key_for(&core.catalog(), &server, sftp)?;
        f(core, &key)
    })
    .await
}

const BROWSER_CLOSED: &str = "This file browser is not open – open it again from the Connect tab";

#[tauri::command]
async fn browser_state(app: AppHandle, server: String, sftp: bool) -> CmdResult<browser::BrowserStateView> {
    with_browser(app, server, sftp, browser_state_of).await
}

/// The browser window's state (also used by the smoke test).
pub fn browser_state_of(core: &AppCore, key: &str) -> CmdResult<browser::BrowserStateView> {
    let view = core.engine.browser_view(key).ok_or(BROWSER_CLOSED)?;
    Ok(browser::state_view(&view, &core.engine.snapshot()))
}

#[tauri::command]
async fn browser_connect(app: AppHandle, server: String, sftp: bool) -> CmdResult<()> {
    with_browser(app, server, sftp, |core, key| {
        check_blocker(core)?;
        core.engine.browser_view(key).ok_or(BROWSER_CLOSED)?;
        core.engine.browser_connect(key);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_disconnect(app: AppHandle, server: String, sftp: bool) -> CmdResult<()> {
    with_browser(app, server, sftp, |core, key| {
        core.engine.browser_disconnect(key, "Disconnected");
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_navigate(app: AppHandle, server: String, sftp: bool, path: String) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, key| {
        core.engine.browser_go_to(key, browser::check_remote_path(&path)?);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_up(app: AppHandle, server: String, sftp: bool) -> CmdResult<()> {
    with_browser(app, server, sftp, |core, key| {
        core.engine.browser_go_up(key);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_back(app: AppHandle, server: String, sftp: bool) -> CmdResult<()> {
    with_browser(app, server, sftp, |core, key| {
        core.engine.browser_go_back(key);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_refresh(app: AppHandle, server: String, sftp: bool) -> CmdResult<()> {
    with_browser(app, server, sftp, |core, key| {
        core.engine.browser_refresh(key);
        Ok(())
    })
    .await
}

/// Double-click: a folder opens, a file is downloaded to the Downloads folder (engine behavior).
#[tauri::command]
async fn browser_open(app: AppHandle, server: String, sftp: bool, name: String) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, key| {
        browser::check_name(&name)?;
        core.engine.browser_open(key, &[name]);
        Ok(())
    })
    .await
}

fn current_path(core: &AppCore, key: &str) -> CmdResult<String> {
    Ok(core.engine.browser_view(key).ok_or(BROWSER_CLOSED)?.info.path)
}

#[tauri::command]
async fn browser_upload_choose(app: AppHandle, server: String, sftp: bool, directory: Option<String>) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, key| {
        let dir = browser::upload_dir(&current_path(core, key)?, directory.as_deref())?;
        let Some(files) = core.app.dialog().file().set_title("Upload").blocking_pick_files() else {
            return Ok(()); // cancelled
        };
        let paths: Vec<PathBuf> = files.into_iter().filter_map(|f| f.into_path().ok()).collect();
        core.engine.browser_upload(key, paths, dir);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_upload_paths(
    app: AppHandle,
    server: String,
    sftp: bool,
    paths: Vec<String>,
    directory: Option<String>,
) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, key| {
        let paths = browser::check_local_paths(&paths)?;
        let dir = browser::upload_dir(&current_path(core, key)?, directory.as_deref())?;
        core.engine.browser_upload(key, paths, dir);
        Ok(())
    })
    .await
}

/// Downloads to the Downloads folder; "already exists" asks with the overwrite dialog (engine → dialogs).
#[tauri::command]
async fn browser_download(app: AppHandle, server: String, sftp: bool, names: Vec<String>) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, key| {
        browser::check_names(&names)?;
        let downloads = core.engine.config().paths.downloads.clone();
        core.engine.browser_download(key, &names, downloads);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_rename(app: AppHandle, server: String, sftp: bool, from: String, to: String) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, key| {
        browser::check_name(&from)?;
        browser::check_name(to.trim())?;
        core.engine.browser_rename(key, &from, &to)
    })
    .await
}

#[tauri::command]
async fn browser_mkdir(app: AppHandle, server: String, sftp: bool, name: String) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, key| {
        browser::check_name(name.trim())?;
        core.engine.browser_mkdir(key, &name)
    })
    .await
}

/// Plans the delete (lists folder contents, links not followed), asks with the counts, then deletes exactly that
/// plan – the UI never sends paths to delete.
#[tauri::command]
async fn browser_delete(app: AppHandle, server: String, sftp: bool, names: Vec<String>) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, key| {
        browser::check_names(&names)?;
        let plan = core.engine.browser_plan_delete(key, &names)?;
        let confirmed = core
            .dialogs
            .ask_value(serde_json::json!({ "kind": "confirm", "message": format!("{}\n\n{}", plan.title, plan.text) }));
        if confirmed {
            core.engine.browser_confirm_delete(key);
        } else {
            core.engine.browser_cancel_delete(key);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_copy_to(
    app: AppHandle,
    server: String,
    sftp: bool,
    names: Vec<String>,
    target: BrowserRef,
) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, source| {
        browser::check_names(&names)?;
        let target_key = browser::key_for(&core.catalog(), &target.server, target.sftp)?;
        if target_key == source {
            return Err("Source and target are the same file browser".to_owned());
        }
        core.engine.browser_view(&target_key).ok_or(BROWSER_CLOSED)?;
        core.engine.browser_copy(&target_key, source, &names, None);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_cancel(app: AppHandle, server: String, sftp: bool) -> CmdResult<()> {
    with_browser(app, server, sftp, |core, key| {
        core.engine.browser_cancel(key);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_dismiss_message(app: AppHandle, server: String, sftp: bool) -> CmdResult<()> {
    with_browser(app, server, sftp, |core, key| {
        core.engine.browser_dismiss_message(key);
        Ok(())
    })
    .await
}

/// Shows the last download in the file manager (the path comes from the engine, never from the web view).
#[tauri::command]
async fn browser_reveal(app: AppHandle, server: String, sftp: bool) -> CmdResult<()> {
    with_browser(app, server, sftp, |core, key| {
        let path = core
            .engine
            .browser_view(key)
            .and_then(|v| v.message)
            .and_then(|m| m.reveal)
            .ok_or("Nothing to show – download something first")?;
        core.app
            .opener()
            .reveal_item_in_dir(&path)
            .map_err(|e| format!("Could not show {path}: {e}"))
    })
    .await
}

/// A drag of `names` starts in this file browser – only remembered, nothing is downloaded (see `InternalDrag`).
#[tauri::command]
async fn browser_drag_begin(app: AppHandle, server: String, sftp: bool, names: Vec<String>) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, key| {
        browser::check_names(&names)?;
        let state = core.app.state::<ConnectState>();
        let mut drag = state.drag.lock().unwrap_or_else(PoisonError::into_inner);
        *drag = DragState {
            pending: Some(InternalDrag {
                source_key: key.to_owned(),
                names,
            }),
            dropped: None,
        };
        Ok(())
    })
    .await
}

/// The drag ended (dropped or cancelled): a drag that was not dropped into a window is forgotten.
#[tauri::command]
fn browser_drag_end(state: tauri::State<'_, ConnectState>) {
    state.drag.lock().unwrap_or_else(PoisonError::into_inner).pending = None;
}

/// The calling file browser got a drop without file paths: if it was the in-app drag recorded for this window,
/// copy its items here (into `directory` = a folder row under the pointer, else the current folder).
#[tauri::command]
async fn browser_drag_drop(
    app: AppHandle,
    window: tauri::WebviewWindow,
    server: String,
    sftp: bool,
    directory: Option<String>,
) -> CmdResult<()> {
    let label = window.label().to_owned();
    with_browser(app, server, sftp, move |core, key| {
        let dropped = core
            .app
            .state::<ConnectState>()
            .drag
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .dropped
            .take();
        let Some((window, drag)) = dropped else { return Ok(()) };
        if window != label || label != browser::window_label(key) || drag.source_key == key {
            return Ok(()); // another window, or dropped back into the source browser
        }
        core.engine.browser_view(&drag.source_key).ok_or(BROWSER_CLOSED)?;
        let dir = browser::upload_dir(&current_path(core, key)?, directory.as_deref())?;
        core.engine.browser_copy(key, &drag.source_key, &drag.names, dir);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn browser_set_selection(app: AppHandle, server: String, sftp: bool, names: Vec<String>) -> CmdResult<()> {
    with_browser(app, server, sftp, move |core, key| {
        if names.len() > 100_000 {
            return Err("Selection too large".to_owned());
        }
        core.app
            .state::<ConnectState>()
            .selections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned(), names);
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_events_reach_the_window() {
        assert_eq!(browser_event_aliases("browser:srv-x"), ["srv-x"]);
        assert_eq!(browser_event_aliases("browser:srv-x-sftp"), ["srv-x-sftp", "srv-x"]);
        assert_eq!(browser_event_aliases("srv-x-sftp"), ["srv-x"]);
        assert!(browser_event_aliases("srv-x").is_empty());
        assert!(browser_event_aliases("-sftp").is_empty());
        assert_eq!(
            browser_event_aliases("browser:srv-x-files-logs"),
            ["srv-x-files-logs", "srv-x+logs"]
        );
        assert_eq!(COMMANDS.len(), 95);
    }
}
