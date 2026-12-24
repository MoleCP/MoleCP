//! Writes connections.yaml and keeps its earlier versions (ADR 0078): every write of the app goes through [`write`],
//! which first copies the current text into `connection-versions/` next to the file. The rules (names, order, what to
//! remove) are in `molecp_core::versions`.
//!
//! A version that cannot be written stops the save: the caller keeps the user's drafts and shows the error, while a
//! save without the copy could not be undone.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use molecp_core::versions::{self, Reason, VersionId};

/// One writer at a time – the editor's Save and an applied AI proposal run on different threads.
static WRITING: Mutex<()> = Mutex::new(());

fn folder(store: &Path) -> PathBuf {
    store.parent().unwrap_or_else(|| Path::new(".")).join(versions::FOLDER)
}

/// The versions, newest first. No folder yet = none.
///
/// # Errors
/// The folder exists but cannot be read.
pub fn list(store: &Path) -> Result<Vec<VersionId>, String> {
    let dir = folder(store);
    let error = |e: std::io::Error| format!("{}: {e}", molecp_platform::paths::tilde(&dir));
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(error(e)),
    };
    let mut names = Vec::new();
    for entry in entries {
        names.push(entry.map_err(error)?.file_name().to_string_lossy().into_owned());
    }
    Ok(versions::sorted(&names))
}

/// The text of a version.
///
/// # Errors
/// It is gone (older than the last [`versions::KEEP`]) or unreadable.
pub fn read(store: &Path, id: VersionId) -> Result<String, String> {
    std::fs::read_to_string(folder(store).join(id.file_name())).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "This version no longer exists – only the newest ones are kept.".to_owned()
        } else {
            format!("The version could not be read: {e}")
        }
    })
}

/// Replaces the file with `text` (atomically, 0600) after keeping its current content as a version. An unchanged
/// text writes nothing.
///
/// # Errors
/// The current file could not be read or kept (then nothing is written), or the write itself failed.
pub fn write(store: &Path, text: &str, reason: Reason) -> Result<(), String> {
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let shown = molecp_platform::paths::tilde(store);
    let current = match std::fs::read(store) {
        Ok(current) => Some(current),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Nothing was saved – {shown} could not be read: {e}")),
    };
    if current.as_deref() == Some(text.as_bytes()) {
        return Ok(());
    }
    let kept = match current {
        Some(current) => keep(store, &current, text.as_bytes(), reason)
            .map_err(|e| format!("Nothing was saved – the previous version could not be kept: {e}"))?,
        None => None,
    };
    if let Err(e) = molecp_platform::fs::write_private(store, text.as_bytes()) {
        // nothing changed, so there is no earlier version either
        if let Some(path) = kept {
            let _ = std::fs::remove_file(path);
        }
        return Err(format!("{shown}: {e}"));
    }
    if let Ok(all) = list(store) {
        for old in all.iter().skip(versions::KEEP) {
            let _ = std::fs::remove_file(folder(store).join(old.file_name()));
        }
    }
    Ok(())
}

/// Writes the version when one is needed; its path.
fn keep(store: &Path, current: &[u8], new: &[u8], reason: Reason) -> Result<Option<PathBuf>, String> {
    let newest = list(store)?.first().copied();
    let newest_text = newest.and_then(|v| std::fs::read(folder(store).join(v.file_name())).ok());
    if !versions::needed(current, new, newest_text.as_deref()) {
        return Ok(None);
    }
    let id = VersionId {
        time: versions::next_time(molecp_platform::time::unix_millis(), newest),
        reason,
    };
    let path = folder(store).join(id.file_name());
    molecp_platform::fs::write_private(&path, current)
        .map_err(|e| format!("{}: {e}", molecp_platform::paths::tilde(&path)))?;
    Ok(Some(path))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn store(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("molecp-versions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("connections.yaml")
    }

    fn done(store: &Path) {
        let _ = std::fs::remove_dir_all(store.parent().unwrap());
    }

    #[test]
    fn keeps_the_text_before_each_change() {
        let s = store("keep");
        write(&s, "one", Reason::Edited).unwrap();
        assert!(list(&s).unwrap().is_empty(), "the first save replaces nothing");
        write(&s, "two", Reason::Imported).unwrap();
        write(&s, "two", Reason::Edited).unwrap();
        let all = list(&s).unwrap();
        assert_eq!(all.len(), 1, "an unchanged save keeps nothing");
        assert_eq!(
            (all[0].reason, read(&s, all[0]).unwrap().as_str()),
            (Reason::Imported, "one")
        );
        // restoring is a change like any other – and can be undone
        write(&s, "one", Reason::Restored).unwrap();
        assert_eq!(read(&s, list(&s).unwrap()[0]).unwrap(), "two");
        assert_eq!(std::fs::read_to_string(&s).unwrap(), "one");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(folder(&s)), 0o700);
            assert_eq!(mode(folder(&s).join(all[0].file_name())), 0o600);
        }
        done(&s);
    }

    #[test]
    fn keeps_the_newest_and_foreign_files() {
        let s = store("cap");
        for i in 0..versions::KEEP + 5 {
            write(&s, &format!("text {i}"), Reason::Edited).unwrap();
        }
        std::fs::write(folder(&s).join("my copy.yaml"), "x").unwrap();
        write(&s, "last", Reason::Edited).unwrap();
        let all = list(&s).unwrap();
        assert_eq!(all.len(), versions::KEEP);
        assert_eq!(read(&s, all[0]).unwrap(), format!("text {}", versions::KEEP + 4));
        assert!(folder(&s).join("my copy.yaml").exists());
        done(&s);
    }

    #[test]
    fn a_broken_file_is_kept_byte_for_byte() {
        let s = store("bytes");
        std::fs::write(&s, b"host: \xff\r\n").unwrap();
        write(&s, "new", Reason::Edited).unwrap();
        let version = folder(&s).join(list(&s).unwrap()[0].file_name());
        assert_eq!(std::fs::read(version).unwrap(), b"host: \xff\r\n");
        done(&s);
    }

    #[test]
    fn no_save_without_the_version() {
        let s = store("blocked");
        std::fs::write(&s, "one").unwrap();
        // a file where the folder should be
        std::fs::write(folder(&s), "x").unwrap();
        let error = write(&s, "two", Reason::Edited).unwrap_err();
        assert!(error.starts_with("Nothing was saved"), "{error}");
        assert_eq!(std::fs::read_to_string(&s).unwrap(), "one");
        done(&s);
    }
}
