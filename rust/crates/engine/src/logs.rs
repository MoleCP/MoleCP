//! Keeps the engine's folder small: logs of running masters/mounts are written by
//! ssh/sshfs for as long as they run, so they are capped; stale logs and terminal scripts are removed.
//! Logs live in the log folder (`paths::log_dir`, ADR 0041); terminal scripts in the runtime folder.

use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

pub const MAX_LOG_SIZE: u64 = 1_000_000;
pub const KEEP_TAIL: u64 = 512_000;
pub const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
const MARKER: &[u8] = "… (older lines removed)\n".as_bytes();

/// One cleaning pass over `dir`: `*.log` / terminal scripts (`*.command`, `*.sh`) untouched for 7 days are
/// deleted, logs get 0600 and are cut to their last 512 KB when larger than 1 MB.
pub fn clean(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !matches!(extension, "log" | "command" | "sh") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        if meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|age| age > MAX_AGE)
        {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        if extension != "log" {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        if meta.len() > MAX_LOG_SIZE {
            let _ = truncate(&path);
        }
    }
}

/// Keeps the tail from a line boundary. ssh/sshfs write with `O_APPEND`, so their next lines follow the kept part.
pub fn truncate(path: &Path) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
    let size = file.seek(SeekFrom::End(0))?;
    if size <= KEEP_TAIL {
        return Ok(());
    }
    file.seek(SeekFrom::Start(size - KEEP_TAIL))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    let start = tail.iter().position(|b| *b == b'\n').map_or(0, |i| i + 1);
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(MARKER)?;
    file.write_all(&tail[start..])
}

/// Cleans `dir` (terminal scripts, leftovers) and `log_dir` at start and every 10 minutes on a thread until dropped.
#[derive(Debug)]
pub struct LogJanitor {
    stop: Arc<AtomicBool>,
}

impl LogJanitor {
    pub fn start(dir: PathBuf, log_dir: PathBuf) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        crate::process::spawn_thread("molecp-log-janitor", move || {
            let mut next = std::time::Instant::now();
            while !flag.load(Ordering::Relaxed) {
                if std::time::Instant::now() >= next {
                    clean(&dir);
                    clean(&log_dir);
                    next = std::time::Instant::now() + Duration::from_secs(600);
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        Self { stop }
    }
}

impl Drop for LogJanitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn truncates_to_tail_at_line_boundary() {
        let dir = std::env::temp_dir().join(format!("molecp-janitor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("tunnel-x.log");
        let line = "0123456789".repeat(9) + "\n"; // 91 bytes
        std::fs::write(&log, line.repeat(12_000)).unwrap();
        std::fs::write(dir.join("keep.txt"), "x").unwrap();
        clean(&dir);
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.starts_with("… (older lines removed)\n0123"));
        assert!(text.len() as u64 <= KEEP_TAIL + MARKER.len() as u64);
        assert!(dir.join("keep.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
