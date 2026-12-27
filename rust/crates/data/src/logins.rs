//! Personal database logins (ADR 0019): stored in the settings
//! (`databaseLogins`, `databaseLoginAssignments` – never in connections.yaml), the password only in the secret store under
//! the account `database <id>`. One login can be used for several servers. Assignments are per database source
//! (ADR 0031: `<server>` for the first database of a server, `<server>/<forward>` for further ones). Sources without a
//! login use the SSH user without password (MySQL `auth_socket`).

use std::collections::BTreeMap;

use molecp_core::models::{DatabaseEngine, source_server_id};
use molecp_engine::settings::{DatabaseLogin, Settings};
use molecp_sql::text::localized_standard_compare;
use molecp_ssh::secrets::Secret;

use crate::access::{SecretAccess, TunnelInfo};

/// Login assigned to a database source (a server id names its first database).
pub fn login_for<'a>(settings: &'a Settings, source: &str) -> Option<&'a DatabaseLogin> {
    let id = settings.database_login_assignments.get(source)?;
    settings.database_logins.iter().find(|l| &l.id == id)
}

/// Database sources that use a login (sorted).
pub fn servers_using(settings: &Settings, id: &str) -> Vec<String> {
    settings
        .database_login_assignments
        .iter()
        .filter(|(_, login)| login.as_str() == id)
        .map(|(server, _)| server.clone())
        .collect()
}

/// User of a login whose password is an API key (`Elasticsearch`, ADR 0085).
pub const API_KEY_USER: &str = "(api-key)";

/// What an empty user means for an engine: `Redis` – a plain password belongs to the user `default`; `Elasticsearch` – the
/// password is an API key. `None` = a user is needed.
pub fn empty_user(engine: DatabaseEngine) -> Option<&'static str> {
    match engine {
        DatabaseEngine::Redis => Some("default"),
        DatabaseEngine::Elasticsearch => Some(API_KEY_USER),
        _ => None,
    }
}

/// The user name of a login as typed; `empty`: what an empty one stands for ([`empty_user`]).
pub fn checked_user(user: &str, empty: Option<&str>) -> Result<String, String> {
    let user = molecp_core::text::trim_blank(user);
    if let (true, Some(empty)) = (user.is_empty(), empty) {
        return Ok(empty.to_owned());
    }
    if user.is_empty() || user.chars().any(char::is_whitespace) {
        return Err("The database user is required and must not contain spaces".to_owned());
    }
    Ok(user.to_owned())
}

/// What an empty user of a login stands for: only when all databases it is (or gets) used by agree.
pub fn empty_user_of(app: &dyn TunnelInfo, login: Option<&str>, assign_to: Option<&str>) -> Option<&'static str> {
    let settings = app.settings();
    let mut sources = login.map(|id| servers_using(&settings, id)).unwrap_or_default();
    sources.extend(assign_to.map(str::to_owned));
    let mut engines = sources
        .iter()
        .filter_map(|id| crate::db::find_source(app, id))
        .map(|(_, source)| empty_user(source.engine));
    let first = engines.next()??;
    engines.all(|e| e == Some(first)).then_some(first)
}

/// A new login with a fresh id (upper-case UUID).
pub fn new_login(name: &str, user: &str, database: &str) -> DatabaseLogin {
    DatabaseLogin {
        id: crate::ids::new_uuid(),
        name: name.to_owned(),
        user: user.to_owned(),
        database: database.to_owned(),
    }
}

/// Pure part of `save`: adds or replaces the login, sorted by title (Finder-like order).
pub fn upsert(logins: &mut Vec<DatabaseLogin>, login: DatabaseLogin) {
    match logins.iter_mut().find(|l| l.id == login.id) {
        Some(existing) => *existing = login,
        None => logins.push(login),
    }
    logins.sort_by(|a, b| localized_standard_compare(&a.title(), &b.title()));
}

/// Pure part of `rename`: servers renamed in Connections keep their logins, also those of further databases
/// (`old/postgres` → `new/postgres`; first wins on a clash).
pub fn renamed(assignments: &BTreeMap<String, String>, renames: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for (source, login) in assignments {
        let server = source_server_id(source);
        let key = match renames.get(server) {
            Some(new) => format!("{new}{}", &source[server.len()..]),
            None => source.clone(),
        };
        result.entry(key).or_insert_with(|| login.clone());
    }
    result
}

/// Stores and changes logins through the engine's settings and the secret store.
#[derive(Clone, Copy)]
pub struct Logins<'a> {
    pub app: &'a dyn TunnelInfo,
    pub secrets: &'a dyn SecretAccess,
}

impl std::fmt::Debug for Logins<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Logins")
    }
}

impl Logins<'_> {
    /// `source`: database source id (ADR 0031).
    pub fn assign(&self, login_id: Option<&str>, source: &str) {
        self.app.update_settings(&mut |s| match login_id {
            Some(id) => {
                s.database_login_assignments.insert(source.to_owned(), id.to_owned());
            }
            None => {
                s.database_login_assignments.remove(source);
            }
        });
    }

    /// Adds or updates a login; `password` `None` keeps the saved one, an empty password deletes it
    /// ("empty = no password" in the login sheet).
    pub fn save(&self, login: &DatabaseLogin, password: Option<&Secret>) {
        if let Some(password) = password {
            let account = login.secret_account();
            if password.expose().is_empty() {
                self.secrets.delete(&account);
            } else {
                self.secrets.save(&account, password);
            }
        }
        self.app
            .update_settings(&mut |s| upsert(&mut s.database_logins, login.clone()));
    }

    pub fn delete(&self, id: &str) {
        let settings = self.app.settings();
        let Some(login) = settings.database_logins.iter().find(|l| l.id == id) else {
            return;
        };
        self.secrets.delete(&login.secret_account());
        self.app.update_settings(&mut |s| {
            s.database_logins.retain(|l| l.id != id);
            s.database_login_assignments.retain(|_, login| login != id);
        });
    }

    pub fn rename(&self, renames: &BTreeMap<String, String>) {
        let current = self.app.settings().database_login_assignments;
        let next = renamed(&current, renames);
        if next != current {
            self.app
                .update_settings(&mut |s| s.database_login_assignments.clone_from(&next));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn redis_password_without_user() {
        assert_eq!(
            checked_user("  ", empty_user(DatabaseEngine::Redis)).as_deref(),
            Ok("default")
        );
        assert_eq!(checked_user(" reader ", Some("default")).as_deref(), Ok("reader"));
        assert!(checked_user("", empty_user(DatabaseEngine::Mysql)).is_err());
        assert!(checked_user("a b", Some("default")).is_err());
        // an API key login that is saved again keeps its user
        let elastic = empty_user(DatabaseEngine::Elasticsearch);
        assert_eq!(checked_user("", elastic).as_deref(), Ok(API_KEY_USER));
        assert_eq!(checked_user(API_KEY_USER, elastic).as_deref(), Ok(API_KEY_USER));
    }

    #[test]
    fn order_and_renames() {
        let mut logins = Vec::new();
        upsert(&mut logins, new_login("reporting", "ro", ""));
        upsert(&mut logins, new_login("", "alice", "dwh"));
        let mut first = logins[1].clone();
        assert_eq!(logins[0].title(), "alice");
        first.user = "ro2".into();
        upsert(&mut logins, first.clone());
        assert_eq!(logins.len(), 2);
        assert_eq!(logins[1].title(), "reporting (ro2)");
        assert!(first.secret_account().starts_with("database "));

        let mut settings = Settings::default();
        settings.database_logins = logins.clone();
        settings.database_login_assignments.insert("a".into(), first.id.clone());
        settings.database_login_assignments.insert("b".into(), first.id.clone());
        settings
            .database_login_assignments
            .insert("a/postgres".into(), first.id.clone());
        assert_eq!(login_for(&settings, "a").unwrap().user, "ro2");
        assert!(login_for(&settings, "c").is_none());
        assert_eq!(servers_using(&settings, &first.id), vec!["a", "a/postgres", "b"]);
        let renames = BTreeMap::from([("a".to_owned(), "a2".to_owned())]);
        let next = renamed(&settings.database_login_assignments, &renames);
        assert_eq!(next.keys().collect::<Vec<_>>(), vec!["a2", "a2/postgres", "b"]);
    }
}
