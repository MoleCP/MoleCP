//! AI Assistants → Sources → Logs and Data Catalog → Logs (ADR 0062): the log modules with their access state and the
//! stored structure (fields, kinds, files, mode – never values); access / refresh / end access only on the user's
//! click, "Forget Structure" removes the catalog file.

use molecp_logs::catalog::LogCatalog;
use molecp_logs::time;
use serde::Serialize;
use tauri::AppHandle;

use super::drafts::ModuleDraft;
use super::{CmdResult, blocking};
use crate::core::AppCore;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogSourceView {
    pub id: String,
    pub title: String,
    pub connection: String,
    pub module: String,
    /// `json`, `logfmt`, `csv`, `pattern`, `text`, `table`.
    pub format: &'static str,
    /// The log file ("" for a table log).
    pub path: String,
    /// `database/table` of a table log ("" otherwise).
    pub table: String,
    /// `auto`, `named`, `off`.
    pub ai: &'static str,
    pub mask_ips: bool,
    pub connect: bool,
    pub accessed: bool,
    /// `full`, `reduced`, `minimal` while accessed.
    pub mode: Option<&'static str>,
    /// The limits this module runs with (general settings or the module's overrides).
    pub max_transfer_mb: u64,
    pub max_seconds: u32,
    pub max_rows: usize,
    /// ISO time of the stored structure ("" = none).
    pub updated: String,
    pub catalog: Option<LogCatalog>,
}

fn view(core: &AppCore, s: &molecp_data::logs::LogSource) -> LogSourceView {
    let limits = molecp_data::logs::limits(&core.settings(), &s.module);
    let catalog = core.logs.logs.catalog(s);
    LogSourceView {
        id: s.id.clone(),
        title: s.title(),
        connection: s.connection.clone(),
        module: s.module.name.clone(),
        format: s.module.format.as_str(),
        path: s.module.path.clone().unwrap_or_default(),
        table: match (&s.module.database, &s.module.table) {
            (Some(db), Some(t)) => format!("{db}/{t}"),
            (None, Some(t)) => t.clone(),
            _ => String::new(),
        },
        ai: s.ai.as_str(),
        mask_ips: s.module.mask_ips,
        connect: s.connect,
        accessed: core.logs.is_open(s),
        mode: core.logs.logs.mode(s).map(molecp_data::logs::Mode::as_str),
        max_transfer_mb: limits.transfer_bytes / (1024 * 1024),
        max_seconds: limits.seconds,
        max_rows: limits.rows,
        updated: catalog
            .as_ref()
            .filter(|c| c.updated > 0)
            .map(|c| time::format(i64::try_from(c.updated).unwrap_or(0).saturating_mul(1000)))
            .unwrap_or_default(),
        catalog,
    }
}

#[tauri::command]
pub async fn log_sources(app: AppHandle) -> CmdResult<Vec<LogSourceView>> {
    blocking(app, |core, _| {
        Ok(core.logs.sources().iter().map(|s| view(core, s)).collect())
    })
    .await
}

/// "Access" / "Refresh Structure": logs in with the connection's login, probes the server and reads a sample.
#[tauri::command]
pub async fn log_source_refresh(app: AppHandle, id: String) -> CmdResult<LogSourceView> {
    blocking(app, move |core, _| {
        let source = core.logs.source_by_id(&id)?;
        core.logs.refresh(&source)?;
        Ok(view(core, &source))
    })
    .await
}

#[tauri::command]
pub async fn log_source_end_access(app: AppHandle, id: String) -> CmdResult<LogSourceView> {
    blocking(app, move |core, _| {
        let source = core.logs.source_by_id(&id)?;
        core.logs.close(&source);
        Ok(view(core, &source))
    })
    .await
}

/// "Forget Structure": removes the stored structure (rebuilt on the next access).
#[tauri::command]
pub async fn log_source_forget(app: AppHandle, id: String) -> CmdResult<LogSourceView> {
    blocking(app, move |core, _| {
        let source = core.logs.source_by_id(&id)?;
        core.logs.logs.remove_catalog(&source);
        Ok(view(core, &source))
    })
    .await
}

/// A preset of the module form: the generic settings it fills (connections.yaml stores those, never the preset).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogPresetView {
    pub id: &'static str,
    pub label: &'static str,
    pub format: &'static str,
    pub pattern: &'static str,
    pub columns: String,
    pub delimiter: &'static str,
    pub time_field: &'static str,
    pub table: &'static str,
    /// The first well-known place, as a suggestion for the path.
    pub path: &'static str,
    pub note: &'static str,
}

#[tauri::command]
pub fn log_presets() -> Vec<LogPresetView> {
    molecp_logs::presets::PRESETS
        .iter()
        .map(|p| LogPresetView {
            id: p.id,
            label: p.label,
            format: p.format.as_str(),
            pattern: p.pattern.unwrap_or_default(),
            columns: p.columns.join(", "),
            delimiter: p.delimiter.as_str(),
            time_field: p.time_field.unwrap_or_default(),
            table: p.table.unwrap_or_default(),
            path: p.paths.first().copied().unwrap_or_default(),
            note: p.note,
        })
        .collect()
}

/// The editor's "Preview" (on click, ADR 0055): logs in with the saved connection, reads the newest lines of the file
/// and shows how the form's settings read them – the lines stay in this window.
#[tauri::command]
pub async fn log_preview(
    app: AppHandle,
    connection: String,
    module: ModuleDraft,
) -> CmdResult<molecp_data::logs::Preview> {
    blocking(app, move |core, _| {
        let module = module.preview_log_module()?;
        if !module.format.is_file() {
            return Err("A log table is read with SQL – open it in the Data tab".into());
        }
        core.logs.preview(&connection, module)
    })
    .await
}

/// What a Data tab run returns: the outcome (rows / groups, counts) and what the run did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRunView {
    /// `full`, `reduced`, `minimal`.
    pub mode: &'static str,
    pub files: Vec<String>,
    pub transferred: u64,
    pub limits_reached: Vec<String>,
    pub partial: bool,
    /// Fields of the rows in a stable order: the catalog's order first, then new ones as they appear.
    pub columns: Vec<String>,
    pub outcome: molecp_logs::eval::Outcome,
}

/// Data tab: a log source's own session is open (`connected`), and its mode.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogDataState {
    pub connected: bool,
    pub mode: Option<&'static str>,
    pub source: LogSourceView,
}

fn data_state(core: &AppCore, id: &str) -> CmdResult<LogDataState> {
    let source = core.logs.source_by_id(id)?;
    Ok(LogDataState {
        connected: core.logs.data_is_open(id),
        mode: core.logs.data_mode(id).map(molecp_data::logs::Mode::as_str),
        source: view(core, &source),
    })
}

#[tauri::command]
pub async fn log_data_state(app: AppHandle, id: String) -> CmdResult<LogDataState> {
    blocking(app, move |core, _| data_state(core, &id)).await
}

/// Data tab "Connect" (the user's click): logs in with the connection and probes the server.
#[tauri::command]
pub async fn log_data_open(app: AppHandle, id: String) -> CmdResult<LogDataState> {
    blocking(app, move |core, _| {
        core.logs.data_open(&id)?;
        data_state(core, &id)
    })
    .await
}

/// Data tab sidebar "Reload" and the Data tab's Connect: the field list and files read again (logs in if needed).
#[tauri::command]
pub async fn log_data_refresh(app: AppHandle, id: String) -> CmdResult<LogDataState> {
    blocking(app, move |core, _| {
        core.logs.data_refresh(&id)?;
        data_state(core, &id)
    })
    .await
}

#[tauri::command]
pub async fn log_data_close(app: AppHandle, id: String) -> CmdResult<LogDataState> {
    blocking(app, move |core, _| {
        core.logs.data_close(&id);
        data_state(core, &id)
    })
    .await
}

/// Data tab request: `kind` = `search` (rows) or `aggregate` (Group by); `args` = the arguments of `search_logs` /
/// `aggregate_logs` – one checked request format for the Data tab and AI assistants.
#[tauri::command]
pub async fn log_data_run(app: AppHandle, id: String, kind: String, args: serde_json::Value) -> CmdResult<LogRunView> {
    blocking(app, move |core, _| {
        let tool = match kind.as_str() {
            "search" => molecp_logs::tools::SEARCH,
            "aggregate" => molecp_logs::tools::AGGREGATE,
            _ => return Err("Unknown log request".into()),
        };
        if serde_json::to_string(&args).map_or(true, |t| t.len() > 64 * 1024) {
            return Err("The request is too large".into());
        }
        let (_, report) = core.logs.data_run(&id, tool, &args)?;
        let mut columns: Vec<String> = core
            .logs
            .source_by_id(&id)
            .ok()
            .and_then(|s| core.logs.logs.catalog(&s))
            .map(|c| c.fields.into_iter().map(|f| f.name).collect())
            .unwrap_or_default();
        let mut seen: std::collections::HashSet<String> = columns.iter().cloned().collect();
        for row in &report.outcome.rows {
            for key in row.r.keys() {
                if seen.insert(key.clone()) {
                    columns.push(key.clone());
                }
            }
        }
        // only columns some row has (the catalog may name fields of other lines)
        columns.retain(|c| report.outcome.rows.iter().any(|r| r.r.contains_key(c)));
        Ok(LogRunView {
            mode: report.mode.map_or("", molecp_data::logs::Mode::as_str),
            files: report.files,
            transferred: report.transferred,
            limits_reached: report.limits_reached,
            partial: report.partial,
            columns,
            outcome: report.outcome,
        })
    })
    .await
}

/// "Detect Logs…" (on click, after the dialog that says what is read – ADR 0055): log-like files of the saved
/// connection with the preset that fits them. Nothing is stored.
#[tauri::command]
pub async fn log_detect(app: AppHandle, connection: String) -> CmdResult<Vec<molecp_data::logs::Detected>> {
    blocking(app, move |core, _| core.logs.detect(&connection)).await
}

/// The connections editor closed or shows another connection: the session "Detect Logs…" / "Preview" kept open for
/// it ends now (`None` = every one) – otherwise after a few idle minutes.
#[tauri::command]
pub async fn log_setup_end(app: AppHandle, connection: Option<String>) -> CmdResult<()> {
    blocking(app, move |core, _| {
        core.logs.setup_end(connection.as_deref());
        Ok(())
    })
    .await
}

/// Data tab "Live" (the user's click, ADR 0062 addendum): follows the current file with the conditions / text of
/// `search_logs` (no time window) and `interval` (1–30 s). Restarting replaces the running view.
#[tauri::command]
pub async fn log_live_start(
    app: AppHandle,
    id: String,
    args: serde_json::Value,
) -> CmdResult<molecp_data::log_live::LivePoll> {
    blocking(app, move |core, _| {
        if serde_json::to_string(&args).map_or(true, |t| t.len() > 64 * 1024) {
            return Err("The request is too large".into());
        }
        core.logs.live_start(&id, &args)
    })
    .await
}

/// The window's poll (about once a second while it is visible): rows after `after`. `None` = no live view (stopped
/// by Disconnect or never started).
#[tauri::command]
pub async fn log_live_poll(
    app: AppHandle,
    id: String,
    after: u64,
) -> CmdResult<Option<molecp_data::log_live::LivePoll>> {
    blocking(app, move |core, _| Ok(core.logs.live_poll(&id, after))).await
}

#[tauri::command]
pub async fn log_live_stop(app: AppHandle, id: String) -> CmdResult<()> {
    blocking(app, move |core, _| {
        core.logs.live_stop(&id);
        Ok(())
    })
    .await
}
