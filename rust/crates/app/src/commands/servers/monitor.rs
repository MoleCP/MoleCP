//! Monitor tab (ADR 0058): checks, editor, toggles, export / import. The runner and the file live in
//! `molecp_data::monitor`; every command checks its input there again (`CheckDraft::to_check`). Secrets go from the
//! editor to Rust once and never back (`secretSaved` only).

use molecp_data::monitor::{
    CheckDraft, DependencyOption, FolderView, ImportItem, Monitor, MonitorView, TestResult, Typed,
};
use serde::Serialize;
use tauri::AppHandle;

use super::{CmdResult, blocking, panels, tilde};

/// Largest import file – a monitor file of hundreds of checks is far below.
const MAX_IMPORT: u64 = 1024 * 1024;

fn checked_id(id: &str) -> CmdResult<&str> {
    if id.is_empty() || id.len() > 64 || id.chars().any(|c| c.is_control() || c == ' ') {
        return Err("Invalid check id".into());
    }
    Ok(id)
}

fn checked_ids(ids: &[String]) -> CmdResult<()> {
    for id in ids {
        checked_id(id)?;
    }
    Ok(())
}

fn secret_value(secret: Option<String>) -> CmdResult<Option<String>> {
    match secret {
        Some(s) if s.len() > 8192 || s.chars().any(char::is_control) => {
            Err("The login value is too long or contains control characters".into())
        }
        other => Ok(other),
    }
}

fn monitor(core: &crate::core::AppCore) -> &std::sync::Arc<Monitor> {
    &core.monitor
}

#[tauri::command]
pub async fn monitor_state(app: AppHandle) -> CmdResult<MonitorView> {
    blocking(app, |core, _| Ok(monitor(core).view())).await
}

/// The editor's form: an existing check or a new one (`id` = null).
#[tauri::command]
pub async fn monitor_draft(app: AppHandle, id: Option<String>) -> CmdResult<CheckDraft> {
    blocking(app, move |core, _| match id {
        None => Ok(Monitor::new_draft()),
        Some(id) => monitor(core)
            .draft(checked_id(&id)?)
            .ok_or_else(|| "The check no longer exists".into()),
    })
    .await
}

#[tauri::command]
pub async fn monitor_dependencies(app: AppHandle) -> CmdResult<Vec<DependencyOption>> {
    blocking(app, |core, _| Ok(monitor(core).dependencies())).await
}

/// Saves a check; `secret` (key / token / password / client secret), `id` (user name / AWS access key id) and
/// `cert_pass` are new values typed in the editor (null keeps the saved one) – sent once, never back (ADR 0070).
#[tauri::command]
pub async fn monitor_save(
    app: AppHandle,
    draft: CheckDraft,
    secret: Option<String>,
    id: Option<String>,
    cert_pass: Option<String>,
) -> CmdResult<String> {
    let (secret, id, cert_pass) = (secret_value(secret)?, secret_value(id)?, secret_value(cert_pass)?);
    blocking(app, move |core, _| {
        monitor(core).save(
            &draft,
            Typed {
                secret: secret.as_deref(),
                id: id.as_deref(),
                cert_pass: cert_pass.as_deref(),
            },
        )
    })
    .await
}

/// "Test": one request with the draft – typed values over the saved ones, not saved.
#[tauri::command]
pub async fn monitor_test(
    app: AppHandle,
    draft: CheckDraft,
    secret: Option<String>,
    id: Option<String>,
    cert_pass: Option<String>,
) -> CmdResult<TestResult> {
    let (secret, id, cert_pass) = (secret_value(secret)?, secret_value(id)?, secret_value(cert_pass)?);
    blocking(app, move |core, _| {
        Ok(monitor(core).test(
            &draft,
            Typed {
                secret: secret.as_deref(),
                id: id.as_deref(),
                cert_pass: cert_pass.as_deref(),
            },
        ))
    })
    .await
}

#[tauri::command]
pub async fn monitor_delete(app: AppHandle, id: String) -> CmdResult<()> {
    blocking(app, move |core, _| monitor(core).delete(checked_id(&id)?)).await
}

/// The checks in a new order (drag and drop on the Monitor page): `ids` = every check id once.
#[tauri::command]
pub async fn monitor_order(app: AppHandle, ids: Vec<String>) -> CmdResult<()> {
    blocking(app, move |core, _| monitor(core).reorder(&ids)).await
}

#[tauri::command]
pub async fn monitor_set_active(app: AppHandle, id: String, active: bool) -> CmdResult<()> {
    blocking(app, move |core, _| monitor(core).set_active(checked_id(&id)?, active)).await
}

#[tauri::command]
pub async fn monitor_set_notify(app: AppHandle, id: String, enabled: bool) -> CmdResult<()> {
    blocking(app, move |core, _| monitor(core).set_notify(checked_id(&id)?, enabled)).await
}

#[tauri::command]
pub async fn monitor_set_mcp(app: AppHandle, id: String, access: String) -> CmdResult<()> {
    blocking(app, move |core, _| monitor(core).set_mcp(checked_id(&id)?, &access)).await
}

// MARK: folders (ADR 0058 addendum 2026-12-19)

/// Saves a folder from its dialog (`id` empty = new). Returns the id.
#[tauri::command]
pub async fn monitor_folder_save(app: AppHandle, folder: FolderView) -> CmdResult<String> {
    if !folder.id.is_empty() {
        checked_id(&folder.id)?;
    }
    blocking(app, move |core, _| monitor(core).save_folder(&folder)).await
}

/// Deletes a folder; its checks stay without a folder.
#[tauri::command]
pub async fn monitor_folder_delete(app: AppHandle, id: String) -> CmdResult<()> {
    blocking(app, move |core, _| monitor(core).delete_folder(checked_id(&id)?)).await
}

/// The folders in a new order (drag and drop): `ids` = every folder id once.
#[tauri::command]
pub async fn monitor_folder_order(app: AppHandle, ids: Vec<String>) -> CmdResult<()> {
    blocking(app, move |core, _| monitor(core).reorder_folders(&ids)).await
}

/// Moves checks into a folder (null = no folder).
#[tauri::command]
pub async fn monitor_move(app: AppHandle, ids: Vec<String>, folder: Option<String>) -> CmdResult<()> {
    checked_ids(&ids)?;
    blocking(app, move |core, _| {
        let folder = folder.as_deref().map(checked_id).transpose()?;
        monitor(core).move_checks(&ids, folder)
    })
    .await
}

/// Pauses or resumes every check of a folder.
#[tauri::command]
pub async fn monitor_folder_set_active(app: AppHandle, id: String, active: bool) -> CmdResult<()> {
    blocking(app, move |core, _| {
        monitor(core).set_folder_active(checked_id(&id)?, active)
    })
    .await
}

/// Mutes every check of a folder for 1–1440 minutes; null unmutes.
#[tauri::command]
pub async fn monitor_folder_mute(app: AppHandle, id: String, minutes: Option<u32>) -> CmdResult<()> {
    if minutes.is_some_and(|m| m == 0 || m > 24 * 60) {
        return Err("Mute for 1 minute to 24 hours".into());
    }
    blocking(app, move |core, _| {
        monitor(core).mute_folder(checked_id(&id)?, minutes);
        Ok(())
    })
    .await
}

/// Runs the active checks of a folder now.
#[tauri::command]
pub async fn monitor_folder_check_now(app: AppHandle, id: String) -> CmdResult<()> {
    blocking(app, move |core, _| {
        monitor(core).check_folder_now(checked_id(&id)?);
        Ok(())
    })
    .await
}

/// Mutes notifications for 1–1440 minutes; null unmutes.
#[tauri::command]
pub async fn monitor_mute(app: AppHandle, id: String, minutes: Option<u32>) -> CmdResult<()> {
    if minutes.is_some_and(|m| m == 0 || m > 24 * 60) {
        return Err("Mute for 1 minute to 24 hours".into());
    }
    blocking(app, move |core, _| {
        monitor(core).mute(checked_id(&id)?, minutes);
        Ok(())
    })
    .await
}

/// One check now, or every active one (`id` = null).
#[tauri::command]
pub async fn monitor_check_now(app: AppHandle, id: Option<String>) -> CmdResult<()> {
    blocking(app, move |core, _| {
        let id = id.as_deref().map(checked_id).transpose()?;
        monitor(core).check_now(id);
        Ok(())
    })
    .await
}

/// "Open in Browser": the check's page in the system browser. The URL comes from the check in Rust (`{port}` = the
/// connected module's local port) – the web view only names the check.
#[tauri::command]
pub async fn monitor_open_page(app: AppHandle, id: String) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt as _;
    blocking(app, move |core, _| {
        let url = monitor(core).browser_url(checked_id(&id)?)?;
        core.app
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|e| format!("Could not open the browser: {e}"))
    })
    .await
}

/// The page text of one message of a check ("Show Messages"); `None` = no answer, or dropped to save memory.
#[tauri::command]
pub async fn monitor_message_text(app: AppHandle, id: String, seq: u64) -> CmdResult<Option<String>> {
    blocking(
        app,
        move |core, _| Ok(monitor(core).message_text(checked_id(&id)?, seq)),
    )
    .await
}

/// Saves the chosen checks as a monitor file (never secrets, never MCP choices). `None` = cancelled.
#[tauri::command]
pub async fn monitor_export(app: AppHandle, ids: Vec<String>) -> CmdResult<Option<String>> {
    blocking(app, move |core, _| {
        if ids.is_empty() {
            return Err("Choose at least one check".into());
        }
        let text = monitor(core).export(&ids);
        let Some(path) = panels::save_file(core, "Export checks", "monitors.yaml", ("YAML", &["yaml"])) else {
            return Ok(None);
        };
        molecp_platform::fs::write_private(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", tilde(&path)))?;
        Ok(Some(tilde(&path)))
    })
    .await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReview {
    pub file_name: String,
    pub items: Vec<ImportItem>,
}

/// Native open panel; the file is checked and compared – nothing is taken before `monitor_import_apply`.
#[tauri::command]
pub async fn monitor_import_pick(app: AppHandle) -> CmdResult<Option<ImportReview>> {
    blocking(app, |core, _| {
        let Some(path) = panels::pick_file(core, "Import checks", None, Some(("YAML", &["yaml", "yml"]))) else {
            return Ok(None);
        };
        let size = std::fs::metadata(&path)
            .map_err(|e| format!("{}: {e}", tilde(&path)))?
            .len();
        if size > MAX_IMPORT {
            return Err(format!("{} is too large for a monitor file", tilde(&path)));
        }
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", tilde(&path)))?;
        let items = monitor(core).import_review(&text)?;
        Ok(Some(ImportReview {
            file_name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            items,
        }))
    })
    .await
}

#[tauri::command]
pub async fn monitor_import_apply(app: AppHandle, ids: Vec<String>) -> CmdResult<usize> {
    blocking(app, move |core, _| monitor(core).import_apply(&ids)).await
}
