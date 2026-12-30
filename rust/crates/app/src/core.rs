//! The app's central state: engine (tunnels, sessions, mounts, browsers), auth (askpass, secrets, lock), data
//! (databases, catalog, MCP control socket) and the adapters that connect them. Commands reach everything through
//! `State<'_, AppCore>`; nothing here knows about the web view except the event sink.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use molecp_auth::{AskpassServer, Auth};
use molecp_catalog::ai_access::{AccessAnswer, AccessDialog};
use molecp_core::models::ServerEntry;
use molecp_data::access::{
    Approver, ProposalAnswer, ProposalDecision, RemoteFiles, SecretAccess, SummaryAnswer, TunnelInfo,
    TunnelStatus as DataTunnelStatus,
};
use molecp_data::ai_requests::AiRequests;
use molecp_data::browser::DataContext;
use molecp_data::catalog_store::CatalogStore;
use molecp_data::control::{ControlHandler, ControlServer};
use molecp_data::updater::CatalogUpdater;
use molecp_engine::Engine;
use molecp_engine::events::{Event, EventSink};
use molecp_engine::hooks::AuthHooks;
use molecp_engine::servers::Catalog;
use molecp_engine::settings::{self, Settings};
use molecp_engine::tunnels::TunnelStatus;
use molecp_ssh::secrets::{Secret, StoredSecret};
use tauri::{AppHandle, Emitter as _, Manager as _};

use crate::dialogs::Dialogs;

/// Forwards engine events to every window (`engine` event, payload = `Event`).
struct TauriSink(AppHandle);

impl EventSink for TauriSink {
    fn emit(&self, event: Event) {
        let _ = self.0.emit("engine", event);
    }
}

/// `AuthHooks` for the engine on top of `molecp-auth`.
struct AuthBridge(Arc<Auth>);

impl AuthHooks for AuthBridge {
    fn child_env(&self) -> Vec<(String, String)> {
        // `remove` (the value-mode variable) is never set in the app's own environment, so `set` is enough.
        self.0
            .child_env()
            .set
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_string_lossy().into_owned()))
            .collect()
    }
    fn mark_pins_verified(&self) {
        self.0.mark_pins_verified();
    }
    fn note_output(&self, text: &str, root_pid: u32) {
        self.0.note_output(text, i32::try_from(root_pid).ok());
    }
    fn login_was_cancelled(&self, root_pid: u32) -> bool {
        i32::try_from(root_pid).is_ok_and(|pid| self.0.login_was_cancelled(pid))
    }
    fn secrets_unlocked(&self) -> bool {
        self.0.is_unlocked()
    }
    fn lock_now(&self) {
        self.0.lock_now();
    }
    fn touch_notices(&self) -> Vec<String> {
        self.0.touch_notices().into_iter().map(|n| n.headline).collect()
    }
    fn set_testing_servers(&self, servers: Option<&[ServerEntry]>) {
        self.0.set_testing_servers(servers);
    }
}

/// `SecretAccess` for the data crate (database login passwords).
struct SecretBridge(Arc<Auth>);

impl SecretAccess for SecretBridge {
    fn stored_secret(&self, account: &str, interactive: bool) -> StoredSecret {
        self.0.stored_secret(account, interactive)
    }
    fn save(&self, account: &str, value: &Secret) {
        // typed by the user just now: usable for this session even while the store is locked or not read yet – the
        // catalog update on the next connect is non-interactive and found "locked" before (Linux test 2026-11-24)
        self.0.remember(value.clone(), account, true);
        self.0.save(value, account);
    }
    fn delete(&self, account: &str) {
        self.0.forget(account);
    }
    fn lock_generation(&self) -> u64 {
        self.0.lock_generation()
    }
    fn system_prompt(&self, run: &mut dyn FnMut()) {
        self.0.system_prompt(run);
    }
}

/// `TunnelInfo` for the data crate on top of the engine; settings changes are saved to the settings file.
pub struct EngineAccess {
    app: AppHandle,
    engine: Arc<Engine>,
    auth: Arc<Auth>,
    settings_path: PathBuf,
    /// Serializes read-modify-write of the settings (two commands at once must not lose a change).
    writing: Mutex<()>,
    /// Set by the reset "Clear Cache & Config" (ADR 0039): nothing is applied or saved any more – a late save (Data tab
    /// flush at quit, a click) would write the settings file and `connections.conf` again after they were removed.
    frozen: std::sync::atomic::AtomicBool,
    /// What AI assistants may use (ADR 0076) – shared with the control socket.
    pub requests: Arc<AiRequests>,
}

impl EngineAccess {
    /// Applies a settings change everywhere (engine, auth lock settings) and saves the file.
    pub fn update(&self, change: &mut dyn FnMut(&mut Settings)) -> Settings {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if self.frozen.load(std::sync::atomic::Ordering::SeqCst) {
            return self.engine.settings();
        }
        let mut settings = self.engine.settings();
        change(&mut settings);
        self.auth.set_settings(crate::auth_setup::auth_settings(&settings));
        self.engine.set_settings(settings.clone());
        if let Err(e) = settings.save(&self.settings_path) {
            eprintln!("settings not saved: {e}");
        }
        settings
    }
}

impl EngineAccess {
    /// Writes connections.yaml and applies it: the current file is kept as a version (ADR 0082), settings follow the
    /// renamed connections, the servers are reloaded. Every save of the app ends here – the editor, an import, an
    /// applied AI proposal, a restored version. `text`: rendered and checked by the caller.
    pub fn store_connections(
        &self,
        text: &str,
        renames: &std::collections::BTreeMap<String, String>,
        reason: molecp_core::versions::Reason,
    ) -> Result<(), String> {
        self.store(text, reason, &mut || {
            self.update(&mut |s| crate::commands::servers::editor::apply_renames(s, renames));
            self.move_data_rules(text);
            // the query history is kept by the connection's name too (ADR 0079)
            if let Some(core) = self.app.try_state::<AppCore>() {
                core.query_history.rename(renames);
            }
        })
    }

    /// The one way to connections.yaml: keeps the version, writes, lets this computer's data follow (`follow`, while the
    /// former catalog is still loaded) and reloads the servers.
    pub fn store(
        &self,
        text: &str,
        reason: molecp_core::versions::Reason,
        follow: &mut dyn FnMut(),
    ) -> Result<(), String> {
        if self.frozen.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("A reset is running – nothing is saved.".into());
        }
        let target = crate::commands::servers::editor::store_path();
        molecp_engine::connection_store::write(&target, text, reason)?;
        follow();
        let catalog = Catalog::load(&target);
        self.auth.update_servers(&catalog.servers);
        self.engine.set_catalog(catalog);
        // set_catalog dropped selections of removed servers – save that right away
        self.update(&mut |_| {});
        Ok(())
    }

    /// Writes a changed connections file from outside the editor (an applied proposal, a data rule set in the Data
    /// Catalog) and tells the windows.
    pub fn save_file(
        &self,
        file: &molecp_core::connections::ConnectionsFile,
        renames: &std::collections::BTreeMap<String, String>,
        reason: molecp_core::versions::Reason,
    ) -> Result<(), String> {
        let mut file = file.clone();
        file.fill_ids(molecp_platform::ids::new_uuid);
        let text = molecp_core::connections::render(&file);
        molecp_core::connections::load(&text).map_err(|e| format!("The connections could not be written: {e}"))?;
        self.store_connections(&text, renames, reason)?;
        self.connections_changed(reason);
        Ok(())
    }

    /// Tells the windows that connections.yaml changed outside their editor: the Connections page reloads, or warns
    /// while it has unsaved edits.
    /// The user's own data rules and the confirmed structures follow a renamed connection or module (ADR 0083) – a rule
    /// that stayed under the old name would be lost without a word.
    fn move_data_rules(&self, text: &str) {
        let Ok(new) = molecp_core::connections::load(text) else {
            return;
        };
        let moved = molecp_core::data_rule::renamed_keys(&self.engine.catalog().file, &new);
        if moved.is_empty() {
            return;
        }
        self.update(&mut |s| {
            let taken: Vec<(String, Vec<String>)> = moved
                .iter()
                .filter_map(|(old, new)| Some((new.clone(), s.data_rules.remove(old)?)))
                .collect();
            s.data_rules.extend(taken);
        });
        if let Some(core) = self.app.try_state::<AppCore>() {
            core.updater.rules.rename(&moved);
        }
    }

    pub fn connections_changed(&self, reason: molecp_core::versions::Reason) {
        let _ = self.app.emit(
            "engine",
            serde_json::json!({ "kind": "connectionsChanged", "reason": reason.as_str() }),
        );
    }
}

impl TunnelInfo for EngineAccess {
    fn servers(&self) -> Arc<Catalog> {
        Arc::new(self.engine.catalog())
    }
    fn files(&self) -> Option<Arc<dyn RemoteFiles>> {
        Some(Arc::new(EngineFiles(Arc::clone(&self.engine))))
    }
    fn settings(&self) -> Settings {
        self.engine.settings()
    }
    fn update_settings(&self, change: &mut dyn FnMut(&mut Settings)) {
        self.update(change);
    }
    fn tunnel_state(&self, id: &str) -> DataTunnelStatus {
        match self.engine.tunnel_state(id) {
            TunnelStatus::Idle => DataTunnelStatus::Disconnected,
            TunnelStatus::Queued => DataTunnelStatus::Connecting("Waiting for another login".into()),
            TunnelStatus::WaitingForKey => DataTunnelStatus::Connecting("Waiting for the security key".into()),
            TunnelStatus::Connecting { phase } => DataTunnelStatus::Connecting(phase),
            TunnelStatus::Connected => DataTunnelStatus::Connected,
            TunnelStatus::Failed { message, .. } => DataTunnelStatus::Failed(message),
        }
    }
    fn is_active(&self, id: &str) -> bool {
        self.engine.is_active(id)
    }
    fn forward_port(&self, id: &str, index: usize) -> Option<u16> {
        self.engine.forward_port(id, index)
    }
    fn connect(&self, id: &str) {
        self.engine.connect(id);
    }
    fn disconnect(&self, id: &str) {
        self.engine.disconnect(id);
    }
    fn note_user(&self, tunnel: &str) {
        self.requests.claim_tunnel(tunnel);
    }
    fn connection_blocker(&self) -> Option<String> {
        self.engine.connection_blocker()
    }
    /// A configuration change an AI assistant proposed and the user applied (ADR 0065): written like the editor's
    /// Save – checked by reading the text back, then [`EngineAccess::store_connections`] – and the windows are told.
    fn save_connections(
        &self,
        file: &molecp_core::connections::ConnectionsFile,
        renames: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        self.save_file(file, renames, molecp_core::versions::Reason::AiProposal)
    }
    fn save_undone(
        &self,
        file: &molecp_core::connections::ConnectionsFile,
        renames: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        self.save_file(file, renames, molecp_core::versions::Reason::Undone)
    }
}

fn access_dialog(dialog: &AccessDialog) -> serde_json::Value {
    let mut json = serde_json::to_value(dialog).unwrap_or_default();
    json["kind"] = serde_json::json!("accessRequests");
    json
}

/// The dialogs an AI assistant's request opens (ADR 0015, 0025, 0076).
struct DialogApprover(Arc<Dialogs>);

impl Approver for DialogApprover {
    fn ask_access(&self, session: u64, dialog: &AccessDialog) -> AccessAnswer {
        match self.0.ask_access(session, access_dialog(dialog)) {
            crate::dialogs::Answer::Access { mode, items } => AccessAnswer {
                mode,
                items: Some(items),
            },
            // closed window or any other answer = nothing is allowed
            _ => AccessAnswer::default(),
        }
    }

    fn update_access(&self, session: u64, dialog: &AccessDialog) {
        self.0.update_access(session, access_dialog(dialog));
    }

    fn withdraw_access(&self, session: u64) {
        self.0.withdraw_access(session);
    }

    fn ask_remote_write(&self, server: &str, tool: &str, arguments: &str, client: Option<&str>) -> bool {
        self.0.ask_value(serde_json::json!({
            "kind": "mcpWrite", "requester": client, "server": server, "tool": tool, "arguments": arguments,
        }))
    }

    fn ask_api_write(&self, api: &str, operation: &str, request: &str, client: Option<&str>) -> bool {
        self.0.ask_value(serde_json::json!({
            "kind": "mcpWrite", "requester": client, "server": api, "tool": operation, "arguments": request,
            "api": true,
        }))
    }

    fn ask_remote_login(&self, server: &str, client: Option<&str>) -> bool {
        self.0
            .ask_value(serde_json::json!({ "kind": "mcpLogin", "requester": client, "server": server }))
    }

    fn ask_summary_consent(&self, source: &str, first: bool, client: Option<&str>) -> SummaryAnswer {
        let answer = self.0.ask_choice(serde_json::json!({
            "kind": "fileSummaries", "requester": client, "source": source, "first": first,
        }));
        match answer.as_deref() {
            Some("always") => SummaryAnswer::Always,
            Some("session" | "allow") => SummaryAnswer::Session,
            Some("never") => SummaryAnswer::Never,
            _ => SummaryAnswer::NotNow,
        }
    }

    fn ask_config_change(&self, proposal: &serde_json::Value, timeout: std::time::Duration) -> ProposalAnswer {
        let (decision, note, option) = match self.0.ask_until(proposal.clone(), timeout) {
            None => (ProposalDecision::Expired, None, false),
            Some(crate::dialogs::Answer::Proposal { decision, note, option }) => {
                let decision = match decision.as_str() {
                    "apply" => ProposalDecision::Apply,
                    "declineAll" => ProposalDecision::DeclineAll,
                    "editor" => ProposalDecision::Editor,
                    _ => ProposalDecision::Decline,
                };
                (decision, note, option)
            }
            // closed window or any other answer = declined
            Some(_) => (ProposalDecision::Decline, None, false),
        };
        ProposalAnswer { decision, note, option }
    }

    fn open_proposal_in_editor(&self, block: &str) -> Result<(), String> {
        self.0.open_proposal_in_editor(block);
        Ok(())
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        self.0.open_url(url)
    }
}

/// Remote file sources (ADR 0037) on top of the engine's file sessions.
struct EngineFiles(Arc<Engine>);

impl RemoteFiles for EngineFiles {
    fn open(&self, key: &str, server: &str, module: &str, mount: bool, scp: bool) -> Result<String, String> {
        self.0.files_open(&molecp_engine::files::FileTarget {
            key: key.to_owned(),
            server: server.to_owned(),
            module: module.to_owned(),
            mount,
            scp,
        })
    }
    fn is_open(&self, key: &str) -> bool {
        self.0.files_is_open(key)
    }
    fn close(&self, key: &str) {
        self.0.files_close(key);
    }
    fn list(&self, key: &str, path: &str) -> Result<Vec<molecp_data::access::Listed>, String> {
        self.0.files_list(key, path)
    }
    fn stat(&self, key: &str, path: &str) -> Result<molecp_data::access::Listed, String> {
        self.0.files_stat(key, path)
    }
    fn read(&self, key: &str, path: &str, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        self.0.files_read(key, path, sink)
    }
    fn run(&self, key: &str, command: &str, stdin: &[u8]) -> Result<String, String> {
        self.0.files_run(key, command, stdin)
    }
    fn run_stream(
        &self,
        key: &str,
        command: &str,
        stdin: &[u8],
        limit: std::time::Duration,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<molecp_data::access::StreamEnd, String> {
        // the flag of the AI assistant's call this thread works on (Activity → Stop)
        self.0
            .files_run_stream(key, command, stdin, limit, molecp_data::cancel::flag(), sink)
    }
    fn read_from(&self, key: &str, path: &str, start: u64, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        self.0.files_read_from(key, path, start, sink)
    }
}

/// Everything the commands need.
pub struct AppCore {
    pub app: AppHandle,
    pub engine: Arc<Engine>,
    pub auth: Arc<Auth>,
    /// The secrets file and its master key (ADR 0043) – the vault's store, also used by Settings → Logins & Keychain.
    pub sealed: Arc<molecp_auth::SealedStore>,
    pub dialogs: Arc<Dialogs>,
    pub access: Arc<EngineAccess>,
    pub data: Arc<DataContext>,
    pub updater: Arc<CatalogUpdater>,
    /// Remote MCP servers (ADR 0034) – shared with the control socket.
    pub remote: Arc<molecp_data::remote::Remote>,
    /// API modules (ADR 0060) – shared with the control socket.
    pub apis: Arc<molecp_data::api::Apis>,
    /// File sources for AI assistants (ADR 0037) – shared with the control socket.
    pub files: Arc<molecp_data::files::FileAccess>,
    /// Log modules (ADR 0062).
    pub logs: Arc<molecp_data::logs::LogAccess>,
    /// AI access the user started in Connect / the menu bar / a favorite and that is still logging in: source id →
    /// what it is doing (ADR 0066). Shared by all windows through the overview.
    ai_busy: Mutex<std::collections::HashMap<String, String>>,
    /// Favorites that are starting right now (ADR 0074).
    pub favorite_runs: crate::commands::connect::favorites::Runs,
    /// MCP activity log (ADR 0040) – written by the control socket, read by AI Assistants → Access.
    pub mcp_log: Arc<molecp_data::mcp_log::McpLog>,
    /// Statements run in the Query tab (ADR 0079).
    pub query_history: Arc<molecp_data::query_history::QueryHistory>,
    /// Words no glossary term explains (ADR 0084).
    pub glossary_gaps: Arc<molecp_data::glossary_gaps::GlossaryGaps>,
    /// Update check (ADR 0057): newer GitHub release for Settings → General and the panel.
    pub app_update: Arc<molecp_data::app_update::AppUpdate>,
    /// Monitor (ADR 0058): web page checks – runs only while Settings → General → Monitor is on.
    pub monitor: Arc<molecp_data::monitor::Monitor>,
    pub secrets: Arc<dyn SecretAccess>,
    pub settings_path: PathBuf,
    askpass: Mutex<Option<AskpassServer>>,
    /// Answers the control socket; kept while MCP is off so it can start again at runtime.
    pub control_handler: Arc<ControlHandler>,
    control: Mutex<Option<ControlServer>>,
}

impl std::fmt::Debug for AppCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppCore")
            .field("settings_path", &self.settings_path)
            .finish_non_exhaustive()
    }
}

impl AppCore {
    /// Builds and starts everything (called once in Tauri's `setup`).
    pub fn start(app: &AppHandle) -> Self {
        let settings_path = settings::settings_path();
        let settings = Settings::load(&settings_path).unwrap_or_else(|e| {
            eprintln!("{e} – using defaults");
            Settings::default()
        });
        let catalog = Catalog::load(&crate::commands::servers::editor::store_path());

        let dialogs = Arc::new(Dialogs::new(app.clone()));
        let (auth, sealed, askpass) = crate::auth_setup::start(app, &dialogs, &settings);
        auth.update_servers(&catalog.servers);

        let engine = Engine::new(
            molecp_engine::config::EngineConfig::default(),
            settings.clone(),
            catalog,
            Arc::new(AuthBridge(auth.clone())),
            Arc::new(TauriSink(app.clone())),
        );
        engine.set_overwrite_prompt(dialogs.clone());
        let _ = engine.end_orphaned_tunnels();

        let access = Arc::new(EngineAccess {
            app: app.clone(),
            engine: engine.clone(),
            auth: auth.clone(),
            settings_path: settings_path.clone(),
            writing: Mutex::new(()),
            frozen: std::sync::atomic::AtomicBool::new(false),
            requests: Arc::default(),
        });
        let secrets: Arc<dyn SecretAccess> = Arc::new(SecretBridge(auth.clone()));
        let updater = CatalogUpdater::new(CatalogStore::new(molecp_platform::paths::data_dir().join("catalog")));
        let remote = Arc::new(molecp_data::remote::Remote::new(
            molecp_platform::paths::data_dir().join("catalog"),
            env!("CARGO_PKG_VERSION"),
        ));
        let apis = Arc::new(molecp_data::api::Apis::new(
            molecp_platform::paths::data_dir().join("catalog"),
        ));
        let data = Arc::new(DataContext {
            app: access.clone(),
            secrets: secrets.clone(),
            updater: updater.clone(),
            remote: remote.clone(),
        });

        // A tunnel connect collects the table list (Data tab, MCP) of the databases behind it when it is missing or
        // older than a day – never with a prompt. Not forced: automatic reconnects (network change, drops) would
        // reload it again and again; the Reload button and `refresh_catalog` force a run.
        let (on_access, on_secrets, on_updater) = (access.clone(), secrets.clone(), updater.clone());
        engine.on_tunnel_connected(Arc::new(move |id: &str| {
            on_updater.update_tunnel(on_access.as_ref(), on_secrets.as_ref(), id, false, false);
        }));
        // The menu bar panel's "Recent" rows (ADR 0071): a module tunnel or mount that came up moves to the front.
        // Off the engine's call path – saving the settings takes the engine's lock again.
        let recent_access = access.clone();
        engine.on_used(Arc::new(move |entry: &str| {
            let (access, entry) = (recent_access.clone(), entry.to_owned());
            std::thread::spawn(move || {
                let now = molecp_platform::time::unix_now();
                access.update(&mut |s| molecp_engine::settings::note_recent(&mut s.recent_connections, &entry, now));
            });
        }));
        engine.start_watchers();
        // MongoDB (ADR 0054 addendum): a kept-open mongosh lives only while its tunnel is connected and the saved
        // passwords are unlocked – checked every second, off the main thread
        let (pruned_engine, pruned_auth) = (Arc::downgrade(&engine), Arc::downgrade(&auth));
        std::thread::spawn(move || {
            while let (Some(engine), Some(auth)) = (pruned_engine.upgrade(), pruned_auth.upgrade()) {
                let unlocked = auth.is_unlocked();
                molecp_data::mongo_session::prune(
                    &|tunnel| engine.tunnel_state(tunnel) == molecp_engine::tunnels::TunnelStatus::Connected,
                    unlocked,
                );
                drop((engine, auth));
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });
        // builds before 2026-11-29 kept their files in ~/.ssh/molecp (ADR 0041) – off the main thread (ssh -O exit)
        let former = engine.clone();
        std::thread::spawn(move || former.clean_former_dir(&molecp_platform::paths::former_app_ssh_dir()));

        let files = Arc::new(molecp_data::files::FileAccess::new(
            access.clone(),
            Arc::new(EngineFiles(engine.clone())),
            molecp_platform::paths::data_dir().join("catalog"),
        ));
        let logs = Arc::new(molecp_data::logs::LogAccess::new(
            access.clone(),
            Arc::new(EngineFiles(engine.clone())),
            Arc::new(molecp_data::logs::Logs::new(
                molecp_platform::paths::data_dir().join("catalog"),
            )),
        ));
        let file_events = app.clone();
        files.set_on_change(Box::new(move || {
            let _ = file_events.emit("files-changed", serde_json::json!({}));
            // Connect, the menu bar panel and the tray show AI access as module rows (ADR 0066)
            let _ = file_events.emit("engine", molecp_engine::events::Event::StateChanged);
        }));
        let log_events = app.clone();
        logs.set_on_change(Box::new(move || {
            let _ = log_events.emit("engine", molecp_engine::events::Event::StateChanged);
        }));

        let mcp_log = Arc::new(molecp_data::mcp_log::McpLog::new(
            molecp_engine::config::EnginePaths::default().log_dir(),
        ));
        mcp_log.rotate(settings.mcp_log_days);
        relay_mcp_log(app, &mcp_log);
        let query_history = Arc::new(molecp_data::query_history::QueryHistory::new(
            &molecp_platform::paths::data_dir(),
        ));
        // expired entries go at launch, also when nobody opens the Query tab; an unreadable file is shown there
        let _ = query_history.apply(settings.query_history, settings.query_history_days);
        let glossary_gaps = Arc::new(molecp_data::glossary_gaps::GlossaryGaps::new(
            &molecp_platform::paths::data_dir(),
        ));
        let _ = glossary_gaps.apply(settings.glossary_gaps, settings.glossary_gap_days);
        let gap_events = app.clone();
        glossary_gaps.set_on_change(Box::new(move || {
            let _ = gap_events.emit("glossary-gaps-changed", serde_json::json!({}));
        }));

        // update check (ADR 0057): at launch (after a short delay) and once a day while the setting is on –
        // never in a build without it (`MOLECP_UPDATE_CHECK=off`)
        let app_update = Arc::new(molecp_data::app_update::AppUpdate::new(
            env!("CARGO_PKG_VERSION"),
            crate::commands::update_check_in_build(),
        ));
        let update_events = app.clone();
        app_update.set_on_change(Box::new(move |view| {
            let _ = update_events.emit("app-update", view);
        }));
        // the What's new window (plan 2026-12-update-notice): after the first check of this app run, once per version,
        // unfocused – never later in the run, never from "Check Now"
        let update_app = app.clone();
        app_update.set_on_found(Box::new(move |available| {
            use tauri::Manager as _;
            let Some(core) = update_app.try_state::<AppCore>() else {
                return;
            };
            let settings = core.settings();
            let found = molecp_core::update::Version::parse(&available.version);
            let shown = settings
                .update_shown
                .as_deref()
                .and_then(molecp_core::update::Version::parse);
            if !settings.update_check || !settings.update_popup || found.is_none() || found <= shown {
                return;
            }
            core.update_settings(|s| s.update_shown = Some(available.version.clone()));
            if let Err(e) = crate::commands::connect::windows::open_update_window(&update_app, false) {
                eprintln!("{e}");
            }
        }));
        let update_engine = Arc::downgrade(&engine);
        app_update.start(move || update_engine.upgrade().is_some_and(|e| e.settings().update_check));

        let monitor = start_monitor(app, &access, &secrets);

        let rule_events = app.clone();
        updater.rules.set_on_change(Box::new(move |_| {
            let _ = rule_events.emit("engine", molecp_engine::events::Event::StateChanged);
        }));
        let mut control_handler = ControlHandler::new(
            access.clone(),
            secrets.clone(),
            Arc::new(DialogApprover(dialogs.clone())),
            updater.clone(),
            remote.clone(),
        );
        control_handler.requests = access.requests.clone();
        let control_handler = Arc::new(control_handler);
        let ai_events = app.clone();
        access.requests.set_on_change(Box::new(move || {
            let _ = ai_events.emit("engine", molecp_engine::events::Event::StateChanged);
        }));
        let ticking = Arc::downgrade(&control_handler);
        std::thread::spawn(move || {
            while let Some(handler) = ticking.upgrade() {
                handler.tick();
                drop(handler);
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        });
        control_handler.set_files(files.clone());
        control_handler.set_log(mcp_log.clone());
        control_handler.set_monitor(monitor.clone());
        control_handler.set_apis(apis.clone());
        control_handler.set_logs(logs.clone());
        control_handler.set_gaps(glossary_gaps.clone());

        let core = Self {
            app: app.clone(),
            engine,
            auth,
            sealed,
            dialogs,
            access,
            data,
            updater,
            remote,
            apis,
            files,
            logs,
            ai_busy: Mutex::new(std::collections::HashMap::new()),
            favorite_runs: crate::commands::connect::favorites::Runs::default(),
            mcp_log,
            query_history,
            glossary_gaps,
            app_update,
            monitor,
            secrets,
            settings_path,
            askpass: Mutex::new(askpass),
            control_handler,
            control: Mutex::new(None),
        };
        if settings.mcp_enabled
            && let Err(e) = core.set_control(true)
        {
            eprintln!("{e}");
        }
        core
    }

    /// Activity → Stop on a running AI assistant call (`ControlHandler::cancel`).
    pub fn cancel_mcp_call(&self, call: &str) -> bool {
        self.control_handler.cancel(call)
    }

    /// The user starts or uses an entry (server id, module tunnel, favorite step): what an AI assistant had opened
    /// stays open from now on (ADR 0076).
    pub fn user_uses(&self, id: &str) {
        let keys = match molecp_core::models::split_tunnel_key(id) {
            Some(_) => vec![id.to_owned()],
            None => self
                .catalog()
                .server(id)
                .map(ServerEntry::tunnel_keys)
                .unwrap_or_default(),
        };
        for key in keys {
            self.access.requests.claim_tunnel(&key);
        }
    }

    /// Starts or stops the MCP control socket (AI Assistants → Access applies at once – before 2026-11-29 it needed a
    /// restart). Off = no socket at all, like a launch with MCP off; the handler (denied-dialog pauses, log) stays.
    /// Err = the socket could not be bound (another instance serves it, path too long).
    pub fn set_control(&self, on: bool) -> Result<(), String> {
        let mut control = self.control.lock().unwrap_or_else(PoisonError::into_inner);
        match (on, control.is_some()) {
            (true, false) => {
                let path = molecp_data::control::default_socket_path();
                let server = ControlServer::start(&path, self.control_handler.clone())
                    .map_err(|e| format!("MCP control socket not started: {e}"))?;
                *control = Some(server);
            }
            (false, true) => drop(control.take()),
            _ => {}
        }
        Ok(())
    }

    /// AI access started from Connect / the menu bar that is still running (source id → text).
    pub fn ai_busy(&self) -> std::collections::HashMap<String, String> {
        self.ai_busy.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Marks a source as busy (`Some`) or done (`None`).
    pub fn set_ai_busy(&self, id: &str, text: Option<&str>) {
        let mut busy = self.ai_busy.lock().unwrap_or_else(PoisonError::into_inner);
        match text {
            Some(t) => busy.insert(id.to_string(), t.to_string()),
            None => busy.remove(id),
        };
    }

    /// Marks a source as busy unless it is already – false: another click / window runs it.
    pub fn claim_ai_busy(&self, id: &str, text: &str) -> bool {
        let mut busy = self.ai_busy.lock().unwrap_or_else(PoisonError::into_inner);
        if busy.contains_key(id) {
            return false;
        }
        busy.insert(id.to_string(), text.to_string());
        true
    }

    pub fn settings(&self) -> Settings {
        self.engine.settings()
    }

    pub fn catalog(&self) -> Catalog {
        self.engine.catalog()
    }

    /// Changes + saves the settings (applied immediately everywhere).
    pub fn update_settings(&self, mut change: impl FnMut(&mut Settings)) -> Settings {
        self.access.update(&mut change)
    }

    /// Reset (ADR 0039) "Clear Cache & Config" began: settings are no longer saved.
    pub fn freeze_settings(&self) {
        let _writing = self.access.writing.lock().unwrap_or_else(PoisonError::into_inner);
        self.access.frozen.store(true, std::sync::atomic::Ordering::SeqCst);
        self.query_history.close();
        self.glossary_gaps.close();
    }

    pub fn settings_frozen(&self) -> bool {
        self.access.frozen.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Reset "Clear Cache & Config": end every connection and session (masters and mounts too, unlike a normal quit),
    /// stop the sockets – nothing may write into the app's folders while they are removed.
    pub fn shutdown_for_reset(&self) {
        self.freeze_settings();
        molecp_data::mongo_session::close_all();
        self.files.end_all();
        self.logs.end_all();
        self.engine.shutdown_for_reset();
        if let Some(server) = self.control.lock().unwrap_or_else(PoisonError::into_inner).take() {
            drop(server);
        }
        if let Some(server) = self.askpass.lock().unwrap_or_else(PoisonError::into_inner).take() {
            drop(server);
        }
    }

    /// Normal quit: tunnels end with the app, sockets are released (masters/mounts stay – ADR 0009/0020).
    pub fn shutdown(&self) {
        molecp_data::mongo_session::close_all();
        self.files.end_all();
        self.logs.end_all();
        self.engine.terminate_all();
        if let Some(server) = self.control.lock().unwrap_or_else(PoisonError::into_inner).take() {
            drop(server);
        }
        if let Some(server) = self.askpass.lock().unwrap_or_else(PoisonError::into_inner).take() {
            drop(server);
        }
    }
}

/// Live view of the MCP activity log: the log's change hook only signals; a worker coalesces bursts (≤ 10 events per
/// second, rule in `25-rust.md`) and sends the changed entries as `mcp-log` (`{"entries":[…]}`). It also sends
/// `mcp-busy` (true/false) when the tray's MCP badge turns on or off – while it is on, the worker looks again every
/// 500 ms, because the badge outlasts the call (`BUSY_LINGER_MS`) and nothing else would clear it.
fn relay_mcp_log(app: &AppHandle, log: &Arc<molecp_data::mcp_log::McpLog>) {
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::Duration;

    let (tx, rx) = std::sync::mpsc::channel::<()>();
    log.set_on_change(Box::new(move || {
        let _ = tx.send(());
    }));
    let weak = Arc::downgrade(log);
    let app = app.clone();
    std::thread::spawn(move || {
        let mut busy = false;
        loop {
            let changed = if busy {
                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(()) => true,
                    Err(RecvTimeoutError::Timeout) => false,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                if rx.recv().is_err() {
                    return;
                }
                true
            };
            if changed {
                std::thread::sleep(Duration::from_millis(100));
                while rx.try_recv().is_ok() {}
            }
            let Some(log) = weak.upgrade() else { return };
            if changed {
                let entries = log.take_changes();
                if !entries.is_empty() {
                    let _ = app.emit("mcp-log", serde_json::json!({ "entries": entries }));
                }
            }
            let now_busy = log.busy();
            if now_busy != busy {
                busy = now_busy;
                let _ = app.emit("mcp-busy", busy);
            }
        }
    });
}

/// Monitor (ADR 0058): `monitors.yaml` in the data folder, its state as the event `monitor`, notifications with a
/// click that opens the Monitor tab. The scheduler idles while the setting is off.
fn start_monitor(
    app: &AppHandle,
    access: &Arc<EngineAccess>,
    secrets: &Arc<dyn SecretAccess>,
) -> Arc<molecp_data::monitor::Monitor> {
    let monitor = molecp_data::monitor::Monitor::new(
        molecp_platform::paths::data_dir().join("monitors.yaml"),
        access.clone(),
        secrets.clone(),
    );
    // Every check sends two changes (start, result) and each event carries the whole view to every window: a burst
    // of changes becomes one event at most every 250 ms (events ≤ 10/s, rule 25), sent by an own thread – the hook
    // runs on the scheduler's threads.
    let (changed, pending) = std::sync::mpsc::channel::<()>();
    monitor.set_on_change(Box::new(move || {
        let _ = changed.send(());
    }));
    let events = app.clone();
    let weak = Arc::downgrade(&monitor);
    std::thread::spawn(move || {
        while pending.recv().is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(250));
            while pending.try_recv().is_ok() {}
            match weak.upgrade() {
                Some(m) => {
                    let _ = events.emit("monitor", m.view());
                }
                None => break,
            }
        }
    });
    match molecp_platform::notify::Notifier::new("MoleCP") {
        Ok(notifier) => {
            let click_app = app.clone();
            monitor.set_on_notice(Box::new(move |notice| {
                let open = click_app.clone();
                let click: molecp_platform::notify::ClickHandler = Arc::new(move || {
                    crate::commands::open_main(&open, Some("monitor"), None);
                });
                let notification = molecp_platform::notify::Notification {
                    tag: format!("monitor-{}", notice.id),
                    title: notice.title.clone(),
                    body: notice.body.clone(),
                    action: None,
                };
                let _ = notifier.show(&notification, Some(click));
            }));
        }
        Err(e) => eprintln!("monitor notifications: {e}"),
    }
    monitor.start();
    monitor
}
