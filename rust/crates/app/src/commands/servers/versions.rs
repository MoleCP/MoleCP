//! Connections → Versions… (ADR 0082): the states of connections.yaml before each change – what the change did, what
//! restoring one would change now, and Restore, which saves like the editor (checked, renames followed, servers
//! reloaded, the current file kept as a version itself).

use std::collections::BTreeMap;

use molecp_core::connections::{self, ConnectionsFile};
use molecp_core::versions::{self, Comparison, Reason, VersionId};
use molecp_engine::connection_store;
use serde::Serialize;
use tauri::AppHandle;

use super::editor::{DraftsPayload, payload, store_path};
use super::{CmdResult, blocking, tilde};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionChangeView {
    pub name: String,
    pub renamed_from: Option<String>,
    /// `added`, `removed`, `changed`.
    pub state: &'static str,
    pub labels: Vec<String>,
    pub risks: Vec<String>,
    /// `DiffLine[]` (empty in the list of versions).
    pub lines: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonView {
    pub changes: Vec<ConnectionChangeView>,
    pub reordered: bool,
}

impl ComparisonView {
    fn new(c: &Comparison, with_lines: bool) -> Self {
        Self {
            changes: c
                .changes
                .iter()
                .map(|x| ConnectionChangeView {
                    name: x.name.clone(),
                    renamed_from: x.renamed_from.clone(),
                    state: x.state.as_str(),
                    labels: x.labels.clone(),
                    risks: x.risks.clone(),
                    lines: if with_lines {
                        molecp_data::proposals::line_views(&x.lines)
                    } else {
                        Vec::new()
                    },
                })
                .collect(),
            reordered: c.reordered,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionView {
    pub id: String,
    /// Unix seconds of the change that replaced this state.
    pub time: i64,
    /// `edited`, `import`, `ai`, `restore`, `ids`.
    pub reason: &'static str,
    /// Connections in this state; `None` = the app cannot read it.
    pub connections: Option<usize>,
    /// Why it cannot be read (not restorable).
    pub problem: Option<String>,
    /// What that change did; `None` when one of the two states is unreadable.
    pub change: Option<ComparisonView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionsPayload {
    pub versions: Vec<VersionView>,
    /// The oldest go beyond this number.
    pub keep: usize,
    /// "~/…/connection-versions"
    pub folder: String,
}

/// The stored file as it is now; `None` when it is missing or broken – a version can be restored all the same.
fn current() -> Option<ConnectionsFile> {
    connections::load(&std::fs::read_to_string(store_path()).ok()?).ok()
}

fn version(id: &str) -> CmdResult<VersionId> {
    VersionId::parse(id).ok_or_else(|| "Unknown version".to_owned())
}

fn load(id: VersionId) -> CmdResult<ConnectionsFile> {
    connections::load(&connection_store::read(&store_path(), id)?)
        .map_err(|e| format!("MoleCP cannot read this version: {e}"))
}

#[tauri::command]
pub async fn connections_versions(app: AppHandle) -> CmdResult<VersionsPayload> {
    blocking(app, |_, _| {
        let store = store_path();
        // newest first: `after` is the state each version was replaced by
        let mut after = current();
        let mut list = Vec::new();
        for id in connection_store::list(&store)? {
            let state = load(id);
            let (file, problem) = match state {
                Ok(mut file) => {
                    if let Some(next) = &after {
                        versions::adopt_ids(&mut file, next);
                    }
                    (Some(file), None)
                }
                Err(e) => (None, Some(e)),
            };
            let change = match (&file, &after) {
                (Some(from), Some(to)) => versions::compare(from, to).ok(),
                _ => None,
            };
            list.push(VersionView {
                id: id.file_name(),
                time: id.time / 1000,
                reason: id.reason.as_str(),
                connections: file.as_ref().map(|f| f.connections.len()),
                problem,
                change: change.map(|c| ComparisonView::new(&c, false)),
            });
            after = file;
        }
        Ok(VersionsPayload {
            versions: list,
            keep: versions::KEEP,
            folder: store
                .parent()
                .map(|d| tilde(&d.join(versions::FOLDER)))
                .unwrap_or_default(),
        })
    })
    .await
}

/// What restoring the version would change in the stored connections (unsaved edits are not part of it).
#[tauri::command]
pub async fn connections_version_diff(app: AppHandle, id: String) -> CmdResult<ComparisonView> {
    let id = version(&id)?;
    blocking(app, move |_, _| {
        let mut file = load(id)?;
        let now = current().unwrap_or_default();
        versions::adopt_ids(&mut file, &now);
        Ok(ComparisonView::new(&versions::compare(&now, &file)?, true))
    })
    .await
}

#[tauri::command]
pub async fn connections_version_restore(app: AppHandle, id: String) -> CmdResult<DraftsPayload> {
    let id = version(&id)?;
    blocking(app, move |core, _| {
        let mut file = load(id)?;
        let now = current();
        if let Some(now) = &now {
            versions::adopt_ids(&mut file, now);
        }
        file.fill_ids(molecp_platform::ids::new_uuid);
        let renames = now.map_or_else(BTreeMap::new, |now| versions::renames(&now, &file));
        let text = connections::render(&file);
        connections::load(&text).map_err(|e| format!("Not restored: {e}"))?;
        core.access.store_connections(&text, &renames, Reason::Restored)?;
        core.access.connections_changed(Reason::Restored);
        Ok(payload(core))
    })
    .await
}
