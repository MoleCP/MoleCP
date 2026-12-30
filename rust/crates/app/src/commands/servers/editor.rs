//! Connections tab (ADR 0033): drafts, validation, saving `connections.yaml`, sharing (export / import with review),
//! login test, personal database logins (ADR 0019/0021).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use molecp_core::connections::{self, ConnectionsFile, FileScope};
use molecp_core::models::{ServerEntry, source_server_id};
use molecp_core::sharing::{self, Decision, ImportAction};
use molecp_core::text::{has_control_characters, trim_blank};
use molecp_core::versions::Reason;
use molecp_engine::login_test::LoginTestResult;
use molecp_engine::servers::View;
use molecp_engine::settings::{DatabaseLogin, Settings};
use molecp_ssh::secrets::Secret;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use super::drafts::{self, ConnectionDraft};
use super::{CmdResult, blocking, locked, panels, tilde};
use crate::core::AppCore;

/// Largest connections file accepted by the import (the real file is ≈ 30 KB).
const MAX_FILE_SIZE: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftsPayload {
    pub drafts: Vec<ConnectionDraft>,
    /// Names of the saved connections (personal settings are keyed by them).
    pub saved_names: Vec<String>,
    /// Where the app keeps its connections ("~/Library/…/connections.yaml").
    pub store_path: String,
    /// Team tags used anywhere (export suffix suggestions, team filter).
    pub teams: Vec<String>,
}

/// The app's own store – the only connections file it reads (data in/out only via import / export).
pub fn store_path() -> PathBuf {
    molecp_platform::paths::data_dir().join("connections.yaml")
}

pub(super) fn payload(core: &AppCore) -> DraftsPayload {
    let catalog = core.catalog();
    let teams: BTreeSet<String> = catalog
        .file
        .connections
        .iter()
        .flat_map(|c| c.teams.iter().cloned())
        .collect();
    DraftsPayload {
        drafts: catalog
            .file
            .connections
            .iter()
            .map(ConnectionDraft::from_connection)
            .collect(),
        saved_names: catalog.file.connections.iter().map(|c| c.name().to_owned()).collect(),
        store_path: tilde(&store_path()),
        teams: teams.into_iter().collect(),
    }
}

/// Renamed connections keep their Connect/export selection, favorites and database login (`applyRenames`).
pub fn apply_renames(settings: &mut Settings, renames: &BTreeMap<String, String>) {
    if renames.is_empty() {
        return;
    }
    let rename = |set: &BTreeSet<String>| -> BTreeSet<String> {
        set.iter().map(|id| renames.get(id).unwrap_or(id).clone()).collect()
    };
    settings.selected_servers = rename(&settings.selected_servers);
    settings.connect_servers = rename(&settings.connect_servers);
    settings.disabled_modules = std::mem::take(&mut settings.disabled_modules)
        .into_iter()
        .map(|key| match key.split_once('/') {
            Some((server, module)) => renames.get(server).map_or(key.clone(), |new| format!("{new}/{module}")),
            None => key,
        })
        .collect();
    for group in &mut settings.favorite_groups {
        molecp_catalog::favorites::rename_server(group, renames);
    }
    settings.database_login_assignments = molecp_data::logins::renamed(&settings.database_login_assignments, renames);
    let plain = settings
        .sqlite_cache_plain
        .iter()
        .map(|id| (id.clone(), String::new()))
        .collect();
    settings.sqlite_cache_plain = molecp_data::logins::renamed(&plain, renames).into_keys().collect();
    // your settings of files / mount modules (ADR 0048): `<server>/<module>`
    settings.file_module_settings = std::mem::take(&mut settings.file_module_settings)
        .into_iter()
        .map(|(key, value)| match key.split_once('/') {
            Some((server, module)) => match renames.get(server) {
                Some(new) => (format!("{new}/{module}"), value),
                None => (key, value),
            },
            None => (key, value),
        })
        .collect();
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| tilde(path), |n| n.to_string_lossy().into_owned())
}

fn check_id(id: &str, what: &str) -> CmdResult<()> {
    if id.is_empty() || id.len() > 256 || has_control_characters(id) {
        return Err(format!("Invalid {what}"));
    }
    Ok(())
}

#[tauri::command]
pub async fn connections_drafts(app: AppHandle) -> CmdResult<DraftsPayload> {
    blocking(app, |core, _| Ok(payload(core))).await
}

#[tauri::command]
pub async fn connections_validate(drafts: Vec<ConnectionDraft>) -> BTreeMap<String, Vec<String>> {
    drafts::validate(&drafts)
}

/// Writes connections.yaml (atomically, 0600, the former file stays as a version), applies renames and reloads.
/// `imported`: the drafts hold an import – the version says so.
#[tauri::command]
pub async fn connections_save(
    app: AppHandle,
    drafts: Vec<ConnectionDraft>,
    imported: Option<bool>,
) -> CmdResult<DraftsPayload> {
    let reason = if imported.unwrap_or_default() {
        Reason::Imported
    } else {
        Reason::Edited
    };
    blocking(app, move |core, _| {
        let text = drafts::render_checked(&drafts, molecp_platform::ids::new_uuid)?;
        let before: Vec<String> = core
            .catalog()
            .file
            .connections
            .iter()
            .map(|c| c.name().to_owned())
            .collect();
        let renames = drafts::renames(&drafts, &before);
        core.access.store_connections(&text, &renames, reason)?;
        Ok(payload(core))
    })
    .await
}

// MARK: sharing

/// A file picked for import, split into one editable block per connection.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum ImportPick {
    Cancelled,
    #[serde(rename_all = "camelCase")]
    Picked {
        file_name: String,
        scope: String,
        team: Option<String>,
        blocks: Vec<String>,
    },
}

/// One connection of the import in the review.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewEntry {
    pub index: usize,
    pub name: String,
    /// `new`, `update`, `unchanged`, `missingParent`, `merged`, `invalid`.
    pub action: &'static str,
    pub local: Option<String>,
    pub changes: Vec<String>,
    pub risks: Vec<String>,
    pub problems: Vec<String>,
    /// Local modules of other teams the file leaves alone (ADR 0063).
    pub kept: Vec<String>,
    /// "Same server as your “x”" (ADR 0086).
    pub same_server: Option<String>,
    /// The other connection of a merge the file still holds (ADR 0086).
    pub undoes_merge: Option<String>,
}

fn file_scope(value: &str) -> CmdResult<FileScope> {
    FileScope::parse(value).ok_or_else(|| format!("Unknown file scope “{value}”"))
}

/// A team name from the web view (the file's `team:` header, the export's team) – the same rule as team tags.
fn team_name(value: Option<String>) -> CmdResult<Option<String>> {
    match value.as_deref().map(trim_blank).filter(|t| !t.is_empty()) {
        None => Ok(None),
        Some(t) if molecp_core::models::is_valid_alias(t) => Ok(Some(t.to_owned())),
        Some(t) => Err(format!("Team “{t}” may only contain letters, digits, “.”, “_” and “-”")),
    }
}

/// Parses the (possibly edited) blocks; a broken block is reported per index instead of failing the whole import.
fn parse_blocks(blocks: &[String]) -> Vec<Result<connections::Connection, String>> {
    blocks
        .iter()
        .map(|b| {
            if b.len() > 256 * 1024 {
                return Err("The block is too large".to_owned());
            }
            connections::parse_block(b).map_err(|e| e.to_string())
        })
        .collect()
}

/// Native open panel; the file is parsed and checked here (either format), the review happens in the dialog.
#[tauri::command]
pub async fn connections_import_pick(app: AppHandle) -> CmdResult<ImportPick> {
    blocking(app, |core, _| {
        let Some(path) = panels::pick_file(core, "Import connections", None, Some(("YAML", &["yaml", "yml"]))) else {
            return Ok(ImportPick::Cancelled);
        };
        let size = std::fs::metadata(&path)
            .map_err(|e| format!("{}: {e}", tilde(&path)))?
            .len();
        if size > MAX_FILE_SIZE {
            return Err(format!("{} is too large for a connections file", tilde(&path)));
        }
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", tilde(&path)))?;
        let file = parse_import(&text)?;
        Ok(ImportPick::Picked {
            file_name: file_name(&path),
            scope: file.scope.as_str().to_owned(),
            team: file.team.clone(),
            blocks: file.connections.iter().map(connections::render_block).collect(),
        })
    })
    .await
}

/// A connections file, references not checked yet (a jump host may already be in the app).
fn parse_import(text: &str) -> CmdResult<ConnectionsFile> {
    connections::parse(text).map_err(|e| e.to_string())
}

/// What the import would do with the current drafts – recomputed after every block edit.
#[tauri::command]
pub async fn connections_import_review(
    drafts: Vec<ConnectionDraft>,
    scope: String,
    team: Option<String>,
    blocks: Vec<String>,
) -> CmdResult<Vec<ReviewEntry>> {
    let scope = file_scope(&scope)?;
    let team = team_name(team)?;
    let local = drafts::to_file(&drafts);
    let parsed = parse_blocks(&blocks);
    let incoming = ConnectionsFile {
        scope,
        team,
        connections: parsed.iter().filter_map(|p| p.as_ref().ok().cloned()).collect(),
    };
    let mut review = sharing::review(&local, &incoming).into_iter();
    Ok(parsed
        .iter()
        .enumerate()
        .map(|(index, p)| {
            if let Err(e) = p {
                return ReviewEntry {
                    index,
                    name: format!("Connection {}", index + 1),
                    action: "invalid",
                    local: None,
                    changes: Vec::new(),
                    risks: Vec::new(),
                    problems: vec![e.clone()],
                    kept: Vec::new(),
                    same_server: None,
                    undoes_merge: None,
                };
            }
            let item = review.next();
            let (action, local, changes) = match item.as_ref().map(|i| &i.action) {
                Some(ImportAction::New) | None => ("new", None, Vec::new()),
                Some(ImportAction::Unchanged) => ("unchanged", None, Vec::new()),
                Some(ImportAction::MissingParent) => ("missingParent", None, Vec::new()),
                Some(ImportAction::Merged { local }) => ("merged", Some(local.clone()), Vec::new()),
                Some(ImportAction::Update { local, changes }) => ("update", Some(local.clone()), changes.clone()),
            };
            ReviewEntry {
                index,
                name: item.as_ref().map(|i| i.name.clone()).unwrap_or_default(),
                action,
                local,
                changes,
                risks: item.as_ref().map(|i| i.risks.clone()).unwrap_or_default(),
                same_server: item.as_ref().and_then(|i| i.same_server.clone()),
                undoes_merge: item.as_ref().and_then(|i| i.undoes_merge.clone()),
                kept: item.as_ref().map(|i| i.kept.clone()).unwrap_or_default(),
                problems: item.map(|i| i.problems).unwrap_or_default(),
            }
        })
        .collect())
}

/// `import`, `skip`, `takeOver` per block.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DecisionInput {
    Import,
    Skip,
    TakeOver,
}

/// Merges the blocks into the drafts (the dialog saves them afterwards like any edit).
#[tauri::command]
pub async fn connections_import_apply(
    drafts: Vec<ConnectionDraft>,
    scope: String,
    team: Option<String>,
    blocks: Vec<String>,
    decisions: Vec<DecisionInput>,
) -> CmdResult<Vec<ConnectionDraft>> {
    let scope = file_scope(&scope)?;
    let team = team_name(team)?;
    if decisions.len() != blocks.len() {
        return Err("Every connection needs a decision".into());
    }
    let mut incoming = ConnectionsFile {
        scope,
        team,
        connections: Vec::new(),
    };
    let mut chosen = Vec::new();
    for (block, decision) in parse_blocks(&blocks).into_iter().zip(decisions) {
        let decision = match decision {
            DecisionInput::Skip => continue,
            DecisionInput::Import => Decision::Import,
            DecisionInput::TakeOver => Decision::TakeOver,
        };
        incoming
            .connections
            .push(block.map_err(|e| format!("Not imported: {e}"))?);
        chosen.push(decision);
    }
    let local = drafts::to_file(&drafts);
    let merged = sharing::merge(&local, &incoming, &chosen);
    // keep draft ids / original names of the connections that were there before, so renames still apply
    Ok(merged
        .connections
        .iter()
        .map(|c| {
            let mut d = ConnectionDraft::from_connection(c);
            if let Some(old) = drafts
                .iter()
                .find(|o| (!c.id.is_empty() && o.uid == c.id) || o.aliases().first() == Some(&c.name()))
            {
                d.id.clone_from(&old.id);
                d.original_name.clone_from(&old.original_name);
            } else {
                d.original_name = None;
            }
            d
        })
        .collect())
}

/// A connection an AI assistant proposed, opened in the editor (ADR 0065) – merged into the drafts like an import.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalDraft {
    pub drafts: Vec<ConnectionDraft>,
    /// Draft id of the proposed connection (selected).
    pub selected: String,
    pub name: String,
}

/// Takes the connection the "Open in Editor…" button of a proposal left (once): it replaces the draft with the same
/// id or is added. Not saved – the user edits and saves it like any change. `None` = nothing waiting.
#[tauri::command]
pub async fn connections_proposal_take(
    app: AppHandle,
    drafts: Vec<ConnectionDraft>,
) -> CmdResult<Option<ProposalDraft>> {
    blocking(app, move |core, _| {
        let Some(block) = core.dialogs.take_proposal_draft() else {
            return Ok(None);
        };
        let Some(Ok(connection)) = parse_blocks(&[block]).pop() else {
            return Err("The proposed connection could not be read.".into());
        };
        let mut drafts = drafts;
        let mut draft = ConnectionDraft::from_connection(&connection);
        let selected = if let Some(old) = drafts
            .iter_mut()
            .find(|d| !connection.id.is_empty() && d.uid == connection.id)
        {
            draft.id.clone_from(&old.id);
            draft.original_name.clone_from(&old.original_name);
            *old = draft;
            old.id.clone()
        } else {
            draft.original_name = None;
            let id = draft.id.clone();
            drafts.push(draft);
            id
        };
        Ok(Some(ProposalDraft {
            drafts,
            selected,
            name: connection.name().to_owned(),
        }))
    })
    .await
}

/// Export of saved connections: Team / Personal / Complete with the file name `connections_<scope>[_<suffix>].yaml`
/// (native save panel). `team` = the team chosen in the dialog: a team export then takes only that team's modules
/// and names it in the file's `team:` header (ADR 0063). `None` = cancelled.
#[tauri::command]
pub async fn connections_export(
    app: AppHandle,
    ids: Vec<String>,
    scope: String,
    suffix: String,
    team: Option<String>,
) -> CmdResult<Option<String>> {
    let scope = file_scope(&scope)?;
    let suffix = trim_blank(&suffix).to_owned();
    if has_control_characters(&suffix) || suffix.len() > 64 {
        return Err("The name suffix must be a short single line".into());
    }
    let for_team = team_name(team)?.filter(|_| scope == FileScope::Team);
    blocking(app, move |core, _| {
        let catalog = core.catalog();
        let selected: HashSet<String> = ids.into_iter().collect();
        let header = for_team
            .clone()
            .or_else(|| (scope != FileScope::Complete && !suffix.is_empty()).then(|| suffix.clone()));
        let file = sharing::export(&catalog.file.connections, &selected, scope, header, for_team.as_deref());
        if file.connections.is_empty() {
            return Err(match scope {
                FileScope::Personal => "The selection has no personal connections or modules.".to_owned(),
                FileScope::Team => match &for_team {
                    Some(t) => format!("The selection has no modules for team {t}."),
                    None => "The selection has no team connections.".to_owned(),
                },
                FileScope::Complete => "Select at least one connection.".to_owned(),
            });
        }
        let text = connections::render(&file);
        connections::load(&text).map_err(|e| format!("Not exported: {e}"))?;
        let name = sharing::file_name(scope, &suffix);
        let Some(path) = panels::save_file(core, "Export connections", &name, ("YAML", &["yaml"])) else {
            return Ok(None);
        };
        molecp_platform::fs::write_private(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", tilde(&path)))?;
        Ok(Some(tilde(&path)))
    })
    .await
}

/// Native panel in `~/.ssh`; returns a `~/…` path.
#[tauri::command]
pub async fn choose_key_file(app: AppHandle) -> CmdResult<Option<String>> {
    blocking(app, |core, _| {
        let dir = molecp_platform::paths::ssh_dir();
        Ok(panels::pick_file(core, "Choose a key file", Some(&dir), None).map(|p| tilde(&p)))
    })
    .await
}

/// Keys in `~/.ssh` (file names with a `.pub` next to them) – only on the user's click "Show keys in ~/.ssh"
/// (ADR 0055): no payload lists them, the folder is read every time anew.
#[tauri::command]
pub async fn list_ssh_keys(app: AppHandle) -> CmdResult<Vec<String>> {
    blocking(app, |_, _| {
        Ok(molecp_engine::ssh_state::private_keys(
            &molecp_platform::paths::ssh_dir(),
        ))
    })
    .await
}

/// Folder of a `folder` module (ADR 0037) or a mount point (`purpose: "mount"`): native panel, `~/…` path. The
/// purpose only picks a fixed title – no text of the frontend reaches the panel.
#[tauri::command]
pub async fn choose_folder(app: AppHandle, purpose: Option<String>) -> CmdResult<Option<String>> {
    let title = match purpose.as_deref() {
        Some("mount") => "Mount point",
        _ => "Folder for AI assistants",
    };
    blocking(app, move |core, _| {
        Ok(panels::pick_folder(core, title, Some(&molecp_platform::paths::home())).map(|p| tilde(&p)))
    })
    .await
}

/// A `SQLite` file on this computer for a database module of a connection without host (ADR 0052).
#[tauri::command]
pub async fn choose_database_file(app: AppHandle) -> CmdResult<Option<String>> {
    blocking(app, |core, _| {
        Ok(panels::pick_file(
            core,
            "SQLite database file",
            Some(&molecp_platform::paths::home()),
            None,
        )
        .map(|p| tilde(&p)))
    })
    .await
}

/// "Test Login" with the values of a draft (also unsaved). Progress: engine status `login-test:<draftId>`.
#[tauri::command]
pub async fn login_test_start(app: AppHandle, draft: ConnectionDraft, drafts: Vec<ConnectionDraft>) -> CmdResult<()> {
    check_id(&draft.id, "draft")?;
    let Some(entry) = draft.to_entry() else {
        return Err("Only connections with an SSH host can be tested".into());
    };
    blocking(app, move |core, state| {
        let catalog = core.catalog();
        let settings = core.settings();
        let view = View::new(&catalog, &settings);
        let options = view.global_options(&view.user());
        locked(&state.tests).insert(draft.id.clone(), (draft.pinned(), draft.mount_pinned()));
        let all: Vec<ServerEntry> = drafts.iter().filter_map(ConnectionDraft::to_entry).collect();
        // the engine checks `unsafe_value_problem` of the server and the jump hosts before running anything
        core.engine.test_login(&draft.id, entry, all, options);
        Ok(())
    })
    .await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginTestView {
    #[serde(flatten)]
    pub result: LoginTestResult,
    pub pinned: Vec<String>,
    pub sftp_pinned: Vec<String>,
}

#[tauri::command]
pub async fn login_test_result(app: AppHandle, draft_id: String) -> CmdResult<LoginTestView> {
    check_id(&draft_id, "draft")?;
    blocking(app, move |core, state| {
        let (pinned, sftp_pinned) = locked(&state.tests).get(&draft_id).cloned().unwrap_or_default();
        Ok(LoginTestView {
            result: core.engine.login_test_result(&draft_id),
            pinned,
            sftp_pinned,
        })
    })
    .await
}

/// Any login test of this app run still running (the PIN retry check waits for it).
pub fn tests_running(core: &AppCore, state: &super::ServersState) -> bool {
    locked(&state.tests)
        .keys()
        .any(|k| core.engine.login_test_result(k).running.is_some())
}

// MARK: database logins

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseLoginInput {
    pub id: Option<String>,
    pub name: String,
    pub user: String,
    pub database: String,
}

fn single_line(value: &str, field: &str) -> CmdResult<String> {
    let value = trim_blank(value);
    if has_control_characters(value) || value.len() > 256 {
        return Err(format!("{field} must be a single line"));
    }
    Ok(value.to_owned())
}

/// Adds or updates a login. `password` None = unchanged, "" = remove the saved one. Never returned.
#[tauri::command]
pub async fn database_login_save(
    app: AppHandle,
    login: DatabaseLoginInput,
    password: Option<String>,
    assign_to: Option<String>,
) -> CmdResult<DatabaseLogin> {
    blocking(app, move |core, _| {
        let empty =
            molecp_data::logins::empty_user_of(core.data.app.as_ref(), login.id.as_deref(), assign_to.as_deref());
        let user = molecp_data::logins::checked_user(&single_line(&login.user, "User")?, empty)?;
        let name = single_line(&login.name, "Name")?;
        let database = single_line(&login.database, "Database")?;
        let settings = core.settings();
        let saved = match &login.id {
            Some(id) => {
                let mut existing = settings
                    .database_logins
                    .iter()
                    .find(|l| &l.id == id)
                    .cloned()
                    .ok_or_else(|| "This login no longer exists".to_owned())?;
                existing.name = name;
                existing.user = user;
                existing.database = database;
                existing
            }
            None => molecp_data::logins::new_login(&name, &user, &database),
        };
        if let Some(server) = &assign_to
            && !has_database(core, server)
        {
            return Err(format!("Unknown database server “{server}”"));
        }
        let logins = molecp_data::logins::Logins {
            app: core.data.app.as_ref(),
            secrets: core.data.secrets.as_ref(),
        };
        let password = password.map(Secret::new);
        logins.save(&saved, password.as_ref());
        if let Some(server) = &assign_to {
            logins.assign(Some(&saved.id), server);
        }
        // the table lists of every database using the login are read again (the access may differ now)
        for source in molecp_data::logins::servers_using(&core.settings(), &saved.id) {
            refresh_catalog(core, &source);
        }
        Ok(saved)
    })
    .await
}

/// "Test Login" of the login window (ADR 0077): tries the typed values without saving them. `password` None = the
/// saved one of `login.id`.
#[derive(Debug, Clone, Serialize)]
pub struct DatabaseLoginTest {
    /// `ok`, `rejected` (the database refused the login) or `failed` (the login could not be tried)
    pub outcome: &'static str,
    pub text: String,
}

#[tauri::command]
pub async fn database_login_test(
    app: AppHandle,
    server: String,
    login: DatabaseLoginInput,
    password: Option<String>,
) -> CmdResult<DatabaseLoginTest> {
    use molecp_data::db::{self, LoginTest};
    use molecp_ssh::secrets::StoredSecret;
    let password = password.map(Secret::new);
    check_id(&server, "server")?;
    blocking(app, move |core, _| {
        let info = core.data.app.as_ref();
        let (entry, source) =
            db::find_source(info, &server).ok_or_else(|| format!("Unknown database server “{server}”"))?;
        let empty = molecp_data::logins::empty_user(source.engine);
        let user = molecp_data::logins::checked_user(&single_line(&login.user, "User")?, empty)?;
        let database = single_line(&login.database, "Database")?;
        let password = match (password, &login.id) {
            (Some(typed), _) => Some(typed),
            (None, None) => None,
            (None, Some(id)) => {
                let settings = core.settings();
                let saved = settings
                    .database_logins
                    .iter()
                    .find(|l| &l.id == id)
                    .ok_or_else(|| "This login no longer exists".to_owned())?;
                match core.data.secrets.stored_secret(&saved.secret_account(), true) {
                    StoredSecret::Found(value) => Some(value),
                    StoredSecret::NotSaved => None,
                    StoredSecret::Locked | StoredSecret::Unreadable => {
                        return Err("The saved password could not be read – unlock MoleCP, then test again".to_owned());
                    }
                }
            }
        };
        info.note_user(&source.tunnel);
        Ok(
            match db::test_login(info, &entry, &source, &user, password, &database) {
                LoginTest::Works => DatabaseLoginTest {
                    outcome: "ok",
                    text: "The database accepted the login.".to_owned(),
                },
                LoginTest::Rejected(text) => DatabaseLoginTest {
                    outcome: "rejected",
                    text,
                },
                LoginTest::Failed(text) => DatabaseLoginTest {
                    outcome: "failed",
                    text,
                },
            },
        )
    })
    .await
}

#[tauri::command]
pub async fn database_login_delete(app: AppHandle, id: String) -> CmdResult<()> {
    check_id(&id, "login")?;
    blocking(app, move |core, _| {
        let logins = molecp_data::logins::Logins {
            app: core.data.app.as_ref(),
            secrets: core.data.secrets.as_ref(),
        };
        let used_by = molecp_data::logins::servers_using(&core.settings(), &id);
        logins.delete(&id);
        for source in used_by {
            refresh_catalog(core, &source);
        }
        Ok(())
    })
    .await
}

/// Database source id (ADR 0031) of a server in connections.yaml.
fn has_database(core: &AppCore, source: &str) -> bool {
    core.catalog()
        .server(source_server_id(source))
        .is_some_and(|s| s.database_source(source).is_some())
}

/// Collects a database's table list again after its login changed (the user acted – may unlock the secret store).
fn refresh_catalog(core: &AppCore, source: &str) {
    core.data.updater.login_changed(source);
    core.data
        .updater
        .update_source(core.data.app.as_ref(), core.data.secrets.as_ref(), source, true, true);
}

/// `server`: database source id (ADR 0031); `login` None = the SSH user without password.
#[tauri::command]
pub async fn database_login_assign(app: AppHandle, server: String, login: Option<String>) -> CmdResult<()> {
    check_id(&server, "server")?;
    blocking(app, move |core, _| {
        if !has_database(core, &server) {
            return Err(format!("Unknown database server “{server}”"));
        }
        if let Some(id) = &login
            && !core.settings().database_logins.iter().any(|l| &l.id == id)
        {
            return Err("This login no longer exists".to_owned());
        }
        let logins = molecp_data::logins::Logins {
            app: core.data.app.as_ref(),
            secrets: core.data.secrets.as_ref(),
        };
        logins.assign(login.as_deref(), &server);
        refresh_catalog(core, &server);
        Ok(())
    })
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use molecp_engine::settings::FavoriteGroup;

    #[test]
    fn renames_follow_selections() {
        let mut s = Settings::default();
        s.selected_servers.insert("old".into());
        s.connect_servers.extend(["old".to_owned(), "keep".to_owned()]);
        s.favorite_groups.push(FavoriteGroup {
            id: "g".into(),
            name: "G".into(),
            server_ids: vec!["old".into()],
            ..FavoriteGroup::default()
        });
        s.database_login_assignments.insert("old".into(), "L".into());
        let renames = BTreeMap::from([("old".to_owned(), "new".to_owned())]);
        apply_renames(&mut s, &renames);
        assert!(s.selected_servers.contains("new") && !s.selected_servers.contains("old"));
        assert!(s.connect_servers.contains("keep") && s.connect_servers.contains("new"));
        assert_eq!(s.favorite_groups[0].server_ids, vec!["new".to_owned()]);
        assert_eq!(s.database_login_assignments.get("new").map(String::as_str), Some("L"));
    }
}
