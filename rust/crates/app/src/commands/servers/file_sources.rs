//! AI Assistants → Sources → "File Sources" (ADR 0037): the sources (files / mount modules with AI file access, folder modules) with
//! their access state and stored metadata, access / end access / refresh on the user's click, clearing the file
//! catalog or only its summaries, the entries with their summaries. The general settings (metadata age, summaries)
//! are in AI Assistants → Access (`settings_patch`); a module may override them. File content never reaches the UI.

use molecp_catalog::files::{EntryKind, SummaryState};
use molecp_core::search::SearchQuery;
use molecp_data::files::SourceState;
use serde::Serialize;
use tauri::AppHandle;

use super::{CmdResult, blocking};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSourceView {
    pub id: String,
    pub title: String,
    /// `sftp`, `scp`, `local`.
    pub kind: &'static str,
    /// Connection of a remote source ("" = local folder).
    pub connection: String,
    /// `auto`, `named`, `off`.
    pub ai: &'static str,
    pub connect: bool,
    /// Module path / local folder ("" = login folder).
    pub start: String,
    pub accessed: bool,
    /// ISO time of the access.
    pub since: Option<String>,
    /// "Reading folders…" while a walk runs.
    pub busy: Option<String>,
    /// ISO time of the stored metadata ("" = none).
    pub updated: String,
    pub root: String,
    pub entries: usize,
    pub files: usize,
    pub hashed: usize,
    pub summaries: usize,
    pub limit: Option<String>,
    /// Module options: hidden files shared, summaries policy (`null` = general setting), metadata age of the module
    /// (`null` = general setting), `read_file` size limit of the module in MB (`null` = general setting).
    pub hidden: bool,
    pub summary_policy: Option<&'static str>,
    pub max_age_hours: Option<u32>,
    pub max_file_size_mb: Option<u32>,
}

fn iso(secs: i64) -> String {
    molecp_catalog::catalog::Timestamp(secs).iso8601()
}

fn view(state: SourceState) -> FileSourceView {
    let s = &state.source;
    let catalog = state.catalog.as_ref();
    FileSourceView {
        id: s.id.clone(),
        title: s.title.clone(),
        kind: s.kind.as_str(),
        connection: s.server.clone().unwrap_or_default(),
        ai: s.ai.as_str(),
        connect: s.connect,
        start: s.start.clone(),
        accessed: state.accessed,
        since: state.since.map(iso),
        busy: state.busy.clone(),
        updated: catalog
            .filter(|c| c.updated > 0)
            .map(|c| iso(c.updated))
            .unwrap_or_default(),
        root: catalog.map(|c| c.root.clone()).unwrap_or_default(),
        entries: catalog.map_or(0, |c| c.entries.len()),
        files: catalog.map_or(0, molecp_catalog::files::FileCatalog::file_count),
        hashed: catalog.map_or(0, molecp_catalog::files::FileCatalog::hashed_count),
        summaries: catalog.map_or(0, molecp_catalog::files::FileCatalog::summary_count),
        limit: catalog.and_then(|c| c.limit.clone()),
        hidden: s.hidden,
        summary_policy: s.summaries.map(molecp_core::connections::SummaryPolicy::as_str),
        max_age_hours: s.max_age_hours,
        max_file_size_mb: s.max_file_size_mb,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSourcesView {
    pub sources: Vec<FileSourceView>,
}

fn all(core: &crate::core::AppCore) -> FileSourcesView {
    FileSourcesView {
        sources: core.files.states().into_iter().map(view).collect(),
    }
}

fn checked_id(id: &str) -> CmdResult<String> {
    let id = id.trim();
    if id.is_empty() || id.len() > 300 || molecp_core::text::has_control_characters(id) {
        return Err("Invalid file source id".into());
    }
    Ok(id.to_owned())
}

#[tauri::command]
pub async fn file_sources(app: AppHandle) -> CmdResult<FileSourcesView> {
    blocking(app, |core, _| Ok(all(core))).await
}

/// "Access": logs in (remote) and reads stale metadata – the user clicked, no approval dialog.
#[tauri::command]
pub async fn file_source_access(app: AppHandle, id: String) -> CmdResult<String> {
    let id = checked_id(&id)?;
    blocking(app, move |core, _| core.files.access_by_user(&id)).await
}

#[tauri::command]
pub async fn file_source_end_access(app: AppHandle, id: String) -> CmdResult<FileSourcesView> {
    let id = checked_id(&id)?;
    blocking(app, move |core, _| {
        core.files.end_access(&id);
        Ok(all(core))
    })
    .await
}

/// "Refresh" (forced, also when the metadata is fresh) and "Index with checksums".
#[tauri::command]
pub async fn file_source_refresh(app: AppHandle, id: String, checksums: bool) -> CmdResult<String> {
    let id = checked_id(&id)?;
    blocking(app, move |core, _| {
        let source = core.files.source(&id)?;
        if !core.files.is_accessed(&source) {
            core.files.access_by_user(&id)?;
        }
        let catalog = core.files.walk(&source, "", checksums)?;
        Ok(format!(
            "{} entries, {} files with a checksum{}",
            catalog.entries.len(),
            catalog.hashed_count(),
            catalog
                .limit
                .map(|l| format!(" – stopped early: {l}"))
                .unwrap_or_default()
        ))
    })
    .await
}

#[tauri::command]
pub async fn file_source_clear(app: AppHandle, id: String) -> CmdResult<FileSourcesView> {
    let id = checked_id(&id)?;
    blocking(app, move |core, _| {
        core.files.clear(&id);
        Ok(all(core))
    })
    .await
}

#[tauri::command]
pub async fn file_source_clear_summaries(app: AppHandle, id: String) -> CmdResult<FileSourcesView> {
    let id = checked_id(&id)?;
    blocking(app, move |core, _| {
        core.files.clear_summaries(&id)?;
        Ok(all(core))
    })
    .await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntryView {
    pub path: String,
    pub kind: &'static str,
    pub size: Option<u64>,
    /// ISO time.
    pub modified: Option<String>,
    pub sha256: Option<String>,
    /// `none`, `current`, `stale`.
    pub summary_state: &'static str,
    pub summary: Option<String>,
    pub summary_by: Option<String>,
    pub summary_written: Option<String>,
}

/// Stored entries (at most 500, filtered by text; `summaries`: only entries with a summary).
#[tauri::command]
pub async fn file_source_entries(
    app: AppHandle,
    id: String,
    filter: String,
    summaries: bool,
) -> CmdResult<Vec<FileEntryView>> {
    let id = checked_id(&id)?;
    if filter.len() > 200 {
        return Err("Filter too long".into());
    }
    blocking(app, move |core, _| {
        let Some(catalog) = core.files.load(&id) else {
            return Ok(Vec::new());
        };
        let query = SearchQuery::phrase(&filter);
        Ok(catalog
            .entries
            .iter()
            .filter(|e| !summaries || e.summary.is_some())
            .filter(|e| query.matches(&[&e.path]))
            .take(500)
            .map(|e| FileEntryView {
                path: e.path.clone(),
                kind: e.kind.as_str(),
                size: (e.kind != EntryKind::Dir).then_some(e.size).flatten(),
                modified: e.modified.map(iso),
                sha256: e.current_hash().map(str::to_owned),
                summary_state: match e.summary_state() {
                    SummaryState::None => "none",
                    SummaryState::Current => "current",
                    SummaryState::Stale => "stale",
                },
                summary: e.summary.as_ref().map(|s| s.text.clone()),
                summary_by: e.summary.as_ref().and_then(|s| s.client.clone()),
                summary_written: e.summary.as_ref().map(|s| iso(s.written)),
            })
            .collect())
    })
    .await
}

/// "Clear all" of the Data tab's Data Catalog: every database catalog, MCP table list and file catalog (tool caches of
/// remote MCP servers stay – the tool review is based on them). A connect collects database catalogs again.
#[tauri::command]
pub async fn catalog_clear_all(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core, _| {
        clear_rebuilt_catalogs(core);
        Ok(())
    })
    .await
}

/// "Clear all" and the reset's "Clear Cache" (ADR 0039): every catalog the app rebuilds by itself – through the
/// updater and the file access, so open views refresh. The rule which file goes is `molecp_core::reset`.
pub fn clear_rebuilt_catalogs(core: &crate::core::AppCore) {
    let dir = core.updater.store.dir.clone();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.filter_map(Result::ok) {
            let name = e.file_name().to_string_lossy().into_owned();
            if !molecp_core::reset::is_rebuilt_catalog(&name) || name.starts_with(molecp_catalog::files::FILE_PREFIX) {
                continue; // tool caches stay; file catalogs go through the file access below
            }
            if let Some(stem) = molecp_catalog::catalog::server_from_file_name(&name) {
                core.updater.delete(&stem.replace('@', "/"));
            }
        }
    }
    core.files.clear_all();
}
