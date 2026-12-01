//! Personal database logins (ADR 0019): stored in the settings, the password only in the secret store. A password
//! goes *in* once with `db_login_save`; answers only say `hasPassword`.

use std::sync::Arc;

use molecp_data::logins::{self, Logins};
use molecp_engine::settings::{DatabaseLogin, Settings};
use molecp_ssh::secrets::Secret;
use tauri::State;

use super::dto::{DatabaseLoginDto, DatabaseLoginInput, DatabaseLoginsDto, Empty};
use super::{CmdResult, CommandError, Data, DataState, blocking, locked, validate};

/// Whether a password is saved – without reading the secret store when it was not read in this run (opening the tab
/// must not cause a keychain prompt). Unknown with saved secrets = "saved" (the sheet then says "type to replace";
/// an empty field keeps the value either way).
fn has_password(state: &DataState, login: &DatabaseLogin, saved: Option<&[String]>) -> bool {
    let account = login.secret_account();
    if let Some(known) = locked(&state.passwords).get(&account) {
        return *known;
    }
    match saved {
        Some(accounts) => accounts.contains(&account),
        None => state.auth.has_saved_secrets(),
    }
}

fn login_dto(
    state: &DataState,
    settings: &Settings,
    login: &DatabaseLogin,
    saved: Option<&[String]>,
) -> DatabaseLoginDto {
    let used_by = logins::servers_using(settings, &login.id);
    let engine = used_by
        .iter()
        .find_map(|id| molecp_data::db::find_source(state.tunnel_info(), id))
        .map(|(_, db)| db.engine.dialect_name());
    DatabaseLoginDto {
        id: login.id.clone(),
        name: login.name.clone(),
        user: login.user.clone(),
        database: login.database.clone(),
        engine,
        has_password: has_password(state, login, saved),
        used_by,
        title: login.title(),
    }
}

/// Saved account names only when the store was read already in this run (no prompt).
fn saved_accounts(state: &DataState) -> Option<Vec<String>> {
    if state.auth.is_loaded() {
        state.auth.saved_accounts(str::to_owned)
    } else {
        None
    }
}

/// Collects the catalogs of these databases (source ids) again (the access may differ with another login) –
/// interactive (may prompt for the secret store); runs in the background.
fn update_catalogs(state: &Arc<DataState>, servers: Vec<String>) {
    let worker = Arc::clone(state);
    std::thread::spawn(move || {
        for id in servers {
            worker
                .data
                .updater
                .update_source(worker.tunnel_info(), worker.data.secrets.as_ref(), &id, true, true);
            if worker.data.updater.is_running(&id) {
                super::events::watch_catalog(&worker, &id);
            }
        }
    });
}

fn changed(state: &DataState) {
    state.emit("db-logins-changed", Empty {});
}

#[tauri::command]
pub async fn db_logins(data: State<'_, Data>) -> CmdResult<DatabaseLoginsDto> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let settings = state.tunnel_info().settings();
        let saved = saved_accounts(&state);
        DatabaseLoginsDto {
            logins: settings
                .database_logins
                .iter()
                .map(|l| login_dto(&state, &settings, l, saved.as_deref()))
                .collect(),
            assignments: settings.database_login_assignments.clone(),
        }
    })
    .await
}

#[tauri::command]
pub fn db_login_assign(data: State<'_, Data>, server_id: String, login_id: Option<String>) -> CmdResult<()> {
    let state = &data.0;
    validate::source(state.tunnel_info(), &server_id)?;
    if let Some(id) = &login_id
        && !state
            .tunnel_info()
            .settings()
            .database_logins
            .iter()
            .any(|l| &l.id == id)
    {
        return Err(CommandError::input(format!("Unknown database login: {id}")));
    }
    Logins {
        app: state.tunnel_info(),
        secrets: state.data.secrets.as_ref(),
    }
    .assign(login_id.as_deref(), &server_id);
    changed(state);
    update_catalogs(state, vec![server_id]);
    Ok(())
}

#[tauri::command]
pub async fn db_login_save(
    data: State<'_, Data>,
    login: DatabaseLoginInput,
    password: Option<String>,
    assign_to: Option<String>,
) -> CmdResult<DatabaseLoginDto> {
    // wrap at once: zeroed on drop, never printed (`Secret`'s Debug shows ***)
    let password = password.map(Secret::new);
    let state = Arc::clone(&data.0);
    let name = molecp_core::text::trim_blank(&login.name).to_owned();
    let user = molecp_core::text::trim_blank(&login.user).to_owned();
    let database = molecp_core::text::trim_blank(&login.database).to_owned();
    for (what, value) in [("Name", &name), ("User", &user), ("Database", &database)] {
        validate::text(what, value, 256, false)?;
    }
    if user.is_empty() || user.chars().any(char::is_whitespace) {
        return Err(CommandError::input(
            "The database user is required and must not contain spaces",
        ));
    }
    if let Some(secret) = &password {
        validate::text("Password", secret.expose(), 4096, false)?;
    }
    if let Some(server) = &assign_to {
        validate::source(state.tunnel_info(), server)?;
    }
    let settings = state.tunnel_info().settings();
    let mut record = match &login.id {
        Some(id) => settings
            .database_logins
            .iter()
            .find(|l| &l.id == id)
            .cloned()
            .ok_or_else(|| CommandError::input(format!("Unknown database login: {id}")))?,
        None => logins::new_login("", "", ""),
    };
    record.name = name;
    record.user = user;
    record.database = database;
    let worker = Arc::clone(&state);
    let saved = record.clone();
    // the secret store may ask for the keychain password – off the main thread
    let dto = blocking(move || {
        let logins = Logins {
            app: worker.tunnel_info(),
            secrets: worker.data.secrets.as_ref(),
        };
        logins.save(&saved, password.as_ref());
        if let Some(secret) = &password {
            locked(&worker.passwords).insert(saved.secret_account(), !secret.expose().is_empty());
        }
        if let Some(server) = &assign_to {
            logins.assign(Some(&saved.id), server);
        }
        let settings = worker.tunnel_info().settings();
        let accounts = saved_accounts(&worker);
        login_dto(&worker, &settings, &saved, accounts.as_deref())
    })
    .await?;
    changed(&state);
    update_catalogs(&state, dto.used_by.clone());
    Ok(dto)
}

#[tauri::command]
pub async fn db_login_delete(data: State<'_, Data>, id: String) -> CmdResult<()> {
    let state = Arc::clone(&data.0);
    validate::text("Login id", &id, validate::MAX_NAME, false)?;
    let settings = state.tunnel_info().settings();
    let Some(login) = settings.database_logins.iter().find(|l| l.id == id).cloned() else {
        return Err(CommandError::input(format!("Unknown database login: {id}")));
    };
    let servers = logins::servers_using(&settings, &id);
    let worker = Arc::clone(&state);
    blocking(move || {
        Logins {
            app: worker.tunnel_info(),
            secrets: worker.data.secrets.as_ref(),
        }
        .delete(&id);
        locked(&worker.passwords).insert(login.secret_account(), false);
    })
    .await?;
    changed(&state);
    update_catalogs(&state, servers);
    Ok(())
}
