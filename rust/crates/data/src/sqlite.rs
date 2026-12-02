//! `SQLite` databases (ADR 0052): `sqlite3 -readonly -safe` on the file – on the server over the connection's ssh login,
//! or on this computer. A copy fetched to this computer is cached encrypted (XChaCha20-Poly1305, `molecp_ssh::sealed`,
//! key in the secret store) for the module's hours (default 24); for a query it is decrypted into a
//! `molecp_platform::memfile::MemFile` (Linux: memory only).

use std::path::{Path, PathBuf};
use std::time::Duration;

use molecp_sql::sqlite;
use molecp_sql::tabular::TabularResult;
use molecp_ssh::sealed::{self, MasterKey};

use crate::db::{ClientStatus, CommandSpec, run_client};

/// A query on a file runs at most this long (the client is killed after it).
pub const TIMEOUT: Duration = Duration::from_secs(120);
/// Cache hours when the module sets none.
pub const DEFAULT_CACHE_HOURS: u32 = 24;
/// Secret store account of the cache key (one key for every cached copy).
pub const CACHE_KEY_ACCOUNT: &str = "sqlite cache key";

/// The remote command (`ssh <alias> -- <command>`): the path is the only value reaching the server's shell and goes
/// through `remote_cmd::quote` (single quotes, control characters refused).
pub fn remote_command(path: &str) -> Result<String, String> {
    let quoted = molecp_ssh::remote_cmd::quote(path)?;
    Ok(format!("sqlite3 {} {quoted}", sqlite::ARGUMENTS.join(" ")))
}

/// Which file sqlite3 reads on this computer.
#[derive(Debug, Clone, Copy)]
pub enum LocalDatabase<'a> {
    /// A database file of the user, opened read-only.
    File(&'a Path),
    /// A decrypted copy (`MemFile`), handed over as stdin – sqlite3 deserializes it into its own memory.
    Copy(&'a Path),
}

/// Runs `statement` (checked by `read_only::check` before) on a database on this computer.
pub fn run_local(
    client: &Path,
    database: LocalDatabase<'_>,
    statement: &str,
    max_rows: i64,
) -> Result<TabularResult, String> {
    let (args, stdin, stdin_file) = match database {
        LocalDatabase::File(path) => {
            let mut args: Vec<String> = sqlite::ARGUMENTS.iter().map(|a| (*a).to_owned()).collect();
            args.push(path.to_string_lossy().into_owned());
            (args, Some(sqlite::script(statement, max_rows)), None)
        }
        LocalDatabase::Copy(path) => (
            sqlite::stdin_copy_arguments(statement, max_rows),
            None,
            Some(path.to_path_buf()),
        ),
    };
    let output = run_client(&CommandSpec {
        program: client.to_path_buf(),
        args,
        env_remove_prefix: "SQLITE",
        env: Vec::new(),
        secret_env: None,
        stdin,
        stdin_file,
        timeout: TIMEOUT,
    });
    match output.status {
        ClientStatus::Exited(0) => Ok(sqlite::parse(&output.stdout)),
        ClientStatus::Exited(code) => Err(error_text(&output.stderr, code)),
        ClientStatus::TimedOut => Err(format!(
            "Query timed out after {} s and was aborted.",
            TIMEOUT.as_secs()
        )),
        ClientStatus::TooMuchOutput => {
            Err("The result is too large – narrow the query (columns, WHERE, LIMIT).".into())
        }
        ClientStatus::SpawnFailed(message) => Err(message),
    }
}

/// sqlite3's message without its "Parse error near line 5:" prefix noise; the exit code when it printed nothing.
pub fn error_text(stderr: &str, code: i32) -> String {
    let text = stderr.trim();
    if text.is_empty() {
        format!("sqlite3 exited with code {code}")
    } else {
        text.to_owned()
    }
}

/// Encrypted copies of fetched files: `<dir>/<source>.bin` (0600), the plain text never on disk.
#[derive(Debug, Clone)]
pub struct SqliteCache {
    dir: PathBuf,
}

const CACHE_MAGIC: &str = "MOLECP-SQLITE-CACHE 1";

impl SqliteCache {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn file(&self, source: &str) -> PathBuf {
        self.dir.join(format!("{}.bin", source.replace(['/', '+'], "@")))
    }

    /// Stores `data` with what identifies the remote file's state (size + modification time) and the time.
    pub fn store(&self, key: &MasterKey, source: &str, state: &str, now: i64, data: &[u8]) -> Result<(), String> {
        let mut plain = format!("{CACHE_MAGIC}\n{state}\n{now}\n").into_bytes();
        plain.extend_from_slice(data);
        let nonce: [u8; sealed::NONCE_LEN] = molecp_platform::ids::random_bytes(sealed::NONCE_LEN)
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or("No random bytes for the cache")?;
        let sealed = sealed::seal(key, &nonce, &plain).ok_or("Could not encrypt the cached copy")?;
        molecp_platform::fs::create_private_dir(&self.dir).map_err(|e| e.to_string())?;
        molecp_platform::fs::write_private(&self.file(source), &sealed).map_err(|e| e.to_string())
    }

    /// The cached copy when it is younger than `hours` and the remote file still has `state`; a stale, foreign or
    /// damaged entry is removed.
    pub fn load(&self, key: &MasterKey, source: &str, state: &str, now: i64, hours: u32) -> Option<Vec<u8>> {
        let path = self.file(source);
        let bytes = std::fs::read(&path).ok()?;
        let fresh = sealed::open(key, &bytes).ok().and_then(|plain| {
            let mut parts = plain.splitn(4, |b| *b == b'\n');
            let (magic, saved_state, stored) = (parts.next()?, parts.next()?, parts.next()?);
            let stored: i64 = std::str::from_utf8(stored).ok()?.parse().ok()?;
            let young = now - stored < i64::from(hours) * 3600;
            (magic == CACHE_MAGIC.as_bytes() && saved_state == state.as_bytes() && young)
                .then(|| parts.next().unwrap_or_default().to_vec())
        });
        if fresh.is_none() {
            let _ = std::fs::remove_file(&path);
        }
        fresh
    }

    /// Removes every cached copy (Reset, "Clear Cache").
    pub fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn key() -> MasterKey {
        MasterKey::from_bytes(&[7u8; sealed::KEY_LEN]).unwrap()
    }

    #[test]
    fn remote_command_quotes_the_path() {
        assert_eq!(
            remote_command("/srv/data/it's.db").unwrap(),
            "sqlite3 -readonly -safe -batch -bail -init /dev/null '/srv/data/it'\\''s.db'"
        );
        assert!(remote_command("/srv/a\nb.db").is_err());
    }

    #[test]
    fn cache_round_trip_state_and_age() {
        let dir = std::env::temp_dir().join(format!("molecp-sqlite-cache-{}", std::process::id()));
        let cache = SqliteCache::new(dir.clone());
        cache
            .store(&key(), "srv/app", "100 1700", 1000, b"SQLite format 3\0data")
            .unwrap();
        let raw = std::fs::read(dir.join("srv@app.bin")).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"SQLite"), "never plain on disk");
        assert_eq!(
            cache.load(&key(), "srv/app", "100 1700", 2000, 24).unwrap(),
            b"SQLite format 3\0data"
        );
        assert!(
            cache.load(&key(), "srv/app", "101 1800", 2000, 24).is_none(),
            "remote file changed"
        );
        cache.store(&key(), "srv/app", "100 1700", 1000, b"x").unwrap();
        assert!(
            cache
                .load(&key(), "srv/app", "100 1700", 1000 + 25 * 3600, 24)
                .is_none(),
            "older than 24 h"
        );
        let other = MasterKey::from_bytes(&[8u8; sealed::KEY_LEN]).unwrap();
        cache.store(&key(), "srv/app", "s", 1000, b"x").unwrap();
        assert!(cache.load(&other, "srv/app", "s", 1000, 24).is_none(), "another key");
        cache.clear();
        assert!(!dir.exists());
    }

    /// The decrypted copy in a memory file, read by the real sqlite3 (skipped without one).
    #[test]
    fn sqlite3_reads_a_memory_file() {
        let Some(client) = crate::db::detect_client(molecp_core::models::DatabaseEngine::Sqlite) else {
            eprintln!("skipped: no sqlite3");
            return;
        };
        let dir = std::env::temp_dir().join(format!("molecp-sqlite-e2e-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.db");
        let status = std::process::Command::new(&client)
            .arg(&file)
            .arg(
                "CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, note TEXT); \
                  INSERT INTO items VALUES (1, 'München', 'a\nb'), (2, 'Köln', NULL);",
            )
            .status()
            .unwrap();
        assert!(status.success());
        let bytes = std::fs::read(&file).unwrap();
        let memory = molecp_platform::memfile::MemFile::create("t", &bytes, &dir).unwrap();
        let copy = LocalDatabase::Copy(memory.path());
        let result = run_local(&client, copy, "SELECT id, name, note FROM items ORDER BY id", 10).unwrap();
        assert_eq!(result.columns, ["id", "name", "note"]);
        assert_eq!(
            result.rows,
            [
                vec![Some("1".into()), Some("München".into()), Some("a\nb".into())],
                vec![Some("2".into()), Some("Köln".into()), None]
            ]
        );
        let limited = run_local(&client, copy, "SELECT id FROM items", 1).unwrap();
        assert_eq!(limited.rows.len(), 1);
        // the user's own file: opened read-only
        let write = run_local(&client, LocalDatabase::File(&file), "DELETE FROM items", 10);
        assert!(write.is_err_and(|e| e.contains("readonly")));
        let same = run_local(&client, LocalDatabase::File(&file), "SELECT count(*) FROM items", 10).unwrap();
        assert_eq!(same.rows, [vec![Some("2".into())]]);
        drop(memory);
        let _ = std::fs::remove_dir_all(dir);
    }
}
