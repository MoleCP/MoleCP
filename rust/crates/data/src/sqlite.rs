//! `SQLite` databases (ADR 0052): `sqlite3 -readonly -safe` on the file – on the server over the connection's ssh login,
//! or on this computer. A copy fetched to this computer is cached encrypted (XChaCha20-Poly1305, `molecp_ssh::sealed`,
//! key in the secret store) for the module's hours (default 24); for a query it is decrypted into a
//! `molecp_platform::memfile::MemFile` (Linux: memory only). The user may switch the encryption off per database on
//! this device (`sqliteCachePlain`, ADR 0052 addendum 2026-12-03): the copy is then a plain 0600 file sqlite3 opens in
//! place – no decryption of the whole file before every query.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use molecp_sql::sqlite;
use molecp_sql::tabular::TabularResult;
use molecp_ssh::sealed::{self, MasterKey};

use std::sync::Arc;

use molecp_core::models::{SqliteFile, SqliteProcess};

use crate::access::RemoteFiles;
use crate::db::{ClientStatus, CommandSpec, run_client};

/// A query on a file runs at most this long (the client is killed after it).
pub const TIMEOUT: Duration = Duration::from_secs(120);
/// Cache hours when the module sets none.
pub const DEFAULT_CACHE_HOURS: u32 = 24;
/// Secret store account of the cache key (one key for every cached copy).
pub const CACHE_KEY_ACCOUNT: &str = "sqlite cache key";

/// Folder of the cached copies (app runtime folder, ADR 0041).
pub fn cache_dir() -> PathBuf {
    molecp_platform::paths::app_runtime_dir().join("sqlite-cache")
}

/// A running download of a copy: bytes so far and the file's size (when the server reported it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Download {
    pub done: u64,
    pub total: Option<u64>,
}

/// Running downloads per database source – the Data tab polls them for its progress bar (big files take a while).
static DOWNLOADS: Mutex<BTreeMap<String, Download>> = Mutex::new(BTreeMap::new());

/// The running download of `source`, if any.
pub fn download(source: &str) -> Option<Download> {
    DOWNLOADS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(source)
        .copied()
}

fn set_download(source: &str, value: Option<Download>) {
    let mut map = DOWNLOADS.lock().unwrap_or_else(PoisonError::into_inner);
    match value {
        Some(d) => {
            map.insert(source.to_owned(), d);
        }
        None => {
            map.remove(source);
        }
    }
}

/// Removes the progress entry when the download ends – also on an error.
struct DownloadGuard<'a>(&'a str);

impl Drop for DownloadGuard<'_> {
    fn drop(&mut self) {
        set_download(self.0, None);
    }
}

/// How a `process: auto` module is read (ADR 0052 addendum 2026-12-15) – the probe's outcome, per database source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoChoice {
    /// `sqlite3` on the server; `false` = a copy read on this computer.
    pub on_server: bool,
    /// What the probe found (`sqlite3 3.45.1 on the server`, `no sqlite3 on the server`, …).
    pub reason: String,
}

/// Probe outcomes of this app run: decided once per source – the server's tools rarely change, and a probe before
/// every query would cost an ssh round trip each. "Test" in Connections probes again (`forget_choice`), and a
/// server read that fails because sqlite3 went away probes again too.
static CHOICES: Mutex<BTreeMap<String, AutoChoice>> = Mutex::new(BTreeMap::new());

/// The choice of a `process: auto` source once a read decided it (`None` before the first read).
pub fn auto_choice(source: &str) -> Option<AutoChoice> {
    CHOICES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(source)
        .cloned()
}

/// Probe the server again on the next read.
pub fn forget_choice(source: &str) {
    CHOICES.lock().unwrap_or_else(PoisonError::into_inner).remove(source);
}

fn set_choice(source: &str, choice: AutoChoice) {
    CHOICES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(source.to_owned(), choice);
}

/// The probe command: the fixed script through `sh -c` (the login shell may be fish or csh), quoted like every
/// remote command.
pub fn probe_command() -> Result<String, String> {
    Ok(format!("sh -c {}", molecp_ssh::remote_cmd::quote(sqlite::PROBE)?))
}

/// May this source end up reading a copy on this computer (cache settings, the local `sqlite3`)? `auto` only once
/// its probe chose the copy.
pub fn reads_copy(source: &str, process: SqliteProcess) -> bool {
    match process {
        SqliteProcess::Local => true,
        SqliteProcess::Server => false,
        SqliteProcess::Auto => auto_choice(source).is_some_and(|c| !c.on_server),
    }
}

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
        ClientStatus::Cancelled => Err(crate::cancel::CANCELLED.to_owned()),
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

/// Largest file copied to this computer (a bigger one is read on the server).
pub const MAX_COPY: usize = 512 * 1024 * 1024;

/// One `SQLite` module of a server, ready to run checked statements (Data tab, MCP, catalog).
#[derive(Clone)]
pub struct SqliteAccess {
    /// Database source id – also the file session key (`sqlite:<id>`) and the cache entry.
    pub source: String,
    pub server: String,
    /// The module's path (absolute or `~/…`).
    pub path: String,
    pub file: SqliteFile,
    /// The app's file sessions – `None` for a file on this computer (connection without host).
    pub files: Option<Arc<dyn RemoteFiles>>,
    /// Local `sqlite3` (processing on this computer).
    pub client: Option<PathBuf>,
    pub cache: SqliteCache,
    /// Cache key; `None` = no encrypted cache (secret store locked / unavailable, or `cache-hours: 0`).
    pub key: Option<Arc<MasterKey>>,
    /// The user switched the cache encryption off for this database on this device (`sqliteCachePlain`).
    pub plain: bool,
    /// Folder for the decrypted copy where no memory file exists (macOS).
    pub temp_dir: PathBuf,
}

impl std::fmt::Debug for SqliteAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteAccess")
            .field("source", &self.source)
            .field("path", &self.path)
            .field("file", &self.file)
            .field("cached", &self.key.is_some())
            .field("plain", &self.plain)
            .finish_non_exhaustive()
    }
}

impl SqliteAccess {
    fn session(&self) -> String {
        format!("sqlite:{}", self.source)
    }

    fn files(&self) -> Result<&Arc<dyn RemoteFiles>, String> {
        self.files
            .as_ref()
            .ok_or_else(|| "This SQLite file is on this computer".to_owned())
    }

    /// Logs in over the connection's ssh login (session master) and resolves `~/` against the login folder.
    fn open(&self) -> Result<String, String> {
        let home = self
            .files()?
            .open(&self.session(), &self.server, "files", false, true)?;
        Ok(match self.path.strip_prefix("~/") {
            Some(rest) => format!("{}/{rest}", home.trim_end_matches('/')),
            None => self.path.clone(),
        })
    }

    /// Runs a checked statement; the result as rows.
    pub fn query(&self, statement: &str, max_rows: i64) -> Result<TabularResult, String> {
        if self.files.is_none() {
            // a file on this computer: read in place, read-only – always its current content
            let client = self.client.as_ref().ok_or("No sqlite3 on this computer")?;
            let path = local_path(&self.path);
            if !path.is_file() {
                return Err(format!("{} does not exist (or is not a file)", path.display()));
            }
            return run_local(client, LocalDatabase::File(&path), statement, max_rows);
        }
        let path = self.open()?;
        match self.file.process {
            SqliteProcess::Server => self.run_on_server(&path, statement, max_rows),
            SqliteProcess::Local => self.run_on_copy(&path, statement, max_rows, None),
            SqliteProcess::Auto => {
                let choice = match auto_choice(&self.source) {
                    Some(choice) => choice,
                    None => self.probe()?,
                };
                if !choice.on_server {
                    return self.run_on_copy(&path, statement, max_rows, Some(&choice.reason));
                }
                match self.run_on_server(&path, statement, max_rows) {
                    // sqlite3 gone since the probe (uninstalled, other host behind the name): decide again once
                    Err(error) if is_missing_sqlite(&error) => {
                        forget_choice(&self.source);
                        let choice = self.probe()?;
                        if choice.on_server {
                            self.run_on_server(&path, statement, max_rows)
                        } else {
                            self.run_on_copy(&path, statement, max_rows, Some(&choice.reason))
                        }
                    }
                    result => result,
                }
            }
        }
    }

    /// `process: auto`: asks the server which `sqlite3` it has and remembers the outcome for this app run. A login
    /// that runs no commands (SFTP-only, nologin) reads the copy; any other failure (network, timeout, a dropped
    /// master) is shown – it never makes a whole copy of the database on this computer (audit 2026-12-16).
    fn probe(&self) -> Result<AutoChoice, String> {
        let command = probe_command()?;
        match self.files()?.run(&self.session(), &command, b"") {
            Ok(out) => {
                let probe = sqlite::ServerProbe::parse(&out);
                let choice = AutoChoice {
                    on_server: probe.usable(),
                    reason: probe.reason(),
                };
                set_choice(&self.source, choice.clone());
                Ok(choice)
            }
            Err(error) if molecp_ssh::ssh_output::shell_refused(&error) => {
                let choice = AutoChoice {
                    on_server: false,
                    reason: format!("the login runs no commands on the server ({})", first_line(&error)),
                };
                set_choice(&self.source, choice.clone());
                Ok(choice)
            }
            Err(error) => Err(format!(
                "Could not check sqlite3 on the server: {} – try again, or choose where the file is read (Read: on \
                 the server / on this computer)",
                first_line(&error)
            )),
        }
    }

    fn run_on_server(&self, path: &str, statement: &str, max_rows: i64) -> Result<TabularResult, String> {
        let command = remote_command(path)?;
        let out = self
            .files()?
            .run(
                &self.session(),
                &command,
                sqlite::script(statement, max_rows).as_bytes(),
            )
            .map_err(|e| server_error(&e))?;
        Ok(sqlite::parse(&out))
    }

    /// Reads the copy; `auto` names why the server could not read the file itself (`process: auto`).
    fn run_on_copy(
        &self,
        path: &str,
        statement: &str,
        max_rows: i64,
        auto: Option<&str>,
    ) -> Result<TabularResult, String> {
        let client = self.client.as_ref().ok_or_else(|| {
            let install = crate::db::install_hint(molecp_core::models::DatabaseEngine::Sqlite);
            match auto {
                Some(reason) => format!(
                    "The file cannot be read on the server ({reason}) and this computer has no sqlite3 for a copy – \
                     install sqlite3 3.37 or newer on the server, or here with `{install}`"
                ),
                None => format!("No sqlite3 on this computer – install it with `{install}`"),
            }
        })?;
        match self.copy(path, auto)? {
            Copy::File(file) => run_local(client, LocalDatabase::File(&file), statement, max_rows),
            Copy::Bytes(bytes) => {
                let memory = molecp_platform::memfile::MemFile::create("molecp-sqlite", &bytes, &self.temp_dir)
                    .map_err(|e| format!("Could not prepare the copy: {e}"))?;
                drop(bytes);
                run_local(client, LocalDatabase::Copy(memory.path()), statement, max_rows)
            }
        }
    }

    /// The copy: the cached one while the remote file is unchanged and the hours did not pass, else a fresh
    /// download (cached again – encrypted, or as a plain file when the user switched the encryption off).
    fn copy(&self, path: &str, auto: Option<&str>) -> Result<Copy, String> {
        // where a too big file can be read instead
        let instead = match auto {
            Some(reason) => format!("{reason} – install sqlite3 3.37 or newer there to read it on the server"),
            None => "read it on the server (process: server)".to_owned(),
        };
        let stat = self.files()?.stat(&self.session(), path)?;
        let state = format!(
            "{} {}",
            stat.size.unwrap_or_default(),
            stat.modified.unwrap_or_default()
        );
        let now = molecp_platform::time::unix_now();
        let hours = self.file.cache_hours;
        if hours > 0 {
            if self.plain {
                if let Some(file) = self.cache.load_plain(&self.source, &state, now, hours) {
                    return Ok(Copy::File(file));
                }
            } else if let Some(key) = self.key.as_deref()
                && let Some(bytes) = self.cache.load(key, &self.source, &state, now, hours)
            {
                return Ok(Copy::Bytes(bytes));
            }
        }
        if stat
            .size
            .is_some_and(|s| usize::try_from(s).map_or(true, |s| s > MAX_COPY))
        {
            return Err(format!(
                "The file is larger than {} MB, too big for a copy on this computer – {instead}",
                MAX_COPY / 1024 / 1024
            ));
        }
        let mut bytes = Vec::new();
        let mut too_big = false;
        let total = stat.size;
        set_download(&self.source, Some(Download { done: 0, total }));
        let _guard = DownloadGuard(&self.source);
        self.files()?.read(&self.session(), path, &mut |chunk| {
            bytes.extend_from_slice(chunk);
            too_big = bytes.len() > MAX_COPY;
            let done = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            set_download(&self.source, Some(Download { done, total }));
            !too_big
        })?;
        if too_big {
            return Err(format!("The file grew beyond the copy limit – {instead}"));
        }
        // a cache that cannot be written only costs the next download
        if hours > 0 {
            if self.plain {
                if let Ok(file) = self.cache.store_plain(&self.source, &state, now, &bytes) {
                    return Ok(Copy::File(file));
                }
            } else if let Some(key) = self.key.as_deref() {
                let _ = self.cache.store(key, &self.source, &state, now, &bytes);
            }
        }
        Ok(Copy::Bytes(bytes))
    }
}

/// Where a query reads the copy from.
enum Copy {
    /// Decrypted (or just downloaded) bytes – handed over through a memory file.
    Bytes(Vec<u8>),
    /// The plain cached file (encryption switched off) – sqlite3 opens it read-only in place.
    File(PathBuf),
}

/// A local path from the file: `~/` = the user's home folder.
pub fn local_path(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => molecp_platform::paths::home().join(rest),
        None => PathBuf::from(path),
    }
}

/// When a local file last changed (seconds) – the catalog is refreshed when it is newer than the catalog (the user's
/// wish: changes are noticed automatically, ADR 0052).
pub fn local_modified(path: &str) -> Option<i64> {
    let modified = std::fs::metadata(local_path(path)).ok()?.modified().ok()?;
    i64::try_from(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs()).ok()
}

/// sqlite3 missing on the server is the common first-time error – say what to do.
fn server_error(error: &str) -> String {
    if is_not_installed(error) {
        "sqlite3 is not installed on the server – install it there (e.g. apt install sqlite3), or let MoleCP decide \
         (Read: automatically) to read a copy on this computer"
            .to_owned()
    } else if is_too_old(error) {
        "The server's sqlite3 is older than 3.37 (no safe mode) – update it, or let MoleCP decide (Read: \
         automatically) to read a copy on this computer"
            .to_owned()
    } else {
        error.to_owned()
    }
}

fn is_not_installed(error: &str) -> bool {
    error.contains("sqlite3: command not found") || error.contains("sqlite3: not found")
}

fn is_too_old(error: &str) -> bool {
    error.contains("unknown option: -safe") || error.contains("-safe") && error.contains("unknown")
}

/// A server read failed because sqlite3 is missing or too old (the texts of `server_error`).
fn is_missing_sqlite(error: &str) -> bool {
    error.starts_with("sqlite3 is not installed on the server") || error.starts_with("The server's sqlite3 is older")
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default().trim()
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

    fn name(source: &str) -> String {
        source.replace(['/', '+'], "@")
    }

    fn file(&self, source: &str) -> PathBuf {
        self.dir.join(format!("{}.bin", Self::name(source)))
    }

    /// The plain copy (encryption switched off) – a database file sqlite3 opens in place.
    fn plain_file(&self, source: &str) -> PathBuf {
        self.dir.join(format!("{}.db", Self::name(source)))
    }

    /// What the plain copy belongs to: magic, remote state, time it was stored.
    fn meta_file(&self, source: &str) -> PathBuf {
        self.dir.join(format!("{}.meta", Self::name(source)))
    }

    /// Removes the cached copy of `source` in both forms ("Fetch fresh", encryption switched on or off).
    pub fn remove(&self, source: &str) {
        let plain = self.plain_file(source);
        for path in [
            self.file(source),
            self.meta_file(source),
            plain.with_extension("db-wal"),
            plain.with_extension("db-shm"),
            plain,
        ] {
            let _ = std::fs::remove_file(path);
        }
    }

    /// When the copy of `source` was stored (seconds) – shown in the Data tab.
    pub fn stored_at(&self, source: &str) -> Option<i64> {
        [self.file(source), self.meta_file(source)].iter().find_map(|path| {
            let modified = std::fs::metadata(path).ok()?.modified().ok()?;
            i64::try_from(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs()).ok()
        })
    }

    /// The cache folder: this user's own and private, in a folder nobody else can change
    /// (`fs::create_owned_private_dir` – the runtime folder may be a fixed name in `/tmp` on Linux).
    fn private_dir(&self) -> Result<(), String> {
        molecp_platform::fs::create_owned_private_dir(&self.dir).map_err(|e| e.to_string())
    }

    /// Stores `data` as a plain database file (0600) – only when the user switched the encryption off.
    pub fn store_plain(&self, source: &str, state: &str, now: i64, data: &[u8]) -> Result<PathBuf, String> {
        self.remove(source);
        self.private_dir()?;
        let file = self.plain_file(source);
        molecp_platform::fs::write_private(&file, data).map_err(|e| e.to_string())?;
        let meta = format!("{CACHE_MAGIC}\n{state}\n{now}\n");
        molecp_platform::fs::write_private(&self.meta_file(source), meta.as_bytes()).map_err(|e| e.to_string())?;
        Ok(file)
    }

    /// The plain copy when it is younger than `hours` and the remote file still has `state`; else it is removed.
    pub fn load_plain(&self, source: &str, state: &str, now: i64, hours: u32) -> Option<PathBuf> {
        let file = self.plain_file(source);
        let fresh = std::fs::read_to_string(self.meta_file(source)).ok().and_then(|meta| {
            let mut lines = meta.lines();
            let (magic, saved_state, stored) = (lines.next()?, lines.next()?, lines.next()?);
            let stored: i64 = stored.parse().ok()?;
            (magic == CACHE_MAGIC && saved_state == state && now - stored < i64::from(hours) * 3600 && file.is_file())
                .then_some(())
        });
        if fresh.is_none() {
            self.remove(source);
            return None;
        }
        Some(file)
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
        // a plain copy from before the user switched the encryption on goes now
        self.remove(source);
        self.private_dir()?;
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
    #[cfg(unix)]
    use crate::access::{Listed, ListedKind};

    /// A "server" that is this computer: commands run with `/bin/sh -c` and only the tools linked into `bin` on
    /// `PATH`, files are read in place; records which way a query went.
    #[cfg(unix)]
    struct ShellServer {
        bin: PathBuf,
        log: Mutex<Vec<String>>,
    }

    #[cfg(unix)]
    impl RemoteFiles for ShellServer {
        fn open(&self, _: &str, _: &str, _: &str, _: bool, _: bool) -> Result<String, String> {
            Ok("/".into())
        }
        fn is_open(&self, _: &str) -> bool {
            true
        }
        fn close(&self, _: &str) {}
        fn list(&self, _: &str, _: &str) -> Result<Vec<Listed>, String> {
            Ok(Vec::new())
        }
        fn stat(&self, _: &str, path: &str) -> Result<Listed, String> {
            let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
            Ok(Listed {
                name: path.into(),
                kind: ListedKind::File,
                size: Some(meta.len()),
                modified: Some(0),
            })
        }
        fn read(&self, _: &str, path: &str, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
            self.log.lock().unwrap().push("read".into());
            sink(&std::fs::read(path).map_err(|e| e.to_string())?);
            Ok(())
        }
        fn run(&self, _: &str, command: &str, stdin: &[u8]) -> Result<String, String> {
            use std::io::Write as _;
            self.log
                .lock()
                .unwrap()
                .push(command.split_whitespace().next().unwrap_or_default().into());
            let mut child = std::process::Command::new("/bin/sh")
                .args(["-c", command])
                .env("PATH", &self.bin)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            child.stdin.take().unwrap().write_all(stdin).unwrap();
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            if out.status.success() {
                Ok(String::from_utf8_lossy(&out.stdout).into_owned())
            } else {
                Err(String::from_utf8_lossy(&out.stderr).into_owned())
            }
        }
    }

    /// `process: auto` (ADR 0052 addendum 2026-12-15): sqlite3 on the server reads there; without it the copy is
    /// read on this computer – the same rows either way.
    #[cfg(unix)]
    #[test]
    fn auto_reads_on_the_server_or_a_copy() {
        let Some(client) = crate::db::detect_client(molecp_core::models::DatabaseEngine::Sqlite) else {
            eprintln!("skipped: no sqlite3");
            return;
        };
        let dir = std::env::temp_dir().join(format!("molecp-sqlite-auto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("t.db");
        std::fs::create_dir_all(&dir).unwrap();
        let status = std::process::Command::new(&client)
            .arg(&file)
            .arg("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT); INSERT INTO items VALUES (1, 'München');")
            .status()
            .unwrap();
        assert!(status.success());
        for (with_sqlite, source) in [(true, "auto-server"), (false, "auto-copy")] {
            let bin = dir.join(format!("bin-{with_sqlite}"));
            std::fs::create_dir_all(&bin).unwrap();
            let mut tools = vec![("sh", PathBuf::from("/bin/sh")), ("head", which("head"))];
            if with_sqlite {
                tools.push(("sqlite3", client.clone()));
            }
            for (name, target) in tools {
                std::os::unix::fs::symlink(target, bin.join(name)).unwrap();
            }
            let server = Arc::new(ShellServer {
                bin,
                log: Mutex::new(Vec::new()),
            });
            let access = SqliteAccess {
                source: source.into(),
                server: "s".into(),
                path: file.to_string_lossy().into_owned(),
                file: SqliteFile {
                    process: SqliteProcess::Auto,
                    cache_hours: 0,
                },
                files: Some(server.clone()),
                client: Some(client.clone()),
                cache: SqliteCache::new(dir.join("cache")),
                key: None,
                plain: false,
                temp_dir: dir.clone(),
            };
            forget_choice(source);
            for _ in 0..2 {
                let rows = access.query("SELECT name FROM items", 10).unwrap();
                assert_eq!(rows.rows, vec![vec![Some("München".to_owned())]]);
            }
            let choice = auto_choice(source).unwrap();
            assert_eq!(choice.on_server, with_sqlite, "{choice:?}");
            assert!(reads_copy(source, SqliteProcess::Auto) != with_sqlite);
            // probed once, then two reads the chosen way
            let log = server.log.lock().unwrap().clone();
            let way = if with_sqlite { "sqlite3" } else { "read" };
            assert_eq!(log, vec!["sh", way, way], "{log:?}");
            forget_choice(source);
        }
        // the probe fails for another reason than a refused shell (here: no `sh` at all, like a network error):
        // an error, never a copy of the whole file
        let bin = dir.join("bin-broken");
        std::fs::create_dir_all(&bin).unwrap();
        let server = Arc::new(ShellServer {
            bin,
            log: Mutex::new(Vec::new()),
        });
        let access = SqliteAccess {
            source: "auto-broken".into(),
            server: "s".into(),
            path: file.to_string_lossy().into_owned(),
            file: SqliteFile {
                process: SqliteProcess::Auto,
                cache_hours: 0,
            },
            files: Some(server.clone()),
            client: Some(client.clone()),
            cache: SqliteCache::new(dir.join("cache")),
            key: None,
            plain: false,
            temp_dir: dir.clone(),
        };
        forget_choice("auto-broken");
        let error = access.query("SELECT name FROM items", 10).unwrap_err();
        assert!(error.contains("Could not check sqlite3 on the server"), "{error}");
        assert!(auto_choice("auto-broken").is_none(), "nothing remembered");
        assert_eq!(server.log.lock().unwrap().clone(), vec!["sh"], "no read of the file");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    fn which(tool: &str) -> PathBuf {
        ["/usr/bin", "/bin"]
            .iter()
            .map(|d| Path::new(d).join(tool))
            .find(|p| p.exists())
            .unwrap()
    }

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
        // plain copy (encryption switched off): a file sqlite3 opens, the same state/age rules
        let file = cache.store_plain("srv/app", "100 1700", 1000, b"plain").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"plain");
        assert!(!dir.join("srv@app.bin").exists(), "the encrypted copy is replaced");
        assert!(cache.stored_at("srv/app").is_some());
        assert_eq!(cache.load_plain("srv/app", "100 1700", 2000, 24), Some(file.clone()));
        assert!(
            cache.load_plain("srv/app", "100 1800", 2000, 24).is_none(),
            "remote file changed"
        );
        assert!(!file.exists(), "a stale plain copy is removed");
        cache.store_plain("srv/app", "100 1700", 1000, b"plain").unwrap();
        cache.store(&key(), "srv/app", "100 1700", 1000, b"x").unwrap();
        assert!(!file.exists(), "switching the encryption on removes the plain copy");
        cache.remove("srv/app");
        assert!(cache.stored_at("srv/app").is_none());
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
        // the hardening reached the copy's connection
        let trusted = run_local(&client, copy, "PRAGMA trusted_schema", 10).unwrap();
        assert_eq!(trusted.rows, [vec![Some("0".into())]]);
        // the user's own file: opened read-only
        let write = run_local(&client, LocalDatabase::File(&file), "DELETE FROM items", 10);
        assert!(write.is_err_and(|e| e.contains("readonly")));
        let same = run_local(&client, LocalDatabase::File(&file), "SELECT count(*) FROM items", 10).unwrap();
        assert_eq!(same.rows, [vec![Some("2".into())]]);
        drop(memory);
        let _ = std::fs::remove_dir_all(dir);
    }
}
