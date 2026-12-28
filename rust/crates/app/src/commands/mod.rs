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
    "page_window_open",
    "dialog_get",
    "dialog_answer",
];

pub fn handler() -> Handler {
    Box::new(tauri::generate_handler![
        app_info,
        open_main_window,
        activity_window_open,
        page_window_open,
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

/// Does this build contain the update check (ADR 0057 addendum)? `MOLECP_UPDATE_CHECK=off` at build time leaves it
/// out; the user's `updateCheck` setting cannot bring it back.
pub fn update_check_in_build() -> bool {
    env!("MOLECP_UPDATE_CHECK") != "off"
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

/// Pages of the main window's sidebar (`MainPage` in api.ts, ADR 0061).
pub const MAIN_PAGES: &[&str] = &[
    "connect",
    "data",
    "monitor",
    "activity",
    "glossary",
    "catalog",
    "sources",
    "access",
    "connections",
    "export",
    "requirements",
];

/// Sections of a page (`SourcesSection` in api.ts) – only "sources" has some.
fn page_sections(page: &str) -> &'static [&'static str] {
    if page == "sources" {
        &["review", "remote", "apis", "files", "logs"]
    } else {
        &[]
    }
}

/// The start query of a page request: fixed names only (no user text reaches the URL or a script), `None` for an
/// unknown page; an unknown or foreign section is dropped.
fn main_query(page: Option<&str>, section: Option<&str>) -> Option<String> {
    let page = page.filter(|p| MAIN_PAGES.contains(p))?;
    Some(match section.filter(|s| page_sections(page).contains(s)) {
        Some(section) => format!("tab={page}&section={section}"),
        None => format!("tab={page}"),
    })
}

/// Opens the main window, optionally on a page (`MAIN_PAGES`) and a section of it (Sources: `remote|apis|files`).
/// `async` because it may create the window: a synchronous command runs on the main thread, and building a web view
/// there deadlocks on Windows (`WebView2` needs that thread – "Open Connect" in the setup did nothing, 2026-12-13).
/// Every command that creates a window is `async` for the same reason.
#[tauri::command]
pub async fn open_main_window(app: AppHandle, tab: Option<String>, section: Option<String>) {
    open_main(&app, tab.as_deref(), section.as_deref());
}

/// `open_main_window` for callers that are not on the main thread (async commands, notification clicks).
pub fn open_main(app: &AppHandle, tab: Option<&str>, section: Option<&str>) {
    if let Some(query) = main_query(tab, section) {
        open_main_query(app, &query);
    } else {
        hide_panel(app);
        show_main_at(app, None);
    }
}

/// The main window at `#/?<query>` – `query` is built from fixed names / percent-encoded ids by the caller. A new
/// window starts on it (URL); a running one switches by hash change.
pub(crate) fn open_main_query(app: &AppHandle, query: &str) {
    hide_panel(app);
    let existed = app.get_webview_window("main").is_some();
    show_main_at(app, Some(query));
    if let (true, Some(window)) = (existed, app.get_webview_window("main")) {
        let _ = window.eval(format!("window.location.hash = '#/?{query}'"));
    }
}

fn hide_panel(app: &AppHandle) {
    if let Some(panel) = app.get_webview_window("panel") {
        let _ = panel.hide();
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
        let _ = window.unminimize();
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

/// The window title of a page opened on its own (sidebar → right click → Open in New Window).
fn page_title(page: &str) -> Option<&'static str> {
    Some(match page {
        "connect" => "Connect",
        "monitor" => "Monitor",
        "glossary" => "Glossary",
        "catalog" => "Data Catalog",
        "sources" => "Sources",
        "access" => "AI Access",
        "connections" => "Connections",
        "export" => "SSH Export",
        "requirements" => "Requirements",
        _ => return None,
    })
}

/// A sidebar page in its own window (`#/page/<page>`, label `page-<page>` – one per page, shown again when it exists;
/// ADR 0061 addendum). Data and Activity have their own windows already (Data window, `activity_window_open`), so
/// they are not offered here. The page name is checked against a fixed list – it becomes part of a URL and a label.
#[tauri::command]
pub async fn page_window_open(app: AppHandle, page: String) -> Result<(), String> {
    let Some(title) = page_title(&page) else {
        return Err(format!("“{page}” cannot be opened in its own window."));
    };
    hide_panel(&app);
    let label = format!("page-{page}");
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        return Ok(());
    }
    let url = tauri::WebviewUrl::App(format!("index.html#/page/{page}").into());
    let window = tauri::WebviewWindowBuilder::new(&app, &label, url)
        .title(format!("MoleCP – {title}"))
        .inner_size(1000.0, 680.0)
        .min_inner_size(600.0, 400.0)
        .build()
        .map_err(|e| format!("Could not open the window: {e}"))?;
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    let _ = window.set_focus();
    Ok(())
}

/// Shows the main window; on macOS the Dock icon comes back while it is open.
pub fn show_main(app: &AppHandle) {
    show_main_at(app, None);
}

/// Shows the main window, creating it when it does not exist (`query` = the start tab of a new window). Closing
/// destroys it (`main.rs`): a main window that was only hidden kept its web view and grew to 2 GB over days
/// (2026-12-09) – a new one costs a moment to load but starts empty.
fn show_main_at(app: &AppHandle, query: Option<&str>) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if app.get_webview_window("main").is_none() {
        let Some(mut config) = app.config().app.windows.iter().find(|w| w.label == "main").cloned() else {
            return;
        };
        config.create = true;
        if let Some(query) = query {
            config.url = tauri::WebviewUrl::App(format!("index.html#/?{query}").into());
        }
        if let Err(e) =
            tauri::WebviewWindowBuilder::from_config(app, &config).and_then(tauri::WebviewWindowBuilder::build)
        {
            eprintln!("main window could not be created: {e}");
        }
    }
    // a minimized window stays in the Dock otherwise: on macOS `set_focus` does nothing while it is minimized
    // (tao checks `isMiniaturized`) and `show` does not restore it – "Connect" in the menu bar did nothing
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_windows_take_fixed_names_only() {
        for page in MAIN_PAGES {
            assert_eq!(
                page_title(page).is_some(),
                !matches!(*page, "data" | "activity"),
                "{page}"
            );
        }
        assert!(page_title("../settings").is_none() && page_title("").is_none());
    }

    #[test]
    fn main_query_takes_fixed_names_only() {
        assert_eq!(
            main_query(Some("connections"), None).as_deref(),
            Some("tab=connections")
        );
        assert_eq!(
            main_query(Some("sources"), Some("apis")).as_deref(),
            Some("tab=sources&section=apis")
        );
        assert_eq!(
            main_query(Some("sources"), Some("review")).as_deref(),
            Some("tab=sources&section=review")
        );
        // a section of another page, or an unknown one, is dropped – the page still opens
        assert_eq!(main_query(Some("data"), Some("apis")).as_deref(), Some("tab=data"));
        assert_eq!(
            main_query(Some("sources"), Some("x'; alert(1)")).as_deref(),
            Some("tab=sources")
        );
        assert_eq!(main_query(Some("x'; alert(1); '"), None), None);
        assert_eq!(main_query(None, Some("apis")), None);
    }
}
