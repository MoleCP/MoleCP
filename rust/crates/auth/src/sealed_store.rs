//! The secrets file with its master key (ADR 0043) as the [`SecretStore`] of the vault: `secrets.bin` in the data
//! folder (XChaCha20-Poly1305, `molecp_ssh::sealed`), the key in the OS secret store (account `master-key`). A copy
//! of the key in the user's password manager is only a backup for "Unlock with Key" – the app never runs a password
//! manager (ADR 0043 addendum 2026-11-30). The vault's rules (read once, never write while unread, ADR 0007) stay
//! unchanged – this store only decides where the bytes come from.
//!
//! - Decrypted values exist only in memory; the file is written atomically (0600) and always sealed.
//! - A file whose key is missing or different is **never** overwritten and no new key is made while it exists:
//!   the user enters the key (recovery) or discards the saved values explicitly – "fail visibly, never
//!   destructively" (`15-coding.md`).
//! - Migration: without a file the former single item (account `secrets`) is read; the first read seals it into the
//!   file (key first, then file, read back, then the former item is removed). Any failure keeps the former item.
//! - Unlock password (ADR 0059): a key slot in the file's header opens the key with a password. The mode is derived
//!   from facts – a slot and the key item in the OS store ("Keychain or password"), a slot without the item
//!   ("password only"), no slot ("Keychain only") – and changes only through the checked operations below, each of
//!   which reads its result back before the previous copy of the key goes.

use molecp_platform::secrets::{SecretBytes, SecretStore, StoreError, StoreRead};
use molecp_ssh::sealed::{
    self, KEY_LEN, KdfParams, MasterKey, NONCE_LEN, OpenError, PasswordSlot, SALT_LEN, SlotError,
};
use molecp_ssh::secrets::Secret;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// What the last access found (Settings → Logins & Keychain shows it with the next step).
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
    /// The OS prompt was denied or cancelled.
    Denied,
    /// No OS secret store (Linux without Secret Service): values only in memory.
    Unavailable,
    /// The key is not in the OS store (or could not be read) and the file has a password slot: the unlock password
    /// opens it (ADR 0059) – a normal locked state, not a recovery case.
    PasswordNeeded,
}

/// What opens the secrets file (ADR 0059) – derived from facts, never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockMode {
    /// The key only in the OS store (default; no password).
    Keychain,
    /// The key in the OS store, and the unlock password opens it too.
    KeychainOrPassword,
    /// Only the unlock password; the key is not in the OS store.
    Password,
}

/// Why the unlock password did not open the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordError {
    /// Wrong password – nothing is changed or counted.
    Wrong,
    /// The file has no password slot (or there is no file).
    NotSet,
    /// The file cannot be read or does not authenticate (cause + next step).
    Unreadable(String),
}

impl std::fmt::Display for PasswordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Wrong => f.write_str("The password does not open the secrets file. Nothing was changed."),
            Self::NotSet => f.write_str("No unlock password is set."),
            Self::Unreadable(why) => f.write_str(why),
        }
    }
}

impl SealedState {
    /// The saved values cannot be read until the user acts: enter the key or discard.
    pub fn needs_recovery(self) -> bool {
        matches!(self, Self::MissingKey | Self::WrongKey | Self::Damaged)
    }
}

#[derive(Debug, Clone)]
pub struct SealedStatus {
    pub state: SealedState,
    /// User-facing detail of a problem (cause + next step).
    pub problem: Option<String>,
    pub file: PathBuf,
    pub mode: UnlockMode,
}

#[derive(Debug)]
struct Inner {
    key: Option<MasterKey>,
    state: SealedState,
    problem: Option<String>,
    /// The last read of the OS store gave no usable key (denied, unavailable, missing, unreadable) – with a password
    /// slot the password opens the file instead.
    store_failed: bool,
}

#[derive(Debug)]
pub struct SealedStore {
    file: PathBuf,
    /// OS store item of the master key (account `master-key`).
    key_store: Box<dyn SecretStore>,
    /// The former single item (account `secrets`, ADR 0007) – read for the migration only.
    former: Box<dyn SecretStore>,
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
    pub fn new(file: PathBuf, key_store: Box<dyn SecretStore>, former: Box<dyn SecretStore>) -> Self {
        Self {
            file,
            key_store,
            former,
            inner: Mutex::new(Inner {
                key: None,
                state: SealedState::Unknown,
                problem: None,
                store_failed: false,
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
        let mode = self.mode();
        let inner = self.inner();
        SealedStatus {
            state: inner.state,
            problem: inner.problem.clone(),
            file: self.file.clone(),
            mode,
        }
    }

    /// The file's header, None without a (readable) file.
    fn header(&self) -> Option<sealed::Header> {
        std::fs::read(&self.file)
            .ok()
            .and_then(|d| sealed::read_header(&d).ok())
    }

    /// The file has a password slot (ADR 0059).
    pub fn has_password(&self) -> bool {
        self.header().is_some_and(|h| h.slot.is_some())
    }

    /// Attributes only – never a prompt.
    pub fn mode(&self) -> UnlockMode {
        if !self.has_password() {
            UnlockMode::Keychain
        } else if self.key_store.exists() {
            UnlockMode::KeychainOrPassword
        } else {
            UnlockMode::Password
        }
    }

    /// The file can only be opened with the unlock password right now: a slot, no key in memory, and the OS store
    /// has none (password only, another computer) or its last read failed (denied, unavailable).
    pub fn needs_password(&self) -> bool {
        if !self.has_password() {
            return false;
        }
        let inner = self.inner();
        inner.key.is_none() && (inner.store_failed || !self.key_store.exists())
    }

    /// The key is in memory (unlocked in this app run).
    pub fn is_key_loaded(&self) -> bool {
        self.inner().key.is_some()
    }

    fn set(inner: &mut Inner, state: SealedState, problem: Option<String>) {
        inner.state = state;
        inner.problem = problem;
    }

    /// The key from the secret store (cached after the first success). Ok(None) = the secret store has none.
    fn fetch_key(&self, inner: &mut Inner) -> Result<Option<MasterKey>, StoreError> {
        if let Some(key) = &inner.key {
            return Ok(Some(key.clone()));
        }
        let key = match self.key_store.read() {
            Ok(StoreRead { data: None, .. }) => None,
            Ok(StoreRead { data: Some(bytes), .. }) => {
                let text = String::from_utf8_lossy(bytes.expose()).into_owned();
                match MasterKey::parse(&text) {
                    Ok(key) => Some(key),
                    Err(e) => {
                        let why = format!("The master key in the secret store is unreadable ({e}).");
                        Self::set(inner, SealedState::MissingKey, Some(why.clone()));
                        inner.store_failed = true;
                        return Err(StoreError::Other(why));
                    }
                }
            }
            Err(e) => {
                Self::set(inner, store_error_state(&e), Some(e.to_string()));
                inner.store_failed = true;
                return Err(e);
            }
        };
        inner.store_failed = key.is_none();
        inner.key.clone_from(&key);
        Ok(key)
    }

    /// The key to seal with: the existing one, or a new one – only while no file exists (a file without its key
    /// waits for the recovery, ADR 0043).
    fn key_for_write(&self, inner: &mut Inner) -> Result<MasterKey, StoreError> {
        if let Some(key) = self.fetch_key(inner)? {
            return Ok(key);
        }
        if self.file.exists() {
            if self.has_password() {
                let why = password_needed_text();
                Self::set(inner, SealedState::PasswordNeeded, Some(why.clone()));
                return Err(StoreError::Other(why));
            }
            let why = missing_key_text();
            Self::set(inner, SealedState::MissingKey, Some(why.clone()));
            return Err(StoreError::Other(why));
        }
        let key = fresh_key()?;
        let text = Secret::new(key.to_text());
        self.key_store.write(text.expose().as_bytes())?;
        inner.key = Some(key.clone());
        Ok(key)
    }

    /// Seals `plain` with the key slot the file has now (a write of the values keeps it).
    fn seal_to_file(&self, key: &MasterKey, plain: &[u8]) -> Result<(), StoreError> {
        let slot = self.header().and_then(|h| h.slot);
        self.seal_with_slot(key, slot.as_ref(), plain)
    }

    fn seal_with_slot(&self, key: &MasterKey, slot: Option<&PasswordSlot>, plain: &[u8]) -> Result<(), StoreError> {
        let nonce: [u8; NONCE_LEN] = random_array()?;
        let data = sealed::seal_with(key, slot, &nonce, plain)
            .ok_or_else(|| StoreError::Other("sealing failed".to_owned()))?;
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
                let has_slot = sealed::read_header(&bytes).is_ok_and(|h| h.slot.is_some());
                let password_needed = |inner: &mut Inner| {
                    let why = password_needed_text();
                    Self::set(inner, SealedState::PasswordNeeded, Some(why.clone()));
                    Err(StoreError::Other(why))
                };
                // password only: the OS store is not asked at all (no prompt for an item that is not there)
                if has_slot && inner.key.is_none() && (inner.store_failed || !self.key_store.exists()) {
                    return password_needed(inner);
                }
                let fetched = self.fetch_key(inner);
                let Some(key) = fetched? else {
                    if has_slot {
                        return password_needed(inner);
                    }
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
                        inner.key = None; // a key entered with "Unlock with Key" is read again next time
                        inner.store_failed = has_slot; // the password may still open it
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
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => match self.former.read() {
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
            },
            Err(e) => {
                let why = format!("{}: {e}", self.file.display());
                Self::set(inner, SealedState::Damaged, Some(why.clone()));
                Err(StoreError::Other(why))
            }
        }
    }

    // MARK: Settings → Logins & Keychain

    /// The master key for "Show master key" – the caller ran the owner authentication first. Creates the key when
    /// nothing is saved yet (so a backup copy can go into a password manager before the first value).
    pub fn master_key(&self) -> Result<MasterKey, String> {
        let mut inner = self.inner();
        self.key_for_write(&mut inner).map_err(why)
    }

    /// "Enter master key": the key must open the existing file; it is saved in the OS secret store (the vault reads
    /// the file on its next access).
    pub fn recover(&self, text: &str) -> Result<(), String> {
        let key = MasterKey::parse(text).map_err(|e| e.to_string())?;
        let data = std::fs::read(&self.file).map_err(|_| "There is no secrets file to recover.".to_owned())?;
        sealed::open(&key, &data).map_err(open_error_text)?;
        if self.mode() == UnlockMode::Password {
            // password only: the key never enters the OS store on its own (ADR 0059) – kept for this app run
            let mut inner = self.inner();
            inner.key = Some(key);
            inner.store_failed = false;
            Self::set(&mut inner, SealedState::Unknown, None);
            return Ok(());
        }
        let text = Secret::new(key.to_text());
        self.key_store
            .write(text.expose().as_bytes())
            .map_err(|e| format!("The key could not be saved: {e}"))?;
        let mut inner = self.inner();
        inner.key = Some(key);
        Self::set(&mut inner, SealedState::Unknown, None);
        Ok(())
    }

    /// "Discard saved values": removes the file, the former item and the key – the next save starts with a new key.
    /// A copy in a password manager stays untouched.
    pub fn discard(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", self.file.display())),
        }
        let _ = self.former.delete_item();
        let mut inner = self.inner();
        match self.key_store.delete_item() {
            Ok(()) | Err(StoreError::Unavailable(_)) => {}
            Err(e) => return Err(format!("The old key could not be removed: {e}")),
        }
        inner.key = None;
        inner.store_failed = false;
        Self::set(&mut inner, SealedState::Empty, None);
        Ok(())
    }

    // MARK: unlock password (ADR 0059)

    /// Opens the key slot with the password and keeps the key for this app run (the vault reads the file next).
    pub fn unlock_with_password(&self, password: &Secret) -> Result<(), PasswordError> {
        let key = self.key_from_password(password)?;
        let mut inner = self.inner();
        inner.key = Some(key);
        if inner.state == SealedState::PasswordNeeded {
            Self::set(&mut inner, SealedState::Unknown, None);
        }
        Ok(())
    }

    /// Checks the password without changing anything (unlock after the timeout lock, owner confirmation).
    pub fn verify_password(&self, password: &Secret) -> Result<(), PasswordError> {
        self.key_from_password(password).map(|_| ())
    }

    fn key_from_password(&self, password: &Secret) -> Result<MasterKey, PasswordError> {
        let data = std::fs::read(&self.file).map_err(|_| PasswordError::NotSet)?;
        let header = sealed::read_header(&data).map_err(|e| PasswordError::Unreadable(open_error_text(e)))?;
        let slot = header.slot.ok_or(PasswordError::NotSet)?;
        let key = slot
            .unwrap(password.expose().as_bytes(), &header.key_id)
            .map_err(|e| match e {
                SlotError::WrongPassword => PasswordError::Wrong,
                SlotError::Damaged => PasswordError::Unreadable(open_error_text(OpenError::Damaged)),
            })?;
        sealed::open(&key, &data).map_err(|e| PasswordError::Unreadable(open_error_text(e)))?;
        Ok(key)
    }

    /// "Password only" after the timeout lock: the key goes too – Touch ID cannot bring it back, the password can.
    /// In the Keychain modes nothing changes (re-reading the store would only add an OS prompt).
    pub fn forget_key(&self) {
        if self.mode() != UnlockMode::Password {
            return;
        }
        let mut inner = self.inner();
        inner.key = None;
        Self::set(&mut inner, SealedState::Unknown, None);
    }

    /// "Use Keychain instead" in the unlock dialog: the next read asks the OS store again.
    pub fn retry_store(&self) {
        self.inner().store_failed = false;
    }

    /// The key for a mode change: from the current password, from memory, from the OS store (may prompt) or – no
    /// file yet – a new one. The caller confirmed the owner (current password or Touch ID) first.
    fn operation_key(&self, inner: &mut Inner, current: Option<&Secret>) -> Result<MasterKey, String> {
        if let Some(password) = current {
            let key = self.key_from_password(password).map_err(|e| match e {
                PasswordError::Wrong => "The current unlock password is wrong. Nothing was changed.".to_owned(),
                other => other.to_string(),
            })?;
            inner.key = Some(key.clone());
            return Ok(key);
        }
        if let Some(key) = &inner.key {
            return Ok(key.clone());
        }
        if !self.file.exists() {
            if !self.key_store.exists() {
                return fresh_key().map_err(why);
            }
        } else if self.has_password() && !self.key_store.exists() {
            return Err(password_needed_text());
        }
        match self.fetch_key(inner).map_err(why)? {
            Some(key) => Ok(key),
            None if !self.file.exists() => fresh_key().map_err(why),
            None => Err(missing_key_text()),
        }
    }

    /// The key in the OS store, read back (macOS: the app wrote the item, reading it needs no prompt).
    fn ensure_key_in_store(&self, key: &MasterKey) -> Result<(), String> {
        let stored = |store: &dyn SecretStore| match store.read() {
            Ok(StoreRead { data: Some(bytes), .. }) => {
                MasterKey::parse(&String::from_utf8_lossy(bytes.expose())).is_ok_and(|k| &k == key)
            }
            _ => false,
        };
        if self.key_store.exists() && stored(self.key_store.as_ref()) {
            return Ok(());
        }
        let text = Secret::new(key.to_text());
        self.key_store
            .write(text.expose().as_bytes())
            .map_err(|e| format!("The key could not be saved in the secret store: {e}"))?;
        if !stored(self.key_store.as_ref()) {
            return Err("The key in the secret store did not read back. Nothing else was changed.".to_owned());
        }
        Ok(())
    }

    /// Rewrites the file with the same values and `slot`, then reads it back: the values with the key and (with a
    /// slot) the key with `password`. Any mismatch restores the previous bytes.
    fn rewrite(&self, key: &MasterKey, slot: Option<&PasswordSlot>, password: Option<&Secret>) -> Result<(), String> {
        let before = std::fs::read(&self.file).ok();
        let plain = match &before {
            Some(data) => sealed::open(key, data).map_err(open_error_text)?,
            None => sealed::empty_values().to_vec(),
        };
        self.seal_with_slot(key, slot, &plain).map_err(why)?;
        let back = std::fs::read(&self.file).map_err(|e| e.to_string());
        let values_ok = back
            .as_ref()
            .is_ok_and(|b| sealed::open(key, b).as_deref() == Ok(plain.as_slice()));
        let slot_ok = match (slot, password) {
            (Some(_), Some(password)) => self.key_from_password(password).is_ok_and(|k| &k == key),
            (None, _) => !self.has_password(),
            (Some(_), None) => false,
        };
        if values_ok && slot_ok {
            return Ok(());
        }
        match before {
            Some(data) => {
                let _ = molecp_platform::fs::write_private(&self.file, &data);
            }
            None => {
                let _ = std::fs::remove_file(&self.file);
            }
        }
        Err("The secrets file did not read back after the change. Nothing was changed.".to_owned())
    }

    /// Sets or changes the unlock password and puts the key where `mode` says (Keychain or password / password
    /// only). `current`: the current password when one is set – otherwise the caller ran the owner confirmation.
    pub fn set_password(&self, password: &Secret, mode: UnlockMode, current: Option<&Secret>) -> Result<(), String> {
        if let Some(problem) = sealed::password_problem(password.expose()) {
            return Err(problem.to_owned());
        }
        if mode == UnlockMode::Keychain {
            return Err("A password needs the mode “Keychain or password” or “password only”.".to_owned());
        }
        let mut inner = self.inner();
        let key = self.operation_key(&mut inner, current)?;
        let slot = PasswordSlot::wrap(
            &key,
            password.expose().as_bytes(),
            KdfParams::DEFAULT,
            random_array::<SALT_LEN>().map_err(why)?,
            random_array::<NONCE_LEN>().map_err(why)?,
        )
        .ok_or_else(|| "The password could not be applied.".to_owned())?;
        if mode == UnlockMode::KeychainOrPassword {
            self.ensure_key_in_store(&key)?;
        }
        self.rewrite(&key, Some(&slot), Some(password))?;
        if mode == UnlockMode::Password {
            self.remove_key_from_store()?;
        }
        inner.key = Some(key);
        inner.store_failed = false;
        if matches!(inner.state, SealedState::PasswordNeeded | SealedState::Empty) {
            Self::set(&mut inner, SealedState::Unknown, None);
        }
        Ok(())
    }

    /// Switches the mode with the password that is set: password only (the current password is required – it is
    /// the only copy afterwards), Keychain or password (the key goes into the OS store), Keychain only (the slot
    /// goes once the key reads back from the store).
    pub fn set_mode(&self, mode: UnlockMode, current: Option<&Secret>) -> Result<(), String> {
        if !self.has_password() {
            return match mode {
                UnlockMode::Keychain => Ok(()),
                _ => Err("Set an unlock password first.".to_owned()),
            };
        }
        let mut inner = self.inner();
        match mode {
            UnlockMode::Password => {
                let Some(password) = current else {
                    return Err("Enter your unlock password – it will be the only way to open the file.".to_owned());
                };
                self.operation_key(&mut inner, Some(password))?;
                self.remove_key_from_store()
            }
            UnlockMode::KeychainOrPassword => {
                let key = self.operation_key(&mut inner, current)?;
                self.ensure_key_in_store(&key)
            }
            UnlockMode::Keychain => {
                let key = self.operation_key(&mut inner, current)?;
                self.ensure_key_in_store(&key)?;
                self.rewrite(&key, None, None)?;
                inner.store_failed = false;
                Ok(())
            }
        }
    }

    fn remove_key_from_store(&self) -> Result<(), String> {
        match self.key_store.delete_item() {
            Ok(()) | Err(StoreError::Unavailable(_)) => Ok(()),
            Err(e) => Err(format!(
                "The key could not be removed from the secret store ({e}) – the mode stays “Keychain or password”."
            )),
        }
    }
}

/// A new random master key.
fn fresh_key() -> Result<MasterKey, StoreError> {
    let bytes = molecp_platform::ids::random_bytes(KEY_LEN).map_err(|e| StoreError::Other(e.to_string()))?;
    MasterKey::from_bytes(&bytes).ok_or_else(|| StoreError::Other("no random key".to_owned()))
}

fn random_array<const N: usize>() -> Result<[u8; N], StoreError> {
    molecp_platform::ids::random_bytes(N)
        .map_err(|e| StoreError::Other(e.to_string()))?
        .try_into()
        .map_err(|_| StoreError::Other("no random bytes".to_owned()))
}

fn password_needed_text() -> String {
    "The saved values are locked with your unlock password – MoleCP asks for it when a saved value is needed."
        .to_owned()
}

/// The message of a store error without the generic prefix (shown in Settings → Logins & Keychain).
fn why(error: StoreError) -> String {
    match error {
        StoreError::Other(why) => why,
        other => other.to_string(),
    }
}

fn missing_key_text() -> String {
    "The master key of the secrets file is missing – enter it in Settings → Logins & Keychain (e.g. the copy in your \
     password manager) or discard the saved values."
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

    /// Everything removed in Settings → Logins & Keychain: the file goes, the key stays (a copy may be in a password manager).
    /// With a password slot the file stays, holding no values – it carries the slot (ADR 0059).
    fn delete_all(&self) -> Result<(), StoreError> {
        if self.has_password() {
            let mut inner = self.inner();
            let key = self.key_for_write(&mut inner)?;
            self.seal_to_file(&key, sealed::empty_values())?;
            let _ = self.former.delete_item();
            Self::set(&mut inner, SealedState::Empty, None);
            return Ok(());
        }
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

    /// A file that holds no values (password modes keep it for the slot) counts as nothing saved – told by its length.
    fn exists(&self) -> bool {
        match std::fs::read(&self.file) {
            Ok(data) => {
                let slot_only =
                    sealed::read_header(&data).is_ok_and(|h| h.slot.is_some()) && sealed::holds_no_values(&data);
                !slot_only || self.former.exists()
            }
            Err(_) => self.former.exists(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use molecp_platform::secrets::MemoryStore;
    use std::sync::Arc;

    struct Fixture {
        dir: PathBuf,
        key: Arc<MemoryStore>,
        former: Arc<MemoryStore>,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("molecp-sealed-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Self {
                dir,
                key: Arc::new(MemoryStore::default()),
                former: Arc::new(MemoryStore::default()),
            }
        }
        fn file(&self) -> PathBuf {
            self.dir.join("secrets.bin")
        }
        fn store(&self) -> SealedStore {
            SealedStore::new(self.file(), Box::new(self.key.clone()), Box::new(self.former.clone()))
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
        let store = f.store();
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
        assert_eq!(read(&f.store()).as_deref(), Some(r#"{"a":"secret-value"}"#));
        store.write(br#"{"b":"2"}"#).unwrap();
        assert_eq!(read(&f.store()).as_deref(), Some(r#"{"b":"2"}"#));
    }

    #[test]
    fn nothing_saved_then_first_write_creates_the_key() {
        let f = Fixture::new("empty");
        let store = f.store();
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
        let store = f.store();
        store.write(br#"{"a":"1"}"#).unwrap();
        let text = store.master_key().unwrap().to_text();
        let before = std::fs::read(f.file()).unwrap();
        f.key.delete_all().unwrap();
        let fresh = f.store();
        assert!(fresh.read().is_err());
        assert_eq!(fresh.status().state, SealedState::MissingKey);
        assert!(fresh.write(b"{}").is_err() && fresh.master_key().is_err());
        assert_eq!(f.key.data(), None, "no new key while the file exists");
        assert_eq!(std::fs::read(f.file()).unwrap(), before, "file untouched");
        // a key of another file
        let other = MasterKey::from_bytes(&[4; KEY_LEN]).unwrap();
        f.key.write(other.to_text().as_bytes()).unwrap();
        let wrong = f.store();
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

    fn pw(v: &str) -> Secret {
        Secret::new(v.to_owned())
    }

    const PW: &str = "a long unlock password";

    #[test]
    fn password_only_from_nothing_saved() {
        let f = Fixture::new("pw-only");
        let store = f.store();
        assert!(store.set_password(&pw("short"), UnlockMode::Password, None).is_err());
        store.set_password(&pw(PW), UnlockMode::Password, None).unwrap();
        assert_eq!(f.key.data(), None, "the key never entered the OS store");
        assert_eq!(store.mode(), UnlockMode::Password);
        assert!(!store.exists(), "a file holding only the slot counts as nothing saved");
        store.write(br#"{"a":"secret-value"}"#).unwrap();
        assert!(store.exists() && store.has_password(), "a write keeps the slot");
        let raw = std::fs::read(f.file()).unwrap();
        // a new app run: only the password opens it, nothing is asked from the OS store
        let next = f.store();
        assert!(next.needs_password());
        assert!(next.read().is_err());
        assert_eq!(next.status().state, SealedState::PasswordNeeded);
        assert!(!next.status().state.needs_recovery());
        assert_eq!(f.key.reads(), 0, "the OS store is not asked in password only");
        assert_eq!(
            next.unlock_with_password(&pw("wrong password!")),
            Err(PasswordError::Wrong)
        );
        assert_eq!(
            std::fs::read(f.file()).unwrap(),
            raw,
            "a wrong password changes nothing"
        );
        next.unlock_with_password(&pw(PW)).unwrap();
        assert!(!next.needs_password());
        assert_eq!(read(&next).as_deref(), Some(r#"{"a":"secret-value"}"#));
        // timeout lock: the key goes
        next.forget_key();
        assert!(next.needs_password() && next.read().is_err());
        // Remove All keeps the file (it carries the slot)
        next.unlock_with_password(&pw(PW)).unwrap();
        next.delete_all().unwrap();
        assert!(f.file().exists() && next.has_password() && !next.exists());
        assert_eq!(read(&next).as_deref(), Some("{}"));
    }

    #[test]
    fn keychain_or_password_opens_on_another_computer_and_when_denied() {
        let f = Fixture::new("kc-or-pw");
        let store = f.store();
        store.write(br#"{"a":"1"}"#).unwrap();
        store
            .set_password(&pw(PW), UnlockMode::KeychainOrPassword, None)
            .unwrap();
        assert_eq!(store.mode(), UnlockMode::KeychainOrPassword);
        assert!(f.key.data().is_some(), "the key stays in the OS store");
        assert_eq!(
            read(&f.store()).as_deref(),
            Some(r#"{"a":"1"}"#),
            "the OS store still opens it"
        );
        // the OS prompt was denied: the password opens the file instead
        f.key.fail_reads(Some(StoreError::Denied));
        let denied = f.store();
        assert!(denied.read().is_err() && denied.needs_password());
        assert_eq!(denied.status().state, SealedState::Denied);
        denied.retry_store();
        assert!(!denied.needs_password(), "“Use Keychain instead” asks the store again");
        assert!(denied.read().is_err() && denied.needs_password());
        denied.unlock_with_password(&pw(PW)).unwrap();
        assert_eq!(read(&denied).as_deref(), Some(r#"{"a":"1"}"#));
        f.key.fail_reads(None);
        // another computer: the file without the key item – the password opens it
        let text = f.key.data().unwrap();
        f.key.delete_all().unwrap();
        let other = f.store();
        assert_eq!(other.mode(), UnlockMode::Password, "derived from facts");
        assert!(other.needs_password());
        other.unlock_with_password(&pw(PW)).unwrap();
        assert_eq!(read(&other).as_deref(), Some(r#"{"a":"1"}"#));
        // and the key goes into this computer's store on request
        other.set_mode(UnlockMode::KeychainOrPassword, None).unwrap();
        assert_eq!(f.key.data().as_deref(), Some(text.as_str()));
    }

    #[test]
    fn mode_changes_keep_a_working_copy() {
        let f = Fixture::new("modes");
        let store = f.store();
        store.write(br#"{"a":"1"}"#).unwrap();
        store
            .set_password(&pw(PW), UnlockMode::KeychainOrPassword, None)
            .unwrap();
        // password only needs the current password – it is the only copy afterwards
        assert!(store.set_mode(UnlockMode::Password, None).is_err());
        assert!(
            store
                .set_mode(UnlockMode::Password, Some(&pw("not the password")))
                .is_err()
        );
        assert!(f.key.data().is_some(), "refused: the key stays");
        store.set_mode(UnlockMode::Password, Some(&pw(PW))).unwrap();
        assert_eq!(f.key.data(), None);
        assert_eq!(store.mode(), UnlockMode::Password);
        // change the password: the old one stops working
        let new = "another long password";
        assert!(
            store
                .set_password(&pw(new), UnlockMode::Password, Some(&pw("wrong current")))
                .is_err()
        );
        store
            .set_password(&pw(new), UnlockMode::Password, Some(&pw(PW)))
            .unwrap();
        assert_eq!(store.verify_password(&pw(PW)), Err(PasswordError::Wrong));
        assert_eq!(store.verify_password(&pw(new)), Ok(()));
        // back to Keychain only: the key into the store first, then the slot goes
        store.set_mode(UnlockMode::Keychain, Some(&pw(new))).unwrap();
        assert!(!store.has_password() && f.key.data().is_some());
        assert_eq!(std::fs::read(f.file()).unwrap()[6], 1, "version 1 again");
        assert_eq!(read(&f.store()).as_deref(), Some(r#"{"a":"1"}"#));
        assert_eq!(store.verify_password(&pw(new)), Err(PasswordError::NotSet));
    }

    #[test]
    fn discard_starts_over() {
        let f = Fixture::new("discard");
        let store = f.store();
        store.write(b"{}").unwrap();
        let old = store.master_key().unwrap();
        std::fs::write(f.file(), b"garbage").unwrap();
        let damaged = f.store();
        assert!(damaged.read().is_err());
        assert_eq!(damaged.status().state, SealedState::Damaged);
        damaged.discard().unwrap();
        assert_eq!(read(&damaged), None);
        damaged.write(b"{}").unwrap();
        assert!(damaged.master_key().unwrap() != old, "a new key");
    }
}
