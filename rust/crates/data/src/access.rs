//! What this crate needs from the rest of the app. The app implements the traits on top of the engine (tunnels,
//! settings), the askpass/secret layer (`molecp-auth`) and the UI (approval dialog) – this crate never starts ssh,
//! never reads the secret store itself and never shows a window.

use std::sync::Arc;

use molecp_catalog::ai_access::{AccessAnswer, AccessDialog};
pub use molecp_engine::files::StreamEnd;
use molecp_engine::servers::Catalog;
use molecp_engine::settings::Settings;
pub use molecp_ssh::remote_cmd::{Listed, ListedKind};
pub use molecp_ssh::secrets::{Secret, StoredSecret};

/// Tunnel state of a server (with the detail texts the control socket reports).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelStatus {
    Disconnected,
    /// Progress text ("Connecting to jump host …", "Touch your security key").
    Connecting(String),
    Connected,
    /// Error text of the failed attempt.
    Failed(String),
}

impl TunnelStatus {
    /// Value of `status` in the control socket's server list.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Disconnected => "disconnected",
            Self::Connecting(_) => "connecting",
            Self::Connected => "connected",
            Self::Failed(_) => "failed",
        }
    }

    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Connecting(text) | Self::Failed(text) => Some(text),
            Self::Disconnected | Self::Connected => None,
        }
    }
}

/// Servers, settings and tunnels – implemented by the app on top of the engine.
pub trait TunnelInfo: Send + Sync {
    /// The loaded connections (with `load_error`).
    fn servers(&self) -> Arc<Catalog>;
    /// Snapshot of the current settings (database logins, paths, `ui` map, Connect selection, MCP switch).
    fn settings(&self) -> Settings;
    /// Changes the settings and saves them (the engine owns the settings file). Used for database logins and the
    /// Data tab's stored state (`ui` map).
    fn update_settings(&self, change: &mut dyn FnMut(&mut Settings));
    fn tunnel_state(&self, id: &str) -> TunnelStatus;
    /// Connected, connecting or queued (tunnel active).
    fn is_active(&self, id: &str) -> bool;
    /// Local port of forward `index` of the server (`None` = off or invalid).
    fn forward_port(&self, id: &str, index: usize) -> Option<u16>;
    /// Starts the tunnel through the normal path (queue, askpass, status) – only after the user's approval or click.
    fn connect(&self, id: &str);
    /// Ends a tunnel an AI assistant opened (ADR 0076, "then disconnect").
    fn disconnect(&self, id: &str) {
        let _ = id;
    }
    /// The user works over this tunnel (Data tab): an AI assistant's task must not close it (ADR 0076).
    fn note_user(&self, tunnel: &str) {
        let _ = tunnel;
    }
    /// Why connections cannot be started right now (user name missing, connections.yaml broken, …).
    fn connection_blocker(&self) -> Option<String>;
    /// The app's remote file sessions – `SQLite` modules read their file through them (ADR 0052).
    fn files(&self) -> Option<Arc<dyn RemoteFiles>> {
        None
    }
    /// Writes the connections store (atomically, 0600) and reloads the servers – a change an AI assistant proposed
    /// and the user applied (ADR 0065). `renames`: old → new name of a renamed connection (settings keyed by it
    /// follow, as when saving in Connections).
    fn save_connections(
        &self,
        file: &molecp_core::connections::ConnectionsFile,
        renames: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        let _ = (file, renames);
        Err("Saving connections is not available".into())
    }

    /// [`Self::save_connections`] for a change of an assistant the user takes back or applies again (ADR 0087).
    ///
    /// # Errors
    /// Like [`Self::save_connections`].
    fn save_undone(
        &self,
        file: &molecp_core::connections::ConnectionsFile,
        renames: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        self.save_connections(file, renames)
    }
}

/// Saved secrets of database logins (account `database <id>`), implemented on top of `molecp-auth`.
pub trait SecretAccess: Send + Sync {
    /// `interactive`: a locked store may be unlocked (Touch ID / password prompt) – only for actions the user or an
    /// AI assistant asked for; automatic catalog updates pass `false` and must never cause a prompt.
    fn stored_secret(&self, account: &str, interactive: bool) -> StoredSecret;
    /// Saves the value (and remembers it for this session as verified).
    fn save(&self, account: &str, value: &Secret);
    /// Removes the saved value and forgets it for this session.
    fn delete(&self, account: &str);
    /// Counts the locks (timeout, "Lock now", key removal): values remembered beside the store – a client certificate
    /// exported from the Keychain (ADR 0070) – are forgotten when it changed.
    fn lock_generation(&self) -> u64 {
        0
    }
    /// Runs something that shows a system prompt (the Keychain's export question), so the focused window gets the
    /// focus back afterwards (rule 25: `focus::keep`).
    fn system_prompt(&self, run: &mut dyn FnMut()) {
        run();
    }
}

/// Login, listing and reading of remote file sources (ADR 0037) – implemented by the app on top of the engine
/// (shared session master; SFTP client or SCP). `key` is the source id. Every call blocks.
pub trait RemoteFiles: Send + Sync {
    /// Logs in (only after the user's approval or click) and returns the login folder. `module` = the files module's
    /// key (`files` = the unnamed one, ADR 0048) – unused for the mount.
    fn open(&self, key: &str, server: &str, module: &str, mount: bool, scp: bool) -> Result<String, String>;
    fn is_open(&self, key: &str) -> bool;
    fn close(&self, key: &str);
    fn list(&self, key: &str, path: &str) -> Result<Vec<Listed>, String>;
    fn stat(&self, key: &str, path: &str) -> Result<Listed, String>;
    /// Streams the file to `sink` until EOF or `sink` returns `false`.
    fn read(&self, key: &str, path: &str, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String>;
    /// Runs a command on the server of an open session with `stdin` (`sqlite3`, ADR 0052); stdout or the error.
    fn run(&self, key: &str, command: &str, stdin: &[u8]) -> Result<String, String>;
    /// Runs a command like [`Self::run`] and streams stdout to `sink` (log modules, ADR 0062): ended when `sink`
    /// returns `false`, after `limit`, or – also while no output comes – when the user stops the AI assistant's call
    /// (`crate::cancel::flag` of the calling thread).
    fn run_stream(
        &self,
        key: &str,
        command: &str,
        stdin: &[u8],
        limit: std::time::Duration,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<StreamEnd, String> {
        let _ = (key, command, stdin, limit, sink);
        Err("Streaming is not available".into())
    }
    /// Reads a file of an SFTP session from byte `start` (log modules without shell access, ADR 0062).
    fn read_from(&self, key: &str, path: &str, start: u64, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        let _ = (key, path, start, sink);
        Err("Reading from an offset is not available".into())
    }
}

/// The user's answer to "store file summaries?" (ADR 0037).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryAnswer {
    /// "Yes" (always).
    Always,
    /// "Yes, ask once per session" – or "Allow" in a later session.
    Session,
    /// "Never".
    Never,
    /// "Not now" (later sessions in session mode) / dialog closed.
    NotNow,
}

/// The user's decision on a configuration change an AI assistant proposed (ADR 0065).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalDecision {
    Apply,
    Decline,
    /// "Decline All from <assistant>": this one and the other waiting proposals of the same assistant.
    DeclineAll,
    /// "Open in Editor…": the proposal goes into the editor as an unsaved draft.
    Editor,
    /// No answer in time, or the window was closed.
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalAnswer {
    pub decision: ProposalDecision,
    /// "Answer with a note…" – sent back to the assistant.
    pub note: Option<String>,
    /// The dialog's checkbox: "Use in Connect and the menu bar" (new connection) / "Start checking right away" (new
    /// Monitor check).
    pub option: bool,
}

/// The dialogs before an AI assistant gets something (ADR 0015, 0076): no Return/Escape shortcuts, on all Spaces.
pub trait Approver: Send + Sync {
    /// The collected requests of one assistant session (ADR 0076): one dialog with a switch per connection. Blocks
    /// until the user decided; default: nothing is allowed.
    fn ask_access(&self, session: u64, dialog: &AccessDialog) -> AccessAnswer {
        let _ = (session, dialog);
        AccessAnswer::default()
    }

    /// Another request joined the open dialog of the session.
    fn update_access(&self, session: u64, dialog: &AccessDialog) {
        let _ = (session, dialog);
    }

    /// The assistant is gone: the session's dialog closes.
    fn withdraw_access(&self, session: u64) {
        let _ = session;
    }

    /// Before every call of a remote MCP tool the user classified as writing (ADR 0034). `server`: "connection ·
    /// module", `arguments`: the call's arguments as JSON text. Blocks until decided; default: not allowed.
    fn ask_remote_write(&self, server: &str, tool: &str, arguments: &str, client: Option<&str>) -> bool {
        let _ = (server, tool, arguments, client);
        false
    }

    /// Before every call of an API operation the user classified as writing (ADR 0060). `api`: "connection · module",
    /// `operation`: "POST /invoices", `request`: method, path and body as sent. Default: not allowed.
    fn ask_api_write(&self, api: &str, operation: &str, request: &str, client: Option<&str>) -> bool {
        let _ = (api, operation, request, client);
        false
    }

    /// An AI assistant called a tool of a remote MCP server that needs a login (OAuth, ADR 0034): ask like a tunnel
    /// approval instead of failing with "not logged in" (user's wish 2026-11-26). Default: not allowed.
    fn ask_remote_login(&self, server: &str, client: Option<&str>) -> bool {
        let _ = (server, client);
        false
    }

    /// An AI assistant wants to store a file summary. `first`: nothing chosen yet – the one-time dialog with
    /// "Yes" / "Yes, ask once per session" / "Never"; otherwise (session mode) "Allow for this session?".
    fn ask_summary_consent(&self, source: &str, first: bool, client: Option<&str>) -> SummaryAnswer {
        let _ = (source, first, client);
        SummaryAnswer::NotNow
    }

    /// A configuration change an AI assistant proposed (ADR 0065): `proposal` is the dialog's content (kind
    /// `configChange`, built by `proposals`). Blocks until decided or `timeout`; default: declined.
    fn ask_config_change(&self, proposal: &serde_json::Value, timeout: std::time::Duration) -> ProposalAnswer {
        let _ = (proposal, timeout);
        ProposalAnswer {
            decision: ProposalDecision::Decline,
            note: None,
            option: false,
        }
    }

    /// "Open in Editor…" of a proposed connection: the main window's Connections page gets `block` as an unsaved
    /// draft (ADR 0065).
    fn open_proposal_in_editor(&self, block: &str) -> Result<(), String> {
        let _ = block;
        Err("No editor available".into())
    }

    /// Opens the login page in the system browser (after `ask_remote_login`).
    fn open_url(&self, url: &str) -> Result<(), String> {
        let _ = url;
        Err("No browser available".into())
    }
}
