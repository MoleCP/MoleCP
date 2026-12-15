//! Activity tab (ADR 0040): the MCP activity log – live entries (running calls and the last ones), the day
//! files, deleting the log and opening its folder, and the MCP processes of a former build ("End Old Sessions",
//! `molecp_data::mcp_sessions`). On/off and the retention are settings (`settings_patch`:
//! `mcpLogEnabled`, `mcpLogDays`); the live updates come as event `mcp-log` (`core::relay_mcp_log`).

use molecp_catalog::mcp_log::{self as pure, Entry};
use molecp_data::mcp_sessions::OutdatedSession;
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
    /// MCP processes of a former build still running – their calls are not recorded (event `mcp-sessions`).
    pub outdated_sessions: Vec<OutdatedSession>,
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
        outdated_sessions: core.mcp_sessions().outdated(),
    }
}

#[tauri::command]
pub async fn mcp_log_state(app: AppHandle) -> CmdResult<McpLogState> {
    blocking(app, |core, _| Ok(state(core))).await
}

/// Finished entries of one day, newest first: `before` = Unix ms of the oldest entry already shown (paging).
#[tauri::command]
pub async fn mcp_log_day(
    app: AppHandle,
    day: String,
    before: Option<i64>,
    limit: Option<usize>,
) -> CmdResult<Vec<Entry>> {
    if pure::civil_days(&day).is_none() {
        return Err("Invalid day".to_owned());
    }
    let limit = limit.unwrap_or(200).clamp(1, MAX_PAGE);
    blocking(app, move |core, _| Ok(core.mcp_log.day(&day, before, limit))).await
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

/// "End Old Sessions": ends the MCP processes of a former build – the AI client then starts the current one (Claude
/// Code reconnects with `/mcp`, Claude Desktop after a restart).
#[tauri::command]
pub async fn mcp_sessions_end(app: AppHandle) -> CmdResult<McpLogState> {
    blocking(app, |core, _| {
        core.mcp_sessions().end_outdated();
        Ok(state(core))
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
