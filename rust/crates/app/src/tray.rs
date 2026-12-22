//! Tray / menu bar. macOS: status item, a click opens the panel window right below it. Windows (`windows`, ADR
//! 0064): notification-area icon, a left click opens the panel at it, a right click the native menu of the Linux tray.
//! Linux: StatusNotifierItem (`linux`) – a left click opens the same panel window (placed at the click where the
//! session allows it – X11; Wayland lets the compositor place it), a right click the native DBusMenu with the
//! quick actions (ADR 0028).

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::AppHandle;

/// When the panel last hid because it lost focus, and the bottom edge it is anchored to (physical px; Linux, panel
/// opened above a bottom task bar – it grows upwards when it sizes to its content).
#[derive(Debug)]
struct PanelState {
    hidden_at: Option<Instant>,
    bottom: Option<f64>,
}

static PANEL: Mutex<PanelState> = Mutex::new(PanelState {
    hidden_at: None,
    bottom: None,
});

fn panel_state() -> std::sync::MutexGuard<'static, PanelState> {
    PANEL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The panel hid because it lost focus (main.rs).
pub fn note_panel_hidden() {
    panel_state().hidden_at = Some(Instant::now());
}

/// A click on the tray icon first takes the focus from the panel (it hides), then arrives as "activate" – that click
/// must not open it again. Only UI behavior, no security decision.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn panel_hid_just_now() -> bool {
    panel_state()
        .hidden_at
        .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
}

/// Keyboard focus for the panel that was just shown: the window, then the web view inside it. A focused window alone
/// may not be enough – the keys go to the window's first responder / focused widget, which must be the web view (user
/// report 2026-12-22: the cursor was not in the search field after a click on the icon).
fn focus_panel(panel: &tauri::WebviewWindow) {
    let _ = panel.set_focus();
    let webview: &tauri::Webview = panel.as_ref();
    let _ = webview.set_focus();
}

/// The panel has the keyboard (main.rs): its page puts the cursor into the search field. An own event – the page's
/// `focus` event was the only trigger before. On macOS the app becomes active only after `focus_panel` ran, so the web
/// view is made first responder once more here (Windows: this event already comes from the focused web view).
pub fn note_panel_focused(app: &AppHandle) {
    use tauri::Emitter as _;
    #[cfg(target_os = "macos")]
    if let Some(panel) = tauri::Manager::get_webview_window(app, "panel") {
        let webview: &tauri::Webview = panel.as_ref();
        let _ = webview.set_focus();
    }
    let _ = app.emit_to("panel", "panel-focused", ());
}

/// Bottom edge the panel keeps while it resizes (`windows::panel_set_height`), None = the top edge stays.
pub fn panel_bottom_anchor() -> Option<f64> {
    panel_state().bottom
}

#[cfg(target_os = "macos")]
pub fn install(app: &AppHandle) -> tauri::Result<()> {
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let icon = tauri::image::Image::from_bytes(status::icon_bytes(status::Icon::Idle, false))?;
    let tray = TrayIconBuilder::with_id("main")
        .icon(icon)
        .icon_as_template(true)
        .tooltip("MoleCP")
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                toggle_panel_under(tray.app_handle(), Some(rect));
            }
        })
        .build(app)?;
    status::watch(app, &tray);
    Ok(())
}

/// Shows the panel centered under the status item (`rect`; none known = the middle of the screen) or hides it.
#[cfg(target_os = "macos")]
fn toggle_panel_under(app: &AppHandle, rect: Option<tauri::Rect>) {
    use tauri::Manager as _;
    let Some(panel) = app.get_webview_window("panel") else {
        return;
    };
    if panel.is_visible().unwrap_or(false) {
        let _ = panel.hide();
        return;
    }
    if let Some(rect) = rect {
        // Center the panel under the icon (physical pixels of the icon's screen).
        let scale = panel.scale_factor().unwrap_or(1.0);
        let pos = rect.position.to_physical::<f64>(scale);
        let size = rect.size.to_physical::<f64>(scale);
        let width = panel.outer_size().map_or(340.0 * scale, |s| f64::from(s.width));
        let x = pos.x + size.width / 2.0 - width / 2.0;
        let y = pos.y + size.height + 4.0;
        let _ = panel.set_position(tauri::PhysicalPosition::new(x, y));
    } else {
        let _ = panel.center();
    }
    let _ = panel.show();
    focus_panel(&panel);
}

/// The global shortcut (ADR 0071): the panel opens where a click on the menu bar / tray icon opens it, or closes.
#[cfg(target_os = "macos")]
pub fn toggle_panel_by_shortcut(app: &AppHandle) {
    let rect = app.tray_by_id("main").and_then(|t| t.rect().ok().flatten());
    toggle_panel_under(app, rect);
}

/// Linux: no tray icon position is known (StatusNotifierItem) – the panel opens at the mouse pointer (X11; Wayland
/// lets the compositor place it, and most Wayland desktops do not deliver global shortcuts to apps at all).
#[cfg(target_os = "linux")]
pub fn toggle_panel_by_shortcut(app: &AppHandle) {
    #[allow(clippy::cast_possible_truncation)] // screen coordinates
    let (x, y) = app.cursor_position().map_or((0, 0), |p| (p.x as i32, p.y as i32));
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || linux::toggle_panel(&app, x, y, None));
}

#[cfg(windows)]
pub fn toggle_panel_by_shortcut(app: &AppHandle) {
    let Some(rect) = app.tray_by_id("main").and_then(|t| t.rect().ok().flatten()) else {
        crate::commands::show_main(app);
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || windows::toggle_panel(&app, rect));
}

/// Menu bar icon state: outline / filled network symbol (something active),
/// a hand while a login waits for a touch of the security key, "done/target" while tunnels or mounts are still
/// coming up and "⚠︎" when one failed. Linux shows the state in the SNI menu/tooltip instead (only tests use it there).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod status {
    use crate::commands::connect::overview::Overview;

    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub enum Icon {
        #[default]
        Idle,
        Active,
        Touch,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Label {
        pub icon: Icon,
        /// An MCP call runs or just ended (MCP access on): the sparkle bottom left (macOS) / the MCP
        /// badge bottom left (Linux) – the connection state keeps the rest of the icon.
        pub mcp: bool,
        /// Text next to the icon ("1/3", "1/3 ⚠︎"); empty = none.
        pub title: String,
    }

    /// Template images rendered from SF Symbols (point.3.(filled.)connected.trianglepath.dotted, hand.tap.fill);
    /// the `-mcp` variants add the app's MCP sparkle bottom left (`icons/render.sh`, same width – the menu bar items
    /// next to it never move). The hand wins: a waiting touch is the urgent one.
    /// SF Symbols may only be used on Apple platforms – the Linux and Windows trays never use them (not even built in).
    #[cfg(target_os = "macos")]
    pub fn icon_bytes(icon: Icon, mcp: bool) -> &'static [u8] {
        match (icon, mcp) {
            (Icon::Idle, false) => include_bytes!("../icons/tray/idle.png"),
            (Icon::Idle, true) => include_bytes!("../icons/tray/idle-mcp.png"),
            (Icon::Active, false) => include_bytes!("../icons/tray/active.png"),
            (Icon::Active, true) => include_bytes!("../icons/tray/active-mcp.png"),
            (Icon::Touch, _) => include_bytes!("../icons/tray/touch.png"),
        }
    }

    /// done = tunnels connected + endpoints mounted; target = tunnels started (incl. waiting/connecting) + mounts
    /// being mounted or mounted. A plain "Unmounting…" is no target; a tear-down before a
    /// remount ("Network changed – unmounting…") is.
    pub fn build(o: &Overview) -> Label {
        let (mut done, mut target, mut failed) = (0usize, 0usize, false);
        for s in &o.servers {
            match s.tunnel.state {
                "connected" => {
                    done += 1;
                    target += 1;
                }
                "connecting" => target += 1,
                "failed" => failed = true,
                _ => {}
            }
            if s.sftp.is_some() {
                match s.mount.state {
                    "mounted" => {
                        done += 1;
                        target += 1;
                    }
                    "busy" if s.mount.message.as_deref() != Some("Unmounting…") => target += 1,
                    "failed" => failed = true,
                    _ => {}
                }
            }
        }
        let c = o.counts;
        let icon = if o.touch.is_some() {
            Icon::Touch
        } else if c.active_tunnels > 0 || c.mounted > 0 || c.ready_masters > 0 {
            Icon::Active
        } else {
            Icon::Idle
        };
        let mut parts = Vec::new();
        if done < target {
            parts.push(format!("{done}/{target}"));
        }
        if failed && target > 0 {
            parts.push("⚠︎".to_owned());
        }
        Label {
            icon,
            mcp: o.mcp_busy,
            title: parts.join(" "),
        }
    }

    /// Updates the status item on engine state changes and when the MCP badge turns on/off (`mcp-busy`; debounced,
    /// log/progress events skipped) – only when the label changed, so a busy log does not redraw the menu bar.
    #[cfg(target_os = "macos")]
    pub fn watch(app: &tauri::AppHandle, tray: &tauri::tray::TrayIcon) {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex, PoisonError};
        use std::time::Duration;

        use tauri::{Listener as _, Manager as _};

        use crate::commands::connect;
        use crate::core::AppCore;

        let last: Arc<Mutex<Option<Label>>> = Arc::new(Mutex::new(None));
        let pending = Arc::new(AtomicBool::new(false));
        let update = {
            let (app, tray, last, pending) = (app.clone(), tray.clone(), last.clone(), pending.clone());
            move || {
                pending.store(false, Ordering::SeqCst);
                let Some(core) = app.try_state::<AppCore>() else { return };
                let label = build(&connect::overview::collect(&core));
                let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
                if last.as_ref() == Some(&label) {
                    return;
                }
                if last.as_ref().is_none_or(|l| (l.icon, l.mcp) != (label.icon, label.mcp))
                    && let Ok(image) = tauri::image::Image::from_bytes(icon_bytes(label.icon, label.mcp))
                {
                    let _ = tray.set_icon(Some(image));
                    let _ = tray.set_icon_as_template(true);
                }
                let _ = tray.set_title((!label.title.is_empty()).then_some(label.title.as_str()));
                *last = Some(label);
            }
        };
        let update = Arc::new(update);
        {
            let update = update.clone();
            tauri::async_runtime::spawn_blocking(move || update());
        }
        let trigger = Arc::new(move || {
            if pending.swap(true, Ordering::SeqCst) {
                return;
            }
            let update = update.clone();
            tauri::async_runtime::spawn_blocking(move || {
                std::thread::sleep(Duration::from_millis(250));
                update();
            });
        });
        {
            let trigger = trigger.clone();
            app.listen("engine", move |event| {
                let kind = serde_json::from_str::<serde_json::Value>(event.payload())
                    .ok()
                    .and_then(|v| v.get("kind").and_then(serde_json::Value::as_str).map(str::to_owned));
                if !matches!(kind.as_deref(), Some("log" | "progress" | "dialog")) {
                    trigger();
                }
            });
        }
        app.listen("mcp-busy", move |_| trigger());
    }
}

#[cfg(target_os = "linux")]
#[allow(clippy::unnecessary_wraps)] // same signature as the macOS tray (main.rs uses `?`)
pub fn install(app: &AppHandle) -> tauri::Result<()> {
    crate::tray::linux::install(app);
    Ok(())
}

/// RGBA pixels → ARGB32 in network byte order, the pixmap format of the SNI tray protocol.
#[cfg(any(target_os = "linux", test))]
fn argb32(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect()
}

/// Where the Linux / Windows panel goes for a click on the tray icon (pure, tested on every OS). Physical pixels.
#[cfg(any(target_os = "linux", windows, test))]
mod placement {
    /// Work area of the clicked screen (without task bars).
    #[derive(Debug, Clone, Copy)]
    pub struct Area {
        pub x: f64,
        pub y: f64,
        pub width: f64,
        pub height: f64,
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Placement {
        pub x: f64,
        pub y: f64,
        /// Set when the panel opens above the click (task bar at the bottom): this edge stays while it resizes.
        pub bottom: Option<f64>,
    }

    const GAP: f64 = 6.0;

    /// Centered on the click, kept inside the work area; above the click in the lower half of the screen (task
    /// bar at the bottom, like the screenshot from CachyOS/KDE), below it otherwise.
    pub fn place(click: (f64, f64), panel: (f64, f64), area: Area) -> Placement {
        let (width, height) = panel;
        let right = (area.x + area.width - width - GAP).max(area.x + GAP);
        let x = (click.0 - width / 2.0).clamp(area.x + GAP, right);
        let area_bottom = area.y + area.height;
        if click.1 >= area.y + area.height / 2.0 {
            let bottom = click.1.min(area_bottom) - GAP;
            Placement {
                x,
                y: (bottom - height).max(area.y + GAP),
                bottom: Some(bottom),
            }
        } else {
            Placement {
                x,
                y: click.1.max(area.y) + GAP,
                bottom: None,
            }
        }
    }
}

/// What the Linux / Windows tray menu shows – built from the overview (pure, so it is tested on every OS).
#[cfg(any(target_os = "linux", windows, test))]
mod model {
    use molecp_catalog::favorites::{self as fav, MemberStatus};

    use crate::commands::connect::overview::{Overview, ServerView};

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Favorite {
        pub id: String,
        /// "Daily (2/3)"
        pub label: String,
        /// Something of the group runs – a click disconnects it, otherwise connects it.
        pub checked: bool,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    #[allow(clippy::struct_excessive_bools)]
    pub struct ActiveServer {
        pub id: String,
        pub label: String,
        pub tunnel_active: bool,
        pub has_tunnel: bool,
        pub has_sftp: bool,
        pub mounted: bool,
        pub terminal_ready: bool,
        /// Named files modules with a browser (ADR 0048): (name, `<id>+<name>`).
        pub file_modules: Vec<(String, String)>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Entry {
        pub id: String,
        pub label: String,
        pub checked: bool,
        /// Has something one click can switch (tunnel or mount).
        pub enabled: bool,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct Model {
        pub favorites: Vec<Favorite>,
        pub active: Vec<ActiveServer>,
        pub groups: Vec<(String, Vec<Entry>)>,
        pub touch: Option<String>,
        /// Tooltip: "2 tunnels · 1 mounted", touch text or the blocker.
        pub status: String,
        pub blocker: Option<String>,
        pub version: String,
        /// "Activity" item: MCP access on (ADR 0040; no longer tied to the log files – addendum 2026-11-30).
        pub activity: bool,
        /// Same rule as the macOS menu bar icon (`status::build`).
        pub icon: super::status::Icon,
        /// MCP badge bottom left (`status::Label::mcp`).
        pub mcp: bool,
    }

    fn member(s: &ServerView) -> MemberStatus {
        MemberStatus {
            has_tunnel: s.has_tunnel,
            has_sftp: s.modules.mount,
            tunnel_active: s.tunnel_active(),
            tunnel_connected: s.tunnel.state == "connected",
            tunnel_connecting: s.tunnel.state == "connecting",
            mounted: s.mounted(),
            mount_busy: s.mount.state == "busy",
            ..MemberStatus::default()
        }
    }

    /// An AI entry (`<server>:ai:<kind>[/<module>]`, ADR 0066): the sources it covers.
    fn ai_member(s: &ServerView, entry: &str) -> MemberStatus {
        let covered: Vec<_> = fav::ai_member(entry)
            .map(|(_, m)| {
                s.ai.iter()
                    .filter(|a| {
                        let kind = if a.kind == fav::AiKind::Logs.as_str() {
                            fav::AiKind::Logs
                        } else {
                            fav::AiKind::Files
                        };
                        m.covers(kind, &a.module)
                    })
                    .collect()
            })
            .unwrap_or_default();
        MemberStatus {
            has_ai: !covered.is_empty(),
            ai_open: !covered.is_empty() && covered.iter().all(|a| a.is_open()),
            ai_busy: covered.iter().any(|a| a.state == "busy"),
            ..MemberStatus::default()
        }
    }

    /// Short state after a server name ("connected", "mounted", "failed").
    fn state_text(s: &ServerView) -> Option<&'static str> {
        if s.tunnel.state == "failed" || s.mount.state == "failed" {
            Some("failed")
        } else if s.tunnel.state == "connecting" || s.mount.state == "busy" {
            Some("connecting")
        } else if s.tunnel.state == "connected" {
            Some("connected")
        } else if s.mounted() {
            Some("mounted")
        } else {
            None
        }
    }

    fn label(s: &ServerView) -> String {
        match state_text(s) {
            Some(t) => format!("{} – {t}", s.id),
            None => s.id.clone(),
        }
    }

    pub fn build(o: &Overview, version: &str) -> Model {
        let mount_blocked = o.mount_blocker.is_some();
        let favorites = o
            .favorites
            .iter()
            .map(|g| {
                let members: Vec<MemberStatus> = g
                    .server_ids
                    .iter()
                    .filter_map(|e| {
                        let (id, part) = fav::member(e);
                        let s = o.server(id)?;
                        if part == fav::Part::Ai {
                            return Some(ai_member(s, e));
                        }
                        // one module tunnel `<server>+<module>`: only its state counts (ADR 0033)
                        Some(
                            match fav::module_tunnel(e).and_then(|k| s.forwards.iter().find(|f| f.key == k)) {
                                Some(f) => MemberStatus {
                                    has_tunnel: !f.port_text.is_empty(),
                                    tunnel_active: matches!(f.tunnel.state, "connecting" | "connected"),
                                    tunnel_connected: f.tunnel.state == "connected",
                                    tunnel_connecting: f.tunnel.state == "connecting",
                                    ..MemberStatus::default()
                                },
                                None => member(s).limited_to(part),
                            },
                        )
                    })
                    .collect();
                let progress = fav::connection_progress(&members, mount_blocked);
                Favorite {
                    id: g.id.clone(),
                    label: format!("{} ({})", g.name, progress.text()),
                    checked: fav::is_partly_active(&members),
                }
            })
            .collect();
        let active = o
            .servers
            .iter()
            .filter(|s| s.is_active())
            .map(|s| ActiveServer {
                id: s.id.clone(),
                label: label(s),
                tunnel_active: s.tunnel_active(),
                has_tunnel: s.has_tunnel,
                has_sftp: s.modules.mount,
                mounted: s.mounted(),
                terminal_ready: s.session.terminal_ready,
                file_modules: s
                    .file_modules
                    .iter()
                    .filter(|m| m.named && !m.scp && !m.off)
                    .map(|m| (m.key.clone(), m.server_ref.clone()))
                    .collect(),
            })
            .collect();
        let mut groups: Vec<(String, Vec<Entry>)> = Vec::new();
        for name in &o.groups {
            let entries: Vec<Entry> = o
                .servers
                .iter()
                .filter(|s| &s.group == name && (s.in_connect || s.is_active()))
                .map(|s| Entry {
                    id: s.id.clone(),
                    label: label(s),
                    checked: s.tunnel_active() || s.mounted(),
                    // `modules.mount`: no mount switched off on this device (ADR 0053)
                    enabled: s.has_tunnel || (s.modules.mount && !mount_blocked),
                })
                .collect();
            if !entries.is_empty() {
                groups.push((name.clone(), entries));
            }
        }
        let c = o.counts;
        let mut parts = vec![format!(
            "{} tunnel{}",
            c.active_tunnels,
            if c.active_tunnels == 1 { "" } else { "s" }
        )];
        if c.mounted > 0 {
            parts.push(format!("{} mounted", c.mounted));
        }
        if c.ready_masters > 0 {
            parts.push(format!("{} terminal", c.ready_masters));
        }
        if c.ai_open > 0 {
            parts.push(format!("{} open for AI", c.ai_open));
        }
        Model {
            favorites,
            active,
            groups,
            touch: o.touch.as_ref().map(|t| t.text.clone()),
            status: parts.join(" · "),
            blocker: o.connection_blocker.clone(),
            version: version.to_owned(),
            activity: o.activity_enabled,
            icon: super::status::build(o).icon,
            mcp: o.mcp_busy,
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    //! SNI tray via `ksni` (pure Rust over D-Bus). A left click (`Activate`) opens the panel window – the native
    //! menu could not show search, switches or colors (Linux test 2026-11-24: "a bit disappointing"). A right click
    //! opens the menu with the panel's quick actions (flat, one submenu level; also the way on hosts that never
    //! send `Activate`, e.g. some versions of the GNOME `AppIndicator` extension); "Open Window" is an item. The menu is rebuilt from the
    //! overview on engine events (debounced – large menus are slow in GNOME); a touch request switches the icon to
    //! the attention state and shows a notification with the hop text.
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::Duration;

    use ksni::TrayMethods as _;
    use ksni::menu::{CheckmarkItem, StandardItem, SubMenu};
    use molecp_platform::notify::{Notification, Notifier};
    use tauri::{AppHandle, Listener as _, Manager as _};

    use super::model::{self, Model};
    use crate::commands::connect;
    use crate::core::AppCore;

    const TOUCH_TAG: &str = "touch";

    /// The app icon with a state badge (`icons/tray-linux.svg` laid over `app-icon.svg` by `icons/render.sh`): the
    /// theme icon `network-server` said nothing about the app (Linux test 2026-11-24), an own drawn mole head read as a
    /// ghost at 22 px (2026-11-28). Several sizes – the host picks the closest. `mcp`: the MCP badge bottom left
    /// (user 2026-11-29) – the connection badge keeps the bottom right, so both show at once (also with a touch).
    fn pixmaps(icon: super::status::Icon, mcp: bool) -> Vec<ksni::Icon> {
        use super::status::Icon;
        let files: [&[u8]; 3] = match (icon, mcp) {
            (Icon::Idle, false) => [
                include_bytes!("../icons/tray-linux/idle-22.png"),
                include_bytes!("../icons/tray-linux/idle-32.png"),
                include_bytes!("../icons/tray-linux/idle-64.png"),
            ],
            (Icon::Idle, true) => [
                include_bytes!("../icons/tray-linux/idle-mcp-22.png"),
                include_bytes!("../icons/tray-linux/idle-mcp-32.png"),
                include_bytes!("../icons/tray-linux/idle-mcp-64.png"),
            ],
            (Icon::Active, false) => [
                include_bytes!("../icons/tray-linux/active-22.png"),
                include_bytes!("../icons/tray-linux/active-32.png"),
                include_bytes!("../icons/tray-linux/active-64.png"),
            ],
            (Icon::Active, true) => [
                include_bytes!("../icons/tray-linux/active-mcp-22.png"),
                include_bytes!("../icons/tray-linux/active-mcp-32.png"),
                include_bytes!("../icons/tray-linux/active-mcp-64.png"),
            ],
            (Icon::Touch, false) => [
                include_bytes!("../icons/tray-linux/touch-22.png"),
                include_bytes!("../icons/tray-linux/touch-32.png"),
                include_bytes!("../icons/tray-linux/touch-64.png"),
            ],
            (Icon::Touch, true) => [
                include_bytes!("../icons/tray-linux/touch-mcp-22.png"),
                include_bytes!("../icons/tray-linux/touch-mcp-32.png"),
                include_bytes!("../icons/tray-linux/touch-mcp-64.png"),
            ],
        };
        files
            .iter()
            .filter_map(|bytes| tauri::image::Image::from_bytes(bytes).ok())
            .filter_map(|image| {
                Some(ksni::Icon {
                    width: i32::try_from(image.width()).ok()?,
                    height: i32::try_from(image.height()).ok()?,
                    data: super::argb32(image.rgba()),
                })
            })
            .collect()
    }

    struct Tray {
        app: AppHandle,
        model: Model,
    }

    /// Runs an action with the app core off the tray's D-Bus thread; errors become an engine alert.
    fn act(app: &AppHandle, f: impl FnOnce(&AppCore) -> Result<(), String> + Send + 'static) {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if let Some(core) = app.try_state::<AppCore>()
                && let Err(message) = f(&core)
            {
                use tauri::Emitter as _;
                let _ = app.emit(
                    "engine",
                    molecp_engine::events::Event::Alert {
                        title: "Action failed".into(),
                        message,
                    },
                );
            }
        });
    }

    fn item(label: impl Into<String>, f: impl Fn(&mut Tray) + Send + 'static) -> ksni::MenuItem<Tray> {
        StandardItem {
            label: label.into(),
            activate: Box::new(f),
            ..Default::default()
        }
        .into()
    }

    fn disabled(label: impl Into<String>) -> ksni::MenuItem<Tray> {
        StandardItem {
            label: label.into(),
            enabled: false,
            ..Default::default()
        }
        .into()
    }

    fn server_menu(a: &model::ActiveServer) -> ksni::MenuItem<Tray> {
        let mut items = Vec::new();
        let id = a.id.clone();
        if a.tunnel_active {
            let id = id.clone();
            items.push(item("Disconnect", move |t| {
                let id = id.clone();
                act(&t.app, move |c| {
                    c.engine.disconnect(&id);
                    Ok(())
                });
            }));
        } else if a.has_tunnel {
            let id = id.clone();
            items.push(item("Connect", move |t| {
                let id = id.clone();
                act(&t.app, move |c| connect::toggle_server(c, &id));
            }));
        }
        {
            let id = id.clone();
            let ready = a.terminal_ready;
            items.push(item(if ready { "Close Terminal" } else { "Open Terminal" }, move |t| {
                let id = id.clone();
                act(&t.app, move |c| {
                    if ready {
                        c.engine.close_terminal(&id);
                    } else {
                        c.engine.open_terminal(&id);
                    }
                    Ok(())
                });
            }));
        }
        if a.has_sftp {
            let id = id.clone();
            let mounted = a.mounted;
            items.push(item(if mounted { "Unmount" } else { "Mount" }, move |t| {
                let id = id.clone();
                act(&t.app, move |c| {
                    if mounted {
                        c.engine.unmount(&id);
                    } else {
                        c.engine.mount(&id);
                    }
                    Ok(())
                });
            }));
        }
        let sftp = a.has_sftp;
        items.push(item("Browse Files", move |t| {
            let (app, id) = (t.app.clone(), id.clone());
            act(&t.app, move |c| connect::windows::open_browser(&app, c, &id, sftp));
        }));
        for (name, server_ref) in &a.file_modules {
            let server_ref = server_ref.clone();
            items.push(item(format!("Browse Files: {name}"), move |t| {
                let (app, server_ref) = (t.app.clone(), server_ref.clone());
                act(&t.app, move |c| {
                    connect::windows::open_browser(&app, c, &server_ref, false)
                });
            }));
        }
        SubMenu {
            label: a.label.clone(),
            submenu: items,
            ..Default::default()
        }
        .into()
    }

    /// Left click on the icon: show the panel at the click (hosts send 0,0 when they don't know it), or hide it.
    pub(super) fn toggle_panel(app: &AppHandle, x: i32, y: i32, token: Option<String>) {
        let Some(panel) = app.get_webview_window("panel") else {
            crate::commands::show_main(app);
            return;
        };
        if panel.is_visible().unwrap_or(false) {
            let _ = panel.hide();
            return;
        }
        if super::panel_hid_just_now() {
            return;
        }
        let (cx, cy) = (f64::from(x), f64::from(y));
        let placed = if (x, y) == (0, 0) {
            None
        } else {
            match (app.monitor_from_point(cx, cy), panel.outer_size()) {
                (Ok(Some(monitor)), Ok(size)) => {
                    let work = monitor.work_area();
                    let area = super::placement::Area {
                        x: f64::from(work.position.x),
                        y: f64::from(work.position.y),
                        width: f64::from(work.size.width),
                        height: f64::from(work.size.height),
                    };
                    Some(super::placement::place(
                        (cx, cy),
                        (f64::from(size.width), f64::from(size.height)),
                        area,
                    ))
                }
                _ => None,
            }
        };
        super::panel_state().bottom = placed.and_then(|p| p.bottom);
        if let Some(p) = placed {
            // ignored on Wayland – the compositor places the window there
            let _ = panel.set_position(tauri::PhysicalPosition::new(p.x, p.y));
        }
        if let Some(token) = token {
            let _ = panel.with_webview(move |webview| {
                use gtk::prelude::{Cast as _, GtkWindowExt as _, WidgetExt as _};
                if let Some(window) = webview
                    .inner()
                    .toplevel()
                    .and_then(|w| w.downcast::<gtk::Window>().ok())
                {
                    window.set_startup_id(&token);
                }
            });
        }
        let _ = panel.show();
        super::focus_panel(&panel);
    }

    impl ksni::Tray for Tray {
        fn id(&self) -> String {
            "molecp".into()
        }
        fn title(&self) -> String {
            "MoleCP".into()
        }
        // Pixmaps instead of a theme icon name (hosts prefer a name when one is set).
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            pixmaps(self.model.icon, self.model.mcp)
        }
        fn attention_icon_pixmap(&self) -> Vec<ksni::Icon> {
            pixmaps(super::status::Icon::Touch, self.model.mcp)
        }
        fn status(&self) -> ksni::Status {
            if self.model.touch.is_some() {
                ksni::Status::NeedsAttention
            } else {
                ksni::Status::Active
            }
        }
        fn tool_tip(&self) -> ksni::ToolTip {
            let description = match (&self.model.touch, &self.model.blocker) {
                (Some(t), _) => format!("Touch your security key – {t}"),
                (None, Some(b)) => b.clone(),
                (None, None) => self.model.status.clone(),
            };
            ksni::ToolTip {
                title: "MoleCP".into(),
                description,
                ..Default::default()
            }
        }
        fn activate(&mut self, x: i32, y: i32) {
            // Wayland: only a window shown with the host's activation token gets the focus (and closes again when
            // it loses it). The token is only readable inside this call.
            let token = ksni::current_xdg_activation_token();
            let app = self.app.clone();
            tauri::async_runtime::spawn_blocking(move || toggle_panel(&app, x, y, token));
        }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            let m = &self.model;
            let mut items = Vec::new();
            if let Some(touch) = &m.touch {
                items.push(disabled(format!("Touch your security key – {touch}")));
                items.push(ksni::MenuItem::Separator);
            }
            if let Some(blocker) = &m.blocker {
                items.push(disabled(blocker.clone()));
                items.push(ksni::MenuItem::Separator);
            }
            for f in &m.favorites {
                let (id, on) = (f.id.clone(), f.checked);
                items.push(
                    CheckmarkItem {
                        label: f.label.clone(),
                        checked: f.checked,
                        activate: Box::new(move |t: &mut Self| {
                            let id = id.clone();
                            act(&t.app, move |c| {
                                if on {
                                    connect::disconnect_group(c, &id)
                                } else {
                                    connect::connect_group(c, &id)
                                }
                            });
                        }),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            if !m.favorites.is_empty() {
                items.push(ksni::MenuItem::Separator);
            }
            items.extend(m.active.iter().map(server_menu));
            if !m.active.is_empty() {
                items.push(ksni::MenuItem::Separator);
            }
            for (name, entries) in &m.groups {
                let submenu = entries
                    .iter()
                    .map(|e| {
                        let id = e.id.clone();
                        CheckmarkItem {
                            label: e.label.clone(),
                            checked: e.checked,
                            enabled: e.enabled,
                            activate: Box::new(move |t: &mut Self| {
                                let id = id.clone();
                                act(&t.app, move |c| connect::toggle_server(c, &id));
                            }),
                            ..Default::default()
                        }
                        .into()
                    })
                    .collect();
                items.push(
                    SubMenu {
                        label: name.clone(),
                        submenu,
                        ..Default::default()
                    }
                    .into(),
                );
            }
            if !m.groups.is_empty() {
                items.push(ksni::MenuItem::Separator);
            }
            items.push(disabled(m.status.clone()));
            items.push(item("Open Window", |t| crate::commands::show_main(&t.app)));
            if m.activity {
                items.push(item("Activity", |t| {
                    let app = t.app.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = crate::commands::activity_window_open(app).await {
                            eprintln!("{e}");
                        }
                    });
                }));
            }
            items.push(item("Settings", |t| {
                if let Err(e) = connect::windows::open_settings(&t.app, None) {
                    eprintln!("{e}");
                }
            }));
            items.push(disabled(format!("Version {}", m.version)));
            items.push(ksni::MenuItem::Separator);
            items.push(item("Quit", |t| connect::quit(&t.app)));
            items
        }
    }

    type TrayHandle = ksni::Handle<Tray>;

    /// Rebuilds the menu from a fresh overview and shows/clears the touch notification. Notifications are blocking
    /// D-Bus calls – they run on the blocking pool, never on an async worker.
    async fn refresh(
        app: &AppHandle,
        handle: &TrayHandle,
        notifier: Arc<Option<Notifier>>,
        last_touch: Arc<Mutex<Option<String>>>,
    ) {
        let app2 = app.clone();
        let built = tauri::async_runtime::spawn_blocking(move || {
            app2.try_state::<AppCore>()
                .map(|core| model::build(&connect::overview::collect(&core), &crate::commands::display_version()))
        })
        .await;
        let Ok(Some(model)) = built else { return };
        let touch = model.touch.clone();
        handle.update(|t| t.model = model).await;
        let _ = tauri::async_runtime::spawn_blocking(move || {
            let mut last = last_touch.lock().unwrap_or_else(PoisonError::into_inner);
            if *last == touch {
                return;
            }
            if let Some(n) = notifier.as_ref() {
                let _ = match &touch {
                    Some(text) => n.show(
                        &Notification {
                            tag: TOUCH_TAG.into(),
                            title: "Touch your security key".into(),
                            body: text.clone(),
                            action: None,
                        },
                        None,
                    ),
                    None => n.close(TOUCH_TAG),
                };
            }
            last.clone_from(&touch);
        })
        .await;
    }

    pub fn install(app: &AppHandle) {
        let tray = Tray {
            app: app.clone(),
            model: Model::default(),
        };
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let handle = match tray.spawn().await {
                Ok(h) => h,
                Err(e) => {
                    // No SNI host (GNOME without the AppIndicator extension): the app stays usable from its window.
                    eprintln!("Tray not available: {e}");
                    return;
                }
            };
            let notifier = Arc::new(
                tauri::async_runtime::spawn_blocking(|| Notifier::new("MoleCP").ok())
                    .await
                    .ok()
                    .flatten(),
            );
            let last_touch = Arc::new(Mutex::new(None::<String>));
            refresh(&app, &handle, notifier.clone(), last_touch.clone()).await;
            // Rebuild on state changes and when the MCP badge turns on/off (`mcp-busy`), at most every 300 ms
            // (log/progress events don't change the menu).
            let pending = Arc::new(AtomicBool::new(false));
            let (app2, handle2) = (app.clone(), handle.clone());
            let trigger = Arc::new(move || {
                if pending.swap(true, Ordering::SeqCst) {
                    return;
                }
                let (app, handle, notifier, last_touch, pending) = (
                    app2.clone(),
                    handle2.clone(),
                    notifier.clone(),
                    last_touch.clone(),
                    pending.clone(),
                );
                tauri::async_runtime::spawn(async move {
                    tokio_sleep(Duration::from_millis(300)).await;
                    pending.store(false, Ordering::SeqCst);
                    refresh(&app, &handle, notifier, last_touch).await;
                });
            });
            {
                let trigger = trigger.clone();
                app.listen("engine", move |event| {
                    let kind = serde_json::from_str::<serde_json::Value>(event.payload())
                        .ok()
                        .and_then(|v| v.get("kind").and_then(serde_json::Value::as_str).map(str::to_owned));
                    if !matches!(kind.as_deref(), Some("log" | "progress" | "dialog")) {
                        trigger();
                    }
                });
            }
            app.listen("mcp-busy", move |_| trigger());
        });
    }

    /// Sleep without a direct tokio dependency: a blocking sleep on the blocking pool.
    async fn tokio_sleep(d: Duration) {
        let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(d)).await;
    }
}

#[cfg(windows)]
pub fn install(app: &AppHandle) -> tauri::Result<()> {
    windows::install(app)
}

#[cfg(windows)]
mod windows {
    //! Notification-area icon on Windows (ADR 0064): colored icons like the Linux tray (SF Symbols are for Apple
    //! platforms only), a left click opens the panel above or below the icon (task bar at the bottom or top), a right
    //! click the native menu built from the same model as the Linux menu. Tooltip = status or the touch request.
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::Duration;

    use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
    use tauri::{AppHandle, Listener as _, Manager as _, Wry};

    use super::model::{self, Model};
    use crate::commands::connect;
    use crate::core::AppCore;

    /// 32 px: Windows scales it to the notification area (16 px at 100 %, 24 at 150 %, 32 at 200 %).
    fn icon_bytes(icon: super::status::Icon, mcp: bool) -> &'static [u8] {
        use super::status::Icon;
        match (icon, mcp) {
            (Icon::Idle, false) => include_bytes!("../icons/tray-linux/idle-32.png"),
            (Icon::Idle, true) => include_bytes!("../icons/tray-linux/idle-mcp-32.png"),
            (Icon::Active, false) => include_bytes!("../icons/tray-linux/active-32.png"),
            (Icon::Active, true) => include_bytes!("../icons/tray-linux/active-mcp-32.png"),
            (Icon::Touch, false) => include_bytes!("../icons/tray-linux/touch-32.png"),
            (Icon::Touch, true) => include_bytes!("../icons/tray-linux/touch-mcp-32.png"),
        }
    }

    /// What a menu item does – its menu id is `<action>:<argument>` (server ids and favorite ids are plain names).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Action {
        GroupOn,
        GroupOff,
        Toggle,
        Disconnect,
        OpenTerminal,
        CloseTerminal,
        Mount,
        Unmount,
        Browse,
        BrowseSftp,
        BrowseModule,
        Window,
        Activity,
        Settings,
        Quit,
    }

    const ACTIONS: [(Action, &str); 15] = [
        (Action::GroupOn, "group-on"),
        (Action::GroupOff, "group-off"),
        (Action::Toggle, "toggle"),
        (Action::Disconnect, "disconnect"),
        (Action::OpenTerminal, "terminal-open"),
        (Action::CloseTerminal, "terminal-close"),
        (Action::Mount, "mount"),
        (Action::Unmount, "unmount"),
        (Action::Browse, "browse"),
        (Action::BrowseSftp, "browse-sftp"),
        (Action::BrowseModule, "browse-module"),
        (Action::Window, "window"),
        (Action::Activity, "activity"),
        (Action::Settings, "settings"),
        (Action::Quit, "quit"),
    ];

    fn menu_id(action: Action, argument: &str) -> String {
        let name = ACTIONS.iter().find(|(a, _)| *a == action).map_or("", |(_, n)| n);
        format!("{name}:{argument}")
    }

    fn parse(id: &str) -> Option<(Action, &str)> {
        let (name, argument) = id.split_once(':')?;
        ACTIONS.iter().find(|(_, n)| *n == name).map(|(a, _)| (*a, argument))
    }

    /// A Windows menu reads `&` as the mnemonic mark – group and server names are shown as they are.
    fn text(label: &str) -> String {
        label.replace('&', "&&")
    }

    /// Runs an action with the app core off the event thread; errors become an engine alert.
    fn act(app: &AppHandle, f: impl FnOnce(&AppCore) -> Result<(), String> + Send + 'static) {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if let Some(core) = app.try_state::<AppCore>()
                && let Err(message) = f(&core)
            {
                use tauri::Emitter as _;
                let _ = app.emit(
                    "engine",
                    molecp_engine::events::Event::Alert {
                        title: "Action failed".into(),
                        message,
                    },
                );
            }
        });
    }

    fn run(app: &AppHandle, id: &str) {
        let Some((action, argument)) = parse(id) else { return };
        let arg = argument.to_owned();
        match action {
            Action::GroupOn => act(app, move |c| connect::connect_group(c, &arg)),
            Action::GroupOff => act(app, move |c| connect::disconnect_group(c, &arg)),
            Action::Toggle => act(app, move |c| connect::toggle_server(c, &arg)),
            Action::Disconnect => act(app, move |c| {
                c.engine.disconnect(&arg);
                Ok(())
            }),
            Action::OpenTerminal => act(app, move |c| {
                c.engine.open_terminal(&arg);
                Ok(())
            }),
            Action::CloseTerminal => act(app, move |c| {
                c.engine.close_terminal(&arg);
                Ok(())
            }),
            Action::Mount => act(app, move |c| {
                c.engine.mount(&arg);
                Ok(())
            }),
            Action::Unmount => act(app, move |c| {
                c.engine.unmount(&arg);
                Ok(())
            }),
            Action::Browse | Action::BrowseSftp | Action::BrowseModule => {
                let handle = app.clone();
                let sftp = action == Action::BrowseSftp;
                act(app, move |c| connect::windows::open_browser(&handle, c, &arg, sftp));
            }
            Action::Window => crate::commands::show_main(app),
            Action::Activity => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = crate::commands::activity_window_open(app).await {
                        eprintln!("{e}");
                    }
                });
            }
            Action::Settings => {
                if let Err(e) = connect::windows::open_settings(app, None) {
                    eprintln!("{e}");
                }
            }
            Action::Quit => connect::quit(app),
        }
    }

    type Item = Box<dyn IsMenuItem<Wry>>;

    fn item(app: &AppHandle, label: &str, action: Action, argument: &str) -> tauri::Result<Item> {
        Ok(Box::new(MenuItem::with_id(
            app,
            menu_id(action, argument),
            text(label),
            true,
            None::<&str>,
        )?))
    }

    fn disabled(app: &AppHandle, label: &str) -> tauri::Result<Item> {
        Ok(Box::new(MenuItem::new(app, text(label), false, None::<&str>)?))
    }

    fn separator(app: &AppHandle) -> tauri::Result<Item> {
        Ok(Box::new(PredefinedMenuItem::separator(app)?))
    }

    fn submenu(app: &AppHandle, label: &str, items: &[Item]) -> tauri::Result<Item> {
        let refs: Vec<&dyn IsMenuItem<Wry>> = items.iter().map(AsRef::as_ref).collect();
        Ok(Box::new(Submenu::with_items(app, text(label), true, &refs)?))
    }

    fn server_menu(app: &AppHandle, a: &model::ActiveServer) -> tauri::Result<Item> {
        let mut items = Vec::new();
        if a.tunnel_active {
            items.push(item(app, "Disconnect", Action::Disconnect, &a.id)?);
        } else if a.has_tunnel {
            items.push(item(app, "Connect", Action::Toggle, &a.id)?);
        }
        items.push(if a.terminal_ready {
            item(app, "Close Terminal", Action::CloseTerminal, &a.id)?
        } else {
            item(app, "Open Terminal", Action::OpenTerminal, &a.id)?
        });
        if a.has_sftp {
            items.push(if a.mounted {
                item(app, "Unmount", Action::Unmount, &a.id)?
            } else {
                item(app, "Mount", Action::Mount, &a.id)?
            });
        }
        let browse = if a.has_sftp { Action::BrowseSftp } else { Action::Browse };
        items.push(item(app, "Browse Files", browse, &a.id)?);
        for (name, server_ref) in &a.file_modules {
            items.push(item(
                app,
                &format!("Browse Files: {name}"),
                Action::BrowseModule,
                server_ref,
            )?);
        }
        submenu(app, &a.label, &items)
    }

    /// The menu of the right click – the same entries as the Linux tray menu.
    fn menu(app: &AppHandle, m: &Model) -> tauri::Result<Menu<Wry>> {
        let mut items: Vec<Item> = Vec::new();
        if let Some(touch) = &m.touch {
            items.push(disabled(app, &format!("Touch your security key – {touch}"))?);
            items.push(separator(app)?);
        }
        if let Some(blocker) = &m.blocker {
            items.push(disabled(app, blocker)?);
            items.push(separator(app)?);
        }
        for f in &m.favorites {
            let action = if f.checked { Action::GroupOff } else { Action::GroupOn };
            items.push(Box::new(CheckMenuItem::with_id(
                app,
                menu_id(action, &f.id),
                text(&f.label),
                true,
                f.checked,
                None::<&str>,
            )?));
        }
        if !m.favorites.is_empty() {
            items.push(separator(app)?);
        }
        for a in &m.active {
            items.push(server_menu(app, a)?);
        }
        if !m.active.is_empty() {
            items.push(separator(app)?);
        }
        for (name, entries) in &m.groups {
            let mut sub: Vec<Item> = Vec::new();
            for e in entries {
                sub.push(Box::new(CheckMenuItem::with_id(
                    app,
                    menu_id(Action::Toggle, &e.id),
                    text(&e.label),
                    e.enabled,
                    e.checked,
                    None::<&str>,
                )?));
            }
            items.push(submenu(app, name, &sub)?);
        }
        if !m.groups.is_empty() {
            items.push(separator(app)?);
        }
        items.push(disabled(app, &m.status)?);
        items.push(item(app, "Open Window", Action::Window, "")?);
        if m.activity {
            items.push(item(app, "Activity", Action::Activity, "")?);
        }
        items.push(item(app, "Settings", Action::Settings, "")?);
        items.push(disabled(app, &format!("Version {}", m.version))?);
        items.push(separator(app)?);
        items.push(item(app, "Quit", Action::Quit, "")?);
        let refs: Vec<&dyn IsMenuItem<Wry>> = items.iter().map(AsRef::as_ref).collect();
        Menu::with_items(app, &refs)
    }

    /// Windows cuts a tooltip at 127 characters.
    fn tooltip(m: &Model) -> String {
        let line = match (&m.touch, &m.blocker) {
            (Some(t), _) => format!("Touch your security key – {t}"),
            (None, Some(b)) => b.clone(),
            (None, None) => m.status.clone(),
        };
        let text = format!("MoleCP – {line}");
        text.chars().take(127).collect()
    }

    /// Left click: the panel at the icon – above it with the task bar at the bottom (it then grows upwards), below it
    /// with the task bar at the top – or hidden when it is open.
    pub(super) fn toggle_panel(app: &AppHandle, rect: tauri::Rect) {
        let Some(panel) = app.get_webview_window("panel") else {
            crate::commands::show_main(app);
            return;
        };
        if panel.is_visible().unwrap_or(false) {
            let _ = panel.hide();
            return;
        }
        if super::panel_hid_just_now() {
            return;
        }
        let scale = panel.scale_factor().unwrap_or(1.0);
        let pos = rect.position.to_physical::<f64>(scale);
        let size = rect.size.to_physical::<f64>(scale);
        let center = pos.x + size.width / 2.0;
        let placed = match (app.monitor_from_point(center, pos.y), panel.outer_size()) {
            (Ok(Some(monitor)), Ok(panel_size)) => {
                let work = monitor.work_area();
                let area = super::placement::Area {
                    x: f64::from(work.position.x),
                    y: f64::from(work.position.y),
                    width: f64::from(work.size.width),
                    height: f64::from(work.size.height),
                };
                // the icon's top edge for a bottom task bar, its bottom edge for a top one
                let lower_half = pos.y >= area.y + area.height / 2.0;
                let click = (center, if lower_half { pos.y } else { pos.y + size.height });
                Some(super::placement::place(
                    click,
                    (f64::from(panel_size.width), f64::from(panel_size.height)),
                    area,
                ))
            }
            _ => None,
        };
        super::panel_state().bottom = placed.and_then(|p| p.bottom);
        if let Some(p) = placed {
            let _ = panel.set_position(tauri::PhysicalPosition::new(p.x, p.y));
        }
        let _ = panel.show();
        super::focus_panel(&panel);
    }

    /// Icon, tooltip and menu from a fresh overview – each only when it changed (a rebuilt menu while it is open
    /// would close it).
    fn refresh(app: &AppHandle, tray: &TrayIcon, last: &Mutex<Option<Model>>) {
        let Some(core) = app.try_state::<AppCore>() else { return };
        let model = model::build(&connect::overview::collect(&core), &crate::commands::display_version());
        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.as_ref() == Some(&model) {
            return;
        }
        if last.as_ref().is_none_or(|l| (l.icon, l.mcp) != (model.icon, model.mcp))
            && let Ok(image) = tauri::image::Image::from_bytes(icon_bytes(model.icon, model.mcp))
        {
            let _ = tray.set_icon(Some(image));
        }
        let _ = tray.set_tooltip(Some(tooltip(&model)));
        match menu(app, &model) {
            Ok(menu) => {
                let _ = tray.set_menu(Some(menu));
            }
            Err(e) => eprintln!("tray menu: {e}"),
        }
        *last = Some(model);
    }

    pub fn install(app: &AppHandle) -> tauri::Result<()> {
        let icon = tauri::image::Image::from_bytes(icon_bytes(super::status::Icon::Idle, false))?;
        let tray = TrayIconBuilder::with_id("main")
            .icon(icon)
            .tooltip("MoleCP")
            .show_menu_on_left_click(false)
            .on_menu_event(|app, event| run(app, event.id().as_ref()))
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    rect,
                    ..
                } = event
                {
                    let app = tray.app_handle().clone();
                    tauri::async_runtime::spawn_blocking(move || toggle_panel(&app, rect));
                }
            })
            .build(app)?;
        let last: Arc<Mutex<Option<Model>>> = Arc::new(Mutex::new(None));
        let pending = Arc::new(AtomicBool::new(false));
        let update = {
            let (app, tray, last, pending) = (app.clone(), tray.clone(), last.clone(), pending.clone());
            Arc::new(move || {
                pending.store(false, Ordering::SeqCst);
                refresh(&app, &tray, &last);
            })
        };
        {
            let update = update.clone();
            tauri::async_runtime::spawn_blocking(move || update());
        }
        // rebuilt on state changes and when the MCP badge turns on/off, at most every 300 ms
        let trigger = Arc::new(move || {
            if pending.swap(true, Ordering::SeqCst) {
                return;
            }
            let update = update.clone();
            tauri::async_runtime::spawn_blocking(move || {
                std::thread::sleep(Duration::from_millis(300));
                update();
            });
        });
        {
            let trigger = trigger.clone();
            app.listen("engine", move |event| {
                let kind = serde_json::from_str::<serde_json::Value>(event.payload())
                    .ok()
                    .and_then(|v| v.get("kind").and_then(serde_json::Value::as_str).map(str::to_owned));
                if !matches!(kind.as_deref(), Some("log" | "progress" | "dialog")) {
                    trigger();
                }
            });
        }
        app.listen("mcp-busy", move |_| trigger());
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn menu_ids_round_trip() {
            for (action, _) in ACTIONS {
                let id = menu_id(action, "shop+files");
                assert_eq!(parse(&id), Some((action, "shop+files")), "{id}");
            }
            assert_eq!(parse("nonsense"), None);
            assert_eq!(text("R&D"), "R&&D");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use crate::commands::connect::overview::{self, Inputs};
    use molecp_engine::servers::Catalog;
    use molecp_engine::settings::{FavoriteGroup, Settings};

    #[test]
    fn tray_model_from_overview() {
        let catalog = Catalog {
            servers: molecp_core::connections::servers_of(
                "- name: s1\n  group: dep\n  host: h\n  modules:\n    - type: terminal\n\
                 \x20   - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33001\n      target: /x.sock\n\
                 \x20   - type: files\n\
                 - name: s2\n  group: other\n  host: h\n  modules:\n    - type: terminal\n    - type: files\n",
            )
            .unwrap(),
            ..Catalog::default()
        };
        let mut settings = Settings::with_default_login("u", "");
        settings.connect_servers.insert("s1".into());
        settings.favorite_groups.push(FavoriteGroup {
            id: "G".into(),
            name: "Daily".into(),
            server_ids: vec!["s1".into()],
        });
        let snapshot = molecp_engine::Snapshot {
            servers: Vec::new(),
            sessions: Vec::new(),
            browsers: Vec::new(),
            touch_notices: Vec::new(),
            connection_blocker: None,
            mount_blocker: None,
            drop_notices: Vec::new(),
            security_key_present: true,
            security_key_used: false,
            active_tunnels: 0,
            mounted: 0,
        };
        let inputs = Inputs {
            snapshot,
            has_saved_secrets: false,
            lock_remaining: None,
            touch: None,
            terminal_app_name: "Terminal".into(),
            conflicts: Vec::new(),
            mcp_busy: false,
            ai_sources: Vec::new(),
            network_run: None,
        };
        let o = overview::build(&catalog, &settings, &inputs);
        let label = super::status::build(&o);
        assert_eq!(label.icon, super::status::Icon::Idle);
        assert_eq!(label.title, "");
        let m = super::model::build(&o, "Beta");
        assert_eq!(m.favorites[0].label, "Daily (0/1)");
        assert!(!m.favorites[0].checked);
        assert_eq!(m.groups.len(), 1, "only groups with Connect servers");
        assert_eq!(m.groups[0].1[0].id, "s1");
        assert!(m.active.is_empty());
        assert_eq!(m.status, "0 tunnels");
        let touching = Inputs {
            touch: Some("1/2 Jump host".into()),
            ..inputs
        };
        let label = super::status::build(&overview::build(&catalog, &settings, &touching));
        assert_eq!(label.icon, super::status::Icon::Touch);
        // the MCP badge only while MCP access is on – log files are not needed
        let calling = Inputs {
            mcp_busy: true,
            ..touching
        };
        let mcp_off = Settings {
            mcp_enabled: false,
            ..settings.clone()
        };
        assert!(!super::status::build(&overview::build(&catalog, &mcp_off, &calling)).mcp);
        let recording = Settings {
            mcp_enabled: true,
            mcp_log_enabled: false,
            ..settings
        };
        let o = overview::build(&catalog, &recording, &calling);
        assert!(super::status::build(&o).mcp && super::model::build(&o, "Beta").mcp);

        // AI access (ADR 0066): an AI favorite counts its sources; the whole connection never includes them
        let source = |module: &str, state: &'static str| overview::AiSourceView {
            id: format!("log:s1/{module}"),
            kind: "logs",
            module: module.into(),
            device_key: module.into(),
            target: "/var/log/x.log".into(),
            state,
            message: None,
            entry: format!("s1:ai:logs/{module}"),
        };
        let mut ai_settings = recording.clone();
        ai_settings.favorite_groups[0].server_ids = vec!["s1:ai:logs".into(), "s1:ai:logs/b".into()];
        let ai_inputs = Inputs {
            ai_sources: vec![("s1".into(), source("a", "on")), ("s1".into(), source("b", "off"))],
            ..calling
        };
        let m = super::model::build(&overview::build(&catalog, &ai_settings, &ai_inputs), "Beta");
        assert_eq!(
            m.favorites[0].label, "Daily (0/2)",
            "all logs: one of two open → not up"
        );
        assert!(!m.favorites[0].checked, "AI access counts only when fully open");
        assert_eq!(m.status, "0 tunnels · 1 open for AI");
        assert_eq!(m.active[0].id, "s1", "an open AI source makes the connection active");
        ai_settings.favorite_groups[0].server_ids = vec!["s1:ai:logs/a".into()];
        let m = super::model::build(&overview::build(&catalog, &ai_settings, &ai_inputs), "Beta");
        assert_eq!(m.favorites[0].label, "Daily (1/1)");
        assert!(m.favorites[0].checked);
    }

    #[test]
    fn mac_tray_templates() {
        // same size per pair: the MCP variant must not move the menu bar items next to it
        for state in ["idle", "active"] {
            let dir = format!("{}/icons/tray", env!("CARGO_MANIFEST_DIR"));
            let plain = tauri::image::Image::from_bytes(&std::fs::read(format!("{dir}/{state}.png")).unwrap()).unwrap();
            let mcp =
                tauri::image::Image::from_bytes(&std::fs::read(format!("{dir}/{state}-mcp.png")).unwrap()).unwrap();
            assert_eq!((plain.width(), plain.height()), (mcp.width(), mcp.height()), "{state}");
            assert_ne!(plain.rgba(), mcp.rgba(), "{state}");
        }
    }

    #[test]
    fn linux_tray_pixmaps() {
        assert_eq!(super::argb32(&[1, 2, 3, 4, 5, 6, 7, 8]), vec![4, 1, 2, 3, 8, 5, 6, 7]);
        // every rendered file decodes, has its size and visible pixels
        for state in ["idle", "active", "touch", "idle-mcp", "active-mcp", "touch-mcp"] {
            for size in [22u32, 32, 64] {
                let path = format!("{}/icons/tray-linux/{state}-{size}.png", env!("CARGO_MANIFEST_DIR"));
                let bytes = std::fs::read(&path).unwrap();
                let image = tauri::image::Image::from_bytes(&bytes).unwrap();
                assert_eq!((image.width(), image.height()), (size, size), "{path}");
                assert!(image.rgba().chunks_exact(4).any(|p| p[3] == 255), "{path}");
            }
        }
    }

    #[test]
    #[allow(clippy::float_cmp)] // exact values (sums of whole pixels)
    fn linux_panel_placement() {
        use super::placement::{Area, Placement, place};
        // 1920×1080 screen, task bar 44 px at the bottom
        let area = Area {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1036.0,
        };
        // click on the icon in the bottom bar → above it, bottom edge anchored
        assert_eq!(
            place((1700.0, 1060.0), (340.0, 460.0), area),
            Placement {
                x: 1530.0,
                y: 1030.0 - 460.0,
                bottom: Some(1030.0)
            }
        );
        // icon at the right edge → kept on screen
        assert_eq!(place((1915.0, 1060.0), (340.0, 460.0), area).x, 1920.0 - 340.0 - 6.0);
        // bar at the top → below the click, no anchor
        let top_bar = Area { y: 30.0, ..area };
        assert_eq!(
            place((100.0, 15.0), (340.0, 460.0), top_bar),
            Placement {
                x: 6.0,
                y: 36.0,
                bottom: None
            }
        );
        // taller than the space above the click → starts at the top of the work area
        assert_eq!(place((900.0, 1060.0), (340.0, 2000.0), area).y, 6.0);
    }
}
