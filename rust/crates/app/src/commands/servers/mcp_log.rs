//! Activity tab (ADR 0040): the MCP activity log – live entries (running calls and the last ones), the day
//! files, deleting the log and opening its folder. On/off and the retention are settings (`settings_patch`:
//! `mcpLogEnabled`, `mcpLogDays`); the live updates come as event `mcp-log` (`core::relay_mcp_log`).

use molecp_catalog::mcp_log::{self as pure, Entry};
use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt as _;

use super::{CmdResult, blocking};

/// Entries one `mcp_log_day` call returns at most.
const MAX_PAGE: usize = 1000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayFileView {
    pub day: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpLogState {
    /// "Write log files": finished calls go to the day files (the live view works without them).
    pub enabled: bool,
    /// MCP access itself is on (nothing is recorded while it is off).
    pub mcp_enabled: bool,
    pub days: u32,
    /// Running calls and the last entries, oldest first.
    pub recent: Vec<Entry>,
    /// Day files, newest first.
    pub files: Vec<DayFileView>,
    /// The log folder (`~/…`).
    pub folder: String,
}

fn state(core: &crate::core::AppCore) -> McpLogState {
    let settings = core.settings();
    McpLogState {
        enabled: settings.mcp_log_enabled,
        mcp_enabled: settings.mcp_enabled,
        days: settings.mcp_log_days,
        recent: core.mcp_log.recent(),
        files: core
            .mcp_log
            .days()
            .into_iter()
            .map(|f| DayFileView {
                day: f.day,
                bytes: f.bytes,
            })
            .collect(),
        folder: molecp_platform::paths::tilde(core.mcp_log.dir()),
    }
}

#[tauri::command]
pub async fn mcp_log_state(app: AppHandle) -> CmdResult<McpLogState> {
    blocking(app, |core, _| Ok(state(core))).await
}

fn valid_day(day: &str) -> CmdResult<()> {
    match pure::civil_days(day) {
        Some(_) => Ok(()),
        None => Err("Invalid day".to_owned()),
    }
}

/// Finished entries of one day that `filter` shows, newest first: `before` = Unix ms of the oldest entry already shown
/// (paging). The filter runs over the whole day, not over the pages loaded so far.
#[tauri::command]
pub async fn mcp_log_day(
    app: AppHandle,
    day: String,
    filter: Option<pure::Filter>,
    before: Option<i64>,
    limit: Option<usize>,
) -> CmdResult<Vec<Entry>> {
    valid_day(&day)?;
    let filter = filter.unwrap_or_default();
    let limit = limit.unwrap_or(200).clamp(1, MAX_PAGE);
    blocking(app, move |core, _| {
        Ok(core.mcp_log.filtered(&day, &filter, before, limit))
    })
    .await
}

/// A day at a glance: calls per hour, busiest targets, slowest calls, answers per assistant (ADR 0087).
#[tauri::command]
pub async fn mcp_log_overview(app: AppHandle, day: String) -> CmdResult<pure::Overview> {
    valid_day(&day)?;
    blocking(app, move |core, _| Ok(core.mcp_log.overview(&day))).await
}

fn change_of(core: &crate::core::AppCore, id: &str, day: Option<&str>) -> CmdResult<(Entry, pure::Change)> {
    let entry = core
        .mcp_log
        .find(id, day)
        .ok_or("This call is no longer in the activity log")?;
    let change = entry
        .change
        .clone()
        .ok_or("This call changed nothing, or an older MoleCP recorded it")?;
    Ok((entry, *change))
}

/// What an applied proposal changed, and whether it can be undone now. `day` = the day file the call was read from.
#[tauri::command]
pub async fn mcp_log_change(app: AppHandle, id: String, day: Option<String>) -> CmdResult<serde_json::Value> {
    blocking(app, move |core, _| {
        let (_, change) = change_of(core, &id, day.as_deref())?;
        molecp_data::config_undo::view(core.access.as_ref(), &change)
    })
    .await
}

/// "Undo Change" / "Apply Again" (`again`) – recorded as an entry of its own. Returns the change as it is now.
#[tauri::command]
pub async fn mcp_log_undo(
    app: AppHandle,
    id: String,
    day: Option<String>,
    again: bool,
) -> CmdResult<serde_json::Value> {
    blocking(app, move |core, _| {
        let (entry, change) = change_of(core, &id, day.as_deref())?;
        let name = molecp_data::config_undo::apply(core.access.as_ref(), &change, again)?;
        let tool = if again { pure::REDO_TOOL } else { pure::UNDO_TOOL };
        core.mcp_log.by_user(tool, &format!("Connections · {name}"), &entry.id);
        molecp_data::config_undo::view(core.access.as_ref(), &change)
    })
    .await
}

/// "Delete Log": every day file and the finished entries in memory.
#[tauri::command]
pub async fn mcp_log_delete(app: AppHandle) -> CmdResult<McpLogState> {
    blocking(app, |core, _| {
        core.mcp_log.delete_all();
        Ok(state(core))
    })
    .await
}

/// "Open Log Folder" in the file manager (created first – it may not exist before the first log line).
#[tauri::command]
pub async fn mcp_log_open_folder(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core, _| {
        let dir = core.mcp_log.dir().to_owned();
        molecp_platform::fs::create_private_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        core.app
            .opener()
            .open_path(dir.to_string_lossy(), None::<&str>)
            .map_err(|e| format!("Could not open the folder: {e}"))
    })
    .await
}

/// "Stop" on a running call: the assistant gets "Cancelled by the user" at once and the work stops where it can
/// (`molecp_data::cancel`). `false` = the call ended meanwhile or cannot be stopped (connecting, a proposal – they
/// wait for a dialog the user answers).
#[tauri::command]
pub async fn mcp_log_cancel(app: AppHandle, call: String) -> CmdResult<bool> {
    if call.is_empty() || call.len() > 64 {
        return Err("Invalid call".to_owned());
    }
    blocking(app, move |core, _| Ok(core.cancel_mcp_call(&call))).await
}
