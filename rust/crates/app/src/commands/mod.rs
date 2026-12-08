//! Tauri commands: the only way the web view talks to the engine. Inputs are validated here again, outputs never
//! contain secrets (25-rust.md → Tauri rules).
// Tauri commands receive their arguments (State, deserialized values) by value.
#![allow(clippy::needless_pass_by_value)]

use molecp_engine::settings::Appearance;
use serde::Serialize;
use tauri::{AppHandle, Emitter as _, Manager as _, State};

pub mod connect;
pub mod data;
pub mod servers;

/// Handler of one command module: its command names and the generated Tauri handler.
pub type Handler = Box<dyn Fn(tauri::ipc::Invoke) -> bool + Send + Sync>;

/// Project page (source, releases, issues) – Settings → General.
pub const PROJECT_URL: &str = "https://github.com/MoleCP/MoleCP";

/// Commands of this file (shared by all windows).
pub const COMMANDS: &[&str] = &[
    "app_info",
    "open_main_window",
    "activity_window_open",
    "dialog_get",
    "dialog_answer",
];

pub fn handler() -> Handler {
    Box::new(tauri::generate_handler![
        app_info,
        open_main_window,
        activity_window_open,
        dialog_get,
        dialog_answer
    ])
}

use crate::core::AppCore;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    version: String,
    os: &'static str,
    build_time: Option<&'static str>,
    /// Settings → General → Appearance; every window applies it at start and on the `appearance` event.
    appearance: Appearance,
}

/// Release stage shown as the version in Settings, the panel and diagnostics (together with the build time, which
/// tells builds apart). The package version in `Cargo.toml` / `tauri.conf.json` / `package.json` stays semver
/// (`0.10.0`) because Cargo, Tauri and the bundle formats need a number.
const RELEASE_STAGE: &str = "Beta";

/// The version as users see it: the release stage ("Beta").
pub fn display_version() -> String {
    RELEASE_STAGE.to_owned()
}

#[tauri::command]
pub fn app_info(app: AppHandle) -> AppInfo {
    let build_time = env!("MOLECP_BUILD_TIME");
    AppInfo {
        version: display_version(),
        os: std::env::consts::OS,
        build_time: (!build_time.is_empty()).then_some(build_time),
        appearance: app
            .try_state::<AppCore>()
            .map(|core| core.settings().appearance)
            .unwrap_or_default(),
    }
}

/// Applies Settings → General → Appearance: every window recolors on the `appearance` event (its CSS follows
/// `data-theme`). On macOS the app's appearance is set too, so title bars and native controls match; on Linux the
/// window manager draws the title bar, and tao's GTK dark-theme switch could not be undone to "System" reliably.
pub fn apply_appearance(app: &AppHandle, appearance: Appearance) {
    #[cfg(target_os = "macos")]
    app.set_theme(match appearance {
        Appearance::System => None,
        Appearance::Light => Some(tauri::Theme::Light),
        Appearance::Dark => Some(tauri::Theme::Dark),
    });
    let _ = app.emit("appearance", appearance);
}

/// Opens the main window, optionally on a tab (`connect|data|activity`) and a section (Data: `databases|glossary|
/// catalog`). Connections and MCP configuration are Settings tabs (ADR 0045, `open_settings`).
#[tauri::command]
pub fn open_main_window(app: AppHandle, tab: Option<String>, section: Option<String>) {
    if let Some(panel) = app.get_webview_window("panel") {
        let _ = panel.hide();
    }
    show_main(&app);
    // Only fixed names reach the script (no user text in eval).
    let tab = tab.filter(|t| ["connect", "data", "monitor", "activity"].contains(&t.as_str()));
    let section = section.filter(|s| ["databases", "glossary", "catalog"].contains(&s.as_str()));
    if let (Some(tab), Some(window)) = (tab, app.get_webview_window("main")) {
        let query = match section {
            Some(section) => format!("tab={tab}&section={section}"),
            None => format!("tab={tab}"),
        };
        let _ = window.eval(format!("window.location.hash = '#/?{query}'"));
    }
}

/// MCP activity in its own window (ADR 0040, user 2026-11-29: activity and connections at a glance) – one window,
/// brought to the front when it is open already.
#[tauri::command]
pub async fn activity_window_open(app: AppHandle) -> Result<(), String> {
    // opened from the menu bar panel: the panel closes first, like for the main window
    if let Some(panel) = app.get_webview_window("panel") {
        let _ = panel.hide();
    }
    if let Some(window) = app.get_webview_window("activity") {
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    let url = tauri::WebviewUrl::App("index.html#/activity".into());
    let window = tauri::WebviewWindowBuilder::new(&app, "activity", url)
        .title("MoleCP – Activity")
        .inner_size(1000.0, 680.0)
        .min_inner_size(640.0, 420.0)
        .build()
        .map_err(|e| format!("Could not open the window: {e}"))?;
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    let _ = window.set_focus();
    Ok(())
}

/// Shows the main window; on macOS the Dock icon comes back while it is open.
pub fn show_main(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The dialog shown in window `#/dialog/<id>` (`None` = answered or expired → the window closes).
#[tauri::command]
pub fn dialog_get(core: State<'_, AppCore>, id: u64) -> Option<serde_json::Value> {
    core.dialogs.get(id)
}

/// The user's answer; a typed secret goes to the askpass server once and is not kept here.
#[tauri::command]
pub fn dialog_answer(core: State<'_, AppCore>, id: u64, answer: crate::dialogs::Answer) {
    core.dialogs.finish(id, answer);
}
