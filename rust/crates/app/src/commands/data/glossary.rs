//! AI Assistants → Glossary: the glossary files (main = own copy or a chosen file, plus further files – ADR 0044;
//! `GlossaryStore` edits one at a time). The editor's drafts live in
//! the frontend; saving validates again here (`draft_problems`) and refuses with kind "invalid" + problems per term.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use molecp_catalog::glossary::{self, GlossaryColumn, GlossaryEntry, GlossaryTable};
use molecp_data::glossary_store::{self, GlossaryStore};
use tauri::State;
use tauri_plugin_dialog::DialogExt as _;

use super::dto::{
    GlossaryColumnDto, GlossaryEntryDto, GlossaryFileDto, GlossaryStateDto, GlossaryTableDto, TermProblems,
};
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

/// The file scope from the frontend (trimmed, empty values left out; the names are checked by the store).
fn scopes_of(scopes: &[String]) -> CmdResult<Vec<String>> {
    if scopes.len() > 100 {
        return Err(CommandError::input("Too many scope values"));
    }
    let mut out = Vec::new();
    for scope in scopes {
        validate::text("Scope", scope, validate::MAX_NAME, false)?;
        let trimmed = molecp_core::text::trim_blank(scope);
        if !trimmed.is_empty() {
            out.push(trimmed.to_owned());
        }
    }
    Ok(out)
}

/// Refuses entries with problems (kind "invalid", problems per term – also a term outside the file's scope).
fn validated(entries: &[GlossaryEntryDto], file_scopes: &[String]) -> CmdResult<Vec<GlossaryEntry>> {
    let converted = from_dto(entries)?;
    let mut problems: Vec<TermProblems> = glossary::file_scope_problems(file_scopes)
        .into_iter()
        .map(|problem| TermProblems {
            term: "Used for".to_owned(),
            problems: vec![problem],
        })
        .collect();
    problems.extend(
        glossary::draft_problems(&converted, file_scopes)
            .into_iter()
            .map(|(entry, problems)| TermProblems {
                term: entry.title().to_owned(),
                problems,
            }),
    );
    if problems.is_empty() {
        Ok(converted)
    } else {
        Err(CommandError::invalid("The glossary has problems", problems))
    }
}

fn request_ids(entries: &[GlossaryEntryDto]) -> Vec<(String, String)> {
    entries.iter().map(|e| (term_key(&e.term), e.id.clone())).collect()
}

/// Every glossary file of the settings: the main one first (ADR 0044).
fn glossary_paths(data: &DataState) -> Vec<PathBuf> {
    let settings = data.tunnel_info().settings();
    glossary_store::all_paths(settings.glossary_path.as_deref(), &settings.glossary_extra_paths)
}

/// The answer for the frontend; remembers the ids it handed out.
fn state_dto(data: &DataState, store: &GlossaryStore, known: Option<Vec<(String, String)>>) -> GlossaryStateDto {
    let mut ids = locked(&data.glossary_ids);
    if let Some(known) = known {
        *ids = known;
    }
    let entries = to_dto(&store.entries, &ids);
    *ids = entries.iter().map(|e| (term_key(&e.term), e.id.clone())).collect();
    let paths = glossary_paths(data);
    let files = paths
        .iter()
        .map(|path| {
            // the edited file from the store (also its load error), the others read for their scope and size
            let (scopes, count) = if *path == store.path {
                (store.scopes.clone(), store.entries.len())
            } else {
                glossary_store::load(path).map_or((Vec::new(), 0), |f| (f.scopes, f.entries.len()))
            };
            GlossaryFileDto {
                display_path: molecp_platform::paths::tilde(path),
                name: path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                scopes,
                count,
            }
        })
        .collect();
    GlossaryStateDto {
        display_path: molecp_platform::paths::tilde(&store.path),
        is_own_copy: store.path == glossary_store::own_path(),
        scopes: store.scopes.clone(),
        entries,
        load_error: store.load_error.clone(),
        files,
        file_index: paths.iter().position(|p| *p == store.path).unwrap_or(0),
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

/// The edited file now lives at `path` (None = the own copy): the main file changes `glossaryPath`, a further one
/// its entry in `glossaryExtraPaths`.
fn remember_path(data: &DataState, old: &Path, path: Option<String>) {
    let info = data.tunnel_info();
    let settings = info.settings();
    let main = glossary_store::current_path(settings.glossary_path.as_deref());
    if old == main {
        if settings.glossary_path != path {
            info.update_settings(&mut |s| s.glossary_path.clone_from(&path));
        }
        return;
    }
    let old = old.to_string_lossy().into_owned();
    info.update_settings(&mut |s| {
        let list = &mut s.glossary_extra_paths;
        match (list.iter().position(|p| *p == old), &path) {
            (Some(index), Some(new)) => new.clone_into(&mut list[index]),
            (Some(index), None) => {
                list.remove(index);
            }
            (None, Some(new)) => list.push(new.clone()),
            (None, None) => {}
        }
    });
}

/// The edited file: still the one in the store when it is in the list, else the main file (changed or removed in
/// another window / Settings).
fn current_file(data: &DataState, store: &mut GlossaryStore, index: Option<usize>) -> CmdResult<()> {
    let paths = glossary_paths(data);
    let wanted = match index {
        Some(i) => paths
            .get(i)
            .cloned()
            .ok_or_else(|| CommandError::input("No such glossary file"))?,
        None if paths.contains(&store.path) => store.path.clone(),
        None => paths.first().cloned().unwrap_or_else(glossary_store::own_path),
    };
    if wanted != store.path {
        store.path = wanted;
    }
    Ok(())
}

/// `index` = the file to edit (0 = main); omitted = the one edited so far.
#[tauri::command]
pub async fn glossary_load(data: State<'_, Data>, index: Option<usize>) -> CmdResult<GlossaryStateDto> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let mut store = locked(&state.glossary);
        current_file(&state, &mut store, index)?;
        store.reload();
        Ok(state_dto(&state, &store, None))
    })
    .await?
}

#[tauri::command]
pub async fn glossary_save(
    data: State<'_, Data>,
    entries: Vec<GlossaryEntryDto>,
    scopes: Vec<String>,
) -> CmdResult<GlossaryStateDto> {
    let scopes = scopes_of(&scopes)?;
    let converted = validated(&entries, &scopes)?;
    let state = Arc::clone(&data.0);
    blocking(move || {
        let mut store = locked(&state.glossary);
        store.set_drafts(converted, scopes);
        if let Err(e) = store.save() {
            store.reset_drafts();
            return Err(CommandError::failed(e));
        }
        Ok(state_dto(&state, &store, Some(request_ids(&entries))))
    })
    .await?
}

/// Another existing file instead of the edited one.
#[tauri::command]
pub async fn glossary_use_file(data: State<'_, Data>) -> CmdResult<Option<GlossaryStateDto>> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let Some(path) = pick_yaml(&state) else { return Ok(None) };
        if glossary_paths(&state).contains(&path) {
            return Err(CommandError::failed("This file is already one of your glossaries"));
        }
        let mut store = locked(&state.glossary);
        let old = store.path.clone();
        let stored = store.use_existing_file(&path).map_err(CommandError::failed)?;
        remember_path(&state, &old, Some(stored));
        Ok(Some(state_dto(&state, &store, None)))
    })
    .await?
}

#[tauri::command]
pub async fn glossary_save_as(
    data: State<'_, Data>,
    entries: Vec<GlossaryEntryDto>,
    scopes: Vec<String>,
) -> CmdResult<Option<GlossaryStateDto>> {
    let scopes = scopes_of(&scopes)?;
    let converted = validated(&entries, &scopes)?;
    let state = Arc::clone(&data.0);
    blocking(move || {
        let Some(path) = save_yaml(&state, "glossary.yaml") else {
            return Ok(None);
        };
        let mut store = locked(&state.glossary);
        if path != store.path && glossary_paths(&state).contains(&path) {
            return Err(CommandError::failed("This file is already one of your glossaries"));
        }
        let old = store.path.clone();
        store.set_drafts(converted, scopes);
        let stored = match store.save_to_new_file(&path) {
            Ok(stored) => stored,
            Err(e) => {
                store.reset_drafts();
                return Err(CommandError::failed(e));
            }
        };
        remember_path(&state, &old, Some(stored));
        Ok(Some(state_dto(&state, &store, Some(request_ids(&entries)))))
    })
    .await?
}

/// The main glossary back to the app's own copy (the chosen file stays untouched).
#[tauri::command]
pub async fn glossary_use_own_copy(data: State<'_, Data>) -> CmdResult<GlossaryStateDto> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let mut store = locked(&state.glossary);
        current_file(&state, &mut store, Some(0))?;
        let old = store.path.clone();
        store.use_own_copy();
        remember_path(&state, &old, None);
        Ok(state_dto(&state, &store, None))
    })
    .await?
}

/// A further glossary file (ADR 0044): an existing one (`create` false) or a new, empty one – edited from now on.
#[tauri::command]
pub async fn glossary_add_file(data: State<'_, Data>, create: bool) -> CmdResult<Option<GlossaryStateDto>> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let picked = if create {
            save_yaml(&state, "glossary-database.yaml")
        } else {
            pick_yaml(&state)
        };
        let Some(path) = picked else { return Ok(None) };
        if glossary_paths(&state).contains(&path) {
            return Err(CommandError::failed("This file is already one of your glossaries"));
        }
        if create {
            glossary_store::write(&[], &[], &path)
                .map_err(|e| CommandError::failed(format!("Could not create the glossary: {e}")))?;
        } else {
            glossary_store::load(&path).map_err(|e| CommandError::failed(format!("Not a valid glossary: {e}")))?;
        }
        let stored = path
            .to_str()
            .ok_or_else(|| CommandError::failed("The path is not valid UTF-8"))?
            .to_owned();
        state
            .tunnel_info()
            .update_settings(&mut |s| s.glossary_extra_paths.push(stored.clone()));
        let mut store = locked(&state.glossary);
        store.path = path;
        store.reload();
        Ok(Some(state_dto(&state, &store, None)))
    })
    .await?
}

/// Removes the edited further file from the list (the file stays on disk); the main glossary is edited next.
#[tauri::command]
pub async fn glossary_remove_file(data: State<'_, Data>) -> CmdResult<GlossaryStateDto> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let mut store = locked(&state.glossary);
        let paths = glossary_paths(&state);
        if paths.first() == Some(&store.path) || !paths.contains(&store.path) {
            return Err(CommandError::failed("The main glossary cannot be removed"));
        }
        let old = store.path.clone();
        remember_path(&state, &old, None);
        current_file(&state, &mut store, Some(0))?;
        store.reload();
        Ok(state_dto(&state, &store, None))
    })
    .await?
}

/// Writes the given entries to a file the user chooses (the current file stays the glossary).
#[tauri::command]
pub async fn glossary_export(
    data: State<'_, Data>,
    entries: Vec<GlossaryEntryDto>,
    scopes: Vec<String>,
) -> CmdResult<bool> {
    let converted = from_dto(&entries)?;
    let scopes = scopes_of(&scopes)?;
    let state = Arc::clone(&data.0);
    blocking(move || {
        let Some(path) = save_yaml(&state, "glossary.yaml") else {
            return Ok(false);
        };
        glossary_store::write(&converted, &scopes, &path)
            .map_err(|e| CommandError::failed(format!("Export failed: {e}")))?;
        Ok(true)
    })
    .await?
}

/// Reads a received glossary.yaml; the frontend merges it into its drafts (same term = replaced). The terms come
/// with the received file's scope (a dedicated glossary merged into another keeps its meaning).
#[tauri::command]
pub async fn glossary_import(data: State<'_, Data>) -> CmdResult<Option<Vec<GlossaryEntryDto>>> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let Some(path) = pick_yaml(&state) else { return Ok(None) };
        let file = glossary_store::load(&path).map_err(|e| CommandError::failed(format!("Import failed: {e}")))?;
        Ok(Some(to_dto(&file.effective_entries(), &[])))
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
        assert!(validated(&[dto("a", "Lead"), dto("b", "Order")], &[]).is_ok());
        let err = validated(&[dto("a", "Lead"), dto("b", "lead "), dto("c", "")], &[]).unwrap_err();
        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["kind"], "invalid");
        let problems = json["problems"].as_array().unwrap();
        assert_eq!(problems.len(), 3);
        assert_eq!(problems[2]["term"], "(unnamed)");
        let mut bad = dto("a", "X");
        bad.tables[0].name = "orders".into();
        assert!(validated(&[bad], &[]).is_err());
        let mut scoped = dto("a", "X");
        scoped.scopes = vec!["reports1/mysql".into()];
        scoped.tables[0].source = "reports1".into();
        let entries = validated(&[scoped.clone()], &[]).unwrap();
        // inside a glossary dedicated to reports1 fine, inside one for another connection not (ADR 0044)
        assert!(validated(&[scoped.clone()], &["reports1".into()]).is_ok());
        assert!(validated(&[scoped.clone()], &["archive".into()]).is_err());
        assert!(validated(&[], &["no name".into()]).is_err());
        assert_eq!(entries[0].tables[0].source.as_deref(), Some("reports1"));
        assert_eq!(to_dto(&entries, &[])[0].tables[0].source, "reports1");
        scoped.scopes = vec!["not a name".into()];
        assert_eq!(
            serde_json::to_value(validated(&[scoped], &[]).unwrap_err()).unwrap()["kind"],
            "invalid"
        );
        let mut control = dto("a", "X");
        control.term = "a\u{7}".into();
        assert_eq!(
            serde_json::to_value(validated(&[control], &[]).unwrap_err()).unwrap()["kind"],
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
