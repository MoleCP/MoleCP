//! The glossary files (ADR 0016, 0044): the main one – the app's own copy (`<data dir>/glossary.yaml`) or a chosen
//! file (settings `glossaryPath`, e.g. in a shared git repo) – plus further files (`glossaryExtraPaths`), each
//! optionally dedicated to a connection or database. The editor works on one file at a time, polled every 3 s – a
//! change by someone else reloads, unless there are unsaved edits (then "changed on disk" is shown). The MCP tools
//! read all of them. The YAML model, reader/writer and the draft helpers live in `molecp_catalog::glossary`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use molecp_catalog::glossary::{self, GlossaryEntry, GlossaryFile};
use molecp_catalog::search::GlossaryLoad;

/// Own copy when no other file was chosen.
pub fn own_path() -> PathBuf {
    molecp_platform::paths::data_dir().join("glossary.yaml")
}

/// The chosen file, otherwise the own copy.
pub fn current_path(chosen: Option<&str>) -> PathBuf {
    chosen.filter(|p| !p.is_empty()).map_or_else(own_path, PathBuf::from)
}

/// Every glossary file: the main one first, then the further ones (duplicates left out).
pub fn all_paths(chosen: Option<&str>, extra: &[String]) -> Vec<PathBuf> {
    let mut paths = vec![current_path(chosen)];
    for path in extra.iter().filter(|p| !p.is_empty()).map(PathBuf::from) {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// Reads a glossary file; a missing file is an empty glossary.
pub fn load(path: &Path) -> Result<GlossaryFile, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => glossary::load(&text).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(GlossaryFile::default()),
        Err(e) => Err(e.to_string()),
    }
}

/// The glossaries as the MCP tools use them: the terms of every file (a dedicated file's scope applied to its
/// terms – ADR 0044) plus the read errors ("glossary.yaml: …"). An unreadable file never hides the others.
pub fn load_for_mcp(paths: &[PathBuf]) -> GlossaryLoad {
    let mut out = GlossaryLoad::default();
    let mut errors = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        match load(path) {
            Ok(file) => out.entries.extend(file.effective_entries()),
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    if !errors.is_empty() {
        out.error = Some(errors.join("; "));
    }
    out
}

/// Writes the file (atomically, 0600, through a symlink of a synced file).
pub fn write(entries: &[GlossaryEntry], scopes: &[String], path: &Path) -> std::io::Result<()> {
    let text = glossary::render(&GlossaryFile {
        scopes: scopes.to_vec(),
        entries: entries.to_vec(),
    });
    molecp_platform::fs::write_private(path, text.as_bytes())
}

/// Modification time and size – a cheap stat of a local file.
pub type Stamp = (Option<SystemTime>, Option<u64>);

pub fn stamp(path: &Path) -> Stamp {
    match std::fs::metadata(path) {
        Ok(meta) => (meta.modified().ok(), Some(meta.len())),
        Err(_) => (None, None),
    }
}

/// What a file check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileCheck {
    Unchanged,
    /// Reloaded (no unsaved edits).
    Reloaded,
    /// Changed by someone else while there are unsaved edits – kept, `changed_on_disk` set.
    ChangedWithEdits,
}

/// Glossary tab state: entries of the file being edited, editable drafts, file stamp.
#[derive(Debug, Clone)]
pub struct GlossaryStore {
    pub path: PathBuf,
    pub entries: Vec<GlossaryEntry>,
    /// The file's own scope (ADR 0044); empty = global glossary.
    pub scopes: Vec<String>,
    pub load_error: Option<String>,
    pub drafts: Vec<GlossaryEntry>,
    pub draft_scopes: Vec<String>,
    pub dirty: bool,
    /// The file was changed by someone else (git pull, sync) while there are unsaved changes.
    pub changed_on_disk: bool,
    stamp: Stamp,
}

impl GlossaryStore {
    pub fn open(path: PathBuf) -> Self {
        let mut store = Self {
            path,
            entries: Vec::new(),
            scopes: Vec::new(),
            load_error: None,
            drafts: Vec::new(),
            draft_scopes: Vec::new(),
            dirty: false,
            changed_on_disk: false,
            stamp: (None, None),
        };
        store.reload();
        store
    }

    pub fn reload(&mut self) {
        match load(&self.path) {
            Ok(file) => {
                self.entries = file.entries;
                self.scopes = file.scopes;
                self.load_error = None;
            }
            Err(e) => {
                self.entries = Vec::new();
                self.scopes = Vec::new();
                self.load_error = Some(e);
            }
        }
        self.stamp = stamp(&self.path);
        self.changed_on_disk = false;
        self.reset_drafts();
    }

    pub fn reset_drafts(&mut self) {
        self.drafts = self.entries.clone();
        self.draft_scopes = self.scopes.clone();
        self.dirty = false;
    }

    /// Replaces the drafts (terms and the file's scope) after an edit in the UI.
    pub fn set_drafts(&mut self, drafts: Vec<GlossaryEntry>, scopes: Vec<String>) {
        if drafts != self.drafts || scopes != self.draft_scopes {
            self.drafts = drafts;
            self.draft_scopes = scopes;
            self.dirty = true;
        }
    }

    /// Problems that prevent saving: the file scope's names, then the terms (also outside the file's scope).
    pub fn problems(&self) -> Option<String> {
        if let Some(problem) = glossary::file_scope_problems(&self.draft_scopes).first() {
            return Some(format!("Used for: {problem}"));
        }
        let problems = glossary::draft_problems(&self.drafts, &self.draft_scopes);
        problems
            .first()
            .map(|(entry, list)| format!("{}: {}", entry.title(), list.join(", ")))
    }

    /// The 3 s poll.
    pub fn check_file(&mut self) -> FileCheck {
        if stamp(&self.path) == self.stamp {
            return FileCheck::Unchanged;
        }
        if self.dirty {
            self.changed_on_disk = true;
            FileCheck::ChangedWithEdits
        } else {
            self.reload();
            FileCheck::Reloaded
        }
    }

    /// Saves the drafts (refused while an entry has problems: the problems are returned).
    pub fn save(&mut self) -> Result<(), String> {
        if let Some(problem) = self.problems() {
            return Err(problem);
        }
        write(&self.drafts, &self.draft_scopes, &self.path).map_err(|e| format!("Could not save the glossary: {e}"))?;
        self.reload();
        Ok(())
    }

    /// Edits an existing glossary.yaml from now on (validated first). Returns the path to store in the settings.
    pub fn use_existing_file(&mut self, chosen: &Path) -> Result<String, String> {
        load(chosen).map_err(|e| format!("Not a valid glossary: {e}"))?;
        chosen
            .to_str()
            .ok_or_else(|| "The path is not valid UTF-8".to_owned())?;
        chosen.clone_into(&mut self.path);
        self.reload();
        Ok(chosen.to_string_lossy().into_owned())
    }

    /// Writes the current drafts to a new file and uses it from now on (path to store in the settings).
    pub fn save_to_new_file(&mut self, target: &Path) -> Result<String, String> {
        write(&self.drafts, &self.draft_scopes, target).map_err(|e| format!("Could not save the glossary: {e}"))?;
        target.clone_into(&mut self.path);
        self.reload();
        Ok(target.to_string_lossy().into_owned())
    }

    /// Back to the app's own copy (the chosen file stays untouched); the caller clears `glossaryPath`.
    pub fn use_own_copy(&mut self) {
        self.path = own_path();
        self.reload();
    }

    pub fn export_file(&self, target: &Path) -> Result<(), String> {
        write(&self.drafts, &self.draft_scopes, target).map_err(|e| format!("Export failed: {e}"))
    }

    /// Merges a received glossary.yaml into the drafts (same term = replaced); the first import into an empty
    /// glossary is saved right away (like connections.yaml).
    pub fn import_file(&mut self, source: &Path) -> Result<(), String> {
        let imported = load(source).map_err(|e| format!("Import failed: {e}"))?;
        glossary::merge_import(&mut self.drafts, imported.entries);
        self.dirty = true;
        if self.entries.is_empty() && self.problems().is_none() {
            self.save()?;
        }
        Ok(())
    }
}

/// Polls the file every `interval` (3 s in the app) and calls `on_change` after a reload or a conflicting change.
#[derive(Debug)]
pub struct GlossaryWatcher {
    stop: Arc<AtomicBool>,
}

impl GlossaryWatcher {
    pub fn start(
        store: Arc<Mutex<GlossaryStore>>,
        interval: Duration,
        on_change: Box<dyn Fn(FileCheck) + Send>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        std::thread::spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                std::thread::sleep(interval);
                let check = store.lock().unwrap_or_else(PoisonError::into_inner).check_file();
                if check != FileCheck::Unchanged {
                    on_change(check);
                }
            }
        });
        Self { stop }
    }
}

impl Drop for GlossaryWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn edits_reload_and_conflicts() {
        let dir = std::env::temp_dir().join(format!("molecp-gl-{}", std::process::id()));
        let path = dir.join("glossary.yaml");
        let mut store = GlossaryStore::open(path.clone());
        assert!(store.entries.is_empty() && store.load_error.is_none());
        let mut entry = glossary::new_entry(None);
        entry.term = "Professional plan".into();
        entry.aliases = "pro".into();
        store.set_drafts(vec![entry], Vec::new());
        assert!(store.dirty);
        store.save().unwrap();
        assert_eq!(store.entries.len(), 1);
        assert!(!store.dirty);
        // someone else changes the file → reload
        std::fs::write(&path, "- term: A\n- term: B\n").unwrap();
        assert_eq!(store.check_file(), FileCheck::Reloaded);
        assert_eq!(store.entries.len(), 2);
        // with unsaved edits → kept, flagged
        store.set_drafts(Vec::new(), Vec::new());
        std::fs::write(&path, "- term: C\n").unwrap();
        assert_eq!(store.check_file(), FileCheck::ChangedWithEdits);
        assert!(store.changed_on_disk && store.drafts.is_empty());
        assert!(load(&dir.join("missing.yaml")).unwrap().entries.is_empty());
        std::fs::write(dir.join("bad.yaml"), "- topic: x\n").unwrap();
        assert!(
            load_for_mcp(&[dir.join("bad.yaml")])
                .error
                .unwrap()
                .starts_with("bad.yaml: ")
        );

        // a dedicated glossary: saved with its scope, its terms carry it for the MCP tools; a bad file never hides
        // the others (ADR 0044)
        let db = dir.join("reports.yaml");
        let mut store = GlossaryStore::open(db.clone());
        let mut entry = glossary::new_entry(None);
        entry.term = "Status 3".into();
        let mut narrower = glossary::new_entry(None);
        narrower.term = "Replica".into();
        narrower.scopes = vec!["reports1/mysql".into()];
        store.set_drafts(vec![entry.clone(), narrower.clone()], vec!["reports1".into()]);
        store.save().unwrap();
        assert_eq!(store.scopes, vec!["reports1".to_owned()]);
        assert!(
            std::fs::read_to_string(&db)
                .unwrap()
                .starts_with("---\nscope: reports1\nterms:\n  # general\n")
        );
        let all = load_for_mcp(&[path.clone(), db.clone(), dir.join("bad.yaml")]);
        assert_eq!(all.entries.len(), 3);
        assert_eq!(all.entries[1].scopes, vec!["reports1".to_owned()]);
        assert_eq!(all.entries[2].scopes, vec!["reports1/mysql".to_owned()]);
        assert!(all.error.unwrap().starts_with("bad.yaml: "));
        // a term for another connection does not belong into it
        narrower.scopes = vec!["archive".into()];
        store.set_drafts(vec![entry, narrower], vec!["reports1".into()]);
        assert!(store.save().unwrap_err().contains("outside the glossary's scope"));
        assert_eq!(
            all_paths(
                None,
                &[db.to_string_lossy().into_owned(), db.to_string_lossy().into_owned()]
            )
            .len(),
            2
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
