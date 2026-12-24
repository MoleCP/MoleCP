//! MoleCP – app shell. Starts without a window (menu bar / tray mode, ADR 0012/0013), the panel opens
//! from the tray icon (macOS) or a native tray menu (Linux, `StatusNotifierItem` – ADR 0028).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod auth_setup;
mod commands;
mod core;
mod dialogs;
mod focus;
mod hotkey;
mod instance;
mod tray;

use tauri::Manager as _;

use crate::commands::Handler;

/// Command modules (each owns its names + generated handler); the invoke handler dispatches by name.
fn handlers() -> Vec<(&'static [&'static str], Handler)> {
    vec![
        (commands::COMMANDS, commands::handler()),
        (commands::connect::COMMANDS, commands::connect::handler()),
        (commands::servers::COMMANDS, commands::servers::handler()),
        (commands::data::COMMANDS, commands::data::handler()),
    ]
}

/// The only commands an askpass / approval dialog window (`dialog-<id>`) may call. Those windows pop up unasked and
/// show text ssh or an MCP client chose; every other command (secrets, settings, connections, queries) is refused
/// there – least privilege per window instead of one capability for all windows (audit 2026-11-30, ADR 0046).
const DIALOG_COMMANDS: &[&str] = &["dialog_get", "dialog_answer", "app_info", "open_host_key_pin"];

/// The What's new window (plan 2026-12-update-notice): its state, the download link and its one setting.
const UPDATE_COMMANDS: &[&str] = &[
    "update_state",
    "open_update",
    "update_popup_get",
    "update_popup_set",
    "app_info",
    // the quarantine command (macOS): copy it, open an empty terminal
    "copy_text",
    "requirement_terminal",
];

/// May the window with this label call this app command?
fn window_may_call(label: &str, command: &str) -> bool {
    if label == commands::connect::windows::UPDATE_WINDOW {
        return UPDATE_COMMANDS.contains(&command);
    }
    !label.starts_with("dialog-") || DIALOG_COMMANDS.contains(&command)
}

/// Menu bar mode: the Dock icon only while a titled window (main, settings, browser, Data window) is visible
/// Panel and dialogs don't count.
fn hide_dock_icon_if_no_window(app: &tauri::AppHandle) {
    let titled_visible = app.webview_windows().iter().any(|(label, w)| {
        label != "panel"
            && label != commands::connect::windows::UPDATE_WINDOW
            && !label.starts_with("dialog-")
            && w.is_visible().unwrap_or(false)
    });
    #[cfg(target_os = "macos")]
    if !titled_visible {
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = titled_visible;
}

fn main() {
    // MCP clients start the AppImage itself with `--mcp` (its mount path `/tmp/.mount_…` changes with every start, so
    // the bundled molecp-cli cannot be registered – 2026-11-29): hand over to it before anything of the app starts.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--mcp" || a == "--agent-hook") {
        let cli = std::env::current_exe().ok().and_then(|exe| {
            exe.parent()
                .map(|dir| dir.join(molecp_platform::tools::executable_name("molecp-cli")))
        });
        if let Some(cli) = cli {
            let error = molecp_platform::procs::exec(&cli, &args);
            eprintln!("molecp-cli could not be started: {error}");
        }
        std::process::exit(1);
    }
    // One app per user: a second start brings the running one to the front and ends here (ADR 0064).
    let instance = instance::claim(&args);
    // Windows (ADR 0064): every child (ssh, curl, database clients) ends with the app – also after a crash, no
    // orphaned tunnels holding ports. A no-op elsewhere.
    if let Err(error) = molecp_platform::procs::end_children_with_app() {
        eprintln!("MoleCP: children are not tied to the app: {error}");
    }
    let handlers = handlers();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(move |invoke| {
            let command = invoke.message.command().to_owned();
            if !window_may_call(invoke.message.webview_ref().label(), &command) {
                invoke
                    .resolver
                    .reject(format!("“{command}” is not available in this window"));
                return true;
            }
            match handlers.iter().find(|(names, _)| names.contains(&command.as_str())) {
                Some((_, handler)) => handler(invoke),
                None => false,
            }
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            // a real first start: no settings and no connections yet (also after a full Reset) → the setup wizard opens
            // – the one window the app shows unasked (rule 00: windows only when the user triggered them)
            let first_start =
                !molecp_engine::settings::settings_path().exists() && !commands::servers::editor::store_path().exists();
            let core = core::AppCore::start(app.handle());
            let show_window = core.settings().show_window_at_launch;
            #[cfg(target_os = "macos")]
            commands::apply_appearance(app.handle(), core.settings().appearance);
            app.manage(core);
            commands::connect::init(app.handle());
            commands::servers::init(app.handle());
            commands::data::init(app.handle());
            tray::install(app.handle())?;
            // the panel's global shortcut (ADR 0071) – registering waits for the main thread, so not from here
            let shortcut = core_hotkey(app.handle());
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                if let Err(e) = hotkey::apply(&handle, &shortcut) {
                    eprintln!("{e}");
                }
            });
            // Linux AppImage: desktop entry + logo so Wayland shows the logo in the title bar (platform::desktop).
            std::thread::spawn(|| {
                let icon = include_bytes!("../icons/128x128@2x.png");
                if let Err(e) = molecp_platform::desktop::integrate_appimage(icon, 256) {
                    eprintln!("desktop entry for the AppImage could not be written: {e}");
                }
            });
            // first start: the default "Open at login" (on) is written once (files – off the main thread)
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                if let Some(core) = handle.try_state::<core::AppCore>() {
                    commands::servers::settings::apply_login_item_default(&core);
                }
            });
            if first_start {
                if let Err(e) = commands::connect::windows::open_setup(app.handle()) {
                    eprintln!("{e}");
                }
            } else if show_window {
                commands::show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Focused(focused) = event {
                focus::note(window.label(), *focused);
            }
            match (window.label(), event) {
                // A dialog window closed without an answer = cancel (the server thread must not block forever).
                (label, tauri::WindowEvent::Destroyed) if label.starts_with("dialog-") => {
                    if let Some(id) = label.strip_prefix("dialog-").and_then(|s| s.parse().ok())
                        && let Some(core) = window.app_handle().try_state::<core::AppCore>()
                    {
                        core.dialogs.finish(id, dialogs::Answer::Cancel);
                    }
                }
                // A drop without file paths = a drag between file browsers (or one dropped elsewhere in the app).
                (label, tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. })) if paths.is_empty() => {
                    commands::connect::note_internal_drop(window.app_handle(), label);
                }
                ("panel", tauri::WindowEvent::Focused(true)) => tray::note_panel_focused(window.app_handle()),
                // The panel behaves like a menu: it closes when it loses focus.
                ("panel", tauri::WindowEvent::Focused(false)) => {
                    let _ = window.hide();
                    tray::note_panel_hidden();
                }
                // the activity window (ADR 0040) and the main window are closed for real (a hidden main window kept its
                // web view and grew to 2 GB, 2026-12-09 – `commands::show_main` creates a new one); the Dock icon
                // follows the titled windows left
                ("activity" | "main", tauri::WindowEvent::Destroyed) => {
                    hide_dock_icon_if_no_window(window.app_handle());
                }
                // a sidebar page in its own window (ADR 0061 addendum) – closed for real like the main window
                (label, tauri::WindowEvent::Destroyed) if label.starts_with("page-") => {
                    hide_dock_icon_if_no_window(window.app_handle());
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            eprintln!("MoleCP could not start: {e}");
            std::process::exit(1);
        }
    };
    app.run(move |handle, event| {
        if let (tauri::RunEvent::Ready, Some(instance)) = (&event, &instance) {
            instance::serve(instance, handle);
        }
        if let tauri::RunEvent::Exit = event {
            // from here on a new start waits for the end of this process (ending tunnels takes a moment)
            if let Some(instance) = &instance {
                instance.quitting();
            }
            let reset = handle
                .try_state::<core::AppCore>()
                .is_some_and(|core| core.settings_frozen());
            if !reset {
                commands::data::flush(handle); // Data tab query tabs (delayed save)
            }
            if let Some(core) = handle.try_state::<core::AppCore>() {
                core.shutdown();
            }
            if reset {
                // the web view may have written its storage again while closing (ADR 0039)
                for dir in molecp_platform::paths::webview_dirs() {
                    let _ = std::fs::remove_dir_all(dir);
                }
            }
        }
    });
}

/// The panel's shortcut from the settings (empty = none).
fn core_hotkey(app: &tauri::AppHandle) -> String {
    use tauri::Manager as _;
    app.try_state::<core::AppCore>()
        .map(|core| core.settings().panel.hotkey)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_windows_only_reach_dialog_commands() {
        assert!(window_may_call("dialog-7", "dialog_answer"));
        assert!(!window_may_call("dialog-7", "secrets_show_master_key"));
        assert!(!window_may_call("dialog-7", "settings_set"));
        assert!(window_may_call("main", "settings_set"));
        assert!(window_may_call("settings", "dialog_get"));
        assert!(window_may_call("update", "open_update") && window_may_call("update", "update_popup_set"));
        assert!(!window_may_call("update", "settings_patch") && !window_may_call("update", "tunnel_connect"));
        for name in UPDATE_COMMANDS {
            assert!(handlers().iter().any(|(names, _)| names.contains(name)), "{name}");
        }
        // every allowed name exists (a rename must not silently lock the dialogs out)
        for name in DIALOG_COMMANDS {
            assert!(handlers().iter().any(|(names, _)| names.contains(name)), "{name}");
        }
    }
}
