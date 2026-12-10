//! Extra windows opened by a click (Settings, file browsers) and the panel size. The app has no Dock icon in menu
//! bar mode; while one of these windows is open it gets one and loses it again when the last titled window
//! closes. Nothing here opens a window on its own (00-project.md → Communication).

use tauri::{AppHandle, Manager as _, WebviewUrl, WebviewWindowBuilder};

use crate::core::AppCore;

/// Settings tabs of the UI route `#/settings/<tab>[/<section>]` (`SettingsTab` in api.ts). Connections and MCP are
/// configuration and live here since 2026-11-30 (ADR 0045), not in the main window.
pub const SETTINGS_TABS: &[&str] = &[
    "general",
    "ssh",
    "secrets",
    "sftp",
    "databases",
    "connections",
    "mcp",
    "requirements",
];

/// Sections of a settings tab (`ServersSection` / `McpSettingsSection` in api.ts).
fn settings_sections(tab: &str) -> &'static [&'static str] {
    match tab {
        "connections" => &["servers", "export"],
        "mcp" => &["general", "remote", "files"],
        _ => &[],
    }
}

pub fn check_settings_tab(tab: Option<&str>) -> Result<Option<&str>, String> {
    match tab {
        None => Ok(None),
        Some(t) if SETTINGS_TABS.contains(&t) => Ok(Some(t)),
        Some(t) => Err(format!("Unknown settings tab “{}”", t.escape_debug())),
    }
}

/// A section only together with the tab it belongs to.
pub fn check_settings_section<'a>(tab: Option<&str>, section: Option<&'a str>) -> Result<Option<&'a str>, String> {
    match (tab, section) {
        (_, None) => Ok(None),
        (Some(t), Some(s)) if settings_sections(t).contains(&s) => Ok(Some(s)),
        (_, Some(s)) => Err(format!("Unknown settings section “{}”", s.escape_debug())),
    }
}

#[cfg(target_os = "macos")]
fn dock_icon(app: &AppHandle, show: bool) {
    let policy = if show {
        tauri::ActivationPolicy::Regular
    } else {
        tauri::ActivationPolicy::Accessory
    };
    let _ = app.set_activation_policy(policy);
}

#[cfg(not(target_os = "macos"))]
fn dock_icon(_app: &AppHandle, _show: bool) {}

/// Titled windows that keep the Dock icon (main window while visible, settings, file browsers).
fn titled_window_open(app: &AppHandle, closing: &str) -> bool {
    app.webview_windows().iter().any(|(label, w)| {
        label != closing
            && match label.as_str() {
                "main" => w.is_visible().unwrap_or(false),
                "settings" | "setup" => true,
                l => l.starts_with("browser-"),
            }
    })
}

/// A settings/browser window was destroyed: drop the Dock icon if it was the last titled window.
fn window_closed(app: &AppHandle, label: &str) {
    if !titled_window_open(app, label) {
        dock_icon(app, false);
    }
}

fn hide_panel(app: &AppHandle) {
    if let Some(panel) = app.get_webview_window("panel") {
        let _ = panel.hide();
    }
}

/// Opens (or brings back) the Settings window at `tab` (and `section` of that tab).
pub fn open_settings(app: &AppHandle, tab: Option<&str>, section: Option<&str>) -> Result<(), String> {
    let tab = check_settings_tab(tab)?;
    let section = check_settings_section(tab, section)?;
    // `tab` / `section` are fixed names (checked above) – nothing user-controlled reaches the script or the URL.
    let route = match (tab, section) {
        (Some(tab), Some(section)) => format!("#/settings/{tab}/{section}"),
        (Some(tab), None) => format!("#/settings/{tab}"),
        _ => "#/settings".to_owned(),
    };
    open_settings_route(app, &route, tab.is_some())
}

/// Settings → Connections with the connection that pins a host key selected and its host key field marked (ADR 0050):
/// `host` as ssh named it in a refused host key (the dialog), or `server` + `sftp` (a `known_hosts` conflict).
pub fn open_host_key_pin(app: &AppHandle, host: Option<&str>, server: Option<&str>, sftp: bool) -> Result<(), String> {
    let core = app.try_state::<AppCore>().ok_or("The app is still starting")?;
    let catalog = core.catalog();
    let (id, sftp) = match (host, server) {
        (Some(host), _) => molecp_ssh::host_keys::pin_owner(&catalog.servers, host)
            .ok_or_else(|| format!("No connection pins the host key of {}", host.escape_debug()))?,
        (None, Some(server)) => {
            let s = catalog
                .server(server)
                .ok_or_else(|| format!("Unknown connection “{}”", server.escape_debug()))?;
            (s.id.clone(), sftp)
        }
        (None, None) => return Err("Name a host or a connection".to_owned()),
    };
    let focus = if sftp { "endpointHostKey" } else { "hostKey" };
    // the id comes from the catalog (validated names); percent-encoded anyway, it ends up in a script string
    // `n` changes every time, so the same target twice still changes the hash (and navigates)
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let route = format!(
        "#/settings/connections/servers?connection={}&focus={focus}&n={nonce}",
        url_component(&id)
    );
    open_settings_route(app, &route, true)
}

/// Everything but `[A-Za-z0-9._-]` as `%XX` – safe in a URL and inside a single-quoted script string.
fn url_component(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-') {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn open_settings_route(app: &AppHandle, route: &str, navigate: bool) -> Result<(), String> {
    hide_panel(app);
    dock_icon(app, true);
    if let Some(window) = app.get_webview_window("settings") {
        if navigate {
            let _ = window.eval(format!("window.location.hash = '{route}'"));
        }
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    let url = format!("index.html{route}");
    // Big enough for the Connections editor (list + form) and the MCP sections (ADR 0045).
    let window = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App(url.into()))
        .title("Settings")
        .inner_size(980.0, 660.0)
        .min_inner_size(720.0, 480.0)
        .center()
        .build()
        .map_err(|e| format!("Could not open the Settings window: {e}"))?;
    let handle = app.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Destroyed = event {
            window_closed(&handle, "settings");
        }
    });
    let _ = window.set_focus();
    Ok(())
}

/// The setup wizard (plan 2026-12-setup-wizards): its own window – at the very first start (no settings, no
/// connections) and from Settings → General → "Run Setup Again". It only edits settings through the usual commands.
pub fn open_setup(app: &AppHandle) -> Result<(), String> {
    hide_panel(app);
    dock_icon(app, true);
    if let Some(window) = app.get_webview_window("setup") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    let window = WebviewWindowBuilder::new(app, "setup", WebviewUrl::App("index.html#/setup".into()))
        .title("Set up MoleCP")
        .inner_size(820.0, 600.0)
        .min_inner_size(640.0, 480.0)
        .center()
        .build()
        .map_err(|e| format!("Could not open the setup window: {e}"))?;
    let handle = app.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Destroyed = event {
            window_closed(&handle, "setup");
        }
    });
    let _ = window.set_focus();
    Ok(())
}

/// The What's new window of a newer version (plan 2026-12-update-notice, ADR 0057 addendum): a small dialog-like
/// window with the release notes and "Download Update".
///
/// `focus` = the user opened it (panel link, Settings). Without it the window comes at app start on its own – the one
/// exception to "no window unasked" besides the setup wizard (user, 2026-12-10): it is created **unfocused**, the app
/// is not activated and gets no Dock icon, so keystrokes stay in the app the user is typing in (rule 00 guards
/// against exactly that).
pub fn open_update_window(app: &AppHandle, focus: bool) -> Result<(), String> {
    if focus {
        hide_panel(app);
    }
    if let Some(window) = app.get_webview_window(UPDATE_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        if focus {
            let _ = window.set_focus();
        }
        return Ok(());
    }
    WebviewWindowBuilder::new(app, UPDATE_WINDOW, WebviewUrl::App("index.html#/update".into()))
        .title("Update Available")
        .inner_size(460.0, 540.0)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .focused(focus)
        .center()
        .build()
        .map_err(|e| format!("Could not open the update window: {e}"))?;
    Ok(())
}

/// Label of the What's new window – `main.rs` limits its commands to `UPDATE_COMMANDS` and leaves it out of the
/// titled windows (no Dock icon, like the dialogs).
pub const UPDATE_WINDOW: &str = "update";

/// Opens the file browser window of a server (the engine connects it – the user clicked).
/// `server` may name a files module (`<server>+<name>`, ADR 0048).
pub fn open_browser(app: &AppHandle, core: &AppCore, server: &str, sftp: bool) -> Result<(), String> {
    let (entry, target) = super::browser::target_of(&core.catalog(), server, sftp)?; // unknown → clear message
    if let Some(blocker) = core.engine.connection_blocker() {
        return Err(format!("{blocker} – fix it in Settings first"));
    }
    let key = core
        .engine
        .open_browser_target(&entry.id, &target)
        .ok_or_else(|| format!("The file browser for {server} could not be opened"))?;
    hide_panel(app);
    dock_icon(app, true);
    let label = super::browser::window_label(&key);
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    let sftp_endpoint = key == entry.sftp_alias();
    let url = format!(
        "index.html#/browser/{server}{}",
        if sftp_endpoint { "/sftp" } else { "" }
    );
    let title = match &target {
        _ if sftp_endpoint => format!("{} – SFTP", entry.id),
        molecp_engine::browser::BrowserTarget::Files(name) if name != molecp_core::models::FileModuleEntry::UNNAMED => {
            format!("{} – {name}", entry.id)
        }
        _ => format!("{} – Files", entry.id),
    };
    let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(url.into()))
        .title(title)
        .inner_size(900.0, 620.0)
        .min_inner_size(560.0, 360.0)
        .center()
        .build()
        .map_err(|e| format!("Could not open the file browser window: {e}"))?;
    let handle = app.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Destroyed = event {
            // Closing the window disconnects and forgets the browser (the master ends unless something else uses it).
            let (app, key, label) = (handle.clone(), key.clone(), label.clone());
            tauri::async_runtime::spawn_blocking(move || {
                if let Some(core) = app.try_state::<AppCore>() {
                    core.engine.close_browser(&key);
                }
                window_closed(&app, &label);
            });
        }
    });
    let _ = window.set_focus();
    Ok(())
}

/// Sizes the panel to its content (logical px), clamped to the space below its top edge on its screen.
pub fn panel_set_height(app: &AppHandle, height: f64) -> Result<(), String> {
    if !height.is_finite() || height <= 0.0 {
        return Err("Invalid panel height".to_owned());
    }
    let Some(panel) = app.get_webview_window("panel") else {
        return Ok(());
    };
    let scale = panel.scale_factor().unwrap_or(1.0);
    let width = panel.inner_size().map_or(340.0, |s| s.to_logical::<f64>(scale).width);
    // Linux, opened above a bottom task bar: the bottom edge stays, the panel grows upwards
    if let Some(bottom) = crate::tray::panel_bottom_anchor() {
        let top = match panel.current_monitor() {
            Ok(Some(monitor)) => f64::from(monitor.work_area().position.y),
            _ => 0.0,
        };
        let height = height.clamp(80.0, ((bottom - top) / scale - 8.0).max(120.0));
        panel
            .set_size(tauri::LogicalSize::new(width, height))
            .map_err(|e| format!("Could not resize the panel: {e}"))?;
        if let Ok(pos) = panel.outer_position() {
            let _ = panel.set_position(tauri::PhysicalPosition::new(f64::from(pos.x), bottom - height * scale));
        }
        return Ok(());
    }
    let max = match (panel.current_monitor(), panel.outer_position()) {
        (Ok(Some(monitor)), Ok(pos)) => {
            let m_scale = monitor.scale_factor();
            let top = f64::from(monitor.position().y) / m_scale;
            let bottom = top + f64::from(monitor.size().height) / m_scale;
            (bottom - f64::from(pos.y) / scale - 8.0).max(120.0)
        }
        _ => 800.0,
    };
    let height = height.clamp(80.0, max);
    panel
        .set_size(tauri::LogicalSize::new(width, height))
        .map_err(|e| format!("Could not resize the panel: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_component_keeps_names_and_encodes_the_rest() {
        assert_eq!(url_component("shop-db1.example_2"), "shop-db1.example_2");
        assert_eq!(url_component("a'b c/ü"), "a%27b%20c%2F%C3%BC");
    }

    #[test]
    fn settings_tabs() {
        assert_eq!(check_settings_tab(Some("ssh")), Ok(Some("ssh")));
        assert_eq!(check_settings_tab(None), Ok(None));
        assert!(check_settings_tab(Some("x'; alert(1); '")).is_err());
        assert_eq!(check_settings_tab(Some("connections")), Ok(Some("connections")));
    }

    #[test]
    fn settings_sections_belong_to_their_tab() {
        assert_eq!(check_settings_section(Some("mcp"), Some("files")), Ok(Some("files")));
        assert_eq!(
            check_settings_section(Some("connections"), Some("export")),
            Ok(Some("export"))
        );
        assert_eq!(check_settings_section(Some("ssh"), None), Ok(None));
        assert!(check_settings_section(Some("ssh"), Some("files")).is_err());
        assert!(check_settings_section(None, Some("files")).is_err());
        assert!(check_settings_section(Some("mcp"), Some("x'; alert(1); '")).is_err());
    }
}
