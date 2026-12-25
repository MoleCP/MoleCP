//! Query history (ADR 0079): list, remove one entry, clear. `data_query_run` records; nothing here runs a statement.

use std::sync::Arc;

use molecp_sql::history::Entry;
use serde::Serialize;
use tauri::State;

use super::dto::StoreEvent;
use super::{CmdResult, CommandError, Data, DataState, blocking, validate};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryDto {
    /// "Remember queries" (Settings → General) is on.
    pub enabled: bool,
    pub days: u32,
    pub entries: Vec<Entry>,
}

pub(super) fn changed(state: &DataState, server_id: &str) {
    state.emit(
        "data-store-changed",
        StoreEvent {
            what: "history",
            server_id: server_id.to_owned(),
        },
    );
}

#[tauri::command]
pub async fn data_query_history(data: State<'_, Data>, server_id: String) -> CmdResult<HistoryDto> {
    validate::data_source(&data.0.data, &server_id)?;
    let state = Arc::clone(&data.0);
    blocking(move || {
        let settings = state.tunnel_info().settings();
        let entries = if settings.query_history {
            state
                .history
                .list(&server_id, settings.query_history_days)
                .map_err(CommandError::input)?
        } else {
            Vec::new()
        };
        Ok(HistoryDto {
            enabled: settings.query_history,
            days: settings.query_history_days,
            entries,
        })
    })
    .await?
}

#[tauri::command]
pub async fn data_query_history_remove(data: State<'_, Data>, server_id: String, id: String) -> CmdResult<()> {
    validate::data_source(&data.0.data, &server_id)?;
    validate::text("Entry id", &id, validate::MAX_NAME, false)?;
    let state = Arc::clone(&data.0);
    blocking(move || {
        state.history.remove(&server_id, &id).map_err(CommandError::input)?;
        changed(&state, &server_id);
        Ok(())
    })
    .await?
}

/// `server_id: null` = every database (also an unreadable file).
#[tauri::command]
pub async fn data_query_history_clear(data: State<'_, Data>, server_id: Option<String>) -> CmdResult<()> {
    if let Some(id) = &server_id {
        validate::data_source(&data.0.data, id)?;
    }
    let state = Arc::clone(&data.0);
    blocking(move || {
        state.history.clear(server_id.as_deref()).map_err(CommandError::input)?;
        changed(&state, server_id.as_deref().unwrap_or_default());
        Ok(())
    })
    .await?
}
