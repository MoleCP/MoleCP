//! File helpers with the app's permission rules: files 0600, folders 0700, atomic writes, symlinks of user files
//! are written through (never replaced by a file).

use std::io::Write as _;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};

/// Creates `dir` (and parents) with 0700 for newly created folders. Windows: the newly created folders get the
/// protected DACL of this user + SYSTEM (ADR 0064); files created inside inherit it.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    #[cfg(windows)]
    let first_new = dir
        .ancestors()
        .take_while(|d| !d.as_os_str().is_empty() && !d.exists())
        .last()
        .map(Path::to_owned);
    builder.create(dir)?;
    #[cfg(windows)]
    if let Some(first_new) = first_new {
        crate::ffi::windows::set_private_acl(&first_new, true)?;
    }
    Ok(())
}

/// A file that can be started: Unix – any execute bit; Windows – a file (whether it runs is decided by the
/// extension, `Tools::detect` looks for `*.exe` names). The one copy of this rule (it was in four crates).
pub fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// Makes an existing file private again (0600; Windows: the protected DACL of this user + SYSTEM – ADR 0064). Errors
/// are the caller's to ignore or show.
pub fn set_private_file(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
    }
    #[cfg(windows)]
    {
        crate::ffi::windows::set_private_acl(path, false)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Ok(())
    }
}

/// Resolves symlinks of an existing file (e.g. a synced `~/.ssh/config`); a missing file resolves to itself.
pub fn resolve(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Writes `data` atomically (temp file in the same folder + rename) with mode 0600, through symlinks.
pub fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let target = resolve(path);
    let dir = target.parent().map_or_else(|| PathBuf::from("."), Path::to_owned);
    create_private_dir(&dir)?;
    let name = target
        .file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&tmp)?;
        // the folder may be a user folder (`~/.ssh`) with a wider ACL / umask: private before any byte is written;
        // the rename in the same folder keeps it (Windows: `MoveFileExW` with `REPLACE_EXISTING` inside std)
        let written = set_private_file(&tmp)
            .and_then(|()| file.write_all(data))
            .and_then(|()| file.sync_all());
        if let Err(e) = written {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    }
    std::fs::rename(&tmp, &target).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Opens a log file for appending (created 0600) – for processes that may outlive the app (never a pipe).
pub fn open_append(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent() {
        create_private_dir(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    options.mode(0o600);
    #[cfg(windows)]
    let new = !path.exists();
    let file = options.open(path)?;
    #[cfg(windows)]
    if new {
        set_private_file(path)?;
    }
    Ok(file)
}
