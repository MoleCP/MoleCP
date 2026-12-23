//! Answers one askpass request. Runs inside the coordinator's
//! exclusive section – at most one of these at a time.
//!
//! Rules (safety critical, `30-ssh-security-keys.md`):
//! - Passphrases are verified locally (`ssh-keygen -y`, value via environment) before they are cached or sent.
//! - A saved PIN is sent automatically only while no other automatic attempt is open, never again after it failed
//!   (ADR 0006); a PIN that logged in before is kept when rejected (ADR 0014).
//! - A saved server password is sent at most once per ssh process (ADR 0017).
//! - One-time codes are never cached, saved or sent automatically (ADR 0024).
//! - Foreign peers (ssh not started by this app run) get dialogs only – nothing read from or written to the store
//!   (ADR 0022).

use crate::presenter::{SecretAnswer, SecretPrompt};
use crate::{Auth, UnlockMethod, UnlockMode, locked};
use molecp_platform::localauth::{self, Unlock};
use molecp_platform::peer;
use molecp_ssh::askpass::{
    self, Answer, Kind, NOTE_FOREIGN_PEER, PIN_REJECTED, PIN_SUSPICIOUS, SAVED_PASSWORD_REJECTED, UNLOCK_REASON,
    WRONG_PASSPHRASE, WRONG_PASSWORD,
};
use molecp_ssh::host_keys::Check;
use molecp_ssh::secrets::{Secret, StoredSecret};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;

fn ok(value: &str) -> Answer {
    Answer::Ok(Some(Secret::new(value.to_owned())))
}

impl Auth {
    /// One request from the socket (not `Notice` – touch notices are handled by the server).
    pub(crate) fn respond(&self, kind: Kind, prompt: &str, pid: i32, trusted: bool) -> Answer {
        // Second line of defense (ADR 0046): the helper classified the prompt, but saved passphrases and PINs are only
        // ever handed out for ssh's own wording – never for a server-chosen keyboard-interactive text.
        let kind = if kind == Kind::Passphrase && askpass::kind(prompt, None) != Kind::Passphrase {
            Kind::Code
        } else {
            kind
        };
        if !trusted && kind.is_secret() {
            return self.ask_without_saved_values(prompt, NOTE_FOREIGN_PEER);
        }
        match kind {
            Kind::Notice => Answer::Ok(None),
            Kind::Confirm => {
                if self.presenter.confirm(prompt) {
                    Answer::Ok(None)
                } else {
                    Answer::Cancel
                }
            }
            Kind::HostKey => self.answer_host_key(prompt),
            Kind::Passphrase => self.ask_passphrase(prompt, pid),
            Kind::Password => self.ask_password(prompt, pid),
            Kind::Code => self.ask_code(prompt, pid),
        }
    }

    /// Which login asks (jump host or server) – ssh's prompts don't say.
    pub(crate) fn headline(&self, pid: i32) -> Option<String> {
        let args = peer::process_args(pid)?;
        self.login_context
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .describe(&args)
    }

    fn answer_host_key(&self, prompt: &str) -> Answer {
        let check = self.pins.read().unwrap_or_else(PoisonError::into_inner).check(prompt);
        match check {
            Check::Match => ok("yes"), // the key pinned in connections.yaml
            Check::Mismatch { expected } => {
                self.presenter
                    .host_key_mismatch(&askpass::host_key_mismatch_text(prompt, &expected));
                ok("no")
            }
            Check::Unpinned => {
                let accepted = self.presenter.confirm_host_key(&askpass::unknown_host_key_text(prompt));
                ok(if accepted { "yes" } else { "no" })
            }
        }
    }

    /// Dialog without saved values (foreign peer): nothing cached, nothing read from or written to the store.
    fn ask_without_saved_values(&self, prompt: &str, note: &'static str) -> Answer {
        let key_file = if askpass::fallback_verifies_key_file(prompt) {
            existing_key_file(&askpass::passphrase_account(prompt))
        } else {
            None
        };
        let kind = match askpass::kind(prompt, None) {
            Kind::Password => Kind::Password,
            Kind::Passphrase => Kind::Passphrase,
            _ => Kind::Code,
        };
        let mut dialog = SecretPrompt {
            kind,
            is_pin: kind == Kind::Passphrase && askpass::is_pin_prompt(prompt),
            title: askpass::fallback_dialog_title(prompt),
            headline: None,
            note: Some(note),
            prompt: prompt.to_owned(),
            remember: None,
            prefilled: false,
        };
        loop {
            let SecretAnswer::Entered { value, .. } = self.presenter.ask_secret(&dialog) else {
                return Answer::Cancel;
            };
            if let Some(key_file) = &key_file
                && !self.verify_passphrase(&value, key_file)
            {
                dialog.note = Some(WRONG_PASSPHRASE);
                continue;
            }
            return Answer::Ok(Some(value));
        }
    }

    /// Passphrase or security-key PIN.
    ///
    /// Passphrases are verified against the key file before they are cached or sent, so a wrong one never reaches
    /// ssh. PINs cannot be checked without using up one of the key's few PIN attempts: a cached PIN is only sent
    /// automatically after it led to a successful connection, and dropped as soon as one fails.
    fn ask_passphrase(&self, prompt: &str, pid: i32) -> Answer {
        let is_pin = askpass::is_pin_prompt(prompt);
        let account = askpass::passphrase_account(prompt);
        let key_file = if is_pin { None } else { existing_key_file(&account) };
        self.lock_if_expired();

        if let Some(value) = locked(&self.cache)
            .entry(&account)
            .filter(|e| e.verified)
            .map(|e| e.value.clone())
        {
            return Answer::Ok(Some(value));
        }

        let saved = self.saved_secret(&account, self.headline(pid).as_deref());
        let auto_fill = self.settings().auto_fill;
        if let Some(saved) = &saved {
            if !is_pin
                && auto_fill
                && let Some(key_file) = &key_file
                && self.verify_passphrase(saved, key_file)
            {
                locked(&self.cache).remember(saved.clone(), &account, true);
                return Answer::Ok(Some(saved.clone()));
            }
            if is_pin {
                let mut cache = locked(&self.cache);
                if cache.is_proven_pin(saved) {
                    cache.remember(saved.clone(), &account, true);
                    return Answer::Ok(Some(saved.clone()));
                }
                // Saved PIN without asking: one automatic attempt at a time; a rejected value is never sent again
                if auto_fill && cache.may_auto_try_pin(saved) {
                    cache.begin_auto_pin(saved.clone(), &account, pid);
                    return Answer::Ok(Some(saved.clone()));
                }
            }
        }

        let (pin_rejected, pin_suspicious, mut prefill) = {
            let mut cache = locked(&self.cache);
            let rejected = is_pin && cache.take_pin_rejected_notice();
            let suspicious = is_pin && !rejected && cache.take_suspicious_notice();
            let prefill = if rejected {
                None
            } else {
                cache.entry(&account).map(|e| e.value.clone()).or_else(|| saved.clone())
            };
            (rejected, suspicious, prefill)
        };
        let mut dialog = SecretPrompt {
            kind: Kind::Passphrase,
            is_pin,
            title: if is_pin { "Security key PIN" } else { "Key passphrase" },
            headline: self.headline(pid),
            note: if pin_rejected {
                Some(PIN_REJECTED)
            } else if pin_suspicious {
                Some(PIN_SUSPICIOUS)
            } else {
                None
            },
            prompt: prompt.to_owned(),
            remember: Some(true),
            prefilled: prefill.is_some(),
        };
        loop {
            let (value, remember) = match self.presenter.ask_secret(&dialog) {
                SecretAnswer::Entered { value, remember } => (value, remember),
                SecretAnswer::KeepPrefilled { remember } => match prefill.clone() {
                    Some(value) => (value, remember),
                    None => return Answer::Cancel,
                },
                SecretAnswer::Cancelled => return Answer::Cancel,
            };
            if let Some(key_file) = &key_file
                && !self.verify_passphrase(&value, key_file)
            {
                prefill = None;
                dialog.prefilled = false;
                dialog.note = Some(WRONG_PASSPHRASE);
                continue;
            }
            locked(&self.cache).remember(value.clone(), &account, !is_pin && key_file.is_some());
            self.unlock();
            if remember {
                self.open_for_write(self.headline(pid));
                self.vault.save(&value, &account);
            } else if saved.is_some() {
                self.vault.delete(&account);
            }
            return Answer::Ok(Some(value));
        }
    }

    /// Server password (password login, e.g. external SFTP servers).
    ///
    /// Passwords cannot be checked locally. A saved or remembered password is sent at most once per ssh process:
    /// ssh only asks the same process again after the server rejected it – then it is removed from the store and
    /// asked for, so a stale password is never retried (servers may lock the account after a few failures).
    fn ask_password(&self, prompt: &str, pid: i32) -> Answer {
        let account = askpass::password_account(prompt);
        self.lock_if_expired();

        let rejected = locked(&self.cache).password_sent(&account, pid).cloned();
        let mut note = None;
        if let Some(rejected) = &rejected {
            // only compare with a loaded item – it was read already when the saved value was sent (no prompt)
            let was_saved = self.vault.peek(&account).as_ref() == Some(rejected);
            locked(&self.cache).forget(&account);
            if was_saved {
                self.vault.delete(&account);
            }
            note = Some(if was_saved {
                SAVED_PASSWORD_REJECTED
            } else {
                WRONG_PASSWORD
            });
        } else {
            let mut cache = locked(&self.cache);
            if let Some(value) = cache.entry(&account).map(|e| e.value.clone()) {
                cache.note_password_sent(value.clone(), &account, pid);
                return Answer::Ok(Some(value));
            }
        }

        let saved = self.saved_secret(&account, self.headline(pid).as_deref());
        if rejected.is_none()
            && self.settings().auto_fill
            && let Some(saved) = &saved
        {
            let mut cache = locked(&self.cache);
            cache.remember(saved.clone(), &account, false);
            cache.note_password_sent(saved.clone(), &account, pid);
            return Answer::Ok(Some(saved.clone()));
        }
        let prefill = if rejected.is_none() { saved.clone() } else { None };
        let dialog = SecretPrompt {
            kind: Kind::Password,
            is_pin: false,
            title: "Password",
            headline: self.headline(pid),
            note,
            prompt: prompt.to_owned(),
            remember: Some(true),
            prefilled: prefill.is_some(),
        };
        let (value, remember) = match self.presenter.ask_secret(&dialog) {
            SecretAnswer::Entered { value, remember } => (value, remember),
            SecretAnswer::KeepPrefilled { remember } => match prefill {
                Some(value) => (value, remember),
                None => return Answer::Cancel,
            },
            SecretAnswer::Cancelled => return Answer::Cancel,
        };
        {
            let mut cache = locked(&self.cache);
            cache.remember(value.clone(), &account, false);
            cache.note_password_sent(value.clone(), &account, pid);
        }
        self.unlock();
        if remember {
            self.open_for_write(self.headline(pid));
            self.vault.save(&value, &account);
        } else if saved.is_some() {
            self.vault.delete(&account);
        }
        Answer::Ok(Some(value))
    }

    /// One-time code (OTP / 2FA): asked every time, visible input, never cached or saved.
    fn ask_code(&self, prompt: &str, pid: i32) -> Answer {
        let dialog = SecretPrompt {
            kind: Kind::Code,
            is_pin: false,
            title: "One-time code",
            headline: self.headline(pid),
            note: None,
            prompt: prompt.to_owned(),
            remember: None,
            prefilled: false,
        };
        match self.presenter.ask_secret(&dialog) {
            SecretAnswer::Entered { value, .. } => {
                Answer::Ok(Some(Secret::new(value.expose().trim_matches([' ', '\t']).to_owned())))
            }
            SecretAnswer::KeepPrefilled { .. } | SecretAnswer::Cancelled => Answer::Cancel,
        }
    }

    /// While locked, saved values are only used after the user proved it's them – exactly once per unlock: either
    /// the store itself prompted while reading (keychain / Secret Service unlock), the unlock password opened the
    /// file (ADR 0059), or the owner authentication.
    fn saved_secret(&self, account: &str, context: Option<&str>) -> Option<Secret> {
        if !self.vault.has_saved_secrets() {
            return None;
        }
        if self.is_unlocked() && self.vault.is_loaded() {
            return self.vault.passphrase(account);
        }
        if !self.open_unlocked(context)? {
            return None;
        }
        self.vault.passphrase(account)
    }

    /// Opens the saved values and unlocks them – one request at a time. Several logins at once (a favorite, tunnels
    /// after the timeout lock) each showed an own "Unlock your saved …" dialog (four at once, 2026-12-23); the ones
    /// that waited now use the answer of the first: unlocked, or refused. `None` = not readable / declined at the
    /// unlock password, `Some(false)` = the owner prompt was refused.
    fn open_unlocked(&self, context: Option<&str>) -> Option<bool> {
        let refusals = self.unlock_refusals.load(Ordering::SeqCst);
        let _one = locked(&self.unlocking);
        let asked = self.open_vault(context)?;
        if self.is_unlocked() {
            return Some(true);
        }
        if !asked {
            if self.unlock_refusals.load(Ordering::SeqCst) != refusals {
                return Some(false);
            }
            if !self.authenticate(UNLOCK_REASON) {
                self.unlock_refusals.fetch_add(1, Ordering::SeqCst);
                return Some(false);
            }
        }
        self.unlock();
        Some(true)
    }

    /// Reads the saved values if not done yet: the OS store first (unless only the password can open them), then
    /// the unlock password dialog when the store had no usable key. `Some(asked)`: loaded – `asked` = the user
    /// proved it's them while loading (OS prompt or password). None: not readable / declined.
    fn open_vault(&self, context: Option<&str>) -> Option<bool> {
        if self.vault.is_loaded() {
            return Some(false);
        }
        let mut asked = false;
        // a further round only after "Use Keychain instead" – bounded, so an unreadable slot never loops by itself
        for _ in 0..4 {
            if !self.needs_password() {
                asked |= self.vault.preload();
                if self.vault.is_loaded() {
                    return Some(asked);
                }
                if !self.needs_password() {
                    return None; // access denied without a password slot: no Touch ID and no second OS prompt
                }
            }
            match self.password_unlock(context.map(str::to_owned), false) {
                Some(true) => {
                    self.vault.preload();
                    return self.vault.is_loaded().then_some(true);
                }
                Some(false) => return None,
                None => {} // "Use Keychain instead": the store is asked again
            }
        }
        None
    }

    /// Touch ID / Mac password through the presenter, which keeps the app's window focus around the system prompt.
    fn owner_authentication(&self, reason: &str) -> Unlock {
        let mut outcome = Unlock::Failed;
        self.presenter
            .system_prompt(&mut || outcome = localauth::authenticate(reason));
        outcome
    }

    pub(crate) fn authenticate(&self, reason: &str) -> bool {
        // ADR 0059: the unlock password instead of Touch ID when the user chose it, and as the real check where the
        // OS has no owner authentication (Linux)
        let has_password = self.sealed().is_some_and(|s| s.mode() != UnlockMode::Keychain);
        if has_password && self.settings().lock_with_password {
            return self.password_confirms(reason);
        }
        match self.unlock_method {
            UnlockMethod::System => match self.owner_authentication(reason) {
                Unlock::Authenticated => true,
                Unlock::Failed => false,
                Unlock::Unsupported if has_password => self.password_confirms(reason),
                Unlock::Unsupported => self.presenter.ask_unlock(reason),
            },
            UnlockMethod::PresenterOnly => self.presenter.ask_unlock(reason),
        }
    }

    /// A secret the app saved itself (password of a database login): from this session, else from the store.
    /// Not `interactive` (automatic catalog update): only while unlocked and the item was read already in this
    /// app run – never an OS prompt the user did not trigger.
    pub fn stored_secret(&self, account: &str, interactive: bool) -> StoredSecret {
        self.lock_if_expired();
        if let Some(value) = locked(&self.cache).entry(account).map(|e| e.value.clone()) {
            return StoredSecret::Found(value);
        }
        if !self.vault.has_saved_secrets() {
            return StoredSecret::NotSaved;
        }
        if !interactive && (!self.is_unlocked() || !self.vault.is_loaded()) {
            return StoredSecret::Locked;
        }
        if !self.vault.is_loaded() || !self.is_unlocked() {
            let context = molecp_ssh::secrets::label(account, "", |_| None);
            match self.open_unlocked(Some(&context)) {
                Some(true) => {}
                Some(false) => return StoredSecret::Locked,
                None if self.needs_password() => return StoredSecret::Locked, // declined the unlock password
                None => return StoredSecret::Unreadable,
            }
        }
        match self.vault.passphrase(account) {
            Some(value) => {
                locked(&self.cache).remember(value.clone(), account, true);
                StoredSecret::Found(value)
            }
            None if self.vault.is_loaded() => StoredSecret::NotSaved,
            None => StoredSecret::Unreadable,
        }
    }

    /// Checks a passphrase locally by decrypting the key file with `ssh-keygen -y` (no security-key touch, no PIN).
    /// The value goes to the helper's value mode via the environment, never the command line (visible in `ps`).
    /// ssh-keygen cannot be started → true (cannot verify – let ssh decide).
    pub fn verify_passphrase(&self, passphrase: &Secret, key_file: &Path) -> bool {
        let mut command = molecp_platform::command::command(&self.ssh_keygen);
        command
            .arg("-y")
            .arg("-f")
            .arg(key_file)
            .env("SSH_ASKPASS", &self.helper)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env(askpass::MARKER, "1")
            .env(askpass::VALUE_VARIABLE, passphrase.expose())
            .env_remove(askpass::SOCKET_VARIABLE)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match command.status() {
            Ok(status) => status.success(),
            Err(_) => true,
        }
    }
}

fn existing_key_file(path: &str) -> Option<PathBuf> {
    let expanded = molecp_platform::paths::expand_tilde(path);
    expanded.is_file().then_some(expanded)
}
