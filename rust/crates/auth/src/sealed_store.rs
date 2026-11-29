//! The secrets file with its master key (ADR 0042) as the [`SecretStore`] of the vault: `secrets.bin` in the data
//! folder (XChaCha20-Poly1305, `molecp_ssh::sealed`), the key in the OS secret store (account `master-key`) or in
//! the user's password manager (a command that prints it). The vault's rules (read once, never write while unread,
//! ADR 0007) stay unchanged – this store only decides where the bytes come from.
//!
//! - Decrypted values exist only in memory; the file is written atomically (0600) and always sealed.
//! - A file whose key is missing or different is **never** overwritten and no new key is made while it exists:
//!   the user enters the key (recovery) or discards the saved values explicitly – "fail visibly, never
//!   destructively" (`15-coding.md`).
//! - Migration: without a file the former single item (account `secrets`) is read; the first read seals it into the
//!   file (key first, then file, read back, then the former item is removed). Any failure keeps the former item.

use molecp_platform::secrets::{SecretBytes, SecretStore, StoreError, StoreRead};
use molecp_ssh::sealed::{self, KEY_LEN, MasterKey, NONCE_LEN, OpenError};
use molecp_ssh::secrets::Secret;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Where the master key lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySource {
    /// macOS Keychain / Linux Secret Service, account `master-key` (default).
    SecretStore,
    /// A password manager command printing the key (`molecp_ssh::sealed::key_command`) – run once per app run.
    Command(Vec<String>),
}

/// What the last access found (Settings → Keychain shows it with the next step).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealedState {
    /// Not read yet in this app run.
    Unknown,
    /// Nothing saved yet.
    Empty,
    /// The file opened with its key.
    Open,
    /// The former single item was read, sealing it into the file failed (retried on the next save).
    Former,
    /// The file exists, its key is not in the secret store.
    MissingKey,
    /// The key does not belong to the file.
    WrongKey,
    /// The file does not authenticate with its key (changed, truncated, not a secrets file, newer version).
    Damaged,
    /// The password manager command failed or printed no key.
    CommandFailed,
    /// The OS prompt was denied or cancelled.
    Denied,
    /// No OS secret store (Linux without Secret Service): values only in memory.
    Unavailable,
}

impl SealedState {
    /// The saved values cannot be read until the user acts: enter the key, retry the password manager or discard.
    pub fn needs_recovery(self) -> bool {
        matches!(
            self,
            Self::MissingKey | Self::WrongKey | Self::Damaged | Self::CommandFailed
        )
    }
}

#[derive(Debug, Clone)]
pub struct SealedStatus {
    pub state: SealedState,
    /// User-facing detail of a problem (cause + next step).
    pub problem: Option<String>,
    pub source: KeySource,
    pub file: PathBuf,
}

/// Runs a password manager command and returns its stdout (tests: a script).
pub trait KeyRunner: Send + Sync + std::fmt::Debug {
    fn run(&self, argv: &[String]) -> Result<Secret, String>;
}

#[derive(Debug)]
struct Inner {
    source: KeySource,
    key: Option<MasterKey>,
    state: SealedState,
    problem: Option<String>,
}

#[derive(Debug)]
pub struct SealedStore {
    file: PathBuf,
    /// OS store item of the master key (account `master-key`).
    key_store: Box<dyn SecretStore>,
    /// The former single item (account `secrets`, ADR 0007) – read for the migration only.
    former: Box<dyn SecretStore>,
    runner: Box<dyn KeyRunner>,
    inner: Mutex<Inner>,
}

fn store_error_state(error: &StoreError) -> SealedState {
    match error {
        StoreError::Unavailable(_) => SealedState::Unavailable,
        StoreError::Denied => SealedState::Denied,
        StoreError::Other(_) => SealedState::Damaged,
    }
}

impl SealedStore {
    pub fn new(
        file: PathBuf,
        key_store: Box<dyn SecretStore>,
        former: Box<dyn SecretStore>,
        runner: Box<dyn KeyRunner>,
        source: KeySource,
    ) -> Self {
        Self {
            file,
            key_store,
            former,
            runner,
            inner: Mutex::new(Inner {
                source,
                key: None,
                state: SealedState::Unknown,
                problem: None,
            }),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn status(&self) -> SealedStatus {
        let inner = self.inner();
        SealedStatus {
            state: inner.state,
            problem: inner.problem.clone(),
            source: inner.source.clone(),
            file: self.file.clone(),
        }
    }

    fn set(inner: &mut Inner, state: SealedState, problem: Option<String>) {
        inner.state = state;
        inner.problem = problem;
    }

    fn command_key(&self, argv: &[String]) -> Result<MasterKey, String> {
        let program = argv.first().map_or("the command", String::as_str);
        let out = self.runner.run(argv)?;
        sealed::key_in_output(out.expose()).map_err(|e| format!("{program} did not print a MoleCP master key ({e})"))
    }

    /// The key from its source (cached after the first success). Ok(None) = the secret store has none.
    fn fetch_key(&self, inner: &mut Inner) -> Result<Option<MasterKey>, StoreError> {
        if let Some(key) = &inner.key {
            return Ok(Some(key.clone()));
        }
        let key = match inner.source.clone() {
            KeySource::SecretStore => match self.key_store.read() {
                Ok(StoreRead { data: None, .. }) => None,
                Ok(StoreRead { data: Some(bytes), .. }) => {
                    let text = String::from_utf8_lossy(bytes.expose()).into_owned();
                    match MasterKey::parse(&text) {
                        Ok(key) => Some(key),
                        Err(e) => {
                            let why = format!("The master key in the secret store is unreadable ({e}).");
                            Self::set(inner, SealedState::MissingKey, Some(why.clone()));
                            return Err(StoreError::Other(why));
                        }
                    }
                }
                Err(e) => {
                    Self::set(inner, store_error_state(&e), Some(e.to_string()));
                    return Err(e);
                }
            },
            KeySource::Command(argv) => match self.command_key(&argv) {
                Ok(key) => Some(key),
                Err(why) => {
                    Self::set(inner, SealedState::CommandFailed, Some(why.clone()));
                    return Err(StoreError::Other(why));
                }
            },
        };
        inner.key.clone_from(&key);
        Ok(key)
    }

    /// The key to seal with: the existing one, or a new one – only while no file exists (a file without its key
    /// waits for the recovery, ADR 0042).
    fn key_for_write(&self, inner: &mut Inner) -> Result<MasterKey, StoreError> {
        if let Some(key) = self.fetch_key(inner)? {
            return Ok(key);
        }
        if self.file.exists() {
            let why = missing_key_text();
            Self::set(inner, SealedState::MissingKey, Some(why.clone()));
            return Err(StoreError::Other(why));
        }
        let bytes = molecp_platform::ids::random_bytes(KEY_LEN).map_err(|e| StoreError::Other(e.to_string()))?;
        let key = MasterKey::from_bytes(&bytes).ok_or_else(|| StoreError::Other("no random key".to_owned()))?;
        let text = Secret::new(key.to_text());
        self.key_store.write(text.expose().as_bytes())?;
        inner.key = Some(key.clone());
        Ok(key)
    }

    fn seal_to_file(&self, key: &MasterKey, plain: &[u8]) -> Result<(), StoreError> {
        let nonce = molecp_platform::ids::random_bytes(NONCE_LEN).map_err(|e| StoreError::Other(e.to_string()))?;
        let nonce: [u8; NONCE_LEN] = nonce
            .try_into()
            .map_err(|_| StoreError::Other("no random nonce".to_owned()))?;
        let data = sealed::seal(key, &nonce, plain).ok_or_else(|| StoreError::Other("sealing failed".to_owned()))?;
        molecp_platform::fs::write_private(&self.file, &data)
            .map_err(|e| StoreError::Other(format!("{}: {e}", self.file.display())))
    }

    /// Seals the former item into the file and removes the item once the file reads back.
    fn migrate(&self, inner: &mut Inner, plain: &[u8]) -> Result<(), String> {
        let key = self.key_for_write(inner).map_err(|e| e.to_string())?;
        self.seal_to_file(&key, plain).map_err(|e| e.to_string())?;
        let back = std::fs::read(&self.file).map_err(|e| e.to_string())?;
        if sealed::open(&key, &back).as_deref() != Ok(plain) {
            let _ = std::fs::remove_file(&self.file); // the former item stays authoritative
            return Err("the new secrets file did not read back".to_owned());
        }
        let _ = self.former.delete_item(); // left over → removed on the next read
        Ok(())
    }

    fn read_locked(&self, inner: &mut Inner) -> Result<Option<SecretBytes>, StoreError> {
        match std::fs::read(&self.file) {
            Ok(bytes) => {
                let Some(key) = self.fetch_key(inner)? else {
                    let why = missing_key_text();
                    Self::set(inner, SealedState::MissingKey, Some(why.clone()));
                    return Err(StoreError::Other(why));
                };
                match sealed::open(&key, &bytes) {
                    Ok(plain) => {
                        Self::set(inner, SealedState::Open, None);
                        if self.former.exists() {
                            let _ = self.former.delete_item(); // a migration that stopped before its last step
                        }
                        Ok(Some(SecretBytes::new(plain)))
                    }
                    Err(e) => {
                        inner.key = None; // a fixed password manager entry is fetched again next time
                        let state = if e == OpenError::WrongKey {
                            SealedState::WrongKey
                        } else {
                            SealedState::Damaged
                        };
                        let why = open_error_text(e);
                        Self::set(inner, state, Some(why.clone()));
                        Err(StoreError::Other(why))
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if inner.source != KeySource::SecretStore {
                    Self::set(inner, SealedState::Empty, None);
                    return Ok(None);
                }
                match self.former.read() {
                    Ok(StoreRead { data: None, .. }) => {
                        Self::set(inner, SealedState::Empty, None);
                        Ok(None)
                    }
                    Ok(StoreRead { data: Some(plain), .. }) => {
                        match self.migrate(inner, plain.expose()) {
                            Ok(()) => Self::set(inner, SealedState::Open, None),
                            Err(why) => Self::set(
                                inner,
                                SealedState::Former,
                                Some(format!("The saved values are still in the former item: {why}")),
                            ),
                        }
                        Ok(Some(plain))
                    }
                    Err(e) => {
                        Self::set(inner, store_error_state(&e), Some(e.to_string()));
                        Err(e)
                    }
                }
            }
            Err(e) => {
                let why = format!("{}: {e}", self.file.display());
                Self::set(inner, SealedState::Damaged, Some(why.clone()));
                Err(StoreError::Other(why))
            }
        }
    }

    // MARK: Settings → Keychain

    /// The master key for "Show master key" – the caller ran the owner authentication first. Creates the key when
    /// nothing is saved yet (so it can go into a password manager before the first value).
    pub fn master_key(&self) -> Result<MasterKey, String> {
        let mut inner = self.inner();
        self.key_for_write(&mut inner).map_err(why)
    }

    /// "Enter master key": the key must open the existing file; it is saved in the OS secret store, which becomes
    /// the source again (the vault reads the file on its next access).
    pub fn recover(&self, text: &str) -> Result<(), String> {
        let key = MasterKey::parse(text).map_err(|e| e.to_string())?;
        let data = std::fs::read(&self.file).map_err(|_| "There is no secrets file to recover.".to_owned())?;
        sealed::open(&key, &data).map_err(open_error_text)?;
        let text = Secret::new(key.to_text());
        self.key_store
            .write(text.expose().as_bytes())
            .map_err(|e| format!("The key could not be saved: {e}"))?;
        let mut inner = self.inner();
        inner.source = KeySource::SecretStore;
        inner.key = Some(key);
        Self::set(&mut inner, SealedState::Unknown, None);
        Ok(())
    }

    /// "Discard saved values": removes the file, the former item and (secret store source) the key – the next
    /// save starts with a new key. Values in a password manager stay untouched.
    pub fn discard(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", self.file.display())),
        }
        let _ = self.former.delete_item();
        let mut inner = self.inner();
        if inner.source == KeySource::SecretStore {
            self.key_store
                .delete_item()
                .map_err(|e| format!("The old key could not be removed: {e}"))?;
        }
        inner.key = None;
        Self::set(&mut inner, SealedState::Empty, None);
        Ok(())
    }

    /// Switches to a password manager: its command must print the current key; then the key is removed from the
    /// OS secret store (otherwise the password manager would add nothing).
    pub fn use_command(&self, argv: Vec<String>) -> Result<(), String> {
        let mut inner = self.inner();
        let current = self.key_for_write(&mut inner).map_err(why)?;
        let fetched = self.command_key(&argv)?;
        if fetched != current {
            return Err(
                "The password manager returned a different key – copy the master key shown here into it first."
                    .to_owned(),
            );
        }
        if inner.source == KeySource::SecretStore {
            match self.key_store.delete_item() {
                Ok(()) | Err(StoreError::Unavailable(_)) => {}
                Err(e) => return Err(format!("The key could not be removed from the secret store: {e}")),
            }
        }
        inner.source = KeySource::Command(argv);
        inner.key = Some(current);
        Ok(())
    }

    /// Switches back to the OS secret store: the current key (from the password manager) is saved there.
    pub fn use_secret_store(&self) -> Result<(), String> {
        let mut inner = self.inner();
        let current = self.key_for_write(&mut inner).map_err(why)?;
        let text = Secret::new(current.to_text());
        self.key_store
            .write(text.expose().as_bytes())
            .map_err(|e| format!("The key could not be saved in the secret store: {e}"))?;
        inner.source = KeySource::SecretStore;
        inner.key = Some(current);
        Ok(())
    }
}

/// The message of a store error without the generic prefix (shown in Settings → Keychain).
fn why(error: StoreError) -> String {
    match error {
        StoreError::Other(why) => why,
        other => other.to_string(),
    }
}

fn missing_key_text() -> String {
    "The master key of the secrets file is missing – enter it (Settings → Keychain) or discard the saved values."
        .to_owned()
}

fn open_error_text(error: OpenError) -> String {
    match error {
        OpenError::WrongKey => {
            "The master key does not belong to the secrets file – enter the right key or discard the saved values."
                .to_owned()
        }
        OpenError::Version(_) => format!("{error}."),
        OpenError::NotSealed | OpenError::Damaged => {
            format!("{error} – restore it from a backup or discard the saved values.")
        }
    }
}

impl SecretStore for SealedStore {
    fn read(&self) -> Result<StoreRead, StoreError> {
        let start = Instant::now();
        let mut inner = self.inner();
        let data = self.read_locked(&mut inner)?;
        Ok(StoreRead {
            data,
            took: start.elapsed(),
        })
    }

    fn write(&self, data: &[u8]) -> Result<(), StoreError> {
        let mut inner = self.inner();
        let key = self.key_for_write(&mut inner)?;
        self.seal_to_file(&key, data)?;
        Self::set(&mut inner, SealedState::Open, None);
        if self.former.exists() {
            let _ = self.former.delete_item();
        }
        Ok(())
    }

    /// Everything removed in Settings → Keychain: the file goes, the key stays (it may be in a password manager).
    fn delete_all(&self) -> Result<(), StoreError> {
        match std::fs::remove_file(&self.file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(StoreError::Other(format!("{}: {e}", self.file.display()))),
        }
        let _ = self.former.delete_item();
        Self::set(&mut self.inner(), SealedState::Empty, None);
        Ok(())
    }

    fn delete_item(&self) -> Result<(), StoreError> {
        self.delete_all()
    }

    fn exists(&self) -> bool {
        self.file.exists() || self.former.exists()
    }
}

// MARK: password manager commands

/// Runs the command with an argument array (never a shell), no stdin, a time limit. Password managers may start a
/// background agent that keeps stdout open (rbw) – the output is taken when the command itself exited, never read
/// to EOF.
#[derive(Debug)]
pub struct SystemRunner {
    pub timeout: Duration,
}

impl Default for SystemRunner {
    fn default() -> Self {
        // the password manager may wait for Touch ID / its unlock dialog
        Self {
            timeout: Duration::from_secs(120),
        }
    }
}

/// GUI apps on macOS get a minimal PATH – the usual install folders of password manager CLIs.
fn program_path(program: &str) -> Result<PathBuf, String> {
    let path = Path::new(program);
    if path.is_absolute() {
        return if path.is_file() {
            Ok(path.to_owned())
        } else {
            Err(format!("{program} does not exist."))
        };
    }
    if program.contains('/') {
        return Err(format!("{program}: use a program name or an absolute path."));
    }
    let home = molecp_platform::paths::home();
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/snap/bin"]
            .iter()
            .map(PathBuf::from),
    );
    dirs.push(home.join(".local/bin"));
    dirs.push(home.join(".cargo/bin"));
    dirs.into_iter()
        .map(|d| d.join(program))
        .find(|p| p.is_file())
        .ok_or_else(|| format!("{program} was not found – install its command line tool or enter its full path."))
}

fn collect(pipe: Option<impl std::io::Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    if let Some(mut pipe) = pipe {
        std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(n) = pipe.read(&mut buffer) {
                if n == 0 || tx.send(buffer[..n].to_vec()).is_err() {
                    break;
                }
            }
            buffer.fill(0);
        });
    }
    rx
}

fn drain(rx: &mpsc::Receiver<Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(300);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(chunk) => out.extend_from_slice(&chunk),
            Err(_) => break,
        }
        if out.len() > 64 * 1024 {
            break;
        }
    }
    out
}

impl KeyRunner for SystemRunner {
    fn run(&self, argv: &[String]) -> Result<Secret, String> {
        let program = argv.first().ok_or_else(|| "No command configured.".to_owned())?;
        let path = program_path(program)?;
        let mut child = molecp_platform::command::command(&path)
            .args(&argv[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{program} could not start: {e}"))?;
        let out = collect(child.stdout.take());
        let err = collect(child.stderr.take());
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("{program} did not answer within {} s.", self.timeout.as_secs()));
                }
                Err(e) => return Err(format!("{program}: {e}")),
            }
        };
        let mut stdout = drain(&out);
        let text = Secret::new(String::from_utf8_lossy(&stdout).into_owned());
        stdout.fill(0);
        if !status.success() {
            let stderr = String::from_utf8_lossy(&drain(&err)).into_owned();
            let first = stderr.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
            let first: String = first.chars().take(200).collect();
            return Err(format!(
                "{program} failed ({status}){}",
                if first.is_empty() {
                    String::new()
                } else {
                    format!(": {first}")
                }
            ));
        }
        Ok(text)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use molecp_platform::secrets::MemoryStore;
    use std::sync::Arc;

    #[derive(Debug, Default)]
    struct Script(Mutex<Option<Result<String, String>>>);
    impl Script {
        fn answer(&self, answer: Result<String, String>) {
            *self.0.lock().unwrap() = Some(answer);
        }
    }
    impl KeyRunner for Arc<Script> {
        fn run(&self, _argv: &[String]) -> Result<Secret, String> {
            self.0
                .lock()
                .unwrap()
                .clone()
                .unwrap_or(Err("no answer".into()))
                .map(Secret::new)
        }
    }

    struct Fixture {
        dir: PathBuf,
        key: Arc<MemoryStore>,
        former: Arc<MemoryStore>,
        script: Arc<Script>,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("molecp-sealed-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Self {
                dir,
                key: Arc::new(MemoryStore::default()),
                former: Arc::new(MemoryStore::default()),
                script: Arc::new(Script::default()),
            }
        }
        fn file(&self) -> PathBuf {
            self.dir.join("secrets.bin")
        }
        fn store(&self, source: KeySource) -> SealedStore {
            SealedStore::new(
                self.file(),
                Box::new(self.key.clone()),
                Box::new(self.former.clone()),
                Box::new(self.script.clone()),
                source,
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn read(store: &SealedStore) -> Option<String> {
        store
            .read()
            .unwrap()
            .data
            .map(|d| String::from_utf8(d.expose().to_vec()).unwrap())
    }

    #[test]
    fn migrates_the_former_item() {
        let f = Fixture::new("migrate");
        f.former.write(br#"{"a":"secret-value"}"#).unwrap();
        let store = f.store(KeySource::SecretStore);
        assert_eq!(read(&store).as_deref(), Some(r#"{"a":"secret-value"}"#));
        assert_eq!(store.status().state, SealedState::Open);
        assert!(!f.former.exists(), "former item removed after the file read back");
        assert!(f.key.data().unwrap().starts_with("MCPK1-"));
        let raw = std::fs::read(f.file()).unwrap();
        assert!(
            !String::from_utf8_lossy(&raw).contains("secret-value"),
            "never plain on disk"
        );
        // a new app run reads the file with the key from the secret store
        assert_eq!(
            read(&f.store(KeySource::SecretStore)).as_deref(),
            Some(r#"{"a":"secret-value"}"#)
        );
        store.write(br#"{"b":"2"}"#).unwrap();
        assert_eq!(read(&f.store(KeySource::SecretStore)).as_deref(), Some(r#"{"b":"2"}"#));
    }

    #[test]
    fn nothing_saved_then_first_write_creates_the_key() {
        let f = Fixture::new("empty");
        let store = f.store(KeySource::SecretStore);
        assert_eq!(read(&store), None);
        assert!(!store.exists());
        assert_eq!(f.key.writes(), 0, "no key before the first value");
        store.write(b"{}").unwrap();
        assert!(store.exists() && f.key.data().is_some());
        store.delete_all().unwrap();
        assert!(!store.exists() && f.key.data().is_some(), "the key stays");
    }

    #[test]
    fn missing_or_wrong_key_never_overwrites() {
        let f = Fixture::new("missing");
        let store = f.store(KeySource::SecretStore);
        store.write(br#"{"a":"1"}"#).unwrap();
        let text = store.master_key().unwrap().to_text();
        let before = std::fs::read(f.file()).unwrap();
        f.key.delete_all().unwrap();
        let fresh = f.store(KeySource::SecretStore);
        assert!(fresh.read().is_err());
        assert_eq!(fresh.status().state, SealedState::MissingKey);
        assert!(fresh.write(b"{}").is_err() && fresh.master_key().is_err());
        assert_eq!(f.key.data(), None, "no new key while the file exists");
        assert_eq!(std::fs::read(f.file()).unwrap(), before, "file untouched");
        // a key of another file
        let other = MasterKey::from_bytes(&[4; KEY_LEN]).unwrap();
        f.key.write(other.to_text().as_bytes()).unwrap();
        let wrong = f.store(KeySource::SecretStore);
        assert!(wrong.read().is_err());
        assert_eq!(wrong.status().state, SealedState::WrongKey);
        assert!(
            wrong.recover(&other.to_text()).is_err(),
            "recovery checks the key against the file"
        );
        wrong.recover(&text).unwrap();
        assert_eq!(read(&wrong).as_deref(), Some(r#"{"a":"1"}"#));
        assert_eq!(f.key.data().as_deref(), Some(text.as_str()));
    }

    #[test]
    fn discard_starts_over() {
        let f = Fixture::new("discard");
        let store = f.store(KeySource::SecretStore);
        store.write(b"{}").unwrap();
        let old = store.master_key().unwrap();
        std::fs::write(f.file(), b"garbage").unwrap();
        let damaged = f.store(KeySource::SecretStore);
        assert!(damaged.read().is_err());
        assert_eq!(damaged.status().state, SealedState::Damaged);
        damaged.discard().unwrap();
        assert_eq!(read(&damaged), None);
        damaged.write(b"{}").unwrap();
        assert!(damaged.master_key().unwrap() != old, "a new key");
    }

    #[test]
    fn password_manager_as_key_source() {
        let f = Fixture::new("command");
        let store = f.store(KeySource::SecretStore);
        store.write(br#"{"a":"1"}"#).unwrap();
        let key = store.master_key().unwrap();
        let argv = vec!["op".to_owned(), "read".to_owned()];
        f.script.answer(Ok("MCPK1-AAAA".into()));
        assert!(store.use_command(argv.clone()).is_err(), "no key printed");
        let other = MasterKey::from_bytes(&[6; KEY_LEN]).unwrap();
        f.script.answer(Ok(other.to_text()));
        assert!(store.use_command(argv.clone()).is_err(), "a different key is refused");
        assert!(f.key.data().is_some());
        f.script.answer(Ok(format!("{}\n", key.to_text())));
        store.use_command(argv.clone()).unwrap();
        assert_eq!(f.key.data(), None, "removed from the secret store");
        assert_eq!(store.status().source, KeySource::Command(argv.clone()));
        // next app run: the key comes from the command
        assert_eq!(
            read(&f.store(KeySource::Command(argv.clone()))).as_deref(),
            Some(r#"{"a":"1"}"#)
        );
        f.script.answer(Err("op failed (exit status: 1): not signed in".into()));
        let failing = f.store(KeySource::Command(argv.clone()));
        assert!(failing.read().is_err());
        assert_eq!(failing.status().state, SealedState::CommandFailed);
        assert!(failing.status().problem.unwrap().contains("not signed in"));
        f.script.answer(Ok(key.to_text()));
        let back = f.store(KeySource::Command(argv));
        back.use_secret_store().unwrap();
        assert_eq!(f.key.data(), Some(key.to_text()));
        assert_eq!(read(&f.store(KeySource::SecretStore)).as_deref(), Some(r#"{"a":"1"}"#));
    }

    #[test]
    fn system_runner_takes_stdout_at_exit() {
        let runner = SystemRunner::default();
        let out = runner
            .run(&["/bin/sh".into(), "-c".into(), "echo MCPK1-X; (sleep 5 &) ; :".into()])
            .unwrap();
        assert_eq!(out.expose().trim(), "MCPK1-X");
        let err = runner.run(&["/bin/sh".into(), "-c".into(), "echo nope >&2; exit 3".into()]);
        assert!(err.unwrap_err().contains("nope"));
        assert!(runner.run(&["no-such-program-molecp".into()]).is_err());
        let slow = SystemRunner {
            timeout: Duration::from_millis(200),
        };
        assert!(
            slow.run(&["/bin/sh".into(), "-c".into(), "sleep 5; :".into()])
                .unwrap_err()
                .contains("within")
        );
    }
}
