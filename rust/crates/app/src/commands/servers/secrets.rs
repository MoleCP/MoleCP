//! Settings → Keychain (saved entries and the servers using them): entry NAMES only, never values.
//! Opening the tab must not trigger the keychain prompt – entries are listed only when the item was read in this app
//! run already, otherwise after "Show Entries" (30-ssh-security-keys.md → Keychain & lock).

use molecp_auth::{SealedState, SealedStatus};
use molecp_core::models::LoginAuth;
use molecp_engine::servers::{View, local_user};
use molecp_engine::settings::{DatabaseLogin, SecretKeySource, Settings};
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
    pub remaining_seconds: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyRow {
    pub owner: String,
    pub fingerprint: String,
}

/// The secrets file (ADR 0043) as Settings → Keychain shows it – never the key itself.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultInfo {
    /// `unknown` | `empty` | `open` | `former` | `missingKey` | `wrongKey` | `damaged` | `commandFailed` | `denied`
    /// | `unavailable`
    pub state: &'static str,
    /// The saved values cannot be read until the user enters the key or discards them.
    pub needs_recovery: bool,
    pub problem: Option<String>,
    pub source: SecretKeySource,
    /// `~/…/secrets.bin`
    pub file: String,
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
        SealedState::CommandFailed => "commandFailed",
        SealedState::Denied => "denied",
        SealedState::Unavailable => "unavailable",
    }
}

pub fn vault_info(status: &SealedStatus, settings: &Settings) -> VaultInfo {
    VaultInfo {
        state: state_name(status.state),
        needs_recovery: status.state.needs_recovery(),
        problem: status.problem.clone(),
        source: settings.secret_key_source.clone(),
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
    pub host_keys: Vec<HostKeyRow>,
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

/// Pinned host keys of connections.yaml (read only here – edited in the Connections tab).
pub fn host_key_rows(view: &View<'_>) -> Vec<HostKeyRow> {
    let mut rows = Vec::new();
    for s in &view.catalog.servers {
        let owner = if s.is_jump_proxy() {
            format!("{} (jump host)", s.id)
        } else {
            s.id.clone()
        };
        for key in &s.host_keys {
            rows.push(HostKeyRow {
                owner: owner.clone(),
                fingerprint: molecp_ssh::host_keys::fingerprint(key).unwrap_or_else(|| key.clone()),
            });
        }
        if s.sftp.as_ref().is_some_and(|sftp| sftp.host.is_some()) {
            for key in s.sftp_host_keys() {
                rows.push(HostKeyRow {
                    owner: format!("{} (SFTP)", s.id),
                    fingerprint: molecp_ssh::host_keys::fingerprint(&key).unwrap_or(key),
                });
            }
        }
    }
    rows
}

pub fn lock_state(core: &AppCore, settings: &Settings) -> LockState {
    LockState {
        enabled: settings.secret_lock_enabled,
        minutes: settings.secret_lock_minutes,
        remaining_seconds: core.auth.tick().map(|d| d.as_secs()),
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
        vault: vault_info(&core.sealed.status(), &settings),
        has_saved: core.auth.has_saved_secrets(),
        entries,
        session,
        lock: lock_state(core, &settings),
        host_keys: host_key_rows(&view),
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
/// is saved yet, so it can go into a password manager first.
#[tauri::command]
pub async fn secrets_master_key(app: tauri::AppHandle) -> super::CmdResult<MasterKeyText> {
    super::blocking(app, |core, _| {
        if !core.auth.confirm_owner("show the master key of your saved passwords") {
            return Err("Not confirmed – the master key is shown only after you confirmed it's you.".to_owned());
        }
        let key = core.sealed.master_key()?;
        Ok(MasterKeyText { key: key.to_text() })
    })
    .await
}

/// "Enter Master Key": opens the existing file with the typed key; the key is saved in the secret store, which
/// becomes the key source.
#[tauri::command]
pub async fn secrets_recover(app: tauri::AppHandle, key: String) -> super::CmdResult<SecretsStatus> {
    check_text(&key, "master key")?;
    super::blocking(app, move |core, _| {
        core.sealed.recover(&key)?;
        core.update_settings(|s| s.secret_key_source = SecretKeySource::default());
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

/// Changes where the master key lives: a password manager must print the current key first; back to the secret
/// store saves it there. Only then is the setting saved.
#[tauri::command]
pub async fn secrets_key_source(app: tauri::AppHandle, source: SecretKeySource) -> super::CmdResult<SecretsStatus> {
    check_text(&source.reference, "reference")?;
    for arg in &source.command {
        check_text(arg, "argument")?;
    }
    if source.command.len() > 32 {
        return Err("Too many arguments".to_owned());
    }
    super::blocking(app, move |core, _| {
        match source.command_line() {
            None => core.sealed.use_secret_store()?,
            Some(argv) => core.sealed.use_command(argv?)?,
        }
        core.update_settings(|s| s.secret_key_source = source.clone());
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
            },
            molecp_engine::settings::SshIdentity {
                id: "p".into(),
                name: "Partner".into(),
                user: "partner".into(),
                auth: molecp_engine::settings::IdentityAuth::Password,
                key: String::new(),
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
    fn kinds_labels_and_host_keys() {
        let (catalog, settings) = fixture();
        assert_eq!(kind("database 1"), SecretKind::Database);
        assert_eq!(kind("password a@b"), SecretKind::Password);
        assert_eq!(kind("Enter PIN for key"), SecretKind::Pin);
        assert_eq!(kind("/k"), SecretKind::Passphrase);
        assert_eq!(
            entry_label("database abc", &settings, "/h"),
            "Database login – ro (reader)"
        );
        assert!(host_key_rows(&View::new(&catalog, &settings)).is_empty());
        assert!(check_account("a\nb").is_err());
        assert!(check_account("password a@b").is_ok());
    }
}
