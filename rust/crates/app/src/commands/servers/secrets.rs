//! Settings → Logins & Keychain (saved entries and the servers using them): entry NAMES only, never values.
//! Opening the tab must not trigger the keychain prompt – entries are listed only when the item was read in this app
//! run already, otherwise after "Show Entries" (30-ssh-security-keys.md → Keychain & lock).

use molecp_auth::{SealedState, SealedStatus, Secret, UnlockMode};
use molecp_core::models::LoginAuth;
use molecp_engine::servers::{View, local_user};
use molecp_engine::settings::{DatabaseLogin, Settings};
use molecp_ssh::secrets::{DATABASE_PREFIX, PASSWORD_PREFIX, expand_tilde, label};
use serde::Serialize;

use crate::core::AppCore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SecretKind {
    Passphrase,
    Pin,
    Password,
    Database,
}

pub fn kind(account: &str) -> SecretKind {
    if account.starts_with(DATABASE_PREFIX) {
        SecretKind::Database
    } else if account.starts_with(PASSWORD_PREFIX) {
        SecretKind::Password
    } else if account.contains("PIN") {
        SecretKind::Pin
    } else {
        SecretKind::Passphrase
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretEntry {
    pub account: String,
    pub label: String,
    pub kind: SecretKind,
    pub usage: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEntry {
    pub account: String,
    pub label: String,
    pub kind: SecretKind,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockState {
    pub enabled: bool,
    pub minutes: i64,
    pub locked: bool,
    pub remaining_seconds: Option<u64>,
    /// "Keychain or password": the unlock password instead of Touch ID after the lock (ADR 0059).
    pub with_password: bool,
}

/// The secrets file (ADR 0043) as Settings → Logins & Keychain shows it – never the key itself.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultInfo {
    /// `unknown` | `empty` | `open` | `former` | `missingKey` | `wrongKey` | `damaged` | `denied` | `unavailable`
    pub state: &'static str,
    /// The saved values cannot be read until the user enters the key or discards them.
    pub needs_recovery: bool,
    pub problem: Option<String>,
    /// Linux: the program serving the Secret Service (`KWallet`, GNOME Keyring, `KeePassXC`, …); None = macOS
    /// (login Keychain) or nobody serves it right now.
    pub provider: Option<String>,
    /// `~/…/secrets.bin`
    pub file: String,
    /// `keychain` | `keychainOrPassword` | `password` (ADR 0059) – derived from the file and the OS store.
    pub mode: &'static str,
    /// Only the unlock password opens the saved values right now ("Unlock…").
    pub needs_password: bool,
}

fn state_name(state: SealedState) -> &'static str {
    match state {
        SealedState::Unknown => "unknown",
        SealedState::Empty => "empty",
        SealedState::Open => "open",
        SealedState::Former => "former",
        SealedState::MissingKey => "missingKey",
        SealedState::WrongKey => "wrongKey",
        SealedState::Damaged => "damaged",
        SealedState::Denied => "denied",
        SealedState::Unavailable => "unavailable",
        SealedState::PasswordNeeded => "passwordNeeded",
    }
}

fn mode_name(mode: UnlockMode) -> &'static str {
    match mode {
        UnlockMode::Keychain => "keychain",
        UnlockMode::KeychainOrPassword => "keychainOrPassword",
        UnlockMode::Password => "password",
    }
}

fn parse_mode(mode: &str) -> Result<UnlockMode, String> {
    match mode {
        "keychain" => Ok(UnlockMode::Keychain),
        "keychainOrPassword" => Ok(UnlockMode::KeychainOrPassword),
        "password" => Ok(UnlockMode::Password),
        _ => Err("Invalid unlock mode".to_owned()),
    }
}

pub fn vault_info(status: &SealedStatus, needs_password: bool) -> VaultInfo {
    VaultInfo {
        mode: mode_name(status.mode),
        needs_password,
        state: state_name(status.state),
        needs_recovery: status.state.needs_recovery(),
        problem: status.problem.clone(),
        provider: molecp_platform::secrets::store_provider(),
        file: molecp_platform::paths::tilde(&status.file),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretsStatus {
    pub auto_fill: bool,
    pub vault: VaultInfo,
    pub has_saved: bool,
    pub entries: Option<Vec<SecretEntry>>,
    pub session: Vec<SessionEntry>,
    pub lock: LockState,
}

fn database_title(logins: &[DatabaseLogin], id: &str) -> Option<String> {
    logins
        .iter()
        .find(|l| l.id.eq_ignore_ascii_case(id))
        .map(DatabaseLogin::title)
}

/// Readable name of an entry (`Keychain.label`).
pub fn entry_label(account: &str, settings: &Settings, home: &str) -> String {
    label(account, home, |id| database_title(&settings.database_logins, id))
}

/// "Used by: srv-a, srv-b (SFTP)" – which servers in connections.yaml use a saved entry.
pub fn usage(account: &str, view: &View<'_>, home: &str) -> Option<String> {
    let mut users: Vec<String> = Vec::new();
    if let Some(id) = account.strip_prefix(DATABASE_PREFIX) {
        users = molecp_data::logins::servers_using(view.settings, id)
            .into_iter()
            .map(|s| format!("{s} (database)"))
            .collect();
        if users.is_empty() {
            // login ids are UUIDs: compare case-insensitively
            users = view
                .settings
                .database_login_assignments
                .iter()
                .filter(|(_, l)| l.eq_ignore_ascii_case(id))
                .map(|(s, _)| format!("{s} (database)"))
                .collect();
        }
    } else if let Some(target) = account.strip_prefix(PASSWORD_PREFIX) {
        let target = target.to_lowercase();
        // no user configured → ssh sends the local user name, so the prompt (and the account) carries that one
        let or_local = |user: String| if user.is_empty() { local_user() } else { user };
        for s in &view.catalog.servers {
            let login = view.login_of(s);
            if login.auth == LoginAuth::Password
                && format!("{}@{}", or_local(login.user), s.host).to_lowercase() == target
            {
                users.push(s.id.clone());
            }
            let sftp = view.sftp_login_of(s);
            if s.sftp.is_some()
                && sftp.auth == LoginAuth::Password
                && format!("{}@{}", or_local(sftp.user), s.sftp_host_name()).to_lowercase() == target
            {
                users.push(format!("{} (SFTP)", s.id));
            }
        }
    } else {
        // passphrase: the key file; PIN: "Enter PIN for ED25519-SK key /path: "
        let path = if account.contains("PIN") {
            let index = account.find(" key ")?;
            account[index + " key ".len()..].trim_matches([':', ' ']).to_owned()
        } else {
            account.to_owned()
        };
        let file = expand_tilde(&path, home);
        let default_key = view.identity_file().map(|f| expand_tilde(&f, home));
        let uses = |login: &molecp_core::config::ResolvedLogin| {
            login.auth == LoginAuth::Key && login.key.as_ref().is_some_and(|k| expand_tilde(k, home) == file)
        };
        for s in &view.catalog.servers {
            let login = view.login_of(s);
            // servers that only fall back to the default key are summed up in one line below
            let own = s.key.is_some() || view.settings.assigned_identity(&s.id).is_some();
            if own && uses(&login) {
                users.push(s.id.clone());
            }
            let own_sftp = s.sftp.as_ref().is_some_and(|sftp| sftp.key.is_some());
            if own_sftp && uses(&view.sftp_login_of(s)) {
                users.push(format!("{} (SFTP)", s.id));
            }
        }
        if default_key.as_deref() == Some(file.as_str()) {
            users.insert(0, "Default identity (servers without their own key)".to_owned());
        }
    }
    if users.is_empty() {
        return Some("Not used by any connection".to_owned());
    }
    let shown = users.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
    let more = if users.len() > 4 {
        format!(" and {} more", users.len() - 4)
    } else {
        String::new()
    };
    Some(format!("Used by: {shown}{more}"))
}

pub fn lock_state(core: &AppCore, settings: &Settings) -> LockState {
    LockState {
        enabled: settings.secret_lock_enabled,
        minutes: settings.secret_lock_minutes,
        remaining_seconds: core.auth.tick().map(|d| d.as_secs()),
        locked: !core.auth.is_unlocked(),
        with_password: settings.secret_lock_password,
    }
}

/// `entries`: `Some` only when the caller may list them (item read in this app run, or "Show Entries").
pub fn status(core: &AppCore, entries: Option<Vec<String>>) -> SecretsStatus {
    let settings = core.settings();
    let catalog = core.catalog();
    let view = View::new(&catalog, &settings);
    let home = molecp_platform::paths::home().to_string_lossy().into_owned();
    let entries = entries.map(|accounts| {
        accounts
            .into_iter()
            .map(|account| SecretEntry {
                label: entry_label(&account, &settings, &home),
                kind: kind(&account),
                usage: usage(&account, &view, &home),
                account,
            })
            .collect()
    });
    let session = core
        .auth
        .session_accounts()
        .into_iter()
        .map(|account| SessionEntry {
            label: if account == "PIN" {
                "Security key PIN".to_owned()
            } else {
                entry_label(&account, &settings, &home)
            },
            kind: kind(&account),
            account,
        })
        .collect();
    SecretsStatus {
        auto_fill: settings.askpass_auto_fill,
        vault: vault_info(&core.sealed.status(), core.sealed.needs_password()),
        has_saved: core.auth.has_saved_secrets(),
        entries,
        session,
        lock: lock_state(core, &settings),
    }
}

/// Entries without a prompt: only when the item was read in this app run already.
pub fn listed_without_prompt(core: &AppCore) -> Option<Vec<String>> {
    if !core.auth.is_loaded() {
        return None;
    }
    let settings = core.settings();
    let home = molecp_platform::paths::home().to_string_lossy().into_owned();
    core.auth.saved_accounts(|a| entry_label(a, &settings, &home))
}

/// "Show Entries": reads the item (may show the OS prompt). A failed read is reported, never treated as "empty".
pub fn listed_with_prompt(core: &AppCore) -> Result<Vec<String>, String> {
    let settings = core.settings();
    let home = molecp_platform::paths::home().to_string_lossy().into_owned();
    core.auth.saved_accounts(|a| entry_label(a, &settings, &home)).ok_or_else(|| {
        "The saved entries could not be read (access denied or the secret store is unavailable). Nothing was changed."
            .to_owned()
    })
}

/// An account name from the web view: a single line of reasonable length.
pub fn check_account(account: &str) -> Result<(), String> {
    if account.is_empty() || account.len() > 4096 || molecp_core::text::has_control_characters(account) {
        return Err("Invalid entry name".to_owned());
    }
    Ok(())
}

#[tauri::command]
pub async fn secrets_status(app: tauri::AppHandle) -> super::CmdResult<SecretsStatus> {
    super::blocking(app, |core, _| Ok(status(core, listed_without_prompt(core)))).await
}

/// "Show Entries" – may trigger the OS prompt (keychain / Secret Service unlock).
#[tauri::command]
pub async fn secrets_show_entries(app: tauri::AppHandle) -> super::CmdResult<SecretsStatus> {
    super::blocking(app, |core, _| {
        let entries = listed_with_prompt(core)?;
        Ok(status(core, Some(entries)))
    })
    .await
}

/// Removes one entry (secret store and this session) – e.g. after a partner changed a password.
#[tauri::command]
pub async fn secret_remove(app: tauri::AppHandle, account: String) -> super::CmdResult<SecretsStatus> {
    check_account(&account)?;
    super::blocking(app, move |core, _| {
        core.auth.forget(&account);
        Ok(status(core, listed_without_prompt(core)))
    })
    .await
}

#[tauri::command]
pub async fn secrets_remove_all(app: tauri::AppHandle) -> super::CmdResult<SecretsStatus> {
    super::blocking(app, |core, _| {
        core.auth.delete_all();
        Ok(status(core, listed_without_prompt(core)))
    })
    .await
}

// MARK: master key (ADR 0043)

/// The master key's text – shown only after the owner authentication, never logged or sent in an event.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MasterKeyText {
    pub key: String,
}

impl std::fmt::Debug for MasterKeyText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MasterKeyText(***)")
    }
}

/// Text from the web view that should hold a key or a reference: one line of reasonable length.
fn check_text(value: &str, what: &str) -> Result<(), String> {
    if value.len() > 1024 || molecp_core::text::has_control_characters(value.trim()) {
        return Err(format!("Invalid {what}"));
    }
    Ok(())
}

/// "Show Master Key": Touch ID / Mac password (Linux: the app's confirmation), then the key. Creates it when nothing
/// is saved yet, so a backup copy can go into a password manager first.
#[tauri::command]
pub async fn secrets_master_key(app: tauri::AppHandle) -> super::CmdResult<MasterKeyText> {
    super::blocking(app, |core, _| {
        if core.sealed.needs_password() {
            core.auth.unlock_saved_values("Show the master key")?; // password only: the key is not in memory yet
        }
        if !core.auth.confirm_owner("show the master key of your saved passwords") {
            return Err("Not confirmed – the master key is shown only after you confirmed it's you.".to_owned());
        }
        let key = core.sealed.master_key()?;
        Ok(MasterKeyText { key: key.to_text() })
    })
    .await
}

/// "Enter Master Key": opens the existing file with the typed key; the key is saved in the secret store.
#[tauri::command]
pub async fn secrets_recover(app: tauri::AppHandle, key: String) -> super::CmdResult<SecretsStatus> {
    check_text(&key, "master key")?;
    super::blocking(app, move |core, _| {
        core.sealed.recover(&key)?;
        let entries = listed_with_prompt(core).ok();
        Ok(status(core, entries))
    })
    .await
}

/// "Discard Saved Values": the file without a usable key is removed (the next save starts with a new key).
#[tauri::command]
pub async fn secrets_discard(app: tauri::AppHandle) -> super::CmdResult<SecretsStatus> {
    super::blocking(app, |core, _| {
        if !core.sealed.status().state.needs_recovery() {
            return Err("The saved values can be read – remove them one by one or with “Remove All”.".to_owned());
        }
        core.sealed.discard()?;
        Ok(status(core, listed_without_prompt(core)))
    })
    .await
}

// MARK: unlock password (ADR 0059)

/// A password from the web view: at most 1024 bytes, no control characters (the store checks the rules of a new one).
fn check_password(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
        return Err("Invalid password".to_owned());
    }
    Ok(())
}

/// The owner proof before a mode change: the current password (checked by the store operation itself), nothing
/// saved yet, or Touch ID / Mac password (Linux: the unlock password where one is set).
fn owner_proven(core: &AppCore, current: Option<&Secret>, reason: &str) -> Result<(), String> {
    if current.is_some() || !core.sealed.file().exists() {
        return Ok(());
    }
    if core.auth.confirm_owner(reason) {
        Ok(())
    } else {
        Err("Not confirmed – nothing was changed.".to_owned())
    }
}

/// Values that lived only in memory (Linux without a Secret Service) go into the file once a password can open it.
fn after_mode_change(core: &AppCore) -> SecretsStatus {
    core.auth.persist_memory_values();
    status(core, listed_without_prompt(core))
}

/// Sets or changes the unlock password; `mode`: `keychainOrPassword` | `password`. `current`: the password set now
/// (required by "password only", optional otherwise – then Touch ID confirms).
#[tauri::command]
pub async fn secrets_set_password(
    app: tauri::AppHandle,
    password: String,
    mode: String,
    current: Option<String>,
) -> super::CmdResult<SecretsStatus> {
    check_password(&password)?;
    if let Some(c) = &current {
        check_password(c)?;
    }
    let mode = parse_mode(&mode)?;
    super::blocking(app, move |core, _| {
        let password = Secret::new(password);
        let current = current.map(Secret::new);
        if let Some(problem) = molecp_ssh::sealed::password_problem(password.expose()) {
            return Err(problem.to_owned());
        }
        owner_proven(
            core,
            current.as_ref(),
            "set the unlock password of your saved passwords",
        )?;
        core.sealed.set_password(&password, mode, current.as_ref())?;
        Ok(after_mode_change(core))
    })
    .await
}

/// Switches between the modes with the password that is set (`keychain` removes it).
#[tauri::command]
pub async fn secrets_set_mode(
    app: tauri::AppHandle,
    mode: String,
    current: Option<String>,
) -> super::CmdResult<SecretsStatus> {
    if let Some(c) = &current {
        check_password(c)?;
    }
    let mode = parse_mode(&mode)?;
    super::blocking(app, move |core, _| {
        let current = current.map(Secret::new);
        if mode != UnlockMode::Password {
            owner_proven(core, current.as_ref(), "change how your saved passwords are unlocked")?;
        }
        core.sealed.set_mode(mode, current.as_ref())?;
        Ok(after_mode_change(core))
    })
    .await
}

/// "Unlock…" (Settings → Logins & Keychain, panel): opens the saved values now – the unlock password dialog in "password
/// only", else the OS store / Touch ID. Clears an earlier "Continue without saved values".
#[tauri::command]
pub async fn secrets_unlock(app: tauri::AppHandle) -> super::CmdResult<SecretsStatus> {
    super::blocking(app, |core, _| {
        core.auth
            .unlock_saved_values("Unlock your saved passwords, passphrases and PINs")?;
        Ok(status(core, listed_without_prompt(core)))
    })
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use molecp_engine::servers::Catalog;

    const YAML: &str = "- name: J\n  group: Jump hosts\n  host: j\n  key: ~/.ssh/jump_sk\n  jump-host: yes\n\
        \x20 modules:\n    - type: terminal\n    - type: files\n\
        - name: s1\n  group: a\n  host: h1\n  via: J\n  modules:\n    - type: terminal\n    - type: files\n\
        \x20   - type: mount\n      path: /d\n      mount: d\n      endpoint:\n        host: files\n        user: up\n\
        \x20       auth: password\n\
        - name: s2\n  group: a\n  host: h2\n  user: bob\n  auth: password\n  modules:\n    - type: terminal\n    - type: files\n";

    fn fixture() -> (Catalog, Settings) {
        let catalog = Catalog {
            servers: molecp_core::connections::servers_of(YAML).unwrap(),
            ..Catalog::default()
        };
        let mut settings = Settings::with_default_login("me", "~/.ssh/id_ed25519_sk");
        settings.database_logins.push(DatabaseLogin {
            id: "ABC".into(),
            name: "ro".into(),
            user: "reader".into(),
            database: String::new(),
        });
        settings.database_login_assignments.insert("s1".into(), "ABC".into());
        (catalog, settings)
    }

    #[test]
    fn usage_per_kind() {
        let (catalog, settings) = fixture();
        let view = View::new(&catalog, &settings);
        let home = "/home/me";
        assert_eq!(usage("password bob@h2", &view, home).unwrap(), "Used by: s2");
        assert_eq!(usage("password UP@files", &view, home).unwrap(), "Used by: s1 (SFTP)");
        assert_eq!(usage("database abc", &view, home).unwrap(), "Used by: s1 (database)");
        assert_eq!(usage("/home/me/.ssh/jump_sk", &view, home).unwrap(), "Used by: J");
        assert_eq!(
            usage(
                "Enter PIN for ED25519-SK key /home/me/.ssh/id_ed25519_sk: ",
                &view,
                home
            )
            .unwrap(),
            "Used by: Default identity (servers without their own key)"
        );
        assert_eq!(
            usage("password x@y", &view, home).unwrap(),
            "Not used by any connection"
        );
        assert_eq!(usage("PIN without path", &view, home), None);
    }

    #[test]
    fn usage_follows_personal_identities() {
        let (catalog, mut settings) = fixture();
        settings.ssh_identities = vec![
            molecp_engine::settings::SshIdentity {
                id: "d".into(),
                name: "Default".into(),
                user: "me".into(),
                auth: molecp_engine::settings::IdentityAuth::Key,
                key: "~/.ssh/id_ed25519_sk".into(),
                add_to_agent: false,
            },
            molecp_engine::settings::SshIdentity {
                id: "p".into(),
                name: "Partner".into(),
                user: "partner".into(),
                auth: molecp_engine::settings::IdentityAuth::Password,
                key: String::new(),
                add_to_agent: false,
            },
        ];
        settings.default_identity = "d".into();
        settings.identity_assignments.insert("s2".into(), "p".into());
        let view = View::new(&catalog, &settings);
        let home = "/home/me";
        assert_eq!(usage("password partner@h2", &view, home).unwrap(), "Used by: s2");
        assert_eq!(
            usage("password bob@h2", &view, home).unwrap(),
            "Not used by any connection"
        );
        assert_eq!(view.identity_usage("p"), ["s2"]);
        // J has its own key but takes the user from the default identity; s2 is assigned
        assert_eq!(view.identity_usage("d"), ["J", "s1"]);
    }

    #[test]
    fn kinds_labels() {
        let (_, settings) = fixture();
        assert_eq!(kind("database 1"), SecretKind::Database);
        assert_eq!(kind("password a@b"), SecretKind::Password);
        assert_eq!(kind("Enter PIN for key"), SecretKind::Pin);
        assert_eq!(kind("/k"), SecretKind::Passphrase);
        assert_eq!(
            entry_label("database abc", &settings, "/h"),
            "Database login – ro (reader)"
        );
        assert!(check_account("a\nb").is_err());
        assert!(check_account("password a@b").is_ok());
    }
}
