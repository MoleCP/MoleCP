# 0032 Linux tray: left click opens the panel window, right click the native menu
**Status:** accepted (supersedes the tray part of ADR 0028)
**Context:** ADR 0028 made the macOS panel a flat native DBusMenu on Linux, because Wayland does not let an app place
a window at the tray icon. The first Linux test on CachyOS/KDE (2026-11-24) found the menu "a bit disappointing":
no search, no switches, no colors, favorites only as check items. The panel (Vue, `#/panel`) already exists on every
platform.
**Decision:** SNI `Activate` (left click) shows the panel window (`ItemIsMenu` false, `ksni::Tray::activate`); a
second click or losing the focus hides it. The right click keeps the native menu with the quick actions – also the
fallback on hosts that never send `Activate` (some GNOME AppIndicator versions). Placement (`tray::placement`,
pure): centered on the click, above it when the click is in the lower half of the screen (bottom task bar; the bottom
edge stays while the panel sizes to its content – `windows::panel_set_height`), below it otherwise, inside the work
area. On Wayland `set_position` is ignored: the compositor places the window (KDE: by its placement policy). The
host's XDG activation token (`ksni::current_xdg_activation_token`, only readable inside `activate`) is handed to the
window with `gtk_window_set_startup_id` – without it Wayland shows the panel without focus, so typing in the search
and closing on focus loss would not work. A click on the icon first blurs the panel (it hides) and then arrives as
`activate`; an `activate` within 500 ms after a blur-hide does not reopen it (UI only, no security decision).
**Consequences:** `gtk` (0.18, already in the build through Tauri) is a direct Linux dependency of `molecp-app`.
On Wayland the panel is not at the icon; without a token (host too old) it may open without focus – a click into it
fixes that. Needs real desktop tests: KDE X11/Wayland, GNOME with the AppIndicator extension.
**Rejected:** a KDE Plasmoid (second toolkit, QML, KDE only); layer-shell positioning (not in GTK3/Tauri, not on
GNOME); keeping only the menu.
