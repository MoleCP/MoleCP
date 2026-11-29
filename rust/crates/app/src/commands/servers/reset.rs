//! Settings → General → Reset (ADR 0039): "Clear Cache" and "Clear Cache & Config". The preview lists what exists on
//! this computer (with sizes); the run removes exactly that (`molecp_data::reset`). "Clear Cache & Config" first ends
//! every connection and session, freezes the settings (nothing is saved any more) and quits the app afterwards – the
//! app itself is removed by the user the usual way (the preview says how).

use molecp_core::reset::Level;
use molecp_data::reset::{self as reset_files, Context, Hooks, Paths};
use serde::Serialize;
use tauri::AppHandle;

use super::{CmdResult, blocking};
use crate::core::AppCore;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetStepView {
    pub title: String,
    pub detail: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetManualView {
    pub title: String,
    pub command: String,
}

/// How the user removes the app itself.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallHint {
    pub text: String,
    /// A command to copy (`.deb`).
    pub command: Option<String>,
    /// The file / bundle to delete (`~/…`).
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetPreview {
    pub level: &'static str,
    pub steps: Vec<ResetStepView>,
    pub manual: Vec<ResetManualView>,
    pub uninstall: UninstallHint,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetOutcomeView {
    pub title: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetResult {
    pub outcomes: Vec<ResetOutcomeView>,
    /// "Clear Cache & Config" without errors: the app quits by itself in a moment.
    pub quitting: bool,
}

fn level(text: &str) -> CmdResult<Level> {
    Level::parse(text).ok_or_else(|| "Unknown reset level".to_owned())
}

fn context() -> Context {
    Context {
        paths: Paths::system(),
        cli_binary: super::mcp_binary(),
        own_pid: std::process::id(),
        secrets_exist: molecp_auth::secret_items_exist(),
        claude_desktop_running: molecp_data::registration::claude_desktop_running(),
    }
}

/// AppImage: the file; macOS: the bundle; a package below `/usr`: the package manager's command.
fn uninstall_hint() -> UninstallHint {
    if let Some(appimage) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) {
        return UninstallHint {
            text: "Then delete the AppImage file.".into(),
            command: None,
            path: Some(molecp_platform::paths::tilde(std::path::Path::new(&appimage))),
        };
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let text = exe.to_string_lossy().into_owned();
    if let Some(index) = text.find(".app/") {
        return UninstallHint {
            text: "Then move MoleCP.app to the Trash.".into(),
            command: None,
            path: Some(molecp_platform::paths::tilde(std::path::Path::new(&text[..index + 4]))),
        };
    }
    if text.starts_with("/usr/") {
        return UninstallHint {
            text: "Then remove the package in a terminal:".into(),
            command: Some("sudo apt remove molecp".into()),
            path: None,
        };
    }
    UninstallHint {
        text: "Then delete the app the way you installed it.".into(),
        command: None,
        path: Some(molecp_platform::paths::tilde(&exe)),
    }
}

#[tauri::command]
pub async fn reset_preview(app: AppHandle, level: String) -> CmdResult<ResetPreview> {
    let level = self::level(&level)?;
    blocking(app, move |_, _| {
        let plan = reset_files::plan(level, &context());
        Ok(ResetPreview {
            level: level.as_str(),
            steps: plan
                .steps
                .iter()
                .map(|s| ResetStepView {
                    title: s.title.clone(),
                    detail: s.detail.clone(),
                    bytes: s.bytes,
                })
                .collect(),
            manual: plan
                .manual
                .iter()
                .map(|m| ResetManualView {
                    title: m.title.clone(),
                    command: m.command.clone(),
                })
                .collect(),
            uninstall: uninstall_hint(),
        })
    })
    .await
}

fn run(core: &AppCore, level: Level) -> Vec<ResetOutcomeView> {
    let ctx = context();
    if level == Level::All {
        core.shutdown_for_reset();
    }
    let plan = reset_files::plan(level, &ctx);
    let delete_secrets = || {
        core.auth.delete_all();
        // the secrets file's master key too (ADR 0043) – every item of the service
        molecp_platform::secrets::system_store(molecp_auth::app_store_id())
            .delete_all()
            .map_err(|e| e.to_string())
    };
    let clear_catalogs = || super::file_sources::clear_rebuilt_catalogs(core);
    let clear_mcp_log = || core.mcp_log.delete_all();
    let hooks = Hooks {
        delete_secrets: &delete_secrets,
        clear_catalogs: Some(&clear_catalogs),
        clear_mcp_log: Some(&clear_mcp_log),
    };
    reset_files::run(&plan, &ctx, &hooks)
        .into_iter()
        .map(|o| ResetOutcomeView {
            title: o.title,
            error: o.error,
        })
        .collect()
}

/// Runs the reset. "Clear Cache & Config" quits the app afterwards (after a moment, so the window can say so); when a
/// step failed it stays open to show it – settings are frozen either way.
#[tauri::command]
pub async fn reset_run(app: AppHandle, level: String) -> CmdResult<ResetResult> {
    let level = self::level(&level)?;
    let handle = app.clone();
    blocking(app, move |core, _| {
        let outcomes = run(core, level);
        let quitting = level == Level::All && outcomes.iter().all(|o| o.error.is_none());
        if quitting {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                handle.exit(0);
            });
        }
        Ok(ResetResult { outcomes, quitting })
    })
    .await
}

/// "Quit" after a "Clear Cache & Config" that reported errors.
#[tauri::command]
pub async fn reset_quit(app: AppHandle) -> CmdResult<()> {
    let handle = app.clone();
    blocking(app, move |core, _| {
        if !core.settings_frozen() {
            return Err("No reset is running".to_owned());
        }
        handle.exit(0);
        Ok(())
    })
    .await
}
