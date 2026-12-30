//! Commands: Connections editor, SSH export, settings, secrets, requirements, diagnostics (PIN retries), login test,
//! database logins (Settings → Logins & Keychain, Connections), AI Assistants → Access's file sources and activity log.
//!
//! Everything that touches files, the secret store, processes or native panels runs off the main thread
//! (`blocking`). Inputs from the web view are validated again here; results never contain secrets.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Manager as _};

use super::Handler;
use crate::core::AppCore;

pub mod api;
pub mod certificates;
pub mod data_rules;
pub mod drafts;
pub mod editor;
pub mod export;
pub mod file_sources;
pub mod log_sources;
pub mod mcp_log;
pub mod merge;
pub mod module_login;
pub mod monitor;
pub mod pin_retries;
pub mod remote_mcp;
pub mod requirements;
pub mod reset;
pub mod reviews;
pub mod secrets;
pub mod settings;
pub mod ssh_export;
pub mod ssh_import;
pub mod versions;

/// Command names handled by this module (must match `tauri::generate_handler!` below).
pub const COMMANDS: &[&str] = &[
    "connections_drafts",
    "connections_validate",
    "connections_save",
    "connections_versions",
    "connections_version_diff",
    "connections_version_restore",
    "connections_duplicates",
    "connections_duplicate_intended",
    "connections_merge_preview",
    "connections_merge",
    "connections_import_pick",
    "connections_import_review",
    "connections_import_apply",
    "connections_proposal_take",
    "connections_export",
    "data_rules",
    "data_rules_waiting",
    "data_rules_change",
    "data_rules_confirm",
    "data_rules_discard",
    "data_rules_grants",
    "api_modules",
    "api_load",
    "api_upload",
    "api_remove_spec",
    "api_review",
    "api_write_access",
    "api_save_login",
    "api_login",
    "api_operation_text",
    "module_login",
    "module_login_save",
    "module_login_browser",
    "module_login_cancel",
    "module_login_test",
    "cert_state",
    "cert_choose",
    "cert_keep_copy",
    "cert_store_list",
    "remote_mcp_list",
    "remote_mcp_login",
    "remote_mcp_logout",
    "remote_mcp_refresh",
    "remote_mcp_review",
    "remote_mcp_write_access",
    "file_sources",
    "log_sources",
    "log_source_refresh",
    "log_source_end_access",
    "log_source_forget",
    "log_presets",
    "log_preview",
    "log_data_state",
    "log_data_open",
    "log_data_close",
    "log_data_refresh",
    "log_data_run",
    "log_detect",
    "log_setup_end",
    "log_live_start",
    "log_live_poll",
    "log_live_stop",
    "file_source_access",
    "file_source_end_access",
    "file_source_refresh",
    "file_source_clear",
    "file_source_clear_summaries",
    "file_source_entries",
    "catalog_clear_all",
    "mcp_log_state",
    "mcp_log_day",
    "mcp_log_overview",
    "mcp_log_change",
    "mcp_log_undo",
    "mcp_log_delete",
    "mcp_log_open_folder",
    "mcp_log_cancel",
    "reset_preview",
    "reset_run",
    "reset_quit",
    "choose_key_file",
    "list_ssh_keys",
    "ssh_config_read",
    "ssh_config_blocks",
    "choose_folder",
    "choose_database_file",
    "login_test_start",
    "login_test_result",
    "database_login_save",
    "database_login_test",
    "database_login_delete",
    "database_login_assign",
    "export_state",
    "set_export_selection",
    "export_use_connect_servers",
    "export_save",
    "settings_get",
    "settings_patch",
    "settings_status",
    "settings_choose_path",
    "open_login_items",
    "monitor_state",
    "monitor_draft",
    "monitor_dependencies",
    "monitor_save",
    "monitor_test",
    "monitor_delete",
    "monitor_order",
    "monitor_set_active",
    "monitor_set_notify",
    "monitor_set_mcp",
    "monitor_mute",
    "monitor_check_now",
    "monitor_message_text",
    "monitor_open_page",
    "monitor_export",
    "monitor_import_pick",
    "monitor_import_apply",
    "monitor_folder_save",
    "monitor_folder_delete",
    "monitor_folder_order",
    "monitor_move",
    "monitor_folder_set_active",
    "monitor_folder_mute",
    "monitor_folder_check_now",
    "catalog_update_all",
    "mcp_setup",
    "requirements",
    "requirement_action",
    "requirement_terminal",
    "pin_retries",
    "pin_retries_check",
    "secrets_status",
    "secrets_show_entries",
    "secret_remove",
    "secrets_remove_all",
    "secrets_master_key",
    "secrets_recover",
    "secrets_discard",
    "secrets_set_password",
    "secrets_set_mode",
    "secrets_unlock",
];

pub fn handler() -> Handler {
    Box::new(tauri::generate_handler![
        editor::connections_drafts,
        editor::connections_validate,
        editor::connections_save,
        versions::connections_versions,
        versions::connections_version_diff,
        versions::connections_version_restore,
        merge::connections_duplicates,
        merge::connections_duplicate_intended,
        merge::connections_merge_preview,
        merge::connections_merge,
        editor::connections_import_pick,
        editor::connections_import_review,
        editor::connections_import_apply,
        editor::connections_proposal_take,
        editor::connections_export,
        data_rules::data_rules,
        data_rules::data_rules_waiting,
        data_rules::data_rules_change,
        data_rules::data_rules_confirm,
        data_rules::data_rules_discard,
        data_rules::data_rules_grants,
        api::api_modules,
        api::api_load,
        api::api_upload,
        api::api_remove_spec,
        api::api_review,
        api::api_write_access,
        api::api_save_login,
        api::api_login,
        api::api_operation_text,
        module_login::module_login,
        module_login::module_login_save,
        module_login::module_login_browser,
        module_login::module_login_cancel,
        module_login::module_login_test,
        certificates::cert_state,
        certificates::cert_choose,
        certificates::cert_keep_copy,
        certificates::cert_store_list,
        remote_mcp::remote_mcp_list,
        remote_mcp::remote_mcp_login,
        remote_mcp::remote_mcp_logout,
        remote_mcp::remote_mcp_refresh,
        remote_mcp::remote_mcp_review,
        remote_mcp::remote_mcp_write_access,
        file_sources::file_sources,
        log_sources::log_sources,
        log_sources::log_source_refresh,
        log_sources::log_source_end_access,
        log_sources::log_source_forget,
        log_sources::log_presets,
        log_sources::log_preview,
        log_sources::log_data_state,
        log_sources::log_data_open,
        log_sources::log_data_close,
        log_sources::log_data_refresh,
        log_sources::log_data_run,
        log_sources::log_detect,
        log_sources::log_setup_end,
        log_sources::log_live_start,
        log_sources::log_live_poll,
        log_sources::log_live_stop,
        file_sources::file_source_access,
        file_sources::file_source_end_access,
        file_sources::file_source_refresh,
        file_sources::file_source_clear,
        file_sources::file_source_clear_summaries,
        file_sources::file_source_entries,
        file_sources::catalog_clear_all,
        mcp_log::mcp_log_state,
        mcp_log::mcp_log_day,
        mcp_log::mcp_log_overview,
        mcp_log::mcp_log_change,
        mcp_log::mcp_log_undo,
        mcp_log::mcp_log_delete,
        mcp_log::mcp_log_open_folder,
        mcp_log::mcp_log_cancel,
        reset::reset_preview,
        reset::reset_run,
        reset::reset_quit,
        editor::choose_key_file,
        editor::list_ssh_keys,
        ssh_import::ssh_config_read,
        ssh_import::ssh_config_blocks,
        editor::choose_folder,
        editor::choose_database_file,
        editor::login_test_start,
        editor::login_test_result,
        editor::database_login_save,
        editor::database_login_test,
        editor::database_login_delete,
        editor::database_login_assign,
        export::export_state,
        export::set_export_selection,
        export::export_use_connect_servers,
        export::export_save,
        settings::settings_get,
        settings::settings_patch,
        settings::settings_status,
        settings::settings_choose_path,
        settings::open_login_items,
        monitor::monitor_state,
        monitor::monitor_draft,
        monitor::monitor_dependencies,
        monitor::monitor_save,
        monitor::monitor_test,
        monitor::monitor_delete,
        monitor::monitor_order,
        monitor::monitor_set_active,
        monitor::monitor_set_notify,
        monitor::monitor_set_mcp,
        monitor::monitor_mute,
        monitor::monitor_check_now,
        monitor::monitor_message_text,
        monitor::monitor_open_page,
        monitor::monitor_export,
        monitor::monitor_import_pick,
        monitor::monitor_import_apply,
        monitor::monitor_folder_save,
        monitor::monitor_folder_delete,
        monitor::monitor_folder_order,
        monitor::monitor_move,
        monitor::monitor_folder_set_active,
        monitor::monitor_folder_mute,
        monitor::monitor_folder_check_now,
        settings::catalog_update_all,
        settings::mcp_setup,
        settings::requirements,
        settings::requirement_action,
        settings::requirement_terminal,
        settings::pin_retries,
        settings::pin_retries_check,
        secrets::secrets_status,
        secrets::secrets_show_entries,
        secrets::secret_remove,
        secrets::secrets_remove_all,
        secrets::secrets_master_key,
        secrets::secrets_recover,
        secrets::secrets_discard,
        secrets::secrets_set_password,
        secrets::secrets_set_mode,
        secrets::secrets_unlock,
    ])
}

/// Claude Desktop setup waiting for Claude to quit (it rewrites its config from memory while it runs).
#[derive(Debug, Default)]
pub struct ClaudeDesktopSetup {
    pub pending: bool,
    pub message: Option<String>,
}

/// Fingerprints pinned in a draft when its login test started: (server, own SFTP host).
type TestPins = (Vec<String>, Vec<String>);

/// State of this module (managed by Tauri).
#[derive(Debug, Default)]
pub struct ServersState {
    /// Login tests started per draft id → fingerprints pinned in the draft at start (server, own SFTP host).
    tests: Mutex<HashMap<String, TestPins>>,
    claude_desktop: Mutex<ClaudeDesktopSetup>,
    /// Outcome of the last "Add to …" per client id (Claude Desktop uses `claude_desktop`).
    client_messages: Mutex<std::collections::BTreeMap<&'static str, String>>,
    pins: Mutex<pin_retries::PinState>,
}

pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Called once in `setup` after `AppCore` is managed.
pub fn init(app: &AppHandle) {
    app.manage(ServersState::default());
}

pub type CmdResult<T> = Result<T, String>;

/// Runs `f` on a blocking thread with the app's state (never on the main thread: files, secret store, panels).
pub async fn blocking<T, F>(app: AppHandle, f: F) -> CmdResult<T>
where
    T: Send + 'static,
    F: FnOnce(&AppCore, &ServersState) -> CmdResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let core = app
            .try_state::<AppCore>()
            .ok_or_else(|| "The app is still starting – try again.".to_owned())?;
        let state = app
            .try_state::<ServersState>()
            .ok_or_else(|| "The app is still starting – try again.".to_owned())?;
        f(&core, &state)
    })
    .await
    .map_err(|e| format!("Internal error: {e}"))?
}

/// `~/…` for display.
pub fn tilde(path: &Path) -> String {
    molecp_platform::paths::tilde(path)
}

pub use molecp_data::registration::cli_binary as mcp_binary;

/// Copies text to the system clipboard (written by Rust, never read).
pub fn copy_to_clipboard(core: &AppCore, text: &str) -> CmdResult<()> {
    use tauri_plugin_clipboard_manager::ClipboardExt as _;
    core.app
        .clipboard()
        .write_text(text.to_owned())
        .map_err(|e| format!("Could not copy: {e}"))
}

/// Native panels (tauri-plugin-dialog), only from blocking threads.
pub mod panels {
    use std::path::{Path, PathBuf};

    use tauri_plugin_dialog::DialogExt as _;

    use crate::core::AppCore;

    fn path(file: Option<tauri_plugin_dialog::FilePath>) -> Option<PathBuf> {
        file.and_then(|f| f.into_path().ok())
    }

    /// Open panel for one file. `filter`: (name, extensions).
    pub fn pick_file(
        core: &AppCore,
        title: &str,
        dir: Option<&Path>,
        filter: Option<(&str, &[&str])>,
    ) -> Option<PathBuf> {
        let mut builder = core.app.dialog().file().set_title(title);
        if let Some(dir) = dir.filter(|d| d.is_dir()) {
            builder = builder.set_directory(dir);
        }
        if let Some((name, extensions)) = filter {
            builder = builder.add_filter(name, extensions);
        }
        path(builder.blocking_pick_file())
    }

    pub fn pick_folder(core: &AppCore, title: &str, dir: Option<&Path>) -> Option<PathBuf> {
        let mut builder = core
            .app
            .dialog()
            .file()
            .set_title(title)
            .set_can_create_directories(true);
        if let Some(dir) = dir.filter(|d| d.is_dir()) {
            builder = builder.set_directory(dir);
        }
        path(builder.blocking_pick_folder())
    }

    pub fn save_file(core: &AppCore, title: &str, name: &str, filter: (&str, &[&str])) -> Option<PathBuf> {
        let builder = core
            .app
            .dialog()
            .file()
            .set_title(title)
            .set_file_name(name)
            .add_filter(filter.0, filter.1);
        path(builder.blocking_save_file())
    }
}
