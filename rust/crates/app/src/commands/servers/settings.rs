//! Settings window: settings apply immediately, derived status, native path panels,
//! MCP client setup, requirements, PIN retries.

use std::path::{Path, PathBuf};
use std::time::Duration;

use molecp_catalog::ai_access::AskMode;
use molecp_core::models::DatabaseEngine;
use molecp_data::registration::{self, Client, Setup, Status};
use molecp_engine::events::Event;
use molecp_engine::servers::View;
use molecp_engine::settings::Settings;
use molecp_platform::autostart::{self, AutostartStatus, LaunchTarget};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tauri::{AppHandle, Emitter as _, Manager as _};

use super::pin_retries::{self, PinRetries};
use super::requirements::{self, Requirement};
use super::{CmdResult, ServersState, blocking, copy_to_clipboard, locked, mcp_binary, panels, tilde};
use crate::core::AppCore;

// MARK: settings_get / settings_patch

#[tauri::command]
pub async fn settings_get(app: AppHandle) -> CmdResult<Settings> {
    blocking(app, |core, _| Ok(core.settings())).await
}

/// Fields that are file paths or single-line values (no control characters – they end up in argv / configs).
const SINGLE_LINE_FIELDS: [&str; 11] = [
    "mountBase",
    "sshfsPath",
    "sshfsOptions",
    "mysqlPath",
    "psqlPath",
    "clickhousePath",
    "sqlitePath",
    "mongoshPath",
    "redisCliPath",
    "terminalApp",
    "glossaryPath",
];

/// Merges a partial settings object from the web view: top-level keys replace, `ui` keys are merged (`null` removes
/// one). Unknown keys are ignored by the settings model; invalid values are rejected as a whole.
pub fn merge_patch(current: &Settings, patch: &Value) -> CmdResult<Settings> {
    let Value::Object(patch) = patch else {
        return Err("Invalid settings change".to_owned());
    };
    let Ok(Value::Object(mut merged)) = serde_json::to_value(current) else {
        return Err("Settings could not be read".to_owned());
    };
    for (key, value) in patch {
        if key == "glossaryExtraPaths" {
            // only files the user picked in a native panel (AI Assistants → Glossary) – ADR 0044
            return Err("Glossary files are changed in MCP → Glossary".to_owned());
        }
        if key == "recentConnections" {
            // the panel's recent list follows what came up (ADR 0071) – only the app writes it
            return Err("The recent connections are kept by the app".to_owned());
        }
        if key == "aiBlocked" {
            return Err("Connections are blocked with “Block for AI Assistants”".to_owned());
        }
        if key == "ui" {
            let Value::Object(changes) = value else {
                return Err("Invalid UI state".to_owned());
            };
            let mut ui = match merged.remove("ui") {
                Some(Value::Object(map)) => map,
                _ => Map::new(),
            };
            for (k, v) in changes {
                if v.is_null() {
                    ui.remove(k);
                } else {
                    ui.insert(k.clone(), v.clone());
                }
            }
            merged.insert("ui".to_owned(), Value::Object(ui));
        } else {
            if SINGLE_LINE_FIELDS.contains(&key.as_str())
                && value.as_str().is_some_and(molecp_core::text::has_control_characters)
            {
                return Err(format!("{key} must be a single line"));
            }
            merged.insert(key.clone(), value.clone());
        }
    }
    let mut settings: Settings =
        serde_json::from_value(Value::Object(merged)).map_err(|e| format!("Invalid settings: {e}"))?;
    settings.secret_lock_minutes = settings.secret_lock_minutes.clamp(1, 240);
    settings.mcp_log_days = molecp_catalog::mcp_log::retention_days(settings.mcp_log_days);
    settings.query_history_days = molecp_sql::history::retention_days(settings.query_history_days);
    settings.glossary_gap_days = molecp_catalog::gaps::retention_days(settings.glossary_gap_days);
    let parallel = settings.mcp_parallel.limits();
    settings.mcp_parallel = molecp_engine::settings::McpParallel {
        enabled: parallel.enabled,
        overall: parallel.overall,
        per_server: parallel.per_server,
        max_calls: parallel.max_calls,
        wait_seconds: parallel.wait_seconds,
    };
    settings.remount_attempts = settings
        .remount_attempts
        .clamp(1, molecp_engine::mounts::MAX_REMOUNT_ATTEMPTS);
    settings.remount_pause_seconds = settings
        .remount_pause_seconds
        .clamp(1, molecp_engine::mounts::MAX_REMOUNT_PAUSE_SECONDS);
    settings.file_read_max_mb = settings
        .file_read_max_mb
        .clamp(1, molecp_core::connections::MAX_FILE_SIZE_MB);
    // Log modules (ADR 0062): the same ranges `molecp_data::logs::limits` applies.
    settings.log_max_transfer_mb = settings.log_max_transfer_mb.clamp(1, 10_000);
    settings.log_max_seconds = settings.log_max_seconds.clamp(5, 3600);
    settings.log_max_rows = settings.log_max_rows.clamp(1, 10_000);
    settings.log_max_answer_kb = settings.log_max_answer_kb.clamp(16, 4096);
    settings.log_max_grid_rows = settings.log_max_grid_rows.clamp(100, 50_000);
    settings.panel.recent = settings
        .panel
        .recent
        .min(molecp_engine::settings::PanelSettings::MAX_RECENT);
    settings.panel.hotkey = settings.panel.hotkey.trim().to_owned();
    crate::hotkey::parse(&settings.panel.hotkey)?;
    validate_identities(&settings)?;
    Ok(settings)
}

/// SSH identities end up in `connections.conf` (`User`, `IdentityFile`) – reject what would break a config line or
/// look like an option, instead of fixing it up (ADR 0030).
pub fn validate_identities(settings: &Settings) -> CmdResult<()> {
    let mut ids = std::collections::BTreeSet::new();
    for identity in &settings.ssh_identities {
        let label = identity.title();
        if identity.id.is_empty()
            || identity.id.len() > 64
            || !identity
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            || !ids.insert(identity.id.as_str())
        {
            return Err(format!("Identity “{label}”: invalid id"));
        }
        for (field, value) in [
            ("name", &identity.name),
            ("user", &identity.user),
            ("key", &identity.key),
        ] {
            if molecp_core::text::has_control_characters(value) {
                return Err(format!("Identity “{label}”: the {field} must be a single line"));
            }
        }
        let user = identity.user_trimmed();
        if user.chars().any(char::is_whitespace) || user.starts_with('-') {
            return Err(format!(
                "Identity “{label}”: the user must not contain spaces or start with “-”"
            ));
        }
        if molecp_core::text::trim_blank(&identity.key).starts_with('-') {
            return Err(format!("Identity “{label}”: the key path must not start with “-”"));
        }
    }
    if !settings.ssh_identities.is_empty()
        && !settings.default_identity.is_empty()
        && !ids.contains(settings.default_identity.as_str())
    {
        return Err("The default identity does not exist".to_owned());
    }
    Ok(())
}

/// What to start at login: the `.app` bundle on macOS, the AppImage or the binary elsewhere – there with
/// `--autostart`, so a start at login never brings up the window of an app that runs already (ADR 0064 addendum
/// 2026-12-24).
pub fn launch_target() -> Option<LaunchTarget> {
    launch_target_with(&[crate::instance::AUTOSTART_ARGUMENT])
}

fn launch_target_with(arguments: &[&str]) -> Option<LaunchTarget> {
    let program = |path: PathBuf| LaunchTarget::Program {
        path,
        args: arguments.iter().map(|a| (*a).to_owned()).collect(),
    };
    if let Some(appimage) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) {
        return Some(program(PathBuf::from(appimage)));
    }
    let exe = std::env::current_exe().ok()?;
    if let Some(bundle) = exe
        .ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
    {
        return Some(LaunchTarget::AppBundle(bundle.to_owned()));
    }
    Some(program(exe))
}

/// Login items written before 2026-12-24 have no `--autostart`: rewritten once, and only when the entry is exactly the
/// one this app wrote – anything else (removed, changed, another location) stays as it is.
fn upgrade_login_item() {
    let (Some(former), Some(target)) = (launch_target_with(&[]), launch_target()) else {
        return;
    };
    if former != target
        && matches!(autostart::status(&former), Ok(AutostartStatus::Enabled))
        && let Err(e) = autostart::apply(true, &target)
    {
        eprintln!("the login item could not be updated: {e}");
    }
}

/// First start: writes the login item of the default "Open at login" (on) once – before, it was written only when the
/// setting was toggled, so new users never got it. Never for a user who switched it off, and only once
/// (`launchAtLoginApplied`): a login item removed outside the app stays removed. A failure is retried at the next
/// start. Debug builds skip it – they would register the build folder's binary as the login item.
pub fn apply_login_item_default(core: &AppCore) {
    if cfg!(debug_assertions) {
        return;
    }
    if !core.settings().login_item_pending() {
        upgrade_login_item();
        return;
    }
    let Some(target) = launch_target() else {
        return;
    };
    match autostart::apply(true, &target) {
        Ok(()) => {
            core.update_settings(|s| s.launch_at_login_applied = true);
        }
        Err(e) => eprintln!("open at login could not be registered: {e}"),
    }
}

fn alert(core: &AppCore, title: &str, message: &str) {
    let _ = core.app.emit(
        "engine",
        Event::Alert {
            title: title.to_owned(),
            message: message.to_owned(),
        },
    );
}

/// How often AI assistants ask (ADR 0076): Access page, setup, panel and tray. Access of a running task stays until it
/// ends.
pub fn set_ask_mode(core: &AppCore, mode: AskMode) {
    core.update_settings(|s| s.ai_ask_mode = mode);
    core.access.requests.sync(mode);
    let _ = core.app.emit("engine", Event::StateChanged);
}

/// Applied immediately; side effects: login item, connections.yaml path, MCP control socket on/off. Lock settings reach `Auth` through
/// `AppCore::update_settings`.
#[tauri::command]
pub async fn settings_patch(app: AppHandle, patch: Value) -> CmdResult<Settings> {
    let handle = app.clone();
    blocking(app, move |core, _| {
        let before = core.settings();
        let mut error = None;
        let after = core.update_settings(|s| match merge_patch(s, &patch) {
            Ok(next) => *s = next,
            Err(e) => error = Some(e),
        });
        if let Some(e) = error {
            return Err(e);
        }
        if before.launch_at_login != after.launch_at_login {
            match launch_target().map(|t| autostart::apply(after.launch_at_login, &t)) {
                Some(Ok(())) => {
                    core.update_settings(|s| s.launch_at_login_applied = true);
                }
                Some(Err(e)) => alert(core, "Open at login", &e.to_string()),
                None => alert(core, "Open at login", "The app's location could not be determined."),
            }
        }
        if before.appearance != after.appearance {
            crate::commands::apply_appearance(&handle, after.appearance);
        }
        if before.update_check != after.update_check {
            if after.update_check {
                core.app_update.request();
            } else {
                core.app_update.clear();
            }
        }
        if before.monitor_enabled != after.monitor_enabled || before.monitor_mcp != after.monitor_mcp {
            // the scheduler starts the due checks at once; the tab and the panel follow the event
            core.monitor.wake();
            let _ = core.app.emit("monitor", core.monitor.view());
        }
        if before.panel.hotkey != after.panel.hotkey
            && let Err(e) = crate::hotkey::apply(&handle, &after.panel.hotkey)
        {
            // registered elsewhere already: the setting stays, the user sees why it does nothing
            alert(core, "Menu bar panel shortcut", &e);
        }
        if before.ai_ask_mode != after.ai_ask_mode {
            set_ask_mode(core, after.ai_ask_mode);
        }
        if before.mcp_log_days != after.mcp_log_days {
            core.mcp_log.rotate(after.mcp_log_days);
        }
        if before.query_history != after.query_history || before.query_history_days != after.query_history_days {
            // off removes the file (the setting says so); fewer days apply at once
            if let Err(e) = core.query_history.apply(after.query_history, after.query_history_days) {
                alert(core, "Query history", &e);
            }
        }
        if before.glossary_gaps != after.glossary_gaps || before.glossary_gap_days != after.glossary_gap_days {
            // like the query history: off removes the file, fewer days apply at once
            if let Err(e) = core.glossary_gaps.apply(after.glossary_gaps, after.glossary_gap_days) {
                alert(core, "Glossary", &e);
            }
        }
        if before.mcp_enabled != after.mcp_enabled
            && let Err(e) = core.set_control(after.mcp_enabled)
        {
            alert(core, "AI assistant access", &e);
        }
        Ok(after)
    })
    .await
}

// MARK: settings_status

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum McpRegistration {
    Registered,
    Outdated,
    Missing,
}

impl From<Status> for McpRegistration {
    fn from(s: Status) -> Self {
        match s {
            Status::Registered => Self::Registered,
            Status::Outdated => Self::Outdated,
            Status::Missing => Self::Missing,
        }
    }
}

/// One AI client in AI Assistants → Access and the setup wizard (`registration::Client`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpClientRow {
    pub id: &'static str,
    pub name: &'static str,
    /// "command" (copy a command) | "link" (install link) | "file" (the app adds the entry on click)
    pub setup: &'static str,
    pub installed: bool,
    pub status: McpRegistration,
    /// The command to run for "command" clients.
    pub command: Option<String>,
    /// The file that holds the entry (`~` form).
    pub config: String,
    /// Outcome of the last "Add to …".
    pub message: Option<String>,
    /// Waiting for the client to quit (Claude Desktop).
    pub pending: bool,
    /// Our entry for adding it by hand (a file with comments is not rewritten).
    pub entry: String,
    pub hint: Option<&'static str>,
    /// The client can tell when a task ends (ADR 0076); set up = its hooks are there too.
    pub reports_tasks: bool,
    /// What the user has to do for that in the client.
    pub task_note: Option<&'static str>,
}

fn client_rows(state: &ServersState, binary: &str) -> Vec<McpClientRow> {
    let messages = locked(&state.client_messages).clone();
    let desktop = locked(&state.claude_desktop);
    Client::ALL
        .into_iter()
        .map(|c| {
            let installed = c.installed();
            let status = if installed { c.status(binary) } else { Status::Missing };
            McpClientRow {
                id: c.id(),
                name: c.name(),
                setup: match c.setup() {
                    Setup::Command => "command",
                    Setup::Link => "link",
                    Setup::EditFile => "file",
                },
                installed,
                status: status.into(),
                command: if installed { c.command(binary) } else { None },
                config: tilde(&c.config()),
                message: if c == Client::ClaudeDesktop {
                    desktop.message.clone()
                } else {
                    messages.get(c.id()).cloned()
                },
                pending: c == Client::ClaudeDesktop && desktop.pending,
                entry: c.entry_text(binary),
                hint: (c == Client::OpenCode).then_some(requirements::OPENCODE_HINT),
                reports_tasks: c.agent().is_some(),
                task_note: c.agent().and_then(molecp_data::task_hooks::Agent::note),
            }
        })
        .collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalChoice {
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    pub found: bool,
    pub install: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tools {
    pub sshfs: ToolStatus,
    pub mysql: ToolStatus,
    pub psql: ToolStatus,
    pub clickhouse: ToolStatus,
    pub sqlite: ToolStatus,
    pub mongosh: ToolStatus,
    pub redis: ToolStatus,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogStatus {
    pub summary: String,
    pub running: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlossaryStatus {
    pub count: usize,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpStatus {
    /// Every client of `registration::Client` (installed or not) – the UI shows the installed ones first.
    pub clients: Vec<McpClientRow>,
    pub name: &'static str,
    /// The command an assistant starts (`molecp-cli --mcp`) and our `mcpServers` entry – for assistants without a
    /// one-click setup.
    pub binary: String,
    pub manual_entry: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // the `SettingsStatus` shape of api.ts
pub struct SettingsStatus {
    pub user_error: Option<&'static str>,
    /// All identities with their usage.
    pub identities: Vec<IdentityStatus>,
    pub login_item_status: Option<String>,
    pub terminal_apps: Vec<TerminalChoice>,
    pub terminal_app_name: String,
    pub servers_path: Option<String>,
    pub has_saved_secrets: bool,
    pub security_key_required: bool,
    pub default_sshfs_options: &'static str,
    pub tools: Tools,
    pub has_postgres_servers: bool,
    /// A connection has a MySQL database module – Settings → Tools shows the mysql client then.
    pub has_mysql_servers: bool,
    /// A connection has a `ClickHouse` module (ADR 0052).
    pub has_clickhouse_servers: bool,
    /// A connection has a `MongoDB` / `Redis` module (ADR 0054).
    pub has_mongodb_servers: bool,
    pub has_redis_servers: bool,
    /// A `SQLite` module may read its copy on this computer (`local`, or `auto` as fallback) – Settings → Tools shows
    /// sqlite3 then (ADR 0052).
    pub has_local_sqlite: bool,
    /// A connection has a mount module – Settings → Network & Mounts is shown only then.
    pub has_mounts: bool,
    pub catalog: CatalogStatus,
    pub glossary: GlossaryStatus,
    pub mcp: McpStatus,
    pub requirements_missing: bool,
    /// Sources reviews waiting – the sidebar badge and the Sources page's section counts.
    pub reviews: super::reviews::ReviewsWaiting,
}

/// One SSH identity in Settings → Logins & Keychain (ADR 0030).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityStatus {
    #[serde(flatten)]
    pub identity: molecp_engine::settings::SshIdentity,
    pub is_default: bool,
    /// Servers whose login uses it, in file order (the popup groups them by group).
    pub used_by: Vec<IdentityUse>,
    pub key_warning: Option<&'static str>,
    pub security_key: bool,
}

/// A server that uses an identity.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityUse {
    pub id: String,
    pub name: String,
    pub group: String,
    /// Assigned in the personal settings (else it takes the default identity).
    pub assigned: bool,
}

fn identity_statuses(view: &View<'_>) -> Vec<IdentityStatus> {
    let default_id = view.settings.default_identity().map(|d| d.id);
    view.settings
        .ssh_identities
        .iter()
        .cloned()
        .map(|identity| {
            let key = identity.key_file();
            let used_by = view
                .identity_usage(&identity.id)
                .iter()
                .filter_map(|id| {
                    view.catalog.server(id).map(|s| IdentityUse {
                        id: s.id.clone(),
                        name: s.display_name(),
                        group: s.group.clone(),
                        assigned: view.settings.identity_assignments.contains_key(&s.id),
                    })
                })
                .collect();
            IdentityStatus {
                is_default: default_id.as_deref() == Some(identity.id.as_str()),
                used_by,
                key_warning: key
                    .as_deref()
                    .filter(|k| !molecp_platform::paths::expand_tilde(k).exists())
                    .map(|_| "File not found"),
                security_key: key
                    .as_deref()
                    .is_some_and(molecp_platform::fido::is_security_key_identity),
                identity,
            }
        })
        .collect()
}

/// Hint when "Open at login" is on but the entry is missing or points elsewhere.
fn login_item_status(settings: &Settings) -> Option<String> {
    if !settings.launch_at_login {
        return None;
    }
    let Some(target) = launch_target() else {
        return Some("The app's location could not be determined".to_owned());
    };
    match autostart::status(&target) {
        Ok(AutostartStatus::Enabled) => None,
        Ok(AutostartStatus::Disabled) => Some("Not registered yet – turn “Open at login” off and on again".to_owned()),
        Ok(AutostartStatus::Mismatch) => {
            Some("Registered for another app location – turn “Open at login” off and on again".to_owned())
        }
        Err(e) => Some(e.to_string()),
    }
}

fn requirements_context(core: &AppCore, state: &ServersState) -> requirements::Context {
    requirements::Context {
        mcp_binary: mcp_binary(),
        secret_store: !core.auth.is_memory_only(),
        client_messages: {
            let mut messages = locked(&state.client_messages).clone();
            if let Some(m) = locked(&state.claude_desktop).message.clone() {
                messages.insert(Client::ClaudeDesktop.id(), m);
            }
            messages
        },
    }
}

fn status(core: &AppCore, state: &ServersState) -> SettingsStatus {
    let catalog = core.catalog();
    let settings = core.settings();
    let view = View::new(&catalog, &settings);
    let identities = identity_statuses(&view);
    let terminals = molecp_platform::terminal::installed_terminals();
    let terminal_app_name = molecp_platform::terminal::terminal_by_id(&settings.terminal_app)
        .or_else(molecp_platform::terminal::default_terminal)
        .map_or_else(|| "Terminal".to_owned(), |t| t.name);
    let binary = mcp_binary();
    let glossary_paths =
        molecp_data::glossary_store::all_paths(settings.glossary_path.as_deref(), &settings.glossary_extra_paths);
    let ctx = requirements_context(core, state);
    let mysql_found = molecp_data::db::client_path(DatabaseEngine::Mysql, &settings.mysql_path).is_some();
    let psql_found = molecp_data::db::client_path(DatabaseEngine::Postgresql, &settings.psql_path).is_some();
    SettingsStatus {
        user_error: view.user_error(),
        security_key_required: identities
            .iter()
            .any(|i| i.security_key && (i.is_default || !i.used_by.is_empty())),
        identities,
        login_item_status: login_item_status(&settings),
        terminal_apps: terminals
            .iter()
            .map(|t| TerminalChoice {
                path: t.id(),
                name: t.name.clone(),
            })
            .collect(),
        terminal_app_name,
        servers_path: Some(tilde(&super::editor::store_path())),
        has_saved_secrets: core.auth.has_saved_secrets(),
        default_sshfs_options: molecp_engine::settings::default_sshfs_options_text(),
        tools: Tools {
            sshfs: ToolStatus {
                found: molecp_engine::config::Tools::sshfs(&settings.sshfs_path).is_some(),
                install: requirements::sshfs_install(),
            },
            mysql: ToolStatus {
                found: mysql_found,
                install: requirements::client_install(DatabaseEngine::Mysql),
            },
            psql: ToolStatus {
                found: psql_found,
                install: requirements::client_install(DatabaseEngine::Postgresql),
            },
            clickhouse: tool_status(&settings, DatabaseEngine::Clickhouse),
            sqlite: tool_status(&settings, DatabaseEngine::Sqlite),
            mongosh: tool_status(&settings, DatabaseEngine::Mongodb),
            redis: tool_status(&settings, DatabaseEngine::Redis),
        },
        has_postgres_servers: has_engine(&catalog, DatabaseEngine::Postgresql),
        has_mysql_servers: has_engine(&catalog, DatabaseEngine::Mysql),
        has_clickhouse_servers: has_engine(&catalog, DatabaseEngine::Clickhouse),
        has_mongodb_servers: has_engine(&catalog, DatabaseEngine::Mongodb),
        has_redis_servers: has_engine(&catalog, DatabaseEngine::Redis),
        has_local_sqlite: catalog.selectable().any(|s| {
            s.forwards.iter().any(|f| {
                f.sqlite
                    .is_some_and(|q| q.process != molecp_core::models::SqliteProcess::Server)
            })
        }),
        has_mounts: catalog.selectable().any(|s| s.sftp.is_some()),
        catalog: CatalogStatus {
            summary: core.updater.summary().text,
            running: core.updater.running().len(),
        },
        glossary: GlossaryStatus {
            count: glossary_paths
                .iter()
                .map(|p| molecp_data::glossary_store::load(p).map_or(0, |f| f.entries.len()))
                .sum(),
            path: match glossary_paths.as_slice() {
                [] => String::new(),
                [one] => tilde(one),
                [first, rest @ ..] => format!("{} and {} more", tilde(first), rest.len()),
            },
        },
        mcp: McpStatus {
            clients: client_rows(state, &binary),
            name: registration::NAME,
            manual_entry: registration::manual_entry_text(&binary),
            binary: binary.clone(),
        },
        requirements_missing: requirements::all(&catalog, &settings, &ctx)
            .iter()
            .any(|r| !r.installed && !r.ignored),
        reviews: super::reviews::waiting(core, &settings),
    }
}

fn tool_status(settings: &Settings, engine: DatabaseEngine) -> ToolStatus {
    ToolStatus {
        found: molecp_data::db::client_path(engine, settings.client_setting(engine)).is_some(),
        install: requirements::client_install(engine),
    }
}

/// Some connection has a database module of this engine (switched on or not – the settings tab is about setting up).
fn has_engine(catalog: &molecp_engine::servers::Catalog, engine: DatabaseEngine) -> bool {
    catalog
        .selectable()
        // MariaDB counts as MySQL: same client (ADR 0051)
        .any(|s| {
            s.forwards
                .iter()
                .any(|f| f.engine().is_some_and(|e| e.is_mysql() == engine.is_mysql()))
        })
}

#[tauri::command]
pub async fn settings_status(app: AppHandle) -> CmdResult<SettingsStatus> {
    blocking(app, |core, state| Ok(status(core, state))).await
}

// MARK: settings_choose_path

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PathField {
    SshfsPath,
    MysqlPath,
    PsqlPath,
    ClickhousePath,
    SqlitePath,
    MongoshPath,
    RedisCliPath,
    TerminalApp,
    MountBase,
}

fn bin_dir(mac: &str) -> PathBuf {
    PathBuf::from(if cfg!(target_os = "macos") { mac } else { "/usr/bin" })
}

/// Native panel for a path field; cancelled = settings unchanged.
#[tauri::command]
pub async fn settings_choose_path(app: AppHandle, field: PathField) -> CmdResult<Settings> {
    blocking(app, move |core, _| {
        let chosen = match field {
            PathField::SshfsPath => panels::pick_file(core, "Choose sshfs", Some(&bin_dir("/usr/local/bin")), None)
                .map(|p| p.to_string_lossy().into_owned()),
            PathField::MysqlPath
            | PathField::PsqlPath
            | PathField::ClickhousePath
            | PathField::SqlitePath
            | PathField::MongoshPath
            | PathField::RedisCliPath => {
                panels::pick_file(core, "Choose the client", Some(&bin_dir("/opt/homebrew/bin")), None)
                    .map(|p| p.to_string_lossy().into_owned())
            }
            PathField::TerminalApp => choose_terminal(core)?,
            PathField::MountBase => {
                panels::pick_folder(core, "Choose the mount folder", Some(&molecp_platform::paths::home()))
                    .map(|p| p.to_string_lossy().into_owned())
            }
        };
        let Some(value) = chosen else {
            return Ok(core.settings());
        };
        if molecp_core::text::has_control_characters(&value) {
            return Err("Paths with line breaks or control characters are not supported".to_owned());
        }
        Ok(core.update_settings(|s| {
            let slot = match field {
                PathField::SshfsPath => &mut s.sshfs_path,
                PathField::MysqlPath => &mut s.mysql_path,
                PathField::PsqlPath => &mut s.psql_path,
                PathField::ClickhousePath => &mut s.clickhouse_path,
                PathField::SqlitePath => &mut s.sqlite_path,
                PathField::MongoshPath => &mut s.mongosh_path,
                PathField::RedisCliPath => &mut s.redis_cli_path,
                PathField::TerminalApp => &mut s.terminal_app,
                PathField::MountBase => &mut s.mount_base,
            };
            slot.clone_from(&value);
        }))
    })
    .await
}

/// A terminal app the session code can start (only the known ones – `terminal_by_id`).
fn choose_terminal(core: &AppCore) -> CmdResult<Option<String>> {
    let mac = cfg!(target_os = "macos");
    let picked = if mac {
        panels::pick_file(
            core,
            "Choose a terminal app",
            Some(Path::new("/Applications")),
            Some(("Application", &["app"])),
        )
    } else {
        panels::pick_file(core, "Choose a terminal", Some(Path::new("/usr/bin")), None)
    };
    let Some(path) = picked else { return Ok(None) };
    let id = if mac {
        path.to_string_lossy().into_owned()
    } else {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    if molecp_platform::terminal::terminal_by_id(&id).is_none() {
        let known: Vec<String> = molecp_platform::terminal::installed_terminals()
            .into_iter()
            .map(|t| t.name)
            .collect();
        return Err(format!(
            "{} is not supported as terminal app. Installed and supported: {}",
            tilde(&path),
            if known.is_empty() {
                "none".to_owned()
            } else {
                known.join(", ")
            }
        ));
    }
    Ok(Some(id))
}

// MARK: login items, catalog, MCP

#[tauri::command]
pub async fn open_login_items(app: AppHandle) -> CmdResult<()> {
    blocking(app, |_, _| {
        if cfg!(target_os = "macos") {
            std::process::Command::new("/usr/bin/open")
                .arg("x-apple.systempreferences:com.apple.LoginItems-Settings.extension")
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("Could not open System Settings: {e}"))
        } else {
            // Linux: XDG autostart has no system dialog to open – the entry is managed by the toggle.
            Ok(())
        }
    })
    .await
}

/// AI Assistants → Access → "Update Now": every connected server, regardless of age (may ask to unlock a password).
#[tauri::command]
pub async fn catalog_update_all(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core, _| {
        if !core.settings().mcp_enabled {
            return Err("Access for AI assistants is off (AI Assistants → Access)".to_owned());
        }
        core.updater
            .update_all(core.data.app.as_ref(), core.data.secrets.as_ref());
        Ok(())
    })
    .await
}

fn write_claude_desktop(state: &ServersState, reopen: &str) {
    let result = registration::add_to_claude_desktop(&registration::claude_desktop_config(), &mcp_binary());
    let mut setup = locked(&state.claude_desktop);
    setup.pending = false;
    setup.message = Some(match result {
        Ok(()) => format!("Added – {reopen}, and the tools will appear in the chat."),
        Err(e) => format!("Could not add: {e}"),
    });
}

/// Claude Desktop rewrites its config from memory while it runs: write now, or as soon as it has quit (polled –
/// only the moment of writing depends on it, never a security decision).
fn setup_claude_desktop(core: &AppCore, state: &ServersState) -> CmdResult<()> {
    if !registration::claude_desktop_installed() {
        return Err("Claude Desktop is not installed".to_owned());
    }
    if !registration::claude_desktop_running() {
        write_claude_desktop(state, "open Claude");
        return Ok(());
    }
    {
        let mut setup = locked(&state.claude_desktop);
        if setup.pending {
            return Ok(());
        }
        setup.pending = true;
        setup.message =
            Some("Quit Claude – the entry is added as soon as Claude has quit. Then open it again.".to_owned());
    }
    let app = core.app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let Some(state) = app.try_state::<ServersState>() else {
                return;
            };
            if !locked(&state.claude_desktop).pending {
                return;
            }
            if !registration::claude_desktop_running() {
                write_claude_desktop(&state, "open Claude again");
                let _ = app.emit("engine", Event::StateChanged);
                return;
            }
        }
    });
    Ok(())
}

/// The hooks that report the end of a task belong to the setup (ADR 0076). `Some` = why they could not be added – the
/// tools work without them, access then ends after 30 minutes.
fn add_task_hook(client: Client, binary: &str) -> Option<String> {
    let agent = client.agent()?;
    molecp_data::task_hooks::set(agent, &agent.path(), binary, true)
        .err()
        .map(|e| format!("{} cannot report the end of a task yet: {e}", client.name()))
}

fn setup_client(core: &AppCore, state: &ServersState, client: Client) -> CmdResult<()> {
    if !client.installed() {
        return Err(format!("{} is not installed", client.name()));
    }
    let binary = mcp_binary();
    match client.setup() {
        Setup::Command => {
            let command = client
                .command(&binary)
                .ok_or_else(|| format!("{} has no setup command", client.name()))?;
            copy_to_clipboard(core, &command)
        }
        Setup::Link => {
            use tauri_plugin_opener::OpenerExt as _;
            if let Some(message) = add_task_hook(client, &binary) {
                locked(&state.client_messages).insert(client.id(), message);
            }
            if client.entries().status(&binary) == Status::Registered {
                return Ok(()); // only the hooks were missing
            }
            core.app
                .opener()
                .open_url(registration::cursor_install_url(&binary), None::<&str>)
                .map_err(|e| format!("Could not open {}: {e}", client.name()))
        }
        Setup::EditFile if client == Client::ClaudeDesktop => setup_claude_desktop(core, state),
        Setup::EditFile => {
            let format = client
                .format()
                .ok_or_else(|| format!("{} keeps no JSON config", client.name()))?;
            let added = if client.entries().status(&binary) == Status::Registered {
                Ok(()) // only the hooks are missing
            } else {
                registration::add_to_config(&client.config(), &binary, format)
            };
            let message = match added {
                Ok(()) => add_task_hook(client, &binary)
                    .unwrap_or_else(|| format!("Added – start {} again, and the tools will appear.", client.name())),
                Err(e) => format!("Could not add: {e}"),
            };
            locked(&state.client_messages).insert(client.id(), message);
            Ok(())
        }
    }
}

#[tauri::command]
pub async fn mcp_setup(app: AppHandle, client: String) -> CmdResult<()> {
    let client = Client::from_id(&client).ok_or_else(|| format!("Unknown AI client “{client}”"))?;
    blocking(app, move |core, state| {
        if !core.settings().mcp_enabled {
            return Err("Access for AI assistants is off (AI Assistants → Access)".to_owned());
        }
        setup_client(core, state, client)
    })
    .await
}

// MARK: requirements

#[tauri::command]
pub async fn requirements(app: AppHandle) -> CmdResult<Vec<Requirement>> {
    blocking(app, |core, state| {
        Ok(requirements::all(
            &core.catalog(),
            &core.settings(),
            &requirements_context(core, state),
        ))
    })
    .await
}

/// The item's button: set up the MCP client, otherwise copy the install command (never runs it).
#[tauri::command]
pub async fn requirement_action(app: AppHandle, id: String) -> CmdResult<()> {
    blocking(app, move |core, state| match id.as_str() {
        id if Client::from_id(id).is_some_and(|c| c.setup() != Setup::Command) => {
            setup_client(core, state, Client::from_id(id).ok_or("Unknown AI client")?)
        }
        _ => {
            let list = requirements::all(&core.catalog(), &core.settings(), &requirements_context(core, state));
            let command = list
                .into_iter()
                .find(|r| r.id == id)
                .and_then(|r| r.command)
                .ok_or_else(|| "Unknown requirement".to_owned())?;
            copy_to_clipboard(core, &command)
        }
    })
    .await
}

/// MoleCP → Requirements "Open Terminal": an empty terminal window to paste the copied command into – nothing runs.
#[tauri::command]
pub async fn requirement_terminal(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core, _state| {
        core.engine.open_shell_terminal();
        Ok(())
    })
    .await
}

// MARK: PIN retries

#[tauri::command]
pub async fn pin_retries(app: AppHandle) -> CmdResult<PinRetries> {
    blocking(app, |core, state| {
        let blocker = pin_retries::blocker(core, super::editor::tests_running(core, state));
        Ok(locked(&state.pins).view(blocker))
    })
    .await
}

/// `fido2-token -L` / `-I` (read-only) – only while no login runs; otherwise the blocker is returned.
#[tauri::command]
pub async fn pin_retries_check(app: AppHandle) -> CmdResult<PinRetries> {
    blocking(app, |core, state| {
        let blocker = pin_retries::blocker(core, super::editor::tests_running(core, state));
        let tool = pin_retries::tool();
        let (Some(tool), None) = (tool, &blocker) else {
            return Ok(locked(&state.pins).view(blocker));
        };
        {
            let mut pins = locked(&state.pins);
            if pins.checking {
                return Ok(pins.view(None));
            }
            pins.checking = true;
        }
        let result = pin_retries::check(&tool);
        let mut pins = locked(&state.pins);
        *pins = result;
        Ok(pins.view(None))
    })
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn patch_merges_ui_and_replaces_fields() {
        let mut current = Settings::default();
        current.ui.insert("mainTab".into(), json!("data"));
        current.ui.insert("old".into(), json!(1));
        let next = merge_patch(
            &current,
            &json!({"mountBase": "/m", "secretLockMinutes": 0, "ui": {"settingsTab": "ssh", "old": null},
                    "selectedServers": ["a"], "unknownKey": true}),
        )
        .unwrap();
        assert_eq!(next.mount_base, "/m");
        assert_eq!(next.secret_lock_minutes, 1);
        assert_eq!(next.ui.get("mainTab"), Some(&json!("data")));
        assert_eq!(next.ui.get("settingsTab"), Some(&json!("ssh")));
        assert!(!next.ui.contains_key("old"));
        assert!(next.selected_servers.contains("a"));
        assert_eq!(next.menu_bar_enabled, current.menu_bar_enabled);
    }

    #[test]
    fn patch_rejects_invalid_values() {
        let current = Settings::default();
        assert!(merge_patch(&current, &json!({"sshfsPath": "/x\n-o evil"})).is_err());
        assert!(merge_patch(&current, &json!({"menuBarEnabled": "yes"})).is_err());
        assert!(merge_patch(&current, &json!(["not", "an", "object"])).is_err());
        assert!(merge_patch(&current, &json!({"ui": 5})).is_err());
    }

    #[test]
    fn remount_settings_are_clamped() {
        let current = Settings::default();
        assert!(current.auto_remount);
        assert_eq!((current.remount_attempts, current.remount_pause_seconds), (10, 10));
        let next = merge_patch(&current, &json!({"remountAttempts": 0, "remountPauseSeconds": 99_999})).unwrap();
        assert_eq!((next.remount_attempts, next.remount_pause_seconds), (1, 3600));
        let next = merge_patch(&current, &json!({"remountAttempts": 5000, "remountPauseSeconds": 3})).unwrap();
        assert_eq!((next.remount_attempts, next.remount_pause_seconds), (1000, 3));
        assert!(merge_patch(&current, &json!({"remountAttempts": -1})).is_err());
        assert!(merge_patch(&current, &json!({"remountAttempts": 2.5})).is_err());
    }

    #[test]
    fn path_fields_parse() {
        let f: PathField = serde_json::from_value(json!("mountBase")).unwrap();
        assert_eq!(f, PathField::MountBase);
        assert_eq!(Client::from_id("claudeDesktop"), Some(Client::ClaudeDesktop));
        assert_eq!(Client::from_id("opencode"), Some(Client::OpenCode));
    }
}
