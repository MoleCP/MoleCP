//! AI Assistants → Glossary → "Asked, but not explained" (ADR 0084): the list, ignoring a word, clearing. Searches are
//! noted by the MCP server; the switch and the days are settings (`glossaryGaps`, `glossaryGapDays`).

use std::sync::Arc;

use molecp_catalog::gaps::{self, Word};
use molecp_data::glossary_store;
use serde::Serialize;
use tauri::State;

use super::{CmdResult, CommandError, Data, blocking, validate};

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GapsDto {
    pub enabled: bool,
    pub days: u32,
    /// Most asked first.
    pub words: Vec<Word>,
    pub ignored: Vec<String>,
}

#[tauri::command]
pub async fn glossary_gaps(data: State<'_, Data>) -> CmdResult<GapsDto> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let settings = state.tunnel_info().settings();
        let mut dto = GapsDto {
            enabled: settings.glossary_gaps,
            days: settings.glossary_gap_days,
            ..GapsDto::default()
        };
        if dto.enabled {
            let stored = state.gaps.list(dto.days).map_err(CommandError::input)?;
            let paths = glossary_store::all_paths(settings.glossary_path.as_deref(), &settings.glossary_extra_paths);
            dto.words = gaps::words(&stored, &glossary_store::load_for_mcp(&paths).entries);
            dto.ignored = stored.ignored;
        }
        Ok(dto)
    })
    .await?
}

/// Hides a word from the list (`ignored: false` = shows it again).
#[tauri::command]
pub async fn glossary_gap_ignore(data: State<'_, Data>, word: String, ignored: bool) -> CmdResult<()> {
    validate::text("Word", &word, validate::MAX_NAME, false)?;
    let state = Arc::clone(&data.0);
    blocking(move || state.gaps.set_ignored(&word, ignored).map_err(CommandError::input)).await?
}

/// Forgets every noted search (also an unreadable file).
#[tauri::command]
pub async fn glossary_gaps_clear(data: State<'_, Data>) -> CmdResult<()> {
    let state = Arc::clone(&data.0);
    blocking(move || state.gaps.clear().map_err(CommandError::input)).await?
}
