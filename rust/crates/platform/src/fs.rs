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

/// [`create_private_dir`] for a folder whose name others can guess (a fixed name in a shared folder such as `/tmp`):
/// another user could have created it first and then read or swap what the app writes there – downloaded server
/// files, `connections.conf` (a swapped config runs any `ProxyCommand`) – audit 2026-12-15. The folder must be this
/// user's own real folder: one of this user that is open to others is made private (0700), one of another user or a
/// symbolic link is refused. Its parent must be a folder only its owner can replace entries in (`peer::trusted_dir`:
/// this user's or root's, no group/other write bit unless sticky like `/tmp`) – an own folder inside another user's
/// folder could be renamed away and swapped. Windows: the folder is under `%LOCALAPPDATA%` / `%TEMP%` of this user.
pub fn create_owned_private_dir(dir: &Path) -> std::io::Result<()> {
    create_private_dir(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let meta = std::fs::symlink_metadata(dir)?;
        if !meta.is_dir() || meta.uid() != crate::ffi::uid() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "{} is not a folder of this user (another user's folder or a link) – remove it and try again",
                    dir.display()
                ),
            ));
        }
        if let Some(parent) = dir.parent().filter(|p| !p.as_os_str().is_empty())
            && !crate::peer::trusted_dir(parent)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "{} is in a folder others can change ({}) – use a folder of this user",
                    dir.display(),
                    parent.display()
                ),
            ));
        }
        if meta.mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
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
    std::fs::canonicalize(path).map_or_else(|_| path.to_owned(), without_verbatim_prefix)
}

/// Windows: `canonicalize` answers `\\?\C:\…`, process lookups and every other tool say `C:\…` – the askpass peer
/// check compared the two and refused the app's own helper, so no login that asks anything worked (test PC,
/// 2026-12-23). Only drive paths are shortened (`\\?\UNC\…` has no such plain form); elsewhere unchanged.
fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(plain) = path.to_str().and_then(|p| p.strip_prefix(r"\\?\"))
            && plain.as_bytes().get(1) == Some(&b':')
        {
            return PathBuf::from(plain);
        }
    }
    path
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

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The askpass peer check compares the resolved helper path with the process lookup's path (ADR 0022).
    #[test]
    fn resolved_path_equals_the_process_lookup() {
        let exe = std::env::current_exe().unwrap();
        assert_eq!(
            Some(resolve(&exe)),
            crate::procs::executable_path(crate::procs::current_pid())
        );
    }

    #[test]
    fn owned_private_dir_tightens_own_and_refuses_links() {
        use std::os::unix::fs::MetadataExt as _;
        let base = std::env::temp_dir().join(format!("molecp-owned-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let mode = |p: &Path| std::fs::symlink_metadata(p).unwrap().mode() & 0o777;

        let fresh = base.join("fresh");
        create_owned_private_dir(&fresh).unwrap();
        assert_eq!(mode(&fresh), 0o700, "new folder");

        let open = base.join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
        create_owned_private_dir(&open).unwrap();
        assert_eq!(mode(&open), 0o700, "an own folder open to others is made private");

        let shared = base.join("shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
        let error = create_owned_private_dir(&shared.join("inner")).unwrap_err();
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::PermissionDenied,
            "parent writable by others, not sticky"
        );
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o1777)).unwrap();
        create_owned_private_dir(&shared.join("inner")).unwrap();

        let link = base.join("link");
        std::os::unix::fs::symlink(&fresh, &link).unwrap();
        let error = create_owned_private_dir(&link).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied, "a link is refused");

        let _ = std::fs::remove_dir_all(&base);
    }
}
