//! The app's ONE secrets item (ADR 0007): JSON `{account: value}`, read once
//! per app run, written only when a value changed.
//!
//! - A failed read (OS prompt denied/cancelled, any error) is **not** cached and the item is never written while
//!   unread – saving on top of an unread item would drop every other saved value (seen up to 5.0).
//! - No secret store (Linux without Secret Service) → memory only for this run, never a file.

use molecp_platform::secrets::{SecretBytes, SecretStore, StoreError, StoreRead};
use molecp_ssh::secrets::Secret;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// A read taking longer than this most likely showed the OS password prompt (the user typed).
pub const PROMPT_READ_DURATION: Duration = Duration::from_millis(700);

#[derive(Debug)]
pub struct SecretVault {
    store: Box<dyn SecretStore>,
    state: Mutex<VaultState>,
}

#[derive(Debug, Default)]
struct VaultState {
    /// None = not read yet in this app run (or the last read failed)
    cache: Option<BTreeMap<String, Secret>>,
    /// The store is unavailable – values live only in `cache` for this run.
    memory_only: bool,
}

/// Outcome of loading the item.
enum Load {
    /// Already loaded before this call
    Cached,
    /// Read now (duration of the read)
    Read(Duration),
    /// Not readable – nothing cached
    Failed,
}

impl SecretVault {
    pub fn new(store: Box<dyn SecretStore>) -> Self {
        Self {
            store,
            state: Mutex::new(VaultState::default()),
        }
    }

    fn state(&self) -> MutexGuard<'_, VaultState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load(&self, state: &mut VaultState) -> Load {
        if state.cache.is_some() {
            return Load::Cached;
        }
        match self.store.read() {
            Ok(StoreRead { data: None, took }) => {
                state.cache = Some(BTreeMap::new());
                Load::Read(took)
            }
            Ok(StoreRead {
                data: Some(bytes),
                took,
            }) => match decode(&bytes) {
                Some(map) => {
                    state.cache = Some(map);
                    Load::Read(took)
                }
                // Undecodable data is treated as unreadable – caching it as empty would overwrite it on the
                // next save: never destroy data on a guess.
                None => Load::Failed,
            },
            Err(StoreError::Unavailable(_)) => {
                state.memory_only = true;
                state.cache = Some(BTreeMap::new());
                Load::Read(Duration::ZERO)
            }
            Err(StoreError::Denied | StoreError::Other(_)) => Load::Failed,
        }
    }

    fn store_map(&self, state: &mut VaultState, map: BTreeMap<String, Secret>) {
        let empty = map.is_empty();
        let encoded = (!empty).then(|| encode(&map));
        state.cache = Some(map);
        if state.memory_only {
            return;
        }
        let result = match encoded {
            None => self.store.delete_all(),
            Some(Some(bytes)) => self.store.write(bytes.expose()),
            Some(None) => return,
        };
        if let Err(StoreError::Unavailable(_)) = result {
            state.memory_only = true; // the Secret Service went away: keep the values for this run
        }
    }

    /// Reads the item if not done yet in this app run. True if the OS most likely showed its password/unlock
    /// prompt while reading (the read took noticeably long because the user typed).
    pub fn preload(&self) -> bool {
        let mut state = self.state();
        match self.load(&mut state) {
            Load::Read(took) => took > PROMPT_READ_DURATION,
            Load::Cached | Load::Failed => false,
        }
    }

    /// Saved value (reads the item if needed – may prompt).
    pub fn passphrase(&self, account: &str) -> Option<Secret> {
        let mut state = self.state();
        if let Load::Failed = self.load(&mut state) {
            return None;
        }
        state.cache.as_ref()?.get(account).cloned()
    }

    /// Saved value only if the item was read already (never a prompt).
    pub fn peek(&self, account: &str) -> Option<Secret> {
        self.state().cache.as_ref()?.get(account).cloned()
    }

    /// Saves a value; unread (denied) or unchanged → no write.
    pub fn save(&self, value: &Secret, account: &str) {
        let mut state = self.state();
        if let Load::Failed = self.load(&mut state) {
            return;
        }
        let Some(mut map) = state.cache.clone() else {
            return;
        };
        if map.get(account) == Some(value) {
            return;
        }
        map.insert(account.to_owned(), value.clone());
        self.store_map(&mut state, map);
    }

    pub fn delete(&self, account: &str) {
        let mut state = self.state();
        if let Load::Failed = self.load(&mut state) {
            return;
        }
        let Some(mut map) = state.cache.clone() else {
            return;
        };
        if map.remove(account).is_none() {
            return;
        }
        self.store_map(&mut state, map);
    }

    /// Drops the loaded values (timeout lock with "password only", ADR 0059): the next use reads the file again,
    /// which needs the unlock password. Memory-only values have no file to come back from and stay.
    pub fn forget(&self) {
        let mut state = self.state();
        if !state.memory_only {
            state.cache = None;
        }
    }

    /// The store became usable (an unlock password on a computer without a Secret Service, ADR 0059): values kept
    /// only in memory so far are written now.
    pub fn persist_memory_values(&self) {
        let mut state = self.state();
        if !state.memory_only {
            return;
        }
        state.memory_only = false;
        let map = state.cache.clone().unwrap_or_default();
        if map.is_empty() {
            return;
        }
        state.cache = None; // store_map sets it again
        self.store_map(&mut state, map);
    }

    /// The item was read in this app run – listing the entries triggers no prompt.
    pub fn is_loaded(&self) -> bool {
        self.state().cache.is_some()
    }

    /// No secret store: values are kept for this app run only.
    pub fn is_memory_only(&self) -> bool {
        self.state().memory_only
    }

    /// Names of the saved entries (no values); reads the item if needed. None = unreadable.
    pub fn saved_accounts(&self) -> Option<Vec<String>> {
        let mut state = self.state();
        if let Load::Failed = self.load(&mut state) {
            return None;
        }
        Some(state.cache.as_ref()?.keys().cloned().collect())
    }

    /// Whether anything is saved – attributes only, never a prompt.
    pub fn has_saved_secrets(&self) -> bool {
        {
            let state = self.state();
            if state.memory_only {
                return state.cache.as_ref().is_some_and(|m| !m.is_empty());
            }
        }
        self.store.exists()
    }

    /// Removes the item.
    pub fn delete_all(&self) {
        let mut state = self.state();
        state.cache = Some(BTreeMap::new());
        if !state.memory_only
            && let Err(StoreError::Unavailable(_)) = self.store.delete_all()
        {
            state.memory_only = true;
        }
    }
}

fn decode(bytes: &SecretBytes) -> Option<BTreeMap<String, Secret>> {
    let map: BTreeMap<String, String> = serde_json::from_slice(bytes.expose()).ok()?;
    Some(map.into_iter().map(|(k, v)| (k, Secret::new(v))).collect())
}

/// Plain JSON object of strings (reading also accepts escaped "/").
fn encode(map: &BTreeMap<String, Secret>) -> Option<SecretBytes> {
    let plain: BTreeMap<&str, &str> = map.iter().map(|(k, v)| (k.as_str(), v.expose())).collect();
    serde_json::to_vec(&plain).ok().map(SecretBytes::new)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use molecp_platform::secrets::MemoryStore;
    use std::sync::Arc;

    #[derive(Debug)]
    struct Shared(Arc<MemoryStore>);
    impl SecretStore for Shared {
        fn read(&self) -> Result<StoreRead, StoreError> {
            self.0.read()
        }
        fn write(&self, data: &[u8]) -> Result<(), StoreError> {
            self.0.write(data)
        }
        fn delete_all(&self) -> Result<(), StoreError> {
            self.0.delete_all()
        }
        fn delete_item(&self) -> Result<(), StoreError> {
            self.0.delete_item()
        }
        fn exists(&self) -> bool {
            self.0.exists()
        }
    }

    fn s(v: &str) -> Secret {
        Secret::new(v.to_owned())
    }

    #[test]
    fn read_once_write_on_change() {
        let store = Arc::new(MemoryStore::with_data(r#"{"a":"1","b\/c":"2"}"#));
        let vault = SecretVault::new(Box::new(Shared(store.clone())));
        assert!(vault.has_saved_secrets() && !vault.is_loaded());
        assert_eq!(vault.passphrase("b/c"), Some(s("2")), "escaped '/' is read");
        assert_eq!(vault.passphrase("a"), Some(s("1")));
        assert_eq!(store.reads(), 1, "read once per run");
        vault.save(&s("1"), "a");
        assert_eq!(store.writes(), 0, "unchanged: no write");
        vault.save(&s("3"), "x");
        assert_eq!(store.writes(), 1);
        assert_eq!(store.data().unwrap(), r#"{"a":"1","b/c":"2","x":"3"}"#);
        vault.delete("a");
        vault.delete("missing");
        assert_eq!(store.writes(), 2);
        assert_eq!(vault.saved_accounts().unwrap(), vec!["b/c", "x"]);
        vault.delete("b/c");
        vault.delete("x");
        assert!(store.data().is_none(), "empty → item deleted");
    }

    #[test]
    fn failed_read_is_not_cached_and_never_overwritten() {
        let store = Arc::new(MemoryStore::with_data(r#"{"a":"1"}"#));
        store.fail_reads(Some(StoreError::Denied));
        let vault = SecretVault::new(Box::new(Shared(store.clone())));
        assert!(!vault.preload());
        assert_eq!(vault.passphrase("a"), None);
        vault.save(&s("2"), "b");
        assert_eq!(store.writes(), 0, "never write while unread");
        assert!(!vault.is_loaded() && vault.saved_accounts().is_none());
        store.fail_reads(None);
        assert_eq!(vault.passphrase("a"), Some(s("1")), "asks again next time");
        let garbage = Arc::new(MemoryStore::with_data("not json"));
        let vault = SecretVault::new(Box::new(Shared(garbage.clone())));
        vault.save(&s("2"), "b");
        assert_eq!(garbage.data().unwrap(), "not json", "undecodable item is kept");
    }

    #[test]
    fn prompt_detection_and_memory_only() {
        let store = Arc::new(MemoryStore::with_data("{}"));
        store.set_read_delay(Duration::from_millis(800));
        let vault = SecretVault::new(Box::new(Shared(store.clone())));
        assert!(vault.preload(), "long read = the OS prompted");
        assert!(!vault.preload(), "loaded already");

        let none = Arc::new(MemoryStore::default());
        none.fail_reads(Some(StoreError::Unavailable("no D-Bus".to_owned())));
        let vault = SecretVault::new(Box::new(Shared(none.clone())));
        assert!(!vault.has_saved_secrets());
        vault.save(&s("1"), "a");
        assert!(vault.is_memory_only() && vault.has_saved_secrets());
        assert_eq!(vault.passphrase("a"), Some(s("1")));
        assert_eq!(none.writes(), 0, "never written anywhere");
    }
}
