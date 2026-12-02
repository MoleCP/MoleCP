//! Servers → SSH Export (preview, errors, warnings, save): the user's
//! own `~/.ssh/conf.d/generated-servers.conf` from the servers ticked here (independent of the Connect selection,
//! ADR 0021).

use std::fmt::Write as _;

use molecp_core::models::{DatabaseEngine, ServerEntry};
use molecp_engine::servers::View;
use serde::Serialize;
use tauri::AppHandle;

use super::ssh_export::{self, ExportPaths, INCLUDE_LINE};
use super::{CmdResult, blocking, tilde};
use crate::core::AppCore;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyItem {
    pub title: String,
    pub value: String,
}

/// `ForwardView` in api.ts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardView {
    pub index: usize,
    pub label: String,
    pub target: String,
    pub default_port: Option<i64>,
    pub port_text: String,
    pub engine: Option<&'static str>,
    /// Database source id (ADR 0031) of a MySQL/PostgreSQL forward – key of its database login.
    pub source: Option<String>,
    pub copy_items: Vec<CopyItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportServer {
    pub id: String,
    pub display_name: String,
    pub group: String,
    pub host: String,
    pub proxy: Option<String>,
    pub selected: bool,
    pub forwards: Vec<ForwardView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub user: String,
    pub identity_file: String,
    pub add_keys_to_agent: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportState {
    pub servers: Vec<ExportServer>,
    pub groups: Vec<String>,
    pub preview: String,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub target: String,
    pub include_present: bool,
    pub include_line: &'static str,
    pub selected_count: usize,
    pub connect_selection_differs: bool,
    pub can_save: bool,
    pub summary: Summary,
    pub load_error: Option<String>,
}

/// Forwards of a server as the port fields show them (personal port, copy menu of database forwards).
pub fn forward_views(view: &View<'_>, server: &ServerEntry, has_saved_secrets: bool) -> Vec<ForwardView> {
    let settings = view.settings;
    // each database forward has its own login (ADR 0031)
    let sources = server.database_sources();
    let source_of = |index: usize| sources.iter().find(|s| s.forward == index);
    let login_of = |index: usize| {
        let id = settings.database_login_assignments.get(&source_of(index)?.id)?;
        settings.database_logins.iter().find(|l| &l.id == id)
    };
    let client = |engine: DatabaseEngine| {
        let configured = match engine {
            DatabaseEngine::Mysql => &settings.mysql_path,
            DatabaseEngine::Postgresql => &settings.psql_path,
        };
        molecp_data::db::client_path(engine, configured).map_or_else(
            || {
                if engine == DatabaseEngine::Mysql {
                    "mysql"
                } else {
                    "psql"
                }
                .to_owned()
            },
            |p| p.to_string_lossy().into_owned(),
        )
    };
    server
        .forwards
        .iter()
        .enumerate()
        .map(|(index, f)| {
            let port_text = match settings.port_overrides.get(&server.forward_key(index)) {
                Some(0) => String::new(),
                Some(port) => port.to_string(),
                None => f.port.map(|p| p.to_string()).unwrap_or_default(),
            };
            let copy_items = view
                .database_strings(server, index, login_of(index), has_saved_secrets, &client)
                .unwrap_or_default()
                .into_iter()
                .map(|(title, value)| CopyItem { title, value })
                .collect();
            ForwardView {
                index,
                label: f.label(),
                target: f.target.clone(),
                default_port: f.port,
                port_text,
                engine: f.engine().map(DatabaseEngine::as_str),
                source: source_of(index).map(|s| s.id.clone()),
                copy_items,
            }
        })
        .collect()
}

fn state(core: &AppCore, filter: &str) -> ExportState {
    let catalog = core.catalog();
    let settings = core.settings();
    let view = View::new(&catalog, &settings);
    let has_saved = core.auth.has_saved_secrets();
    let mut servers = Vec::new();
    let mut groups = Vec::new();
    for (group, list) in catalog.grouped(filter) {
        groups.push(group.clone());
        for s in list {
            servers.push(ExportServer {
                id: s.id.clone(),
                display_name: s.display_name(),
                group: group.clone(),
                host: s.host.clone(),
                proxy: s.proxy.clone(),
                selected: settings.selected_servers.contains(&s.id),
                forwards: forward_views(&view, s, has_saved),
            });
        }
    }
    let paths = ExportPaths::below(&molecp_platform::paths::home());
    let ssh = core.engine.ssh_state();
    let identity_exists = view
        .identity_file()
        .is_some_and(|f| molecp_platform::paths::expand_tilde(&f).exists());
    let foreign: Vec<(String, String)> = ssh
        .foreign_patterns
        .iter()
        .map(|p| (p.pattern.clone(), p.file.clone()))
        .collect();
    let errors = view.export_errors();
    let now = molecp_platform::time::local_timestamp(molecp_platform::time::unix_now());
    let user = view.user();
    let connect = &settings.connect_servers;
    ExportState {
        servers,
        groups,
        preview: view.export_config(&tilde(&paths.output), &now),
        warnings: view.export_warnings(identity_exists, &foreign),
        can_save: errors.is_empty() && catalog.load_error.is_none(),
        errors,
        target: tilde(&paths.output),
        include_present: ssh.include_present,
        include_line: INCLUDE_LINE,
        selected_count: catalog
            .selectable()
            .filter(|s| settings.selected_servers.contains(&s.id))
            .count(),
        connect_selection_differs: !connect.is_empty() && *connect != settings.selected_servers,
        summary: Summary {
            user,
            identity_file: view.identity_file().unwrap_or_else(|| "none".to_owned()),
            add_keys_to_agent: settings.default_identity().is_some_and(|i| i.adds_to_agent()),
        },
        load_error: catalog.load_error.clone(),
    }
}

#[tauri::command]
pub async fn export_state(app: AppHandle, filter: Option<String>) -> CmdResult<ExportState> {
    blocking(app, move |core, _| {
        Ok(state(core, filter.as_deref().unwrap_or_default()))
    })
    .await
}

#[tauri::command]
pub async fn set_export_selection(app: AppHandle, servers: Vec<String>, on: bool) -> CmdResult<()> {
    blocking(app, move |core, _| {
        let catalog = core.catalog();
        if let Some(unknown) = servers.iter().find(|id| !catalog.selectable().any(|s| &s.id == *id)) {
            return Err(format!("Unknown server “{unknown}”"));
        }
        core.update_settings(|s| {
            for id in &servers {
                if on {
                    s.selected_servers.insert(id.clone());
                } else {
                    s.selected_servers.remove(id);
                }
            }
        });
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn export_use_connect_servers(app: AppHandle) -> CmdResult<()> {
    blocking(app, |core, _| {
        core.update_settings(|s| s.selected_servers.clone_from(&s.connect_servers));
        Ok(())
    })
    .await
}

/// Writes the export and the Include – only on the user's click ("Save"). Returns the text of the "Saved" alert.
#[tauri::command]
pub async fn export_save(app: AppHandle) -> CmdResult<String> {
    blocking(app, |core, _| {
        let catalog = core.catalog();
        let settings = core.settings();
        let view = View::new(&catalog, &settings);
        if let Some(e) = &catalog.load_error {
            return Err(format!("The connections could not be loaded: {e}"));
        }
        let errors = view.export_errors();
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        let paths = ExportPaths::below(&molecp_platform::paths::home());
        let now = molecp_platform::time::local_timestamp(molecp_platform::time::unix_now());
        let content = view.export_config(&tilde(&paths.output), &now);
        let result = ssh_export::save(&content, &paths).map_err(|e| format!("Save failed: {e}"))?;
        let count = catalog
            .selectable()
            .filter(|s| settings.selected_servers.contains(&s.id))
            .count();
        let mut message = format!("Wrote {count} server(s) to {}.", tilde(&paths.output));
        if result.include_added {
            let _ = write!(message, "\n\nAdded “{INCLUDE_LINE}” to ~/.ssh/config.");
            if let Some(backup) = result.backup {
                let _ = write!(message, "\nBackup: {}", tilde(&backup));
            }
        }
        Ok(message)
    })
    .await
}
