//! Askpass server and secrets layer of MoleCP (ADR 0004–0007, 0014, 0017, 0022, 0024). Security critical – read
//! `.ai/rules/30-ssh-security-keys.md` first.
//!
//! ssh runs the bundled `molecp-askpass` helper for every prompt; the helper forwards `<kind> <ssh pid> <prompt>`
//! over a unix socket to [`AskpassServer`], which checks the peer (ADR 0022), serializes the request
//! (coordinator) and answers it with the PIN/passphrase/password/one-time-code rules below, asking the user through
//! the app's [`Presenter`].
//!
//! The engine owns one [`Auth`] (`Arc`), starts the server, passes [`Auth::child_env`] to every ssh/sshfs/sftp it
//! starts, feeds ssh's `-v` output to [`Auth::note_output`] and updates servers/settings.

mod coordinator;
mod lock;
mod presenter;
mod responder;
mod sealed_store;
mod server;
#[cfg(test)]
mod tests;
mod vault;

pub use lock::AuthSettings;
pub use molecp_platform::peer::BindError;
pub use molecp_ssh::secrets::{Secret, StoredSecret};
pub use presenter::{Presenter, SecretAnswer, SecretPrompt, TouchNotice, UnlockAnswer, UnlockPrompt};
pub use sealed_store::{PasswordError, SealedState, SealedStatus, SealedStore, UnlockMode};
pub use server::AskpassServer;
pub use vault::SecretVault;

use coordinator::Coordinator;
use lock::SecretLock;
use molecp_core::models::ServerEntry;
use molecp_platform::secrets::{SecretStore, StoreId};
use molecp_ssh::askpass::{MARKER, SOCKET_VARIABLE, VALUE_VARIABLE};
use molecp_ssh::host_keys::HostKeyPins;
use molecp_ssh::login_context::LoginContext;
use molecp_ssh::secrets::{KEYCHAIN_ACCOUNT, KEYCHAIN_ITEM_LABEL, KEYCHAIN_SERVICE, SecretCache, standard_compare};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

/// The real secrets item. Tests must use [`StoreId`]s with a throwaway service.
pub fn app_store_id() -> StoreId {
    StoreId {
        service: KEYCHAIN_SERVICE.to_owned(),
        account: KEYCHAIN_ACCOUNT.to_owned(),
        label: KEYCHAIN_ITEM_LABEL.to_owned(),
    }
}

/// The OS store item holding the master key of the secrets file (ADR 0043) – same service as the former item.
pub fn key_store_id() -> StoreId {
    StoreId {
        service: KEYCHAIN_SERVICE.to_owned(),
        account: molecp_ssh::sealed::KEY_ACCOUNT.to_owned(),
        label: molecp_ssh::sealed::KEY_ITEM_LABEL.to_owned(),
    }
}

/// Reset (ADR 0039): the OS store holds the master key or the former item (attributes only – never a prompt).
pub fn secret_items_exist() -> bool {
    molecp_platform::secrets::system_store(app_store_id()).exists()
        || molecp_platform::secrets::system_store(key_store_id()).exists()
}

/// How saved values are unlocked after the timeout lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockMethod {
    /// OS owner authentication (macOS Touch ID / Mac password); [`Presenter::ask_unlock`] where unsupported (Linux).
    System,
    /// Only [`Presenter::ask_unlock`] (tests – never a real Touch ID prompt).
    PresenterOnly,
}

#[derive(Debug, Clone)]
pub struct AuthOptions {
    /// The bundled `molecp-askpass` binary: `SSH_ASKPASS` of every child and the only accepted socket peer.
    pub helper: PathBuf,
    /// Askpass socket (`molecp_platform::peer::askpass_socket_path()`; tests: a short temp path).
    pub socket_path: PathBuf,
    /// `ssh-keygen` next to the ssh binary (Homebrew OpenSSH) – local passphrase check.
    pub ssh_keygen: PathBuf,
    pub settings: AuthSettings,
    pub unlock: UnlockMethod,
}

/// Variables for every ssh/sshfs/sftp child (inherit the rest of the environment).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildEnv {
    pub set: Vec<(&'static str, OsString)>,
    /// Never inherited: the value mode would answer every prompt with that value.
    pub remove: Vec<&'static str>,
}

impl ChildEnv {
    pub fn apply(&self, command: &mut Command) {
        for name in &self.remove {
            command.env_remove(name);
        }
        for (name, value) in &self.set {
            command.env(name, value);
        }
    }
}

pub(crate) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The askpass/secrets state of one app run.
pub struct Auth {
    helper: PathBuf,
    helper_text: String,
    socket_path: PathBuf,
    ssh_keygen: PathBuf,
    unlock_method: UnlockMethod,
    settings: RwLock<AuthSettings>,
    vault: SecretVault,
    cache: Mutex<SecretCache>,
    lock: SecretLock,
    coordinator: Coordinator,
    presenter: Arc<dyn Presenter>,
    pins: RwLock<HostKeyPins>,
    login_context: RwLock<LoginContext>,
    /// The secrets file behind the vault's store (ADR 0043/0059) – None in tests with a plain store.
    sealed: RwLock<Option<Arc<SealedStore>>>,
    /// One unlock password dialog at a time; requests arriving meanwhile wait for its outcome.
    password_dialog: Mutex<()>,
    /// One unlock after the timeout lock at a time ([`Self::open_unlocked`]) – taken before `password_dialog`.
    unlocking: Mutex<()>,
    /// Counts refused owner prompts: who waited for that prompt takes the refusal instead of asking again.
    unlock_refusals: AtomicU64,
    /// "Continue without saved values": no unlock password dialog opens by itself again in this app run.
    password_declined: AtomicBool,
    /// Counts `lock_now` – remembered values outside the vault (a Keychain certificate export, ADR 0070) end with it.
    lock_generation: AtomicU64,
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auth")
            .field("helper", &self.helper)
            .field("socket_path", &self.socket_path)
            .finish_non_exhaustive()
    }
}

impl Auth {
    /// `store`: `molecp_platform::secrets::system_store(app_store_id())` in the app.
    pub fn new(options: AuthOptions, store: Box<dyn SecretStore>, presenter: Arc<dyn Presenter>) -> Arc<Self> {
        // proc_pidpath / /proc/<pid>/exe report the resolved path
        let helper = molecp_platform::fs::resolve(&options.helper);
        Arc::new(Self {
            helper_text: helper.to_string_lossy().into_owned(),
            helper,
            socket_path: options.socket_path,
            ssh_keygen: options.ssh_keygen,
            unlock_method: options.unlock,
            settings: RwLock::new(options.settings),
            vault: SecretVault::new(store),
            cache: Mutex::new(SecretCache::default()),
            lock: SecretLock::default(),
            coordinator: Coordinator::default(),
            presenter,
            pins: RwLock::new(HostKeyPins::default()),
            login_context: RwLock::new(LoginContext::default()),
            sealed: RwLock::new(None),
            password_dialog: Mutex::new(()),
            unlocking: Mutex::new(()),
            unlock_refusals: AtomicU64::new(0),
            password_declined: AtomicBool::new(false),
            lock_generation: AtomicU64::new(0),
        })
    }

    /// The secrets file the vault's store is (the app passes the same `SealedStore`): enables the unlock password
    /// (ADR 0059).
    pub fn set_sealed(&self, sealed: Arc<SealedStore>) {
        *self.sealed.write().unwrap_or_else(PoisonError::into_inner) = Some(sealed);
    }

    pub(crate) fn sealed(&self) -> Option<Arc<SealedStore>> {
        self.sealed.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The saved values can only be opened with the unlock password right now.
    pub fn needs_password(&self) -> bool {
        self.sealed().is_some_and(|s| s.needs_password())
    }

    /// The unlock password dialog: `Some(true)` = the file opens now, `Some(false)` = declined / cancelled, None =
    /// not needed (no slot, key in memory, or "Use Keychain instead"). Waits while another dialog is open.
    pub(crate) fn password_unlock(&self, context: Option<String>, explicit: bool) -> Option<bool> {
        let sealed = self.sealed()?;
        let _one = locked(&self.password_dialog);
        if !sealed.needs_password() {
            return None; // opened meanwhile (another request's dialog) or not needed
        }
        if explicit {
            self.password_declined.store(false, Ordering::SeqCst);
        } else if self.password_declined.load(Ordering::SeqCst) {
            return Some(false);
        }
        let mut prompt = UnlockPrompt {
            context,
            wrong: false,
            keychain: sealed.mode() == UnlockMode::KeychainOrPassword,
            confirm_only: false,
        };
        loop {
            match self.presenter.ask_unlock_password(&prompt) {
                UnlockAnswer::Password(password) => match sealed.unlock_with_password(&password) {
                    Ok(()) => return Some(true),
                    Err(PasswordError::Wrong) => prompt.wrong = true,
                    // unreadable / no slot: the normal read reports it in Settings → Logins & Keychain
                    Err(_) => return None,
                },
                UnlockAnswer::UseKeychain => {
                    sealed.retry_store();
                    return None;
                }
                UnlockAnswer::ContinueWithout | UnlockAnswer::Cancelled => {
                    self.password_declined.store(true, Ordering::SeqCst);
                    return Some(false);
                }
            }
        }
    }

    /// The password as proof that it's the user (after the timeout lock in "Keychain or password", Linux owner
    /// confirmation) – nothing is opened. False = cancelled.
    pub(crate) fn password_confirms(&self, reason: &str) -> bool {
        let Some(sealed) = self.sealed() else {
            return false;
        };
        let _one = locked(&self.password_dialog);
        let mut prompt = UnlockPrompt {
            context: Some(reason.to_owned()),
            wrong: false,
            keychain: false,
            confirm_only: true,
        };
        loop {
            match self.presenter.ask_unlock_password(&prompt) {
                UnlockAnswer::Password(password) => match sealed.verify_password(&password) {
                    Ok(()) => return true,
                    Err(PasswordError::Wrong) => prompt.wrong = true,
                    Err(_) => return false,
                },
                UnlockAnswer::UseKeychain | UnlockAnswer::ContinueWithout | UnlockAnswer::Cancelled => return false,
            }
        }
    }

    /// Settings → Logins & Keychain / panel "Unlock…": opens the saved values now (password dialog when needed, else the OS
    /// store's prompt) and starts the lock countdown. Clears an earlier "Continue without saved values".
    pub fn unlock_saved_values(&self, context: &str) -> Result<(), String> {
        if self.password_unlock(Some(context.to_owned()), true) == Some(false) {
            return Err("Not unlocked.".to_owned());
        }
        let store_asked = self.vault.preload();
        if !self.vault.is_loaded() {
            return Err(
                "The saved values could not be opened (access denied or the secret store is unavailable).".to_owned(),
            );
        }
        if !self.is_unlocked() && !store_asked && !self.sealed().is_some_and(|s| s.mode() == UnlockMode::Password) {
            // opened from memory or the OS store without a prompt: the owner proof still applies (ADR 0007)
            let _one = locked(&self.unlocking);
            if !self.is_unlocked() && !self.authenticate(molecp_ssh::askpass::UNLOCK_REASON) {
                return Err("Not unlocked.".to_owned());
            }
        }
        self.unlock();
        Ok(())
    }

    /// After a mode change: values kept only in memory (no Secret Service) go into the file now.
    pub fn persist_memory_values(&self) {
        self.vault.persist_memory_values();
    }

    /// Before a value is saved: in "password only" the file must be open first (the dialog asks once).
    pub(crate) fn open_for_write(&self, context: Option<String>) {
        if !self.vault.is_loaded() && self.needs_password() {
            let _ = self.password_unlock(context, false);
        }
    }

    pub fn settings(&self) -> AuthSettings {
        *self.settings.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Settings → Logins & Keychain changed (applied immediately).
    pub fn set_settings(&self, settings: AuthSettings) {
        *self.settings.write().unwrap_or_else(PoisonError::into_inner) = settings;
    }

    /// connections.yaml changed: host key pins and the login descriptions.
    pub fn update_servers(&self, servers: &[ServerEntry]) {
        self.pins
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .update(servers);
        *self.login_context.write().unwrap_or_else(PoisonError::into_inner) = LoginContext::new(servers);
    }

    /// Pins of unsaved drafts while "Test Login" runs; None ends it.
    pub fn set_testing_servers(&self, servers: Option<&[ServerEntry]>) {
        self.pins
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .set_testing(servers);
    }

    pub fn socket_path(&self) -> &std::path::Path {
        &self.socket_path
    }

    /// Environment for ssh/sshfs/sftp children: the helper as `SSH_ASKPASS` (forced, so no `DISPLAY`/tty is
    /// needed – OpenSSH ≥ 8.4), the socket to reach this app.
    pub fn child_env(&self) -> ChildEnv {
        ChildEnv {
            set: vec![
                ("SSH_ASKPASS", self.helper.clone().into_os_string()),
                ("SSH_ASKPASS_REQUIRE", OsString::from("force")),
                (MARKER, OsString::from("1")),
                (SOCKET_VARIABLE, self.socket_path.clone().into_os_string()),
            ],
            remove: vec![VALUE_VARIABLE],
        }
    }

    // MARK: login outcomes (engine)

    /// A login succeeded: the PINs used for it are correct.
    pub fn mark_pins_verified(&self) {
        locked(&self.cache).mark_pins_verified();
    }

    /// A login failed with a PIN error: unconfirmed PINs are never sent automatically again and removed from the
    /// store (only if the saved value is still the rejected one). Proven PINs are kept (ADR 0014).
    pub fn forget_pins(&self) {
        let rejected = locked(&self.cache).forget_pins();
        for item in rejected {
            if self.vault.passphrase(&item.account).as_ref() == Some(&item.value) {
                self.vault.delete(&item.account);
            }
        }
    }

    /// The process the app started (`root`: tunnel/session/sshfs) had a cancelled passphrase/PIN dialog.
    pub fn login_was_cancelled(&self, root: i32) -> bool {
        self.coordinator.login_was_cancelled(root)
    }

    /// Applies ssh's `-v` output of a login (`root`: the process the app started, None if unknown): a wrong-PIN
    /// line forgets PINs (unless the login was cancelled), "Authenticated to" proves them.
    pub fn note_output(&self, text: &str, root: Option<i32>) {
        let cancelled = root.is_some_and(|r| self.login_was_cancelled(r));
        let note = molecp_ssh::ssh_output::note_authentication(text, cancelled);
        if note.forget_pins {
            self.forget_pins();
        }
        if note.mark_verified {
            self.mark_pins_verified();
        }
    }

    // MARK: secrets (engine / settings)

    /// Keep a value for this session (e.g. a database password typed in a dialog).
    pub fn remember(&self, value: Secret, account: &str, verified: bool) {
        locked(&self.cache).remember(value, account, verified);
    }

    /// Save a value in the store (database login passwords).
    pub fn save(&self, value: &Secret, account: &str) {
        self.open_for_write(Some(molecp_ssh::secrets::label(account, "", |_| None)));
        self.vault.save(value, account);
    }

    /// Settings → Logins & Keychain "Remove": forget for this session and delete the saved entry.
    pub fn forget(&self, account: &str) {
        locked(&self.cache).forget(account);
        self.vault.delete(account);
    }

    /// Saved entries (names only), sorted by `label` (`molecp_ssh::secrets::label`). Reads the item if needed –
    /// call it only after "Show Entries" or when [`Auth::is_loaded`]. None = unreadable.
    pub fn saved_accounts(&self, label: impl Fn(&str) -> String) -> Option<Vec<String>> {
        if !self.vault.is_loaded() && self.needs_password() {
            let _ = self.password_unlock(Some("Show your saved entries".to_owned()), true);
        }
        let mut accounts = self.vault.saved_accounts()?;
        accounts.sort_by(|a, b| standard_compare(&label(a), &label(b)));
        Some(accounts)
    }

    /// Accounts with a value in this session ("PIN" for every PIN), sorted.
    pub fn session_accounts(&self) -> Vec<String> {
        locked(&self.cache).accounts()
    }

    /// Anything saved – attributes only, never a prompt.
    pub fn has_saved_secrets(&self) -> bool {
        self.vault.has_saved_secrets()
    }

    /// The item was read in this app run (listing entries needs no prompt).
    pub fn is_loaded(&self) -> bool {
        self.vault.is_loaded()
    }

    /// No secret store (Linux without Secret Service): values only for this run.
    pub fn is_memory_only(&self) -> bool {
        self.vault.is_memory_only()
    }

    pub fn delete_all(&self) {
        locked(&self.cache).forget_all();
        self.vault.delete_all();
    }

    /// Owner authentication before the master key is shown (ADR 0043): Touch ID / Mac password, where the OS has
    /// none (Linux) the app's own unlock dialog.
    pub fn confirm_owner(&self, reason: &str) -> bool {
        self.authenticate(reason)
    }

    // MARK: timeout lock

    /// How often the values were locked in this app run (see `lock_generation`).
    pub fn lock_generation(&self) -> u64 {
        self.lock_generation.load(Ordering::SeqCst)
    }

    /// Runs a call that shows a system prompt through the presenter (focus handling, rule 25).
    pub fn system_prompt(&self, run: &mut dyn FnMut()) {
        self.presenter.system_prompt(run);
    }

    pub fn is_unlocked(&self) -> bool {
        self.lock.is_unlocked(self.settings(), Instant::now())
    }

    /// "Lock" by the user or a pulled security key: forget remembered values now – also with the timeout lock off,
    /// the next use of a saved value then needs the unlock (ADR 0007 addendum 2026-12-22).
    pub fn lock_now(&self) {
        self.lock.lock_by_user();
        self.forget_unlocked();
    }

    /// The part "Lock" and the timeout share. The loaded item stays in memory: re-reading would only add
    /// a second OS prompt, the unlock is guarded by the owner authentication anyway. "Password only" (ADR 0059):
    /// the key and the loaded values go too – a real lock, only the password brings them back.
    fn forget_unlocked(&self) {
        self.lock.clear();
        self.lock_generation.fetch_add(1, Ordering::SeqCst);
        locked(&self.cache).forget_all();
        if let Some(sealed) = self.sealed()
            && sealed.mode() == UnlockMode::Password
        {
            sealed.forget_key();
            self.vault.forget();
        }
    }

    pub(crate) fn lock_if_expired(&self) {
        if self.lock.is_expired(self.settings(), Instant::now()) {
            self.forget_unlocked();
        }
    }

    pub(crate) fn unlock(&self) {
        self.lock.unlock(self.settings(), Instant::now());
    }

    /// Call every second (timer): locks when the time is up; returns the countdown (None = locked/off).
    pub fn tick(&self) -> Option<Duration> {
        self.lock_if_expired();
        self.lock.remaining(self.settings(), Instant::now())
    }

    // MARK: touch notices

    pub fn touch_notices(&self) -> Vec<TouchNotice> {
        self.coordinator.notices()
    }

    /// The touch the user should do now (oldest open request).
    pub fn current_touch(&self) -> Option<TouchNotice> {
        self.touch_notices().into_iter().next()
    }

    /// "Cancel" in the touch notice/banner.
    pub fn cancel_touch(&self, pid: i32) {
        if let Some(notices) = self.coordinator.cancel_touch(pid) {
            self.presenter.touch_notice_changed(&notices);
        }
    }
}
