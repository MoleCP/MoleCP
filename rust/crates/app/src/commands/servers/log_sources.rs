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
