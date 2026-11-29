//! MCP tab → Glossary: the glossary file (own copy or a chosen file, `GlossaryStore`). The editor's drafts live in
//! the frontend; saving validates again here (`draft_problems`) and refuses with kind "invalid" + problems per term.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use molecp_catalog::glossary::{self, GlossaryColumn, GlossaryEntry, GlossaryTable};
use molecp_data::glossary_store::{self, GlossaryStore};
use tauri::State;
use tauri_plugin_dialog::DialogExt as _;

use super::dto::{GlossaryColumnDto, GlossaryEntryDto, GlossaryStateDto, GlossaryTableDto, TermProblems};
use super::{CmdResult, CommandError, Data, DataState, blocking, locked, validate};

/// Terms of one glossary at most (the file is passed around – a sanity bound, not a product limit).
const MAX_ENTRIES: usize = 20_000;
/// One text field of a term (bytes).
const MAX_FIELD: usize = 200_000;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn new_id(prefix: char) -> String {
    format!("{prefix}{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

fn term_key(term: &str) -> String {
    molecp_core::text::trim_blank(term).to_lowercase()
}

/// Entries for the frontend. Ids are editor-only (not in the file): a term that was in the last answer / request
/// keeps its id, so the selection survives a save or reload.
fn to_dto(entries: &[GlossaryEntry], known: &[(String, String)]) -> Vec<GlossaryEntryDto> {
    entries
        .iter()
        .map(|e| {
            let key = term_key(&e.term);
            let id = known
                .iter()
                .find(|(term, _)| *term == key)
                .map_or_else(|| new_id('g'), |(_, id)| id.clone());
            GlossaryEntryDto {
                id,
                topic: e.topic.clone(),
                term: e.term.clone(),
                aliases: e.aliases.clone(),
                description: e.description.clone(),
                scopes: e.scopes.clone(),
                tables: e
                    .tables
                    .iter()
                    .map(|t| GlossaryTableDto {
                        name: t.name.clone(),
                        source: t.source.clone().unwrap_or_default(),
                    })
                    .collect(),
                columns: e
                    .columns
                    .iter()
                    .map(|c| GlossaryColumnDto {
                        id: new_id('c'),
                        name: c.name.clone(),
                        description: c.description.clone(),
                    })
                    .collect(),
                example: e.example.clone(),
                instructions: e.instructions.clone(),
                always: e.always,
            }
        })
        .collect()
}

fn check_field(what: &str, value: &str) -> CmdResult<()> {
    validate::text(what, value, MAX_FIELD, true)
}

/// Entries from the frontend (each gets its own identity – duplicate terms are found by `problems`).
fn from_dto(entries: &[GlossaryEntryDto]) -> CmdResult<Vec<GlossaryEntry>> {
    if entries.len() > MAX_ENTRIES {
        return Err(CommandError::input("Too many glossary entries"));
    }
    entries
        .iter()
        .map(|e| {
            for (what, value) in [
                ("Topic", &e.topic),
                ("Term", &e.term),
                ("Aliases", &e.aliases),
                ("Description", &e.description),
                ("Example", &e.example),
                ("Instructions", &e.instructions),
            ] {
                check_field(what, value)?;
            }
            for table in &e.tables {
                validate::text("Table", &table.name, validate::MAX_NAME, false)?;
                validate::text("Table source", &table.source, validate::MAX_NAME, false)?;
            }
            // the names themselves are checked by `problems` (kind "invalid", shown per term)
            for scope in &e.scopes {
                validate::text("Scope", scope, validate::MAX_NAME, false)?;
            }
            for column in &e.columns {
                validate::text("Column", &column.name, validate::MAX_NAME, false)?;
                check_field("Column note", &column.description)?;
            }
            Ok(GlossaryEntry {
                topic: e.topic.clone(),
                term: e.term.clone(),
                aliases: e.aliases.clone(),
                description: e.description.clone(),
                scopes: e
                    .scopes
                    .iter()
                    .map(|s| molecp_core::text::trim_blank(s).to_owned())
                    .filter(|s| !s.is_empty())
                    .collect(),
                tables: e
                    .tables
                    .iter()
                    .map(|t| {
                        let source = molecp_core::text::trim_blank(&t.source);
                        GlossaryTable {
                            name: t.name.clone(),
                            source: (!source.is_empty()).then(|| source.to_owned()),
                        }
                    })
                    .collect(),
                columns: e
                    .columns
                    .iter()
                    .map(|c| GlossaryColumn {
                        name: c.name.clone(),
                        description: c.description.clone(),
                    })
                    .collect(),
                example: e.example.clone(),
                instructions: e.instructions.clone(),
                always: e.always,
                ..GlossaryEntry::new()
            })
        })
        .collect()
}

/// Refuses entries with problems (kind "invalid", problems per term).
fn validated(entries: &[GlossaryEntryDto]) -> CmdResult<Vec<GlossaryEntry>> {
    let converted = from_dto(entries)?;
    let problems: Vec<TermProblems> = glossary::draft_problems(&converted)
        .into_iter()
        .map(|(entry, problems)| TermProblems {
            term: entry.title().to_owned(),
            problems,
        })
        .collect();
    if problems.is_empty() {
        Ok(converted)
    } else {
        Err(CommandError::invalid("The glossary has problems", problems))
    }
}

fn request_ids(entries: &[GlossaryEntryDto]) -> Vec<(String, String)> {
    entries.iter().map(|e| (term_key(&e.term), e.id.clone())).collect()
}

/// The answer for the frontend; remembers the ids it handed out.
fn state_dto(data: &DataState, store: &GlossaryStore, known: Option<Vec<(String, String)>>) -> GlossaryStateDto {
    let mut ids = locked(&data.glossary_ids);
    if let Some(known) = known {
        *ids = known;
    }
    let entries = to_dto(&store.entries, &ids);
    *ids = entries.iter().map(|e| (term_key(&e.term), e.id.clone())).collect();
    GlossaryStateDto {
        display_path: molecp_platform::paths::tilde(&store.path),
        is_own_copy: store.path == glossary_store::own_path(),
        entries,
        load_error: store.load_error.clone(),
    }
}

/// Native panel (blocking – call inside `blocking`).
fn pick_yaml(data: &DataState) -> Option<PathBuf> {
    data.app
        .dialog()
        .file()
        .add_filter("YAML", &["yaml", "yml"])
        .blocking_pick_file()?
        .into_path()
        .ok()
}

fn save_yaml(data: &DataState, name: &str) -> Option<PathBuf> {
    data.app
        .dialog()
        .file()
        .add_filter("YAML", &["yaml", "yml"])
        .set_file_name(name)
        .blocking_save_file()?
        .into_path()
        .ok()
}

/// `glossaryPath` setting (None = own copy).
fn remember_path(data: &DataState, path: Option<String>) {
    let info = data.tunnel_info();
    if info.settings().glossary_path != path {
        info.update_settings(&mut |s| s.glossary_path.clone_from(&path));
    }
}

#[tauri::command]
pub async fn glossary_load(data: State<'_, Data>) -> CmdResult<GlossaryStateDto> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let mut store = locked(&state.glossary);
        // the path may have been changed elsewhere (Settings → MCP)
        let path = glossary_store::current_path(state.tunnel_info().settings().glossary_path.as_deref());
        if path != store.path {
            store.path = path;
        }
        store.reload();
        state_dto(&state, &store, None)
    })
    .await
}

#[tauri::command]
pub async fn glossary_save(data: State<'_, Data>, entries: Vec<GlossaryEntryDto>) -> CmdResult<GlossaryStateDto> {
    let converted = validated(&entries)?;
    let state = Arc::clone(&data.0);
    blocking(move || {
        let mut store = locked(&state.glossary);
        store.set_drafts(converted);
        if let Err(e) = store.save() {
            store.reset_drafts();
            return Err(CommandError::failed(e));
        }
        Ok(state_dto(&state, &store, Some(request_ids(&entries))))
    })
    .await?
}

#[tauri::command]
pub async fn glossary_use_file(data: State<'_, Data>) -> CmdResult<Option<GlossaryStateDto>> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let Some(path) = pick_yaml(&state) else { return Ok(None) };
        let mut store = locked(&state.glossary);
        let stored = store.use_existing_file(&path).map_err(CommandError::failed)?;
        remember_path(&state, Some(stored));
        Ok(Some(state_dto(&state, &store, None)))
    })
    .await?
}

#[tauri::command]
pub async fn glossary_save_as(
    data: State<'_, Data>,
    entries: Vec<GlossaryEntryDto>,
) -> CmdResult<Option<GlossaryStateDto>> {
    let converted = validated(&entries)?;
    let state = Arc::clone(&data.0);
    blocking(move || {
        let Some(path) = save_yaml(&state, "glossary.yaml") else {
            return Ok(None);
        };
        let mut store = locked(&state.glossary);
        store.set_drafts(converted);
        let stored = match store.save_to_new_file(&path) {
            Ok(stored) => stored,
            Err(e) => {
                store.reset_drafts();
                return Err(CommandError::failed(e));
            }
        };
        remember_path(&state, Some(stored));
        Ok(Some(state_dto(&state, &store, Some(request_ids(&entries)))))
    })
    .await?
}

#[tauri::command]
pub async fn glossary_use_own_copy(data: State<'_, Data>) -> CmdResult<GlossaryStateDto> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let mut store = locked(&state.glossary);
        store.use_own_copy();
        remember_path(&state, None);
        state_dto(&state, &store, None)
    })
    .await
}

/// Writes the given entries to a file the user chooses (the current file stays the glossary).
#[tauri::command]
pub async fn glossary_export(data: State<'_, Data>, entries: Vec<GlossaryEntryDto>) -> CmdResult<bool> {
    let converted = from_dto(&entries)?;
    let state = Arc::clone(&data.0);
    blocking(move || {
        let Some(path) = save_yaml(&state, "glossary.yaml") else {
            return Ok(false);
        };
        glossary_store::write(&converted, &path).map_err(|e| CommandError::failed(format!("Export failed: {e}")))?;
        Ok(true)
    })
    .await?
}

/// Reads a received glossary.yaml; the frontend merges it into its drafts (same term = replaced).
#[tauri::command]
pub async fn glossary_import(data: State<'_, Data>) -> CmdResult<Option<Vec<GlossaryEntryDto>>> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let Some(path) = pick_yaml(&state) else { return Ok(None) };
        let entries = glossary_store::load(&path).map_err(|e| CommandError::failed(format!("Import failed: {e}")))?;
        Ok(Some(to_dto(&entries, &[])))
    })
    .await?
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn dto(id: &str, term: &str) -> GlossaryEntryDto {
        GlossaryEntryDto {
            id: id.into(),
            topic: String::new(),
            term: term.into(),
            aliases: String::new(),
            description: String::new(),
            scopes: Vec::new(),
            tables: vec![GlossaryTableDto {
                name: "shop.orders".into(),
                source: String::new(),
            }],
            columns: vec![GlossaryColumnDto {
                id: "c".into(),
                name: "id".into(),
                description: "key".into(),
            }],
            example: String::new(),
            instructions: String::new(),
            always: false,
        }
    }

    #[test]
    fn validation_and_ids() {
        assert!(validated(&[dto("a", "Lead"), dto("b", "Order")]).is_ok());
        let err = validated(&[dto("a", "Lead"), dto("b", "lead "), dto("c", "")]).unwrap_err();
        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["kind"], "invalid");
        let problems = json["problems"].as_array().unwrap();
        assert_eq!(problems.len(), 3);
        assert_eq!(problems[2]["term"], "(unnamed)");
        let mut bad = dto("a", "X");
        bad.tables[0].name = "orders".into();
        assert!(validated(&[bad]).is_err());
        let mut scoped = dto("a", "X");
        scoped.scopes = vec!["reports1/mysql".into()];
        scoped.tables[0].source = "reports1".into();
        let entries = validated(&[scoped.clone()]).unwrap();
        assert_eq!(entries[0].tables[0].source.as_deref(), Some("reports1"));
        assert_eq!(to_dto(&entries, &[])[0].tables[0].source, "reports1");
        scoped.scopes = vec!["not a name".into()];
        assert_eq!(
            serde_json::to_value(validated(&[scoped]).unwrap_err()).unwrap()["kind"],
            "invalid"
        );
        let mut control = dto("a", "X");
        control.term = "a\u{7}".into();
        assert_eq!(
            serde_json::to_value(validated(&[control]).unwrap_err()).unwrap()["kind"],
            "input"
        );

        // ids survive by term, new terms get fresh ids
        let entries = from_dto(&[dto("x", "Lead"), dto("y", "Order")]).unwrap();
        let known = request_ids(&[dto("id-1", " lead")]);
        let out = to_dto(&entries, &known);
        assert_eq!(out[0].id, "id-1");
        assert!(out[1].id.starts_with('g'));
        assert_eq!(out[1].columns[0].name, "id");
    }
}
