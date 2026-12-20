//! A decrypted copy that only the reading tool sees (ADR 0052): `SQLite` files processed on this computer are kept
//! encrypted; for one query they are written to a `MemFile`.
//! - Linux: an anonymous file in memory (`memfd`, never on a disk); a child of the same user opens it through
//!   `/proc/<pid>/fd/<n>` – no descriptor is inherited by other children (close-on-exec).
//! - other systems: a 0600 file in the private temp folder (0700), removed when the `MemFile` is dropped – the user is
//!   told about it where the cache is configured.

use std::fs::File;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct MemFile {
    path: PathBuf,
    /// Keeps the memory file open (Linux) / the temp file to remove (elsewhere).
    _file: File,
    remove: bool,
}

impl MemFile {
    /// Whether the plain copy stays in memory (no disk) on this system.
    pub const IN_MEMORY: bool = cfg!(target_os = "linux");

    /// `contents` as a file readable by a child process; `temp_dir` is used where no memory file exists.
    pub fn create(name: &str, contents: &[u8], temp_dir: &Path) -> std::io::Result<Self> {
        #[cfg(target_os = "linux")]
        {
            use std::io::Write as _;
            use std::os::fd::AsRawFd as _;
            let _ = temp_dir;
            let fd = crate::ffi::memfd(name)?;
            let mut file = File::from(fd);
            file.write_all(contents)?;
            file.flush()?;
            let path = PathBuf::from(format!("/proc/{}/fd/{}", std::process::id(), file.as_raw_fd()));
            Ok(Self {
                path,
                _file: file,
                remove: false,
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            crate::fs::create_private_dir(temp_dir)?;
            let path = temp_dir.join(format!("{name}-{}", crate::ids::new_uuid()));
            crate::fs::write_private(&path, contents)?;
            let file = File::open(&path)?;
            Ok(Self {
                path,
                _file: file,
                remove: true,
            })
        }
    }

    /// Path a child process opens (read-only).
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for MemFile {
    fn drop(&mut self) {
        if self.remove {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn readable_by_path_and_gone_afterwards() {
        let dir = std::env::temp_dir().join(format!("molecp-memfile-{}", std::process::id()));
        let file = MemFile::create("t", b"hello", &dir).unwrap();
        assert_eq!(std::fs::read(file.path()).unwrap(), b"hello");
        let path = file.path().to_owned();
        let id = file_id(&path);
        drop(file);
        // Linux: the path is `/proc/<pid>/fd/<n>` – a test thread running in parallel may get the freed number `n`
        // right away (CI failed on `!path.exists()`, 2026-12-19), so the check is "no longer this file"
        assert!(id.is_some());
        assert_ne!(file_id(&path), id, "{path:?} still opens the copy");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Device + inode (Unix; elsewhere only "exists"), `None` = no file at the path.
    fn file_id(path: &Path) -> Option<(u64, u64)> {
        let meta = path.metadata().ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            Some((meta.dev(), meta.ino()))
        }
        #[cfg(not(unix))]
        {
            let _ = meta;
            Some((0, 0))
        }
    }
}
