//! Extra Data windows: own browser per window (label `data-<windowId>`, route
//! `#/data/<windowId>`), title "Data – <server>" plus table / "Query". The main window remembers its server
//! (`dataServer`) and its tabs (`dataTabs`, written by the web view); extra windows live in memory only. A window's
//! state here is the one of its active tab (ADR 0075).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use molecp_data::store;
use tauri::{Manager as _, State, WebviewUrl, WebviewWindowBuilder};

use super::dto::{DataWindowState, MainPending, OpenWindowDto, Pane, TabStart};
use super::{CmdResult, CommandError, Data, DataState, locked, validate};

static NEXT_WINDOW: AtomicU64 = AtomicU64::new(1);

/// Tauri has no window subtitle – the table / "Query" goes into the title after a middle dot.
pub fn window_title(state: &DataWindowState) -> String {
    let server = state.server_id.as_deref().unwrap_or("no server");
    match (state.pane, state.table.as_deref()) {
        (Pane::Query, _) => format!("Data – {server} · Query"),
        (Pane::Tools, _) => format!("Data – {server} · Tools"),
        (_, Some(table)) => format!("Data – {server} · {table}"),
        (_, None) => format!("Data – {server}"),
    }
}

fn check_state(data: &DataState, state: &DataWindowState) -> CmdResult<()> {
    if let Some(id) = &state.server_id {
        validate::data_source(&data.data, id)?;
    }
    if let Some(table) = &state.table {
        validate::text("Table", table, validate::MAX_NAME, false)?;
    }
    if let Some(start) = &state.start {
        for name in [&start.query, &start.tool].into_iter().flatten() {
            validate::text("Name", name, validate::MAX_NAME, false)?;
        }
        validate::arguments(&start.values)?;
        validate::text("Filter", &start.filter, validate::MAX_FILTER, true)?;
        super::tables::sort_keys(&start.order)?;
    }
    Ok(())
}

/// Opens a new Data window; async so the window is not built inside the main thread's command dispatch.
#[tauri::command]
pub async fn data_open_window(
    data: State<'_, Data>,
    server_id: Option<String>,
    table: Option<String>,
    pane: Option<Pane>,
    start: Option<TabStart>,
) -> CmdResult<OpenWindowDto> {
    let initial = DataWindowState {
        server_id,
        table,
        pane: pane.unwrap_or_default(),
        query: start.as_ref().and_then(|s| s.query.clone()),
        open_table: None,
        start,
    };
    check_state(&data.0, &initial)?;
    let window_id = open_window(&data.0, initial)?;
    Ok(OpenWindowDto { window_id })
}

/// Builds an extra Data window that starts with `initial` (also `query`: the tab it shows) and returns its id.
/// Call it from an async command – never inside the main thread's command dispatch.
pub fn open_window(data: &Arc<DataState>, initial: DataWindowState) -> CmdResult<String> {
    let count = NEXT_WINDOW.fetch_add(1, Ordering::Relaxed);
    let window_id = format!("w{count}x{:x}", molecp_platform::time::unix_now());
    validate::window_id(&window_id)?;
    let title = window_title(&initial);
    locked(&data.windows).insert(window_id.clone(), initial);
    let app = data.app.clone();
    let url = WebviewUrl::App(format!("index.html#/data/{window_id}").into());
    let built = WebviewWindowBuilder::new(&app, format!("data-{window_id}"), url)
        .title(title)
        .inner_size(1100.0, 680.0)
        .min_inner_size(760.0, 420.0)
        .build();
    let window = match built {
        Ok(window) => window,
        Err(e) => {
            locked(&data.windows).remove(&window_id);
            return Err(CommandError::failed(format!("Could not open the window: {e}")));
        }
    };
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    let _ = window.set_focus();
    let state = Arc::downgrade(data);
    let id = window_id.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Destroyed = event
            && let Some(state) = state.upgrade()
        {
            locked(&state.windows).remove(&id);
            state.store.flush();
            hide_dock_icon_if_no_window(&state);
        }
    });
    Ok(window_id)
}

/// The Data window of a source (a favorite, ADR 0074): the one that shows it already comes to the front, else a new one.
/// Same threads as [`open_window`].
pub fn show_source(data: &Arc<DataState>, source: &str) -> CmdResult<()> {
    let initial = DataWindowState {
        server_id: Some(source.to_owned()),
        table: None,
        pane: Pane::default(),
        query: None,
        open_table: None,
        start: None,
    };
    check_state(data, &initial)?;
    let shown: Vec<String> = locked(&data.windows)
        .iter()
        .filter(|(_, w)| w.server_id.as_deref() == Some(source))
        .map(|(id, _)| format!("data-{id}"))
        .collect();
    if let Some(window) = shown.iter().find_map(|label| data.app.get_webview_window(label)) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    open_window(data, initial).map(|_| ())
}

/// The Dock icon stays only while a titled window is open.
fn hide_dock_icon_if_no_window(state: &DataState) {
    #[cfg(target_os = "macos")]
    {
        let main_visible = state
            .app
            .get_webview_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false));
        if !main_visible && locked(&state.windows).is_empty() {
            let _ = state.app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = state;
}

#[tauri::command]
pub fn data_window_state(data: State<'_, Data>, window_id: String) -> CmdResult<DataWindowState> {
    validate::window_id(&window_id)?;
    if window_id == "main" {
        let server_id = store::data_server(&data.0.tunnel_info().settings().ui);
        return Ok(DataWindowState {
            server_id,
            table: None,
            pane: Pane::Data,
            query: None,
            open_table: None,
            start: None,
        });
    }
    Ok(locked(&data.0.windows).get(&window_id).cloned().unwrap_or_default())
}

/// Open requests that arrived while the main window did not exist – taken once by the new window's start.
#[tauri::command]
pub fn data_main_pending(data: State<'_, Data>) -> MainPending {
    std::mem::take(&mut *locked(&data.0.main_pending))
}

#[tauri::command]
pub fn data_set_window_state(data: State<'_, Data>, window_id: String, mut state: DataWindowState) -> CmdResult<()> {
    validate::window_id(&window_id)?;
    state.query = None; // engine-side only
    check_state(&data.0, &state)?;
    if window_id == "main" {
        let info = data.0.tunnel_info();
        if store::data_server(&info.settings().ui) != state.server_id {
            info.update_settings(&mut |s| store::set_data_server(&mut s.ui, state.server_id.as_deref()));
        }
        return Ok(());
    }
    let title = window_title(&state);
    {
        let mut windows = locked(&data.0.windows);
        if !windows.contains_key(&window_id) && data.0.app.get_webview_window(&format!("data-{window_id}")).is_none() {
            return Err(CommandError::input(format!("Unknown window: {window_id}")));
        }
        // the window's query tab stays while it shows the same server
        if let Some(previous) = windows.get(&window_id)
            && previous.server_id == state.server_id
        {
            state.query.clone_from(&previous.query);
        }
        windows.insert(window_id.clone(), state);
    }
    if let Some(window) = data.0.app.get_webview_window(&format!("data-{window_id}")) {
        let _ = window.set_title(&title);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles() {
        let mut state = DataWindowState {
            server_id: Some("srv-x".into()),
            table: None,
            pane: Pane::Data,
            query: None,
            open_table: None,
            start: None,
        };
        assert_eq!(window_title(&state), "Data – srv-x");
        state.table = Some("shop.orders".into());
        assert_eq!(window_title(&state), "Data – srv-x · shop.orders");
        state.pane = Pane::Query;
        assert_eq!(window_title(&state), "Data – srv-x · Query");
        state.pane = Pane::Tools;
        assert_eq!(window_title(&state), "Data – srv-x · Tools");
        assert_eq!(window_title(&DataWindowState::default()), "Data – no server");
    }
}
