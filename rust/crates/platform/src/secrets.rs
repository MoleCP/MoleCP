//! The OS secret store holding the app's ONE secrets item (JSON `{account: value}`, ADR 0007): macOS Keychain generic
//! password (service "MoleCP", account "secrets"), Linux Freedesktop Secret Service (ADR 0028). Policy (read once,
//! never write while unread, lock) lives in `molecp-auth`; this module only reads, writes and deletes the item.
//!
//! Windows: Credential Manager (ADR 0064). No Secret Service on Linux → [`StoreError::Unavailable`]: the auth layer keeps secrets in memory only – there is
//! deliberately no file fallback.

use std::fmt;
use std::time::{Duration, Instant};

/// Which item: service + account (+ label when it is created). Tests use a throwaway service name – never the
/// real item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreId {
    pub service: String,
    pub account: String,
    /// Label of a new macOS Keychain item (Linux items are labelled with `service`).
    pub label: String,
}

/// Bytes of the item (all saved secrets): never printed, zeroed on drop (best effort).
#[derive(Clone, PartialEq, Eq)]
pub struct SecretBytes(Vec<u8>);

impl SecretBytes {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&self.0);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// No secret store on this system (Linux without a Secret Service / D-Bus session, Windows for now).
    Unavailable(String),
    /// The OS prompt was denied or cancelled (macOS keychain access, Secret Service unlock prompt).
    Denied,
    Other(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(why) => write!(f, "no secret store available ({why})"),
            Self::Denied => f.write_str("access to the secret store was denied or cancelled"),
            Self::Other(why) => write!(f, "secret store error: {why}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// Result of a read.
#[derive(Debug)]
pub struct StoreRead {
    /// None = no item saved
    pub data: Option<SecretBytes>,
    /// How long the read took – a long read means the OS showed its password/unlock prompt (the lock uses
    /// this to avoid a second Touch ID prompt right after the keychain prompt).
    pub took: Duration,
}

pub trait SecretStore: Send + Sync + fmt::Debug {
    /// Reads the item; may show the OS prompt (keychain access, collection unlock).
    fn read(&self) -> Result<StoreRead, StoreError>;
    /// Creates or replaces the item.
    fn write(&self, data: &[u8]) -> Result<(), StoreError>;
    /// Removes every item of the service (Reset: the secrets file's key and the former item alike).
    fn delete_all(&self) -> Result<(), StoreError>;
    /// Removes only this item (service + account) – the master key or the former secrets item (ADR 0043).
    fn delete_item(&self) -> Result<(), StoreError>;
    /// Whether this item (service + account) exists – attributes only, never a prompt.
    fn exists(&self) -> bool;
}

/// A shared store (the secrets file of `molecp-auth` is used by the vault and by Settings → Logins & Keychain).
impl<T: SecretStore + ?Sized> SecretStore for std::sync::Arc<T> {
    fn read(&self) -> Result<StoreRead, StoreError> {
        (**self).read()
    }
    fn write(&self, data: &[u8]) -> Result<(), StoreError> {
        (**self).write(data)
    }
    fn delete_all(&self) -> Result<(), StoreError> {
        (**self).delete_all()
    }
    fn delete_item(&self) -> Result<(), StoreError> {
        (**self).delete_item()
    }
    fn exists(&self) -> bool {
        (**self).exists()
    }
}

/// The system's secret store for `id`.
pub fn system_store(id: StoreId) -> Box<dyn SecretStore> {
    #[cfg(target_os = "macos")]
    {
        Box::new(keychain::Keychain { id })
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(secret_service::SecretServiceStore { id })
    }
    #[cfg(windows)]
    {
        Box::new(credential_manager::CredentialStore { id })
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        Box::new(UnsupportedStore { id })
    }
}

/// Which program provides the secret store right now, for Settings → Logins & Keychain and diagnostics. Linux: the owner of
/// the Secret Service D-Bus name (GNOME Keyring, `KWallet`, `KeePassXC`, … – the desktop decides, the app only uses
/// the default collection); a `KeePassXC` user sees its dialog on unlock and should not look for "the keyring"
/// (user, 2026-11-30). None = nobody serves it (D-Bus may start one on first use) or not Linux. Never starts the
/// service and never triggers an unlock prompt: it only asks the bus who owns the name.
pub fn store_provider() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        secret_service::provider_process().map(|name| provider_label(&name))
    }
    #[cfg(windows)]
    {
        Some("Windows Credential Manager".to_owned())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

/// Display name for the process serving the Secret Service (`/proc/<pid>/comm`, cut to 15 bytes by the kernel).
/// Unknown programs are shown by their process name; control characters are dropped (another process chose it).
pub fn provider_label(process: &str) -> String {
    let name: String = process.trim().chars().filter(|c| !c.is_control()).take(32).collect();
    match name.as_str() {
        "gnome-keyring-d" | "gnome-keyring-daemon" => "GNOME Keyring".to_owned(),
        "ksecretd" | "kwalletd" | "kwalletd5" | "kwalletd6" => "KWallet".to_owned(),
        "keepassxc" | "KeePassXC" => "KeePassXC".to_owned(),
        "oo7-daemon" => "oo7".to_owned(),
        _ => name,
    }
}

/// Stub for systems without an implementation yet (Windows): every access is `Unavailable`.
#[derive(Debug)]
pub struct UnsupportedStore {
    pub id: StoreId,
}

impl SecretStore for UnsupportedStore {
    fn read(&self) -> Result<StoreRead, StoreError> {
        Err(StoreError::Unavailable("not implemented on this OS".to_owned()))
    }
    fn write(&self, _data: &[u8]) -> Result<(), StoreError> {
        Err(StoreError::Unavailable("not implemented on this OS".to_owned()))
    }
    fn delete_all(&self) -> Result<(), StoreError> {
        Err(StoreError::Unavailable("not implemented on this OS".to_owned()))
    }
    fn delete_item(&self) -> Result<(), StoreError> {
        Err(StoreError::Unavailable("not implemented on this OS".to_owned()))
    }
    fn exists(&self) -> bool {
        false
    }
}

/// In-memory store for tests (engine and auth): scripted failures, read/write counters.
#[derive(Debug, Default)]
pub struct MemoryStore {
    state: std::sync::Mutex<MemoryState>,
}

#[derive(Debug, Default)]
struct MemoryState {
    data: Option<Vec<u8>>,
    fail_reads: Option<StoreError>,
    read_delay: Duration,
    reads: usize,
    writes: usize,
}

impl MemoryStore {
    pub fn with_data(data: &str) -> Self {
        let store = Self::default();
        store.lock().data = Some(data.as_bytes().to_vec());
        store
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryState> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Following reads fail with `error` (None: succeed again).
    pub fn fail_reads(&self, error: Option<StoreError>) {
        self.lock().fail_reads = error;
    }

    /// Reads take this long (simulates the OS prompt).
    pub fn set_read_delay(&self, delay: Duration) {
        self.lock().read_delay = delay;
    }

    pub fn data(&self) -> Option<String> {
        self.lock()
            .data
            .as_ref()
            .map(|d| String::from_utf8_lossy(d).into_owned())
    }

    pub fn reads(&self) -> usize {
        self.lock().reads
    }

    pub fn writes(&self) -> usize {
        self.lock().writes
    }
}

impl SecretStore for MemoryStore {
    fn read(&self) -> Result<StoreRead, StoreError> {
        let start = Instant::now();
        let (result, delay) = {
            let mut state = self.lock();
            state.reads += 1;
            let result = match &state.fail_reads {
                Some(error) => Err(error.clone()),
                None => Ok(state.data.clone()),
            };
            (result, state.read_delay)
        };
        std::thread::sleep(delay);
        Ok(StoreRead {
            data: result?.map(SecretBytes::new),
            took: start.elapsed(),
        })
    }

    fn write(&self, data: &[u8]) -> Result<(), StoreError> {
        let mut state = self.lock();
        state.writes += 1;
        state.data = Some(data.to_vec());
        Ok(())
    }

    fn delete_all(&self) -> Result<(), StoreError> {
        let mut state = self.lock();
        state.writes += 1;
        state.data = None;
        Ok(())
    }

    fn delete_item(&self) -> Result<(), StoreError> {
        self.delete_all()
    }

    fn exists(&self) -> bool {
        self.lock().data.is_some()
    }
}

#[cfg(target_os = "macos")]
mod keychain {
    use super::{SecretBytes, SecretStore, StoreError, StoreId, StoreRead};
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
    use security_framework::passwords::{PasswordOptions, generic_password, set_generic_password_options};
    use std::time::Instant;

    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    const ERR_SEC_USER_CANCELED: i32 = -128;
    const ERR_SEC_AUTH_FAILED: i32 = -25293;
    const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;

    /// Generic password item in the login keychain (not the data protection keychain).
    #[derive(Debug)]
    pub struct Keychain {
        pub id: StoreId,
    }

    fn map(error: security_framework::base::Error) -> StoreError {
        match error.code() {
            ERR_SEC_USER_CANCELED | ERR_SEC_AUTH_FAILED | ERR_SEC_INTERACTION_NOT_ALLOWED => StoreError::Denied,
            code => StoreError::Other(format!("OSStatus {code}")),
        }
    }

    impl SecretStore for Keychain {
        fn read(&self) -> Result<StoreRead, StoreError> {
            let start = Instant::now();
            let result = generic_password(PasswordOptions::new_generic_password(
                &self.id.service,
                &self.id.account,
            ));
            let took = start.elapsed();
            match result {
                Ok(bytes) => Ok(StoreRead {
                    data: Some(SecretBytes::new(bytes)),
                    took,
                }),
                Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(StoreRead { data: None, took }),
                Err(e) => Err(map(e)),
            }
        }

        fn write(&self, data: &[u8]) -> Result<(), StoreError> {
            // add with label, or update only the data of the existing item (keeps its label and ACL)
            let mut options = PasswordOptions::new_generic_password(&self.id.service, &self.id.account);
            options.set_label(&self.id.label);
            set_generic_password_options(data, options).map_err(map)
        }

        fn delete_all(&self) -> Result<(), StoreError> {
            match ItemSearchOptions::new()
                .class(ItemClass::generic_password())
                .service(&self.id.service)
                .delete()
            {
                Ok(()) => Ok(()),
                Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
                Err(e) => Err(map(e)),
            }
        }

        fn delete_item(&self) -> Result<(), StoreError> {
            match ItemSearchOptions::new()
                .class(ItemClass::generic_password())
                .service(&self.id.service)
                .account(&self.id.account)
                .delete()
            {
                Ok(()) => Ok(()),
                Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
                Err(e) => Err(map(e)),
            }
        }

        fn exists(&self) -> bool {
            ItemSearchOptions::new()
                .class(ItemClass::generic_password())
                .service(&self.id.service)
                .account(&self.id.account)
                .load_attributes(true)
                .limit(Limit::Max(1))
                .search()
                .is_ok_and(|items| !items.is_empty())
        }
    }
}

/// Windows (ADR 0064): a generic credential in Credential Manager, target `<service>/<account>` (`MoleCP/master-key`),
/// persisted for this computer only. Like Linux' Secret Service, every process of the user can read it – no per-app
/// ACL; reading never prompts.
#[cfg(windows)]
mod credential_manager {
    use super::{SecretBytes, SecretStore, StoreError, StoreId, StoreRead};
    use crate::ffi::windows::credentials;
    use std::time::Instant;

    #[derive(Debug)]
    pub struct CredentialStore {
        pub id: StoreId,
    }

    impl CredentialStore {
        fn target(&self) -> String {
            format!("{}/{}", self.id.service, self.id.account)
        }
    }

    fn map(code: u32) -> StoreError {
        match code {
            // ERROR_NO_SUCH_LOGON_SESSION: no credential store for this logon (service accounts, some remote sessions)
            1312 => StoreError::Unavailable("Credential Manager has no store for this logon session".to_owned()),
            5 => StoreError::Denied, // ERROR_ACCESS_DENIED
            code => StoreError::Other(format!("Win32 error {code}")),
        }
    }

    impl SecretStore for CredentialStore {
        fn read(&self) -> Result<StoreRead, StoreError> {
            let start = Instant::now();
            let data = credentials::read(&self.target()).map_err(map)?;
            Ok(StoreRead {
                data: data.map(SecretBytes::new),
                took: start.elapsed(),
            })
        }

        fn write(&self, data: &[u8]) -> Result<(), StoreError> {
            credentials::write(&self.target(), &self.id.account, &self.id.label, data).map_err(map)
        }

        fn delete_all(&self) -> Result<(), StoreError> {
            for target in credentials::list(&format!("{}/*", self.id.service)).map_err(map)? {
                credentials::delete(&target).map_err(map)?;
            }
            Ok(())
        }

        fn delete_item(&self) -> Result<(), StoreError> {
            credentials::delete(&self.target()).map_err(map)
        }

        fn exists(&self) -> bool {
            credentials::list(&self.target()).is_ok_and(|names| !names.is_empty())
        }
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used, clippy::expect_used)]
    mod tests {
        use super::*;

        #[test]
        fn round_trip_in_a_throwaway_service() {
            let service = format!("MoleCP-test-{}", std::process::id());
            let store = CredentialStore {
                id: StoreId {
                    service: service.clone(),
                    account: "master-key".to_owned(),
                    label: "MoleCP test".to_owned(),
                },
            };
            assert!(store.read().unwrap().data.is_none());
            assert!(!store.exists());
            store.write(b"MCPK1-test").unwrap();
            assert!(store.exists());
            assert_eq!(store.read().unwrap().data.unwrap().expose(), b"MCPK1-test");
            store.write(b"MCPK1-other").unwrap();
            assert_eq!(store.read().unwrap().data.unwrap().expose(), b"MCPK1-other");
            store.delete_all().unwrap();
            assert!(store.read().unwrap().data.is_none());
            store.delete_item().unwrap(); // missing is fine
        }
    }
}

#[cfg(target_os = "linux")]
mod secret_service {
    use super::{SecretBytes, SecretStore, StoreError, StoreId, StoreRead};
    use ::secret_service::blocking::{Collection, SecretService};
    use ::secret_service::{EncryptionType, Error};
    use std::collections::HashMap;
    use std::time::Instant;

    /// Attribute naming the app's items (`application=molecp`); `service` of the [`StoreId`] is used as
    /// its value, so tests with a throwaway service never match the real item.
    const APPLICATION: &str = "application";
    const ACCOUNT: &str = "account";

    /// One item in the default collection with attributes `application=<id.service>`, `account=<id.account>`.
    /// Remember: on Linux every process of the session can read it (no per-app ACL) – the timeout lock matters.
    #[derive(Debug)]
    pub struct SecretServiceStore {
        pub id: StoreId,
    }

    fn map(error: Error) -> StoreError {
        match error {
            Error::Prompt => StoreError::Denied,
            Error::Unavailable => StoreError::Unavailable("no Secret Service on the D-Bus session".to_owned()),
            Error::Zbus(e) => StoreError::Unavailable(e.to_string()),
            other => StoreError::Other(other.to_string()),
        }
    }

    /// Process name of the Secret Service owner on the session bus (`GetNameOwner` never activates a service).
    pub fn provider_process() -> Option<String> {
        let connection = zbus::blocking::Connection::session().ok()?;
        let bus = zbus::blocking::fdo::DBusProxy::new(&connection).ok()?;
        let name = zbus::names::BusName::try_from("org.freedesktop.secrets").ok()?;
        let owner = bus.get_name_owner(name).ok()?;
        let pid = bus.get_connection_unix_process_id(owner.into()).ok()?;
        crate::procs::process_name(i32::try_from(pid).ok()?)
    }

    impl SecretServiceStore {
        fn application(&self) -> String {
            // "MoleCP" → "molecp"
            self.id.service.to_lowercase().replace(' ', "-")
        }

        fn connect() -> Result<SecretService<'static>, StoreError> {
            SecretService::connect(EncryptionType::Dh).map_err(map)
        }

        fn collection<'a>(service: &'a SecretService<'a>) -> Result<Collection<'a>, StoreError> {
            let collection = match service.get_default_collection() {
                Ok(c) => c,
                Err(Error::NoResult) => service
                    .get_any_collection()
                    .or_else(|_| service.create_collection("Login", "default"))
                    .map_err(map)?,
                Err(e) => return Err(map(e)),
            };
            if collection.is_locked().map_err(map)? {
                collection.unlock().map_err(map)?; // the keyring's unlock prompt
                if collection.is_locked().map_err(map)? {
                    return Err(StoreError::Denied);
                }
            }
            Ok(collection)
        }
    }

    impl SecretStore for SecretServiceStore {
        fn read(&self) -> Result<StoreRead, StoreError> {
            let start = Instant::now();
            let service = Self::connect()?;
            let application = self.application();
            let attributes = HashMap::from([(APPLICATION, application.as_str()), (ACCOUNT, self.id.account.as_str())]);
            let found = service.search_items(attributes).map_err(map)?;
            let item = match (found.unlocked.into_iter().next(), found.locked.into_iter().next()) {
                (Some(item), _) => item,
                (None, Some(item)) => {
                    item.unlock().map_err(map)?; // unlock prompt of the collection
                    if item.is_locked().map_err(map)? {
                        return Err(StoreError::Denied);
                    }
                    item
                }
                (None, None) => {
                    return Ok(StoreRead {
                        data: None,
                        took: start.elapsed(),
                    });
                }
            };
            let secret = item.get_secret().map_err(map)?;
            Ok(StoreRead {
                data: Some(SecretBytes::new(secret)),
                took: start.elapsed(),
            })
        }

        fn write(&self, data: &[u8]) -> Result<(), StoreError> {
            let service = Self::connect()?;
            let collection = Self::collection(&service)?;
            let application = self.application();
            let attributes = HashMap::from([(APPLICATION, application.as_str()), (ACCOUNT, self.id.account.as_str())]);
            collection
                // label = the service name ("MoleCP"): what keyring browsers (Seahorse, KWallet) show
                .create_item(&self.id.service, attributes, data, true, "application/json")
                .map(|_| ())
                .map_err(map)
        }

        fn delete_all(&self) -> Result<(), StoreError> {
            let service = Self::connect()?;
            let application = self.application();
            let found = service
                .search_items(HashMap::from([(APPLICATION, application.as_str())]))
                .map_err(map)?;
            for item in &found.locked {
                item.unlock().map_err(map)?;
            }
            for item in found.unlocked.iter().chain(found.locked.iter()) {
                item.delete().map_err(map)?;
            }
            Ok(())
        }

        fn delete_item(&self) -> Result<(), StoreError> {
            let service = Self::connect()?;
            let application = self.application();
            let attributes = HashMap::from([(APPLICATION, application.as_str()), (ACCOUNT, self.id.account.as_str())]);
            let found = service.search_items(attributes).map_err(map)?;
            for item in &found.locked {
                item.unlock().map_err(map)?;
            }
            for item in found.unlocked.iter().chain(found.locked.iter()) {
                item.delete().map_err(map)?;
            }
            Ok(())
        }

        fn exists(&self) -> bool {
            let Ok(service) = Self::connect() else {
                return false;
            };
            let application = self.application();
            service
                .search_items(HashMap::from([
                    (APPLICATION, application.as_str()),
                    (ACCOUNT, self.id.account.as_str()),
                ]))
                .is_ok_and(|found| !found.unlocked.is_empty() || !found.locked.is_empty())
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn throwaway() -> StoreId {
        StoreId {
            service: format!("molecp-test-{}", std::process::id()),
            account: "secrets".to_owned(),
            label: "molecp-cli test item".to_owned(),
        }
    }

    #[test]
    fn provider_labels() {
        assert_eq!(provider_label("gnome-keyring-d\n"), "GNOME Keyring");
        assert_eq!(provider_label("ksecretd"), "KWallet");
        assert_eq!(provider_label("kwalletd6"), "KWallet");
        assert_eq!(provider_label("keepassxc"), "KeePassXC");
        assert_eq!(provider_label("pass-secret-ser"), "pass-secret-ser");
        assert_eq!(provider_label("evil\u{1b}[2J"), "evil[2J");
    }

    #[test]
    fn memory_store() {
        let store = MemoryStore::with_data("{}");
        assert!(store.exists());
        assert_eq!(store.read().unwrap().data.unwrap().expose(), b"{}");
        store.fail_reads(Some(StoreError::Denied));
        assert_eq!(store.read().unwrap_err(), StoreError::Denied);
        store.delete_all().unwrap();
        assert!(!store.exists());
        assert_eq!(format!("{:?}", SecretBytes::new(b"x".to_vec())), "***");
    }

    /// Real OS store with a throwaway service name (macOS: login keychain, may prompt; Linux: needs a running
    /// Secret Service, see `rust/docker/secret-service-test.sh`). Never touches the real item.
    #[test]
    #[ignore = "needs the macOS login keychain or a Linux Secret Service (rust/docker/secret-service-test.sh)"]
    fn system_store_round_trip() {
        let id = throwaway();
        assert_ne!(id.service, "MoleCP");
        let store = system_store(id);
        let _ = store.delete_all();
        assert!(!store.exists());
        assert!(store.read().unwrap().data.is_none());
        store.write(br#"{"a":"1"}"#).unwrap();
        assert!(store.exists());
        assert_eq!(store.read().unwrap().data.unwrap().expose(), br#"{"a":"1"}"#);
        store.write(br#"{"a":"2"}"#).unwrap();
        assert_eq!(store.read().unwrap().data.unwrap().expose(), br#"{"a":"2"}"#);
        let other = system_store(StoreId {
            account: "other".to_owned(),
            ..throwaway()
        });
        other.write(b"x").unwrap();
        other.delete_item().unwrap();
        assert!(
            !other.exists() && store.exists(),
            "delete_item removes only its own item"
        );
        store.delete_all().unwrap();
        assert!(!store.exists());
    }
}
