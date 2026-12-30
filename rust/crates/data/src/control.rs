//! Control socket of the running app for the MCP mode (ADR 0015, 0019, 0025, 0031): lists the
//! databases (one entry per MySQL/PostgreSQL forward: `<server>` for the first, `<server>/<forward>` for further ones)
//! and their tunnel status, asks the user before opening a tunnel and runs
//! read-only queries with the user's database login – the password stays in the app. The MCP process never starts
//! ssh itself.
//!
//! Protocol – one
//! request per connection, one JSON object per line:
//! ```text
//! {"op":"servers"}                → {"ok":true,"enabled":…,"user":…,"glossary":…,"servers":[…]} – only servers selected
//!                                   for Connect or with an active tunnel; "all":true lists every server, each with
//!                                   "connect":true|false (ADR 0025)
//! {"op":"connect","server":"id"}  → {"ok":true,"result":"approved|denied|active"} – blocks while the dialog shows
//!                                   ("recent":true = denied less than a minute ago, no dialog)
//! {"op":"refreshCatalog","server":"id"} → {"ok":true} – starts a catalog update in the background
//! {"op":"refreshCatalog","server":"id","wait":true} → {"ok":true,"text":"…"} – collects it now (MCP refresh_catalog)
//! {"op":"query","server":"id","sql":"…","database":"…","max_rows":1000} → {"ok":true,"text":"…","failed":false}
//! {"op":"browse","server":"id","table":"schema.table","filter":"…","order":"a DESC, b","limit":100,"offset":0,
//!  "database":"…"}                 → like query – the statement is built by `TableQuery` (Data tab, ADR 0027)
//! {"op":"structure","server":"id","table":"schema.table"} → {"ok":true,"text":"Keys:…"} – keys and foreign keys,
//!                                   read live (MCP describe_table); never prompts for a locked password
//! {"op":"remoteTools"}            → {"ok":true,"tools":[{name,description,inputSchema,write}],"waiting":["…"]} –
//!                                   reviewed remote MCP tools (ADR 0034); servers without (all) tools and why
//! {"op":"remoteCall","name":"…","arguments":{…}} → {"ok":true,"result":{…}} or {"ok":true,"text":"…","isError":true}
//!                                   – asks before a write tool and before opening the connection's tunnel
//! {"op":"fileTools"}              → {"ok":true,"tools":[…]} – the file tools (ADR 0037; without
//!                                   save_file_summary when the user chose "Never")
//! {"op":"files","name":"…","arguments":{…}} → {"ok":true,"text":"…","isError":false|true} – asks before access
//! {"op":"monitorTools"}           → {"ok":true,"tools":[…]} – monitor_status / monitor_page while Monitor and its
//!                                   MCP switch are on (ADR 0058)
//! {"op":"monitor","name":"…","arguments":{…}} → {"ok":true,"text":"…","isError":false|true}
//! {"op":"apiTools"}              → {"ok":true,"tools":[…]} – api_list / api_describe / api_call while an API module
//!                                   offers an operation (ADR 0060)
//! {"op":"api","name":"…","arguments":{…}} → {"ok":true,"text":"…","isError":false|true} – excluded operations get
//!                                   the answer of an unknown one and are recorded as `excluded`
//! {"op":"configTools"}           → {"ok":true,"tools":[…]} – read_config / propose_config_change while an area of
//!                                   AI Assistants → Access → Changes is on (ADR 0065)
//! {"op":"config","name":"…","arguments":{…}} → {"ok":true,"text":"…","isError":false|true} – a proposal blocks
//!                                   until the user decided in the dialog (at most 10 minutes)
//! {"op":"logTools"}              → {"ok":true,"tools":[…]} – the log tools while a log module is shared (ADR 0062)
//! {"op":"logs","name":"…","arguments":{…}} → {"ok":true,"text":"…","isError":false|true} – asks before access
//! {"op":"logFind","keywords":"…"} → {"ok":true,"hits":[[source, "format log, fields: …"],…]} – for find_data
//! {"op":"logOverview"}           → {"ok":true,"text":"…"} – the "Server logs: n log sources" line for list_servers
//! {"op":"apiFind","keywords":"…"} → {"ok":true,"hits":[[api, "operationId GET /path – summary"],…]} – visible
//!                                   operations for a find_data answer (never excluded ones)
//! {"op":"logStart","tool":"…","arguments":{…},"session":<pid>} → {"ok":true,"call":"<id>"|null} – MCP activity log
//!                                   (ADR 0040; `null` = the log is off)
//! {"op":"logEnd","call":"<id>","error":"…"|null,"ms":12,"bytes":340} → {"ok":true} (error = text of a failed call)
//! "call":"<id>" on connect / query / browse / structure / files / remoteCall attaches what the app executed to that log entry
//! {"op":"parallel"}             → {"ok":true,"enabled":…,"overall":4,"perServer":2,"maxCalls":16,"waitSeconds":60} –
//!                                   limits of parallel calls (ADR 0068)
//! "batch":"<id>","part":<n> on logStart, "waited":<ms> on logEnd – parts of a run_parallel batch (ADR 0068)
//! {"op":"mcpSession","relay":1}  → {"ok":true}, then the connection carries one MCP session (JSON-RPC lines both
//!                                   ways) served by `mcp_stdio::run` inside the app – `molecp-cli --mcp` is only the
//!                                   relay (ADR 0069); another relay version → {"ok":false,"error":"…"}
//! {"op":"hello"}                  → {"ok":true} – heartbeat of `--mcp` processes from before ADR 0069
//! errors                          → {"ok":false,"error":"…"}
//! ```
//! Any local process of the user can connect (the socket is 0600 in the user's temp/runtime folder; connections of
//! another uid are closed without an answer – `peer::is_same_user`), so the app checks every statement again and asks
//! before every tunnel.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use molecp_catalog::ai_access::{Denied, Reach, Resource, Scope, Target, TargetKind};
use molecp_core::models::{AiAccess, DatabaseEngine, DatabaseSource, ServerEntry};
use molecp_core::text::trim_blank;
use molecp_engine::servers::View;
use molecp_platform::peer::{self, BindError, LocalStream, SocketIdentity};
use molecp_sql::data_rules::{self, Refusal, Refused};
use molecp_sql::key_rules::KeyGuard;
use molecp_sql::structure::TableStructure;
use molecp_sql::table::{self, TableQuery, TableRef};
use molecp_sql::{client, read_only, variables};
use serde_json::{Map, Value, json};

use crate::access::{Approver, SecretAccess, TunnelInfo, TunnelStatus};
use crate::ai_requests::{AiRequests, Asker, Caller};
use crate::data_rules::{AiGuard, Rules};
use crate::db;
use crate::glossary_store;
use crate::logins;
use crate::mcp_log::McpLog;
use crate::remote::{Endpoint, RemoteError};
use crate::task_hooks::Relays;
use crate::updater::CatalogUpdater;

/// Answer text while the MCP mode is disabled.
pub const DISABLED: &str = molecp_catalog::mcp::DISABLED;
/// Request lines longer than this are dropped.
pub const MAX_REQUEST_LINE: usize = 65_536;
/// Answers may be long (query text up to 80 000 characters, JSON-escaped; `read_file` of a binary file carries it
/// base64-encoded – up to `MAX_FILE_SIZE_MB` = 100 MB → ≈134 MB). A client limited to 64 KiB would take a longer
/// answer for "app not running"; the client reads up to this.
pub const MAX_RESPONSE_LINE: usize = 160 * 1024 * 1024;

/// Default socket: macOS `$TMPDIR/molecp-control-<uid>.sock` (one app instance per socket), Linux
/// `$XDG_RUNTIME_DIR/molecp-control.sock`.
pub fn default_socket_path() -> PathBuf {
    peer::socket_path("control")
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `text` cut to `max` characters for a write-approval dialog, with a visible note when it was cut – an approval must
/// never hide what the assistant actually sends (security check 2026-12-22).
fn shortened(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_owned();
    }
    let shown: String = text.chars().take(max).collect();
    format!("{shown}\n… ({max} of {total} characters shown)")
}

/// Reads one `\n`-terminated line of at most `max` bytes (`None`: EOF before the newline, too long, not UTF-8).
pub fn read_line_limited(reader: &mut impl std::io::BufRead, max: usize) -> Option<String> {
    let mut data = Vec::new();
    let limit = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
    reader.take(limit).read_until(b'\n', &mut data).ok()?;
    if data.last() != Some(&b'\n') {
        return None;
    }
    data.pop();
    String::from_utf8(data).ok()
}

// MARK: Client side (MCP process)

/// Sends one request to the running app. `None` = app not running (or too old to know the socket).
pub fn send(path: &Path, request: &Value) -> Option<Value> {
    let mut stream = peer::connect_own(path).ok()?; // the app as this user, never another user's socket (ADR 0046)
    let line = format!("{request}\n");
    stream.write_all(line.as_bytes()).ok()?;
    let mut reader = BufReader::new(stream);
    let answer = read_line_limited(&mut reader, MAX_RESPONSE_LINE)?;
    serde_json::from_str::<Value>(&answer).ok().filter(Value::is_object)
}

// MARK: Server side (app)

fn error(text: impl Into<String>) -> Value {
    json!({"ok": false, "error": text.into()})
}

/// `as? Int` of a JSON number (integers, and doubles without fraction like Foundation's `NSNumber`).
fn json_int(value: Option<&Value>) -> Option<i64> {
    let number = value?.as_number()?;
    number.as_i64().or_else(|| {
        number
            .as_f64()
            .filter(|f| f.fract() == 0.0 && f.abs() < 9.0e15)
            .map(|f| {
                #[allow(clippy::cast_possible_truncation)]
                let int = f as i64;
                int
            })
    })
}

/// Answers control requests; owns the approval flow.
pub struct ControlHandler {
    pub app: Arc<dyn TunnelInfo>,
    pub secrets: Arc<dyn SecretAccess>,
    pub approver: Arc<dyn Approver>,
    pub updater: Arc<CatalogUpdater>,
    /// Remote MCP servers (gateway, ADR 0034).
    pub remote: Arc<crate::remote::Remote>,
    /// File access (ADR 0037) – set by the app after start (`None`: the file tools answer "not available").
    files: Mutex<Option<Arc<crate::files::FileAccess>>>,
    /// MCP activity log (ADR 0040) – set by the app after start (`None`: calls are not recorded).
    log: Mutex<Option<Arc<McpLog>>>,
    /// Monitor (ADR 0058) – set by the app after start.
    monitor: Mutex<Option<Arc<crate::monitor::Monitor>>>,
    /// API modules (ADR 0060) – set by the app after start.
    apis: Mutex<Option<Arc<crate::api::Apis>>>,
    /// Log modules (ADR 0062) – set by the app after start.
    logs: Mutex<Option<Arc<crate::logs::LogAccess>>>,
    /// Words no glossary term explains (ADR 0084) – set by the app after start.
    gaps: Mutex<Option<Arc<crate::glossary_gaps::GlossaryGaps>>>,
    /// Configuration changes proposed by AI assistants (ADR 0065): waiting proposals per assistant.
    proposals: crate::proposals::Proposals,
    /// Calls the user can stop on the Activity page ([`crate::cancel`]).
    calls: crate::cancel::Calls,
    /// Requests and grants of the assistants (ADR 0076).
    pub requests: Arc<AiRequests>,
    /// The task each session works on: when its client's hook last reported one (Unix ms) – groups the activity log
    /// (ADR 0087).
    tasks: Mutex<HashMap<u64, i64>>,
    /// Which processes run the open sessions – for the hooks of the coding agents ([`crate::task_hooks`]).
    relays: Mutex<Relays>,
    /// One approval dialog at a time.
    dialog: Mutex<()>,
    /// One browser login for a call at a time, and how many finished per module (key = secret account): calls of
    /// one server run in parallel (ADR 0068 addendum 2026-12-16) – a call that waited while another logged in sends
    /// again instead of asking a second time.
    login_running: Mutex<()>,
    logins_done: Mutex<HashMap<String, u64>>,
}

impl std::fmt::Debug for ControlHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ControlHandler").finish_non_exhaustive()
    }
}

impl ControlHandler {
    pub fn new(
        app: Arc<dyn TunnelInfo>,
        secrets: Arc<dyn SecretAccess>,
        approver: Arc<dyn Approver>,
        updater: Arc<CatalogUpdater>,
        remote: Arc<crate::remote::Remote>,
    ) -> Self {
        Self {
            app,
            secrets,
            approver,
            updater,
            remote,
            files: Mutex::new(None),
            log: Mutex::new(None),
            monitor: Mutex::new(None),
            apis: Mutex::new(None),
            logs: Mutex::new(None),
            gaps: Mutex::new(None),
            calls: crate::cancel::Calls::default(),
            proposals: crate::proposals::Proposals::default(),
            requests: Arc::default(),
            relays: Mutex::default(),
            tasks: Mutex::default(),
            dialog: Mutex::new(()),
            login_running: Mutex::new(()),
            logins_done: Mutex::new(HashMap::new()),
        }
    }

    fn logins_done(&self, account: &str) -> u64 {
        locked(&self.logins_done).get(account).copied().unwrap_or(0)
    }

    fn login_finished(&self, account: &str) {
        *locked(&self.logins_done).entry(account.to_owned()).or_default() += 1;
    }

    pub fn set_files(&self, files: Arc<crate::files::FileAccess>) {
        *locked(&self.files) = Some(files);
    }

    pub fn set_monitor(&self, monitor: Arc<crate::monitor::Monitor>) {
        *locked(&self.monitor) = Some(monitor);
    }

    pub fn set_apis(&self, apis: Arc<crate::api::Apis>) {
        *locked(&self.apis) = Some(apis);
    }

    pub fn set_logs(&self, logs: Arc<crate::logs::LogAccess>) {
        *locked(&self.logs) = Some(logs);
    }

    pub fn set_gaps(&self, gaps: Arc<crate::glossary_gaps::GlossaryGaps>) {
        *locked(&self.gaps) = Some(gaps);
    }

    /// The store of unexplained words and the days it keeps, while the user has it switched on (ADR 0084).
    pub fn gaps(&self) -> Option<(Arc<crate::glossary_gaps::GlossaryGaps>, u32)> {
        let settings = self.app.settings();
        let gaps = locked(&self.gaps).clone()?;
        settings.glossary_gaps.then_some((gaps, settings.glossary_gap_days))
    }

    pub fn set_log(&self, log: Arc<McpLog>) {
        *locked(&self.log) = Some(log);
    }

    /// Changes the log entry of the request's call (`"call"`), if the log records it.
    fn log_update(&self, request: &Value, change: impl FnOnce(&mut molecp_catalog::mcp_log::Entry)) {
        let Some(id) = request.get("call").and_then(Value::as_str) else {
            return;
        };
        if let Some(log) = locked(&self.log).clone() {
            log.update(id, change);
        }
    }

    /// A request from the socket: a logged call that does work (database, files, logs, APIs, remote MCP, Monitor)
    /// runs so that the user can stop it on the Activity page ([`Self::cancel`]). Connecting a tunnel and proposing a
    /// change are left out – they wait for a dialog the user answers instead, and a proposal applied after an early
    /// "cancelled" would contradict the assistant's answer.
    pub fn handle_call<'a>(self: &Arc<Self>, request: &Value, caller: impl Into<Caller<'a>>) -> Value {
        let caller = caller.into();
        let op = request.get("op").and_then(Value::as_str);
        let stoppable = matches!(
            op,
            Some(
                "query"
                    | "browse"
                    | "structure"
                    | "refreshCatalog"
                    | "remoteCall"
                    | "files"
                    | "monitor"
                    | "api"
                    | "logs"
            )
        );
        let call = request.get("call").and_then(Value::as_str).filter(|_| stoppable);
        let Some(call) = call else {
            return self.handle(request, caller);
        };
        let this = Arc::clone(self);
        let request_copy = request.clone();
        let (client, session) = (caller.client.map(str::to_owned), caller.session);
        self.calls.run(call, move || {
            this.handle(&request_copy, Caller::session(client.as_deref(), session))
        })
    }

    /// "Stop" on the Activity page: the assistant gets [`crate::cancel::CANCELLED`] at once, the work stops where it
    /// can ([`crate::cancel`]); the entry ends as cancelled. `false` = the call is not running (any more) or cannot be
    /// stopped.
    pub fn cancel(&self, call: &str) -> bool {
        if !self.calls.is_running(call) {
            return false;
        }
        // the detail first: the MCP process reports the end right after it got the "cancelled" answer
        if let Some(log) = locked(&self.log).clone() {
            log.update(call, |e| {
                e.detail(molecp_catalog::mcp_log::CANCELLED_DETAIL, "by the user");
            });
        }
        self.calls.cancel(call)
    }

    /// The call can be stopped now.
    pub fn can_cancel(&self, call: &str) -> bool {
        self.calls.is_running(call)
    }

    /// `logStart`: a call id while MCP access is on, `null` otherwise (the MCP process then sends nothing more). The
    /// live view always gets the call; day files only while "Write log files" is on (ADR 0040 addendum 2026-11-30).
    fn log_start(&self, request: &Value, caller: Caller<'_>) -> Value {
        let settings = self.app.settings();
        let log = locked(&self.log).clone();
        let (Some(log), true) = (log, settings.mcp_enabled) else {
            return json!({"ok": true, "call": null});
        };
        let tool = request.get("tool").and_then(Value::as_str).unwrap_or_default();
        let arguments = request.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let session = json_int(request.get("session"))
            .and_then(|p| u32::try_from(p).ok())
            .unwrap_or_default();
        let files = settings.mcp_log_enabled.then_some(settings.mcp_log_days);
        let id = log.start(files, settings.mcp_log_days, caller.client, session, tool, &arguments);
        let task = locked(&self.tasks).get(&caller.session).copied();
        log.update(&id, |e| {
            e.task = task;
            e.connection = self.connection_of(e);
        });
        if let Some(batch) = request.get("batch").and_then(Value::as_str) {
            let part = json_int(request.get("part")).and_then(|p| u32::try_from(p).ok());
            let calls = arguments.get("calls").and_then(Value::as_array).map(Vec::len);
            log.update(&id, |e| {
                e.in_batch(batch, part);
                if let (None, Some(n)) = (part, calls) {
                    e.detail("calls", &n.to_string());
                }
            });
        }
        json!({"ok": true, "call": id})
    }

    /// The connection of a call's target (`shop-db1/mysql`, `files:reports1/logs`, `log:web1/access`): any alias in any
    /// letter case, like the tools take it. Several targets or an unknown one = `None`.
    fn connection_of(&self, e: &molecp_catalog::mcp_log::Entry) -> Option<String> {
        use molecp_catalog::mcp_log::Kind;
        if !matches!(e.kind, Kind::Database | Kind::Files | Kind::Logs | Kind::Api) {
            return None;
        }
        let target = e.target.as_deref()?;
        let target = target.split_once(':').map_or(target, |(_, t)| t);
        let name = target.split(['/', ' ']).next()?.to_lowercase();
        if target.contains(", ") {
            return None;
        }
        let catalog = self.app.servers();
        let is_it = |names: &[String]| names.iter().any(|n| n.to_lowercase() == name);
        // the runtime view first (what the database tools search), then connections without a host (APIs, folders)
        let server = catalog
            .database_servers()
            .find(|s| is_it(&s.names))
            .map(|s| s.id.clone());
        server.or_else(|| {
            let mut all = catalog.file.connections.iter();
            all.find(|c| is_it(&c.names)).map(|c| c.name().to_owned())
        })
    }

    /// The client's hook reported the start or end of a task.
    fn task_reported(&self, session: u64) {
        locked(&self.tasks).insert(session, molecp_platform::time::unix_millis());
    }

    /// A refusal of the user (or a block) in the activity log.
    fn log_refusal(&self, request: &Value, why: Option<&'static str>) {
        let Some(why) = why else { return };
        self.log_update(request, |e| {
            e.detail("approval", "denied");
            e.detail("refusal", why);
            e.set_status(molecp_catalog::mcp_log::Status::Denied);
        });
    }

    fn log_end(&self, request: &Value) -> Value {
        let id = request.get("call").and_then(Value::as_str).unwrap_or_default();
        let error = request.get("error").and_then(Value::as_str);
        let number = |key: &str| json_int(request.get(key)).and_then(|n| u64::try_from(n).ok());
        if let Some(log) = locked(&self.log).clone() {
            if let Some(waited) = number("waited").filter(|w| *w > 0) {
                log.update(id, |e| e.waited_ms = Some(waited));
            }
            log.end(id, error, number("ms").unwrap_or_default(), number("bytes"));
        }
        json!({"ok": true})
    }

    fn file_tools(&self) -> Value {
        let summaries = self.app.settings().file_summaries != Some(molecp_engine::settings::SummaryConsent::Never);
        let available = locked(&self.files).is_some();
        let tools = if available {
            molecp_catalog::files::tools(summaries)
        } else {
            Vec::new()
        };
        json!({"ok": true, "tools": tools})
    }

    fn file_call(&self, request: &Value, caller: Caller<'_>) -> Value {
        let name = request.get("name").and_then(Value::as_str).unwrap_or_default();
        let arguments = request.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let Some(files) = locked(&self.files).clone() else {
            return json!({"ok": true, "text": "File access is not available in this MoleCP", "isError": true});
        };
        let asker = self.asker(caller);
        let mut result = files.call(name, &arguments, &asker);
        self.log_refusal(request, asker.refusal().filter(|_| result.is_err()));
        self.point_to_logs(name, &arguments, &mut result);
        if name == "read_file" && result.is_ok() {
            let arg = |key: &str| arguments.get(key).and_then(Value::as_str).unwrap_or_default();
            if let Some((size, sha256)) = files.file_version(arg("source"), arg("path")) {
                self.log_update(request, |e| {
                    if let Some(size) = size {
                        e.detail("size", &size.to_string());
                    }
                    if let Some(sha256) = &sha256 {
                        e.detail("sha256", sha256);
                    }
                });
            }
        }
        match result {
            Ok(answer) => {
                let mut reply = json!({"ok": true, "text": answer.text, "isError": false});
                if let Some(attachment) = &answer.attachment {
                    reply["attachment"] = attachment.to_mcp();
                }
                reply
            }
            Err(text) => json!({"ok": true, "text": text, "isError": true}),
        }
    }

    /// Server logs are log sources, not files: assistants that look for them with the file tools get pointed to the
    /// log tools – the user should not need to know how MoleCP shares them (2026-12-14: `access_files` on a connection
    /// with only log modules answered "Unknown file source" and the assistant gave up).
    fn point_to_logs(&self, name: &str, arguments: &Value, result: &mut Result<crate::files::FileAnswer, String>) {
        let Some(logs) = locked(&self.logs).clone() else { return };
        let arg = |key: &str| arguments.get(key).and_then(Value::as_str).unwrap_or_default();
        match (name, result) {
            ("list_file_sources", Ok(answer)) => answer.text.push_str(&logs.overview_pointer()),
            ("find_files", Ok(answer)) => {
                answer
                    .text
                    .push_str(&molecp_logs::tools::keyword_pointer(&logs.find(arg("keywords"))));
            }
            (_, Err(text)) if text.starts_with(crate::files::UNKNOWN_SOURCE) => {
                text.push_str(&logs.connection_pointer(arg("source")));
            }
            _ => {}
        }
    }

    /// A database by any alias of its server, case-insensitive: `alias` = the first database, `alias/<forward>` a
    /// further one (ADR 0031).
    fn find(&self, name: Option<&Value>) -> Option<(ServerEntry, DatabaseSource)> {
        let wanted = trim_blank(name?.as_str()?).to_lowercase();
        let (alias, forward) = match wanted.split_once(DatabaseSource::SEPARATOR) {
            Some((alias, forward)) => (alias, Some(forward)),
            None => (wanted.as_str(), None),
        };
        let catalog = self.app.servers();
        let server = catalog
            .database_servers()
            .find(|s| s.names.iter().any(|n| n.to_lowercase() == alias))?;
        // `ai: off` and databases switched off on this device (ADR 0053) are unknown to AI assistants
        let settings = self.app.settings();
        let sources: Vec<DatabaseSource> = server
            .database_sources()
            .into_iter()
            .filter(|s| s.ai != AiAccess::Off && !settings.module_off(&server.id, &s.label))
            .collect();
        let source = match forward {
            None => sources.into_iter().next(),
            Some(forward) => {
                let id = format!("{}{}{forward}", server.id, DatabaseSource::SEPARATOR).to_lowercase();
                sources
                    .into_iter()
                    .find(|s| s.id.to_lowercase() == id || (s.primary && s.label.to_lowercase() == forward))
            }
        }?;
        Some((server.clone(), source))
    }

    /// Servers the user works with: ticked for Connect, or with an active tunnel (also one connected by name).
    fn in_connect(&self, server: &ServerEntry, connect_servers: &std::collections::BTreeSet<String>) -> bool {
        // a SQLite file on this computer (no host) is in scope like a local folder (ADR 0052)
        server.host.is_empty() || connect_servers.contains(&server.id) || self.app.is_active(&server.id)
    }

    /// One request (blocks while an approval dialog is shown or a query runs).
    pub fn handle<'a>(&self, request: &Value, caller: impl Into<Caller<'a>>) -> Value {
        let caller = caller.into();
        let requester = caller.client;
        let op = request.get("op").and_then(Value::as_str);
        let name = request.get("server");
        let server_text = || name.and_then(Value::as_str).unwrap_or_default().to_owned();
        match op {
            Some("servers") => self.server_list(request.get("all").and_then(Value::as_bool) == Some(true)),
            Some("logStart") => self.log_start(request, caller),
            Some("logEnd") => self.log_end(request),
            // heartbeat of a `--mcp` process from before the relay (ADR 0069)
            Some("hello") => json!({"ok": true}),
            Some("refreshCatalog") if request.get("wait").and_then(Value::as_bool) == Some(true) => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let Some((server, source)) = self.find(name) else {
                    return error(format!("Unknown server: {}", server_text()));
                };
                self.refresh_now(&server, &source, request, caller)
            }
            Some("refreshCatalog") => {
                // the MCP process saw "table doesn't exist": the catalog of that server is outdated
                if let Some((server, source)) = self.find(name)
                    && self.asker(caller).allowed_now(&self.database_target(&server, &source))
                {
                    self.updater
                        .update_source(self.app.as_ref(), self.secrets.as_ref(), &source.id, true, true);
                }
                json!({"ok": true})
            }
            Some("connect") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let Some(names) = request.get("servers").and_then(Value::as_array) else {
                    return self.connect(&[name], request, caller).pop().unwrap_or_default();
                };
                let names: Vec<Option<&Value>> = names.iter().map(Some).collect();
                json!({"ok": true, "results": self.connect(&names, request, caller)})
            }
            // Claude Code's hooks: a task starts or ends (ADR 0076)
            Some("taskBoundary") => {
                let reports = request.get("hook").and_then(Value::as_bool) == Some(true);
                if reports {
                    self.task_reported(caller.session);
                }
                self.close(&self.requests.task_end(caller.session, reports));
                json!({"ok": true})
            }
            Some("query") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let Some((server, source)) = self.find(name) else {
                    return error(format!(
                        "Unknown server: {} – call list_servers for the available ids.",
                        server_text()
                    ));
                };
                self.query(&server, &source, request, caller)
            }
            Some(op @ ("browse" | "structure")) => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let Some((server, source)) = self.find(name) else {
                    return error(format!(
                        "Unknown server: {} – call list_servers for the available ids.",
                        server_text()
                    ));
                };
                if op == "browse" {
                    self.browse(&server, &source, request, caller)
                } else {
                    self.structure(&server, &source, request, caller)
                }
            }
            Some("remoteTools") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                self.remote_tools()
            }
            Some("remoteCall") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                self.remote_call(request, caller)
            }
            Some("fileTools") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                self.file_tools()
            }
            Some("files") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                self.file_call(request, caller)
            }
            // limits of parallel calls (ADR 0068) – read by the MCP server before every call
            Some("parallel") => self.app.settings().mcp_parallel.limits().to_reply(),
            Some("configTools") => {
                json!({"ok": true, "tools": crate::proposals::tools(&self.app.settings())})
            }
            Some("config") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let name = request.get("name").and_then(Value::as_str).unwrap_or_default();
                let arguments = request.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let ctx = crate::proposals::Context {
                    app: self.app.as_ref(),
                    approver: self.approver.as_ref(),
                    monitor: locked(&self.monitor).clone(),
                    dialog: &self.dialog,
                    client: requester,
                };
                let outcome = self.proposals.call(&ctx, name, &arguments);
                self.log_update(request, |e| {
                    if let Some(target) = &outcome.target {
                        e.set_target(target);
                    }
                    if let Some(change) = outcome.change {
                        e.detail("change", change);
                    }
                    if !outcome.labels.is_empty() {
                        e.detail("differences", &outcome.labels.join(", "));
                    }
                    e.change = outcome.record.clone().map(Box::new);
                    e.detail("outcome", outcome.result);
                    match outcome.result {
                        "declined" | "expired" => e.set_status(molecp_catalog::mcp_log::Status::Denied),
                        "refused" => e.set_status(molecp_catalog::mcp_log::Status::Rejected),
                        _ => {}
                    }
                });
                json!({"ok": true, "text": outcome.text, "isError": outcome.is_error})
            }
            Some("monitorTools") => {
                let tools = locked(&self.monitor).as_ref().map(|m| m.tools()).unwrap_or_default();
                json!({"ok": true, "tools": tools})
            }
            Some("monitor") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let name = request.get("name").and_then(Value::as_str).unwrap_or_default();
                let arguments = request.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let Some(monitor) = locked(&self.monitor).clone() else {
                    return json!({"ok": true, "text": "Monitor is not available in this MoleCP", "isError": true});
                };
                match monitor.call(name, &arguments) {
                    Ok(text) => json!({"ok": true, "text": text, "isError": false}),
                    Err(text) => json!({"ok": true, "text": text, "isError": true}),
                }
            }
            Some("apiTools") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let tools = locked(&self.apis)
                    .as_ref()
                    .map(|a| a.tools(&self.app.servers(), &self.app.settings()))
                    .unwrap_or_default();
                json!({"ok": true, "tools": tools})
            }
            Some("apiFind") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let keywords = request.get("keywords").and_then(Value::as_str).unwrap_or_default();
                let hits = locked(&self.apis)
                    .as_ref()
                    .map(|a| a.find(&self.app.servers(), &self.app.settings(), keywords))
                    .unwrap_or_default();
                json!({"ok": true, "hits": hits})
            }
            Some("api") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                self.api_call(request, caller)
            }
            Some("logTools") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let tools = locked(&self.logs).as_ref().map(|l| l.tools()).unwrap_or_default();
                json!({"ok": true, "tools": tools})
            }
            Some("logFind") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let keywords = request.get("keywords").and_then(Value::as_str).unwrap_or_default();
                let hits = locked(&self.logs)
                    .as_ref()
                    .map(|l| l.find(keywords))
                    .unwrap_or_default();
                json!({"ok": true, "hits": hits})
            }
            Some("logOverview") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                let text = locked(&self.logs)
                    .as_ref()
                    .map(|l| l.overview_pointer())
                    .unwrap_or_default();
                json!({"ok": true, "text": text})
            }
            Some("logs") => {
                if !self.app.settings().mcp_enabled {
                    return error(DISABLED);
                }
                self.log_call(request, caller)
            }
            _ => error("Unknown request"),
        }
    }

    /// A log tool (ADR 0062): approval and runs in [`crate::logs::LogAccess`]; the activity log gets the source, mode,
    /// file count and transferred bytes – never log lines.
    fn log_call(&self, request: &Value, caller: Caller<'_>) -> Value {
        let Some(logs) = locked(&self.logs).clone() else {
            return json!({"ok": true, "text": "Logs are not available in this MoleCP", "isError": true});
        };
        let name = request.get("name").and_then(Value::as_str).unwrap_or_default();
        let arguments = request.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let asker = self.asker(caller);
        let mut detail = crate::logs::CallDetail::default();
        let result = logs.call(name, &arguments, &asker, &mut detail);
        self.log_refusal(request, asker.refusal().filter(|_| result.is_err()));
        self.log_update(request, |e| {
            if let Some(mode) = &detail.mode {
                e.detail("mode", mode);
            }
            if detail.files > 0 {
                e.detail("files", &detail.files.to_string());
                e.detail("transferred", &detail.transferred.to_string());
            }
        });
        match result {
            Ok(text) => json!({"ok": true, "text": text, "isError": false}),
            Err(text) => json!({"ok": true, "text": text, "isError": true}),
        }
    }

    /// An API tool (ADR 0060). Excluded operations: the neutral answer, the reason only in the activity log.
    fn api_call(&self, request: &Value, caller: Caller<'_>) -> Value {
        let failed = |text: String| json!({"ok": true, "text": text, "isError": true});
        let Some(apis) = locked(&self.apis).clone() else {
            return failed("APIs are not available in this MoleCP".into());
        };
        let name = request.get("name").and_then(Value::as_str).unwrap_or_default();
        let arguments = request.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let catalog = self.app.servers();
        let settings = self.app.settings();
        let excluded = |why: &str, label: Option<&str>| {
            self.log_update(request, |e| {
                e.set_status(molecp_catalog::mcp_log::Status::Excluded);
                e.detail("excluded", why);
                if let Some(label) = label {
                    e.set_request(label);
                }
            });
        };
        if name != "api_call" {
            let answer = apis.answer(&catalog, &settings, name, &arguments);
            if let Some(why) = &answer.excluded {
                excluded(why, None);
            }
            return json!({"ok": true, "text": answer.text, "isError": answer.is_error});
        }
        let prepared = match apis.prepare(&catalog, &settings, &arguments) {
            Ok(p) => p,
            Err(refused) => {
                if let crate::api::Refused::Excluded(_, why, label) = &refused {
                    excluded(why, Some(label));
                }
                return crate::api::refused_answer(&refused);
            }
        };
        let ep = &prepared.endpoint;
        let label = format!("{} {}", prepared.operation.id, prepared.operation.label());
        self.log_update(request, |e| {
            e.set_target(&ep.title());
            e.set_request(&label);
        });
        let target = self.endpoint_target(
            TargetKind::Api,
            &ep.connection,
            &ep.module.name,
            ep.tunnel.as_ref().map(|(_, _, key)| key.as_str()),
        );
        if let Err(text) = self.allow(request, caller, &target) {
            return failed(text);
        }
        if prepared.access == molecp_api::rules::Access::Write {
            // Show the full relative target incl. query parameters (operation arguments, not the login – that is
            // added later in `send`): the user must see what they approve, not only method + path (security check
            // 2026-12-22). A cut body is marked so an approval never hides what follows.
            let mut target = prepared.built.path.clone();
            if !prepared.built.query.is_empty() {
                let pairs: Vec<String> = prepared
                    .built
                    .query
                    .iter()
                    .map(|(k, val)| format!("{k}={val}"))
                    .collect();
                target.push('?');
                target.push_str(&pairs.join("&"));
            }
            let summary = format!("{} {target}", prepared.built.method.as_str());
            let body = prepared.built.body.as_ref().map(|(_, b)| shortened(b, 2000));
            let text = match body {
                Some(b) => format!("{summary}\n\n{b}"),
                None => summary,
            };
            let allowed = {
                let _dialog = locked(&self.dialog);
                self.approver
                    .ask_api_write(&ep.title(), &prepared.operation.label(), &text, caller.client)
            };
            self.log_update(request, |e| {
                e.detail("write", if allowed { "allowed" } else { "denied" });
                if !allowed {
                    e.set_status(molecp_catalog::mcp_log::Status::Denied);
                }
            });
            if !allowed {
                return failed(format!(
                    "The user did not allow {} on {}.",
                    prepared.operation.id,
                    ep.title()
                ));
            }
        }
        if let Some((_, _, key)) = &ep.tunnel
            && let Err(text) = self.ensure_tunnel(key, caller, &target)
        {
            return failed(text);
        }
        // stopped while a confirmation or the tunnel was pending: the assistant was told "cancelled" – never send
        if crate::cancel::requested() {
            return failed(crate::cancel::CANCELLED.to_owned());
        }
        let send = || apis.send(self.app.as_ref(), self.secrets.as_ref(), &settings, &prepared);
        let account = ep.secret_account();
        let logins_before = self.logins_done(&account);
        let result = match send() {
            Err(crate::api::ApiError::NeedsLogin) if ep.module.login.auth.needs_browser() => {
                let _login = locked(&self.login_running);
                if self.logins_done(&account) != logins_before {
                    // a parallel call of this module logged in while this one waited
                    return match send() {
                        Ok(text) => json!({"ok": true, "text": text, "isError": false}),
                        Err(e) => failed(e.text(ep)),
                    };
                }
                let allowed = {
                    let _dialog = locked(&self.dialog);
                    self.approver.ask_remote_login(&ep.title(), caller.client)
                };
                if !allowed {
                    return failed(crate::api::ApiError::NeedsLogin.text(ep));
                }
                let login = if ep.module.login.auth == molecp_core::connections::HttpAuth::OauthDevice {
                    apis.login_device(self.secrets.as_ref(), ep, &|_code: &str, url: &str| {
                        let _ = self.approver.open_url(url);
                    })
                } else {
                    apis.login_browser(self.secrets.as_ref(), ep, &|url: &str| self.approver.open_url(url))
                };
                match login {
                    Ok(()) => {
                        self.login_finished(&account);
                        send()
                    }
                    Err(text) => return failed(format!("{}: login failed – {text}", ep.title())),
                }
            }
            other => other,
        };
        let removed = prepared.removed.load(Ordering::Relaxed);
        if removed > 0 {
            self.log_update(request, |e| e.detail("fields removed", &removed.to_string()));
        }
        match result {
            Ok(text) => json!({"ok": true, "text": text, "isError": false}),
            Err(e) => failed(e.text(ep)),
        }
    }

    fn remote_tools(&self) -> Value {
        let catalog = self.app.servers();
        let tools: Vec<Value> = self
            .remote
            .offered(&catalog, &self.app.settings())
            .into_iter()
            .map(|o| {
                let schema: Value = serde_json::from_str(&o.tool.schema).unwrap_or_else(|_| json!({"type": "object"}));
                json!({
                    "name": o.gateway_name,
                    "description": format!("[{} – remote MCP server through MoleCP] {}", o.endpoint.title(), o.tool.description),
                    "inputSchema": schema,
                    "write": o.access == molecp_catalog::remote::Access::Write,
                })
            })
            .collect();
        let waiting = self.remote.waiting(&catalog, &self.app.settings());
        json!({"ok": true, "tools": tools, "waiting": waiting})
    }

    /// One remote tool call: write tools only after the user allowed this call; the connection's tunnel only after
    /// approval (like a database tunnel, ADR 0015).
    fn remote_call(&self, request: &Value, caller: Caller<'_>) -> Value {
        let failed = |text: String| json!({"ok": true, "text": text, "isError": true});
        let name = request.get("name").and_then(Value::as_str).unwrap_or_default();
        let arguments = request.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let catalog = self.app.servers();
        let Some(offered) = self
            .remote
            .offered(&catalog, &self.app.settings())
            .into_iter()
            .find(|o| o.gateway_name == name)
        else {
            // a reviewed-as-excluded tool is refused like an unknown one and recorded as excluded (ADR 0060)
            if crate::remote::endpoints(&catalog).iter().any(|ep| {
                let device = self.app.settings().mcp_remote.get(&ep.key).cloned();
                self.remote.cached_tools(ep).tools.iter().any(|t| {
                    molecp_catalog::remote::gateway_name(&ep.connection, &ep.module, &t.name) == name
                        && device.as_ref().and_then(|d| d.tools.get(&t.name)).is_some_and(|r| {
                            molecp_catalog::remote::Access::Excluded
                                == serde_json::from_value(json!(r.access))
                                    .unwrap_or(molecp_catalog::remote::Access::Excluded)
                        })
                })
            }) {
                self.log_update(request, |e| {
                    e.set_status(molecp_catalog::mcp_log::Status::Excluded);
                    e.detail("excluded", "your review");
                });
            }
            return failed(format!(
                "Unknown or not allowed tool: {name} – review its tools in MoleCP (AI Assistants → Sources)"
            ));
        };
        let ep = &offered.endpoint;
        self.log_update(request, |e| {
            e.set_target(&ep.title());
            e.connection = Some(ep.connection.clone());
            e.detail("tool", &offered.tool.name);
        });
        let target = self.endpoint_target(
            TargetKind::Mcp,
            &ep.connection,
            &ep.module,
            ep.tunnel.as_ref().map(|(_, _, key)| key.as_str()),
        );
        if let Err(text) = self.allow(request, caller, &target) {
            return failed(text);
        }
        if offered.access == molecp_catalog::remote::Access::Write {
            let text = serde_json::to_string_pretty(&arguments).unwrap_or_default();
            let short = shortened(&text, 2000);
            let allowed = {
                let _dialog = locked(&self.dialog);
                self.approver
                    .ask_remote_write(&ep.title(), &offered.tool.name, &short, caller.client)
            };
            self.log_update(request, |e| {
                e.detail("write", if allowed { "allowed" } else { "denied" });
                if !allowed {
                    e.set_status(molecp_catalog::mcp_log::Status::Denied);
                }
            });
            if !allowed {
                return failed(format!(
                    "The user did not allow {} on {}.",
                    offered.tool.name,
                    ep.title()
                ));
            }
        }
        if let Some((_, _, key)) = &ep.tunnel
            && let Err(text) = self.ensure_tunnel(key, caller, &target)
        {
            return failed(text);
        }
        if crate::cancel::requested() {
            return failed(crate::cancel::CANCELLED.to_owned());
        }
        let call = || {
            self.remote.call_tool(
                self.app.as_ref(),
                self.secrets.as_ref(),
                ep,
                &offered.tool.name,
                &arguments,
            )
        };
        let logins_before = self.logins_done(&ep.secret_account());
        let result = match call() {
            Err(RemoteError::NeedsLogin) if ep.login.auth.needs_browser() => {
                match self.login_for_call(ep, caller.client, logins_before) {
                    Ok(()) => call(),
                    Err(text) => return failed(text),
                }
            }
            other => other,
        };
        match result {
            Ok(result) => json!({"ok": true, "result": result}),
            Err(e) => failed(e.text(ep)),
        }
    }

    /// No (valid) login for a remote tool call: ask the user like a tunnel approval, then run the OAuth login in the
    /// browser (≤ 5 minutes). The dialog lock is held only while asking – the login itself waits for the browser.
    /// `logins_before`: the module's finished logins before the call was sent – a parallel call that logged in
    /// meanwhile counts, and this one just sends again.
    fn login_for_call(&self, ep: &Endpoint, requester: Option<&str>, logins_before: u64) -> Result<(), String> {
        let account = ep.secret_account();
        let _login = locked(&self.login_running);
        if self.logins_done(&account) != logins_before {
            return Ok(());
        }
        let allowed = {
            let _dialog = locked(&self.dialog);
            self.approver.ask_remote_login(&ep.title(), requester)
        };
        if !allowed {
            return Err(format!(
                "{}: not logged in – the user did not log in now (MoleCP: Connections → the connection's MCP \
                 login, or AI Assistants → Sources → Remote Servers).",
                ep.title()
            ));
        }
        self.remote
            .login(
                self.app.as_ref(),
                self.secrets.as_ref(),
                ep,
                &|url: &str| self.approver.open_url(url),
                &|_code: &str, url: &str| {
                    let _ = self.approver.open_url(url);
                },
            )
            .map_err(|e| format!("{}: login failed – {e}", ep.title()))?;
        self.login_finished(&account);
        Ok(())
    }

    /// The tunnel of an API / remote MCP server the user just allowed: connect, wait (≤ 3 minutes – login with the
    /// security key).
    fn ensure_tunnel(&self, key: &str, caller: Caller<'_>, target: &Target) -> Result<(), String> {
        let server_id = molecp_core::models::server_of(key);
        if self.app.tunnel_state(key) == TunnelStatus::Connected {
            return Ok(());
        }
        if !self.app.is_active(key) {
            if let Some(blocker) = self.app.connection_blocker() {
                return Err(blocker);
            }
            // a tunnel that ended while a write action was confirmed is asked for again
            let asker = self.asker(caller);
            if target.reach != Reach::Closed {
                asker.allow(&Target {
                    reach: Reach::Closed,
                    ..target.clone()
                })?;
            }
            // a parallel call to the same module may have started it meanwhile
            if !self.app.is_active(key) {
                self.app.connect(key);
                asker.opened(target);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(180);
        while Instant::now() < deadline {
            match self.app.tunnel_state(key) {
                TunnelStatus::Connected => return Ok(()),
                TunnelStatus::Failed(text) => return Err(format!("{server_id}: {text}")),
                TunnelStatus::Disconnected if !self.app.is_active(key) => {
                    return Err(format!("{server_id}: the tunnel was not started"));
                }
                _ => std::thread::sleep(Duration::from_millis(500)),
            }
        }
        Err(format!("{server_id}: the tunnel did not connect in time"))
    }

    // MARK: Requests and grants (ADR 0076)

    fn asker<'a>(&'a self, caller: Caller<'a>) -> Asker<'a> {
        Asker {
            app: self.app.as_ref(),
            approver: self.approver.as_ref(),
            dialog: &self.dialog,
            requests: self.requests.as_ref(),
            caller,
            refused: Mutex::default(),
        }
    }

    /// [`Asker::allow`] with a refusal in the activity log.
    fn allow(&self, request: &Value, caller: Caller<'_>, target: &Target) -> Result<Scope, String> {
        let asker = self.asker(caller);
        let result = asker.allow(target);
        self.log_refusal(request, asker.refusal());
        result
    }

    fn database_target(&self, server: &ServerEntry, source: &DatabaseSource) -> Target {
        let selected = self.in_connect(server, &self.app.settings().connect_servers);
        let reach = if source.sqlite.is_some() {
            // a SQLite file has no tunnel (its ssh login happens with the first query – ADR 0052)
            if selected { Reach::Direct } else { Reach::Unselected }
        } else if self.app.is_active(&source.tunnel) {
            Reach::Open
        } else {
            Reach::Closed
        };
        let group = if server.group.is_empty() {
            String::new()
        } else {
            format!("{} · ", server.group)
        };
        Target {
            key: format!("database:{}", source.id),
            connection: server.id.clone(),
            kind: TargetKind::Database,
            title: source.id.clone(),
            detail: format!("{group}{}, read-only queries", source.engine.title()),
            reach,
            resource: source.sqlite.is_none().then(|| Resource::Tunnel(source.tunnel.clone())),
            warning: (!selected).then(|| crate::files::NOT_IN_CONNECT.to_owned()),
            note: None,
        }
    }

    fn endpoint_target(&self, kind: TargetKind, connection: &str, module: &str, tunnel: Option<&str>) -> Target {
        let what = if kind == TargetKind::Api {
            "API"
        } else {
            "Remote MCP server"
        };
        let settings = self.app.settings();
        Target {
            key: format!(
                "{}:{connection}/{module}",
                if kind == TargetKind::Api { "api" } else { "mcp" }
            ),
            connection: connection.to_owned(),
            kind,
            title: format!("{connection} · {module}"),
            detail: if tunnel.is_some() {
                format!("{what} behind a tunnel")
            } else {
                format!("{what}, reached without a tunnel")
            },
            reach: match tunnel {
                None => Reach::Direct,
                Some(key) if self.app.is_active(key) => Reach::Open,
                Some(_) => Reach::Closed,
            },
            resource: tunnel.map(|key| Resource::Tunnel(key.to_owned())),
            warning: (tunnel.is_some() && !settings.connect_servers.contains(connection))
                .then(|| crate::files::NOT_IN_CONNECT.to_owned()),
            note: None,
        }
    }

    /// Ends what a finished task had opened.
    fn close(&self, resources: &[Resource]) {
        for resource in resources {
            match resource {
                Resource::Tunnel(key) => self.app.disconnect(key),
                Resource::Files(id) => {
                    if let Some(files) = locked(&self.files).clone() {
                        files.end_access(id);
                    }
                }
                Resource::Logs(id) => {
                    if let Some(logs) = locked(&self.logs).clone()
                        && let Ok(source) = logs.source_by_id(id)
                    {
                        logs.close(&source);
                    }
                }
            }
        }
    }

    /// An assistant's session starts; `pid` = its relay.
    pub fn session_started(&self, session: u64, pid: Option<i32>) {
        let relay = pid.map(crate::task_hooks::ancestors).unwrap_or_default();
        if locked(&self.relays).add(session, relay) {
            self.task_reported(session);
            self.requests.task_end(session, true);
        }
    }

    /// `molecp-cli --agent-hook`: a coding agent starts or ends a task – `pid` = the hook, its agent's sessions are meant.
    pub fn task_hook(&self, pid: Option<i32>) {
        let hook = pid.map(crate::task_hooks::ancestors).unwrap_or_default();
        let sessions = locked(&self.relays).report(hook);
        for session in sessions {
            self.task_reported(session);
            self.close(&self.requests.task_end(session, true));
        }
    }

    /// An assistant's session ended (called when its connection closed – calls may still be waiting for a dialog).
    pub fn session_ended(&self, session: u64) {
        locked(&self.relays).remove(session);
        locked(&self.tasks).remove(&session);
        let close = self.requests.session_end(session, self.approver.as_ref());
        self.close(&close);
    }

    /// Every few seconds: access that was allowed for half an hour ends.
    pub fn tick(&self) {
        self.requests.sync(self.app.settings().ai_ask_mode);
        let close = self.requests.tick(molecp_platform::time::unix_now(), self.app.as_ref());
        self.close(&close);
    }

    /// "End AI Access" of a connection.
    pub fn end_ai_access(&self, connection: &str) {
        let close = self.requests.end_connection(connection);
        self.close(&close);
    }

    /// "Let It Ask Again" on the Activity page: the refusals of a connection are forgotten.
    pub fn let_ask_again(&self, connection: &str) {
        self.requests.forget_refusals(connection);
    }

    /// "End AI Access" for everything.
    pub fn end_all_ai_access(&self) {
        let connections: std::collections::BTreeSet<String> =
            self.requests.grants().into_iter().map(|g| g.connection).collect();
        for connection in connections {
            self.end_ai_access(&connection);
        }
    }

    /// "Block for AI Assistants" / "Allow Again". Blocking ends the running access too.
    pub fn set_ai_blocked(&self, connection: &str, blocked: bool) {
        if blocked {
            crate::ai_requests::block(
                self.app.as_ref(),
                &[connection.to_owned()],
                molecp_platform::time::unix_now(),
            );
            self.end_ai_access(connection);
        } else {
            let id = self.app.servers().connection_id(connection);
            self.app.update_settings(&mut |s| {
                s.ai_blocked.remove(&id);
            });
        }
    }

    /// `connect_server`: one result per name, in order. Everything that needs the user is asked in one dialog; only
    /// each database's own tunnel is started (ADR 0033).
    fn connect(&self, names: &[Option<&Value>], request: &Value, caller: Caller<'_>) -> Vec<Value> {
        let blocker = self.app.connection_blocker();
        let mut results: Vec<Result<(DatabaseSource, Target), Value>> = Vec::new();
        for name in names {
            let Some((server, source)) = self.find(*name) else {
                let text = name.and_then(Value::as_str).unwrap_or_default();
                results.push(Err(error(format!("Unknown server: {text}"))));
                continue;
            };
            results.push(if let Some(blocker) = &blocker {
                Err(error(blocker.clone()))
            } else if source.sqlite.is_none() && db::source_port(self.app.as_ref(), &source).is_none() {
                Err(error(format!(
                    "{} has no active database forward (local port turned off in the Connect tab?)",
                    source.id
                )))
            } else {
                let target = self.database_target(&server, &source);
                Ok((source, target))
            });
        }
        let targets: Vec<Target> = results
            .iter()
            .filter_map(|r| r.as_ref().ok().map(|(_, target)| target.clone()))
            .collect();
        let asker = self.asker(caller);
        let mut outcomes = asker.authorize(&targets).into_iter();
        let answers: Vec<Value> = results
            .into_iter()
            .map(|r| {
                let (source, target) = match r {
                    Ok(pair) => pair,
                    Err(answer) => return answer,
                };
                match outcomes.next().unwrap_or(Err(Denied::Now)) {
                    Ok(scope) => {
                        let start = target.reach == Reach::Closed && !self.app.is_active(&source.tunnel);
                        if start {
                            self.app.connect(&source.tunnel);
                            asker.opened(&target);
                        }
                        let mut answer = json!({"ok": true, "result": if start { "approved" } else { "active" }});
                        if !scope.text().is_empty() {
                            answer["scope"] = json!(scope.text());
                        }
                        answer
                    }
                    Err(denied) => {
                        let mut answer = json!({"ok": true, "result": "denied"});
                        match denied {
                            Denied::Now => {}
                            Denied::Recently => answer["recent"] = json!(true), // no dialog shown
                            Denied::Session | Denied::Blocked => answer["text"] = json!(denied.text(&source.id)),
                        }
                        answer
                    }
                }
            })
            .collect();
        self.log_update(request, |e| {
            if let [target] = targets.as_slice() {
                e.set_target(&target.title);
                e.connection = Some(target.connection.clone());
            }
            let result = |a: &Value| a.get("result").and_then(Value::as_str).unwrap_or("error").to_owned();
            let all: Vec<String> = match names {
                [_] => answers.iter().map(result).collect(),
                _ => names
                    .iter()
                    .zip(&answers)
                    .map(|(n, a)| format!("{}: {}", n.and_then(Value::as_str).unwrap_or_default(), result(a)))
                    .collect(),
            };
            if !targets.is_empty() {
                e.detail("approval", &all.join(", "));
            }
            if let Some(why) = asker.refusal() {
                e.detail("refusal", why);
            }
            if answers.iter().all(|a| result(a) == "denied") {
                e.set_status(molecp_catalog::mcp_log::Status::Denied);
            }
        });
        answers
    }

    /// `refresh_catalog`: collects the catalog of one database now, through its connected tunnel, with the database
    /// login (a locked saved password may be unlocked – the user's assistant asked). An update already running (the
    /// connect hook) is waited for first instead of starting a second one.
    fn refresh_now(&self, server: &ServerEntry, source: &DatabaseSource, request: &Value, caller: Caller<'_>) -> Value {
        let id = &source.id;
        if crate::db::source_state(self.app.as_ref(), source) != TunnelStatus::Connected {
            return error(format!("{id} is not connected – call connect_server first."));
        }
        // its own permission too (ADR 0076): the tunnel may be open for the user or another assistant
        if let Err(text) = self.allow(request, caller, &self.database_target(server, source)) {
            return error(text);
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        while self.updater.is_running(id) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(300));
        }
        let connection = match db::database_connection(self.app.as_ref(), self.secrets.as_ref(), server, source, true) {
            Ok(c) => c,
            Err(e) => return error(e.message),
        };
        match self.updater.run_update(id, &connection) {
            Ok(schema) => {
                let schema = self.visible_catalog(source, schema);
                json!({"ok": true, "text": molecp_catalog::mcp::refresh_text(id, &schema)})
            }
            Err(e) => error(format!("{id}: the catalog could not be collected – {e}")),
        }
    }

    /// A stored catalog as an assistant sees it (`find_data`, `describe_table`, `list_servers`).
    pub fn catalog_for_assistants(&self, id: &str) -> Option<molecp_catalog::catalog::ServerSchema> {
        let schema = self.updater.store.load(id)?;
        match db::find_source(self.app.as_ref(), id) {
            Some((_, source)) => Some(self.visible_catalog(&source, schema)),
            // not a database module of a connection (a table list of a remote MCP server)
            None => Some(schema),
        }
    }

    /// Glossary terms without the names of excluded tables and columns; the term itself stays.
    pub fn glossary_for_assistants(&self, entries: &mut [molecp_catalog::glossary::GlossaryEntry]) {
        let settings = self.app.settings();
        let rules: Vec<(String, molecp_core::data_rule::DataRule)> = db::all_sources(self.app.as_ref())
            .into_iter()
            .filter_map(|(_, source)| Some((source.id.clone(), Rules::of(&settings, &source).ok()??)))
            .flat_map(|(id, r)| r.rules.into_iter().map(move |rule| (id.clone(), rule)))
            .collect();
        if !rules.is_empty() {
            crate::data_rules::visible_glossary(entries, &rules);
        }
    }

    fn visible_catalog(
        &self,
        source: &DatabaseSource,
        schema: molecp_catalog::catalog::ServerSchema,
    ) -> molecp_catalog::catalog::ServerSchema {
        let rules = Rules::of(&self.app.settings(), source);
        self.updater.rules.visible(source, &rules, schema)
    }

    /// The data rules of a database applied to its structure as it is now (ADR 0083). `Ok(None)` = no rules. `Err` = the
    /// answer: without a look at the structure nothing is sent.
    fn guard(
        &self,
        source: &DatabaseSource,
        connection: &db::DatabaseConnection,
        database: Option<&str>,
    ) -> Result<Option<AiGuard>, Value> {
        let failed = |why: String| {
            error(format!(
                "The data rules of {} could not be checked – nothing was sent: {why}",
                source.id
            ))
        };
        let Some(rules) = Rules::of(&self.app.settings(), source).map_err(failed)? else {
            return Ok(None);
        };
        if connection.engine == DatabaseEngine::Redis {
            return Ok(Some(AiGuard::Keys(KeyGuard::new(rules.keys))));
        }
        let guard = self
            .updater
            .rules
            .guard(&source.rules_key(), &rules, connection, database);
        guard.map(Some).map_err(failed)
    }

    /// The answer to a statement the data rules refuse: neutral for the assistant, the rule only in the activity log.
    fn excluded(&self, request: &Value, refusal: &Refusal) -> Value {
        self.log_update(request, |e| {
            e.set_status(molecp_catalog::mcp_log::Status::Excluded);
            e.detail("excluded", &refusal.reason.text());
        });
        error(format!("Refused: {}", refusal.text))
    }

    /// Checks the statement again (any local process can use the socket), resolves the login – a locked saved
    /// password may be unlocked (the user's AI assistant asked) – and runs it.
    fn query(&self, server: &ServerEntry, source: &DatabaseSource, request: &Value, caller: Caller<'_>) -> Value {
        let id = &source.id;
        // Check first – before the tunnel state and the login: a write is rejected even on a server that is not
        // connected (the assistant was told to connect first, only to be refused after the user's approval – seen
        // 2026-11-29), when no client is installed or the password is locked (no unlock prompt for a statement that
        // would be refused anyway).
        let sql = request.get("sql").and_then(Value::as_str).unwrap_or_default();
        self.log_update(request, |e| e.set_target(id));
        let rejected = |rejection: String| {
            self.log_update(request, |e| e.set_status(molecp_catalog::mcp_log::Status::Rejected));
            error(format!("Rejected: {rejection}"))
        };
        // `SET @var = …;` lines first (MySQL user variables, like the Query tab): their values are put into the
        // query, the check below runs on the result – nothing is changed after it (ADR 0027 order)
        let prepare = |engine| variables::prepare_script(sql, engine).and_then(|s| read_only::check(&s, engine));
        if let Err(rejection) = prepare(source.engine) {
            return rejected(rejection.to_string());
        }
        if crate::db::source_state(self.app.as_ref(), source) != TunnelStatus::Connected {
            return error(format!(
                "{id} is not connected – call connect_server first (the user has to approve it)."
            ));
        }
        // its own permission too (ADR 0076): the tunnel may be open for the user or another assistant
        if let Err(text) = self.allow(request, caller, &self.database_target(server, source)) {
            return error(text);
        }
        let connection = match db::database_connection(self.app.as_ref(), self.secrets.as_ref(), server, source, true) {
            Ok(c) => c,
            Err(e) => return error(e.message),
        };
        let database = request.get("database").and_then(Value::as_str);
        let guard = match self.guard(source, &connection, database) {
            Ok(guard) => guard,
            Err(answer) => return answer,
        };
        // Again with the connection's engine and the data rules – the statement that is sent is always the checked one.
        let checked = variables::prepare_script(sql, connection.engine)
            .map_err(|r| Refused::ReadOnly(r.message))
            .and_then(|s| {
                if let Some(guard) = guard.as_ref().and_then(AiGuard::keys) {
                    return guard.statement(&s);
                }
                if let Some(guard) = guard.as_ref().and_then(AiGuard::docs) {
                    return guard.statement(&s, database.or(connection.database.as_deref()));
                }
                if let Some(guard) = guard.as_ref().and_then(AiGuard::search) {
                    return guard.statement(&s);
                }
                let guard = guard.as_ref().and_then(AiGuard::sql);
                if let Some(guard) = guard {
                    let database = database.or(connection.database.as_deref());
                    guard.check_database(database).map_err(Refused::Rules)?;
                }
                data_rules::statement(&s, connection.engine, guard)
            });
        let statement = match checked {
            Ok(statement) => statement,
            Err(Refused::ReadOnly(rejection)) => return rejected(rejection),
            Err(Refused::Rules(refusal)) => {
                self.log_update(request, |e| e.set_request(sql));
                return self.excluded(request, &refusal);
            }
        };
        self.log_update(request, |e| {
            e.set_request(statement.as_str());
            e.detail("engine", connection.engine.as_str());
            if let Some(database) = database.or(connection.database.as_deref()).filter(|d| !d.is_empty()) {
                e.detail("database", database);
            }
            e.detail("user", &connection.user);
        });
        let max_rows = client::clamp_max_rows(json_int(request.get("max_rows")));
        let output = match guard.as_ref().and_then(AiGuard::keys) {
            Some(keys) => {
                let (mut output, removed) = connection.run_keys_for_assistant(&statement, keys, database, max_rows);
                if removed > 0 {
                    self.log_update(request, |e| e.detail("names removed", &removed.to_string()));
                }
                // always the same sentence: whether something was removed would tell that a key exists
                let name = molecp_sql::redis::parse(statement.as_str()).map(|c| c.name());
                if !output.failed && name.is_ok_and(|n| n == "SCAN" || n == "HKEYS") {
                    output.text.push_str("\n(Excluded keys and fields are not listed.)");
                }
                output
            }
            None => match (
                guard.as_ref().and_then(AiGuard::docs),
                guard.as_ref().and_then(AiGuard::search),
            ) {
                (Some(docs), _) => connection.run_documents_for_assistant(&statement, docs, database, max_rows),
                (_, Some(search)) => connection.run_search_for_assistant(&statement, search, max_rows),
                _ => connection.run_for_assistant(&statement, database, max_rows),
            },
        };
        self.answer(source, &connection, &output)
    }

    /// The table, filter and order of a `browse` request as the Data tab's `TableQuery` – identifiers quoted by
    /// `molecp_sql::quote`, the filter is user text and goes through the read-only check with the rest. PostgreSQL
    /// `schema.table` uses `database` (request, else the login's default).
    fn browse_query(request: &Value, engine: DatabaseEngine, database: Option<&str>) -> Result<TableQuery, String> {
        let name = request.get("table").and_then(Value::as_str).unwrap_or_default();
        let Some(mut reference) = TableRef::from_name(engine, name) else {
            return Err(format!(
                "Table “{name}” – name it as in the catalog: schema.table (PostgreSQL: database.schema.table)."
            ));
        };
        if reference.database.is_none() && engine == DatabaseEngine::Postgresql {
            reference.database = database.map(str::to_owned);
        }
        let mut query = TableQuery::new(reference);
        request
            .get("filter")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .clone_into(&mut query.filter);
        query.order = table::parse_order(request.get("order").and_then(Value::as_str).unwrap_or_default())
            .map_err(|r| format!("Rejected: {r}"))?;
        query.limit = client::clamp_max_rows(Some(
            json_int(request.get("limit")).unwrap_or(TableQuery::DEFAULT_LIMIT),
        ));
        query.offset = json_int(request.get("offset")).unwrap_or(0).max(0);
        Ok(query)
    }

    /// `browse_table`: rows of one table through `TableQuery::checked` – the same order as `query`: check first
    /// (before tunnel and login), then again with the connection's engine; the checked statement is what runs.
    fn browse(&self, server: &ServerEntry, source: &DatabaseSource, request: &Value, caller: Caller<'_>) -> Value {
        let id = &source.id;
        self.log_update(request, |e| e.set_target(id));
        if source.engine == DatabaseEngine::Elasticsearch {
            return self.elastic_browse(server, source, request, caller);
        }
        if source.engine.is_nosql() {
            return self.nosql_browse(server, source, request, caller);
        }
        let rejected = |rejection: String| {
            self.log_update(request, |e| e.set_status(molecp_catalog::mcp_log::Status::Rejected));
            error(rejection)
        };
        let requested_database = request
            .get("database")
            .and_then(Value::as_str)
            .filter(|d| !d.is_empty());
        let build = |engine, database| {
            let query = Self::browse_query(request, engine, database)?;
            let statement = query.checked(&query.select()).map_err(|r| format!("Rejected: {r}"))?;
            Ok::<_, String>((query, statement))
        };
        if let Err(text) = build(source.engine, requested_database) {
            return rejected(text);
        }
        if crate::db::source_state(self.app.as_ref(), source) != TunnelStatus::Connected {
            return error(format!(
                "{id} is not connected – call connect_server first (the user has to approve it)."
            ));
        }
        // its own permission too (ADR 0076): the tunnel may be open for the user or another assistant
        if let Err(text) = self.allow(request, caller, &self.database_target(server, source)) {
            return error(text);
        }
        let connection = match db::database_connection(self.app.as_ref(), self.secrets.as_ref(), server, source, true) {
            Ok(c) => c,
            Err(e) => return error(e.message),
        };
        let (mut query, _) = match build(connection.engine, requested_database.or(connection.database.as_deref())) {
            Ok(built) => built,
            Err(text) => return rejected(text),
        };
        let database = query.table.connection_database().to_owned();
        let guard = match self.guard(source, &connection, Some(&database)) {
            Ok(guard) => guard,
            Err(answer) => return answer,
        };
        let guard = guard.as_ref().and_then(AiGuard::sql);
        // `SELECT *` would be refused – the page shows the columns that are left
        if let Some(open) = guard.and_then(|g| g.open_columns(&query.table.schema, &query.table.table)) {
            if open.is_empty() {
                return error(format!("{} has no columns that are available here", query.table.table));
            }
            query.columns = Some(open);
        }
        let checked = guard
            .map_or(Ok(()), |g| {
                g.check_database(Some(&query.table.schema)).map_err(Refused::Rules)
            })
            .and_then(|()| data_rules::statement(&query.select(), connection.engine, guard));
        let statement = match checked {
            Ok(statement) => statement,
            Err(Refused::ReadOnly(rejection)) => return rejected(format!("Rejected: {rejection}")),
            Err(Refused::Rules(refusal)) => {
                self.log_update(request, |e| e.set_request(&query.select()));
                return self.excluded(request, &refusal);
            }
        };
        self.log_update(request, |e| {
            e.set_request(statement.as_str());
            e.detail("engine", connection.engine.as_str());
            e.detail("database", &database);
            e.detail("user", &connection.user);
        });
        let output = connection.run_for_assistant(&statement, Some(&database), query.limit);
        self.answer(source, &connection, &output)
    }

    /// `browse_table` of a `MongoDB` collection (`find` with the filter document) or a `Redis` key group (the key
    /// browser; the filter is a glob pattern). The same order as SQL: build and check first, then tunnel and login.
    fn nosql_browse(
        &self,
        server: &ServerEntry,
        source: &DatabaseSource,
        request: &Value,
        caller: Caller<'_>,
    ) -> Value {
        let id = &source.id;
        let rejected = |rejection: String| {
            self.log_update(request, |e| e.set_status(molecp_catalog::mcp_log::Status::Rejected));
            error(rejection)
        };
        let name = request.get("table").and_then(Value::as_str).unwrap_or_default();
        let Some((schema, table)) = Self::nosql_name(name) else {
            return rejected(format!(
                "Table “{name}” – name it as in the catalog: database.collection (Redis: db0.prefix:*)."
            ));
        };
        let filter = request.get("filter").and_then(Value::as_str).unwrap_or_default();
        let order = match table::parse_order(request.get("order").and_then(Value::as_str).unwrap_or_default()) {
            Ok(order) => order,
            Err(r) => return rejected(format!("Rejected: {r}")),
        };
        let limit = client::clamp_max_rows(Some(
            json_int(request.get("limit")).unwrap_or(TableQuery::DEFAULT_LIMIT),
        ));
        let offset = json_int(request.get("offset")).unwrap_or(0).max(0);
        let mongo = source.engine == DatabaseEngine::Mongodb;
        let statement = if mongo {
            let pairs: Vec<(String, bool)> = order.iter().map(|k| (k.column.clone(), k.descending)).collect();
            match molecp_sql::mongo::page_request(table, filter, &pairs, offset, Some(limit)) {
                Ok(r) => r.shell(),
                Err(r) => return rejected(format!("Rejected: {r}")),
            }
        } else {
            let pattern = if filter.trim().is_empty() { table } else { filter.trim() };
            format!("SCAN … MATCH {}", molecp_sql::redis::quote(pattern.as_bytes()))
        };
        if crate::db::source_state(self.app.as_ref(), source) != TunnelStatus::Connected {
            return error(format!(
                "{id} is not connected – call connect_server first (the user has to approve it)."
            ));
        }
        // its own permission too (ADR 0076): the tunnel may be open for the user or another assistant
        if let Err(text) = self.allow(request, caller, &self.database_target(server, source)) {
            return error(text);
        }
        let connection = match db::database_connection(self.app.as_ref(), self.secrets.as_ref(), server, source, true) {
            Ok(c) => c,
            Err(e) => return error(e.message),
        };
        let guard = match self.guard(source, &connection, None) {
            Ok(guard) => guard,
            Err(answer) => return answer,
        };
        let documents = match guard.as_ref().and_then(AiGuard::docs) {
            Some(docs) => match docs.statement(&statement, Some(schema)) {
                Ok(checked) => Some((docs, checked)),
                Err(Refused::ReadOnly(r)) => return rejected(format!("Rejected: {r}")),
                Err(Refused::Rules(refusal)) => {
                    self.log_update(request, |e| e.set_request(&statement));
                    return self.excluded(request, &refusal);
                }
            },
            None => None,
        };
        let guard = guard.as_ref().and_then(AiGuard::keys);
        if let Some(reason) = guard.and_then(|g| g.group_closed(table)) {
            return self.excluded(
                request,
                &Refusal {
                    text: format!("{name} is not available."),
                    reason,
                },
            );
        }
        // Redis: the request is the key browser's `SCAN … MATCH` (many rounds) – table and pattern let the activity
        // open the key group in the Data tab ("Open in Data", ADR 0054 addendum 2026-12-02); Redis has no Query pane
        self.log_update(request, |e| {
            e.set_request(&statement);
            e.detail("engine", connection.engine.as_str());
            e.detail("database", schema);
            if !mongo {
                e.detail("table", name);
                let pattern = if filter.trim().is_empty() { table } else { filter.trim() };
                e.detail("pattern", pattern);
            }
            e.detail("user", &connection.user);
        });
        let output = if let Some((docs, checked)) = &documents {
            connection.run_documents_for_assistant(checked, docs, Some(schema), limit)
        } else if mongo {
            connection.run(&statement, Some(schema), limit, Some(client::MAX_OUTPUT))
        } else {
            let pattern = if filter.trim().is_empty() { table } else { filter.trim() };
            let descending = order.first().is_some_and(|k| k.column == "key" && k.descending);
            let limit = usize::try_from(limit).unwrap_or(100).min(1000);
            let offset = usize::try_from(offset).unwrap_or(0);
            match crate::nosql::redis_page(&connection, schema, pattern, descending, offset, limit, guard) {
                Ok((rows, _)) => molecp_catalog::catalog::RunOutput {
                    text: client::finish_output(
                        &molecp_sql::sqlite::batch_text(&rows),
                        i64::try_from(limit).unwrap_or(i64::MAX),
                        Some(client::MAX_OUTPUT),
                        true,
                    ),
                    failed: false,
                },
                Err(text) => molecp_catalog::catalog::RunOutput { text, failed: true },
            }
        };
        self.answer(source, &connection, &output)
    }

    /// `browse_table` of an `Elasticsearch` index (ADR 0085): a search with the filter, sort and page. The same order as
    /// SQL: build and check first, then tunnel, permission and login.
    fn elastic_browse(
        &self,
        server: &ServerEntry,
        source: &DatabaseSource,
        request: &Value,
        caller: Caller<'_>,
    ) -> Value {
        let id = &source.id;
        let rejected = |rejection: String| {
            self.log_update(request, |e| e.set_status(molecp_catalog::mcp_log::Status::Rejected));
            error(format!("Rejected: {rejection}"))
        };
        let index = Self::index_name(request.get("table").and_then(Value::as_str).unwrap_or_default());
        let filter = request.get("filter").and_then(Value::as_str).unwrap_or_default();
        let order = match table::parse_order(request.get("order").and_then(Value::as_str).unwrap_or_default()) {
            Ok(order) => order
                .iter()
                .map(|k| (k.column.clone(), k.descending))
                .collect::<Vec<_>>(),
            Err(r) => return rejected(r.to_string()),
        };
        let limit = client::clamp_max_rows(Some(
            json_int(request.get("limit")).unwrap_or(TableQuery::DEFAULT_LIMIT),
        ));
        let offset = json_int(request.get("offset")).unwrap_or(0).max(0);
        // a text column is sorted by its keyword sub-field – the catalog knows it
        let columns = self
            .updater
            .store
            .load(id)
            .and_then(|c| c.tables.into_iter().find(|t| t.name == index))
            .map(|t| t.columns)
            .unwrap_or_default();
        let order = crate::nosql::elastic_order(&columns, &order);
        let statement = match molecp_sql::elastic::page_request(index, filter, &order, offset, limit) {
            Ok(r) => r.text(),
            Err(r) => return rejected(r.to_string()),
        };
        if crate::db::source_state(self.app.as_ref(), source) != TunnelStatus::Connected {
            return error(format!(
                "{id} is not connected – call connect_server first (the user has to approve it)."
            ));
        }
        // its own permission too (ADR 0076): the tunnel may be open for the user or another assistant
        if let Err(text) = self.allow(request, caller, &self.database_target(server, source)) {
            return error(text);
        }
        let connection = match db::database_connection(self.app.as_ref(), self.secrets.as_ref(), server, source, true) {
            Ok(c) => c,
            Err(e) => return error(e.message),
        };
        let guard = match self.guard(source, &connection, None) {
            Ok(guard) => guard,
            Err(answer) => return answer,
        };
        let guard = guard.as_ref().and_then(AiGuard::search);
        let checked = match guard {
            Some(guard) => guard.statement(&statement),
            None => data_rules::statement(&statement, connection.engine, None),
        };
        let checked = match checked {
            Ok(checked) => checked,
            Err(Refused::ReadOnly(r)) => return rejected(r),
            Err(Refused::Rules(refusal)) => {
                self.log_update(request, |e| e.set_request(&statement));
                return self.excluded(request, &refusal);
            }
        };
        self.log_update(request, |e| {
            e.set_request(checked.as_str());
            e.detail("engine", connection.engine.as_str());
            e.detail("user", &connection.user);
        });
        let output = match guard {
            Some(guard) => connection.run_search_for_assistant(&checked, guard, limit),
            None => connection.run_for_assistant(&checked, None, limit),
        };
        self.answer(source, &connection, &output)
    }

    /// `indices.orders` as in the catalog, or just `orders` – index names contain dots themselves.
    fn index_name(name: &str) -> &str {
        let name = name.trim();
        name.strip_prefix("indices.").unwrap_or(name)
    }

    /// Keys and foreign keys of one table for `describe_table`, read live. Never unlocks a saved password (the
    /// catalog answer is complete without the keys) and never connects – the MCP process asks only for connected
    /// servers.
    fn structure(&self, server: &ServerEntry, source: &DatabaseSource, request: &Value, caller: Caller<'_>) -> Value {
        let id = &source.id;
        let name = request.get("table").and_then(Value::as_str).unwrap_or_default();
        if crate::db::source_state(self.app.as_ref(), source) != TunnelStatus::Connected {
            return error(format!("{id} is not connected"));
        }
        // read along with a catalog answer – never a reason to ask the user
        if !self.asker(caller).allowed_now(&self.database_target(server, source)) {
            return error("not allowed for this task yet – call connect_server if you need them");
        }
        // ADR 0054: MongoDB indexes are read live; a Redis key group has no keys
        if source.engine == DatabaseEngine::Redis {
            return json!({"ok": true, "text": "Keys:\nnone (Redis key group)\nForeign keys:\nnone"});
        }
        // the catalog has every field of the mapping; an index has no keys besides `_id`
        if source.engine == DatabaseEngine::Elasticsearch {
            return json!({"ok": true, "text": "Keys:\nPRIMARY (_id)\nForeign keys:\nnone\n\
                text (.keyword) = full text; sort, group and compare the whole value with the sub-field <field>.keyword. \
                nested = use a nested query with its path."});
        }
        if source.engine == DatabaseEngine::Mongodb {
            let Some((database, collection)) = Self::nosql_name(name) else {
                return error(format!("“{name}” is not database.collection"));
            };
            let connection =
                match db::database_connection(self.app.as_ref(), self.secrets.as_ref(), server, source, false) {
                    Ok(c) => c,
                    Err(e) => return error(e.message),
                };
            let guard = match self.guard(source, &connection, None) {
                Ok(guard) => guard,
                Err(answer) => return answer,
            };
            let guard = guard.as_ref().and_then(AiGuard::docs);
            // the same check as a request for all documents: closed, unknown or the server's own
            if let Some(guard) = guard {
                let all = match molecp_sql::mongo::page_request(collection, "", &[], 0, None) {
                    Ok(r) => r.shell(),
                    Err(r) => return error(format!("Rejected: {r}")),
                };
                if let Err(Refused::Rules(refusal)) = guard.statement(&all, Some(database)) {
                    return self.excluded(request, &refusal);
                }
            }
            return match crate::nosql::mongo_structure(&connection, database, collection) {
                Ok(structure) => {
                    let structure = match guard {
                        Some(g) => crate::data_rules::visible_fields(structure, g, database, collection),
                        None => structure,
                    };
                    json!({"ok": true, "text": structure.keys_text()})
                }
                Err(e) if guard.is_some() => error(e.split(['{', '[']).next().unwrap_or_default()),
                Err(e) => error(e),
            };
        }
        let connection = match db::database_connection(self.app.as_ref(), self.secrets.as_ref(), server, source, false)
        {
            Ok(c) => c,
            Err(e) => return error(e.message),
        };
        let Some(mut reference) = TableRef::from_name(connection.engine, name) else {
            return error(format!("“{name}” is not schema.table"));
        };
        if reference.database.is_none() && connection.engine == DatabaseEngine::Postgresql {
            reference.database.clone_from(&connection.database);
        }
        let (Some(columns), Some(keys), Some(foreign)) = (
            TableStructure::columns_query(&reference),
            TableStructure::keys_query(&reference),
            TableStructure::foreign_keys_query(&reference),
        ) else {
            return error("unsupported characters in the table name");
        };
        let guard = match self.guard(source, &connection, reference.database.as_deref()) {
            Ok(guard) => guard,
            Err(answer) => return answer,
        };
        let guard = guard.as_ref().and_then(AiGuard::sql);
        if let Some(reason) = guard.and_then(|g| g.table_closed(&reference.schema, &reference.table)) {
            return self.excluded(
                request,
                &Refusal {
                    text: format!("{name} is not available."),
                    reason: reason.clone(),
                },
            );
        }
        self.log_update(request, |e| {
            e.detail("keys", id);
            e.detail("user", &connection.user);
        });
        match crate::browser::read_structure(&connection, &reference, [columns, keys, foreign], false) {
            Ok(structure) if structure.columns.is_empty() => error(format!(
                "{name} was not found on {id} (call refresh_catalog if it moved)"
            )),
            Ok(structure) => {
                let shown = match guard {
                    Some(g) => crate::data_rules::visible_keys(structure, g, &reference.schema, &reference.table),
                    None => structure,
                };
                json!({"ok": true, "text": shown.keys_text()})
            }
            Err(e) => error(e.to_string()),
        }
    }

    /// The reply to a statement that ran: on "unknown table" the catalog is collected again, on "access denied" the
    /// login hint is added.
    fn answer(
        &self,
        source: &DatabaseSource,
        connection: &db::DatabaseConnection,
        output: &molecp_catalog::catalog::RunOutput,
    ) -> Value {
        let id = &source.id;
        if output.failed && connection.is_unknown_object(&output.text) {
            // tables may have moved – collect the catalog of this server again
            self.updater
                .update_source(self.app.as_ref(), self.secrets.as_ref(), id, true, true);
            return json!({"ok": true, "failed": true, "text": format!(
                "{}\n(The data catalog of {id} is being updated – call find_data again in a few seconds.)", output.text
            )});
        }
        if output.failed && connection.is_access_denied(&output.text) {
            let hint = db::access_denied_hint(
                &self.app.settings(),
                source,
                &connection.user,
                Some(connection.password.is_some()),
            );
            return json!({"ok": true, "failed": true, "text": format!("{}\n({hint})", output.text)});
        }
        json!({"ok": true, "failed": output.failed, "text": output.text})
    }

    /// `MongoDB` `database.collection` / `Redis` `db0.prefix:*` (ADR 0054): split at the **first** dot – database names
    /// never contain one, collection names and key patterns may.
    fn nosql_name(name: &str) -> Option<(&str, &str)> {
        let (schema, table) = name.trim().split_once('.')?;
        (!schema.is_empty() && !table.is_empty()).then_some((schema, table))
    }

    /// `all: false` (old MCP processes) leaves out servers not selected for Connect.
    fn server_list(&self, all: bool) -> Value {
        let settings = self.app.settings();
        let catalog = self.app.servers();
        let view = View::new(&catalog, &settings);
        let mut servers = Vec::new();
        for server in catalog.database_servers() {
            let connect = self.in_connect(server, &settings.connect_servers);
            if !all && !connect {
                continue;
            }
            // one entry per database (ADR 0031): `<server>` for the first, `<server>/<forward>` for further ones
            // `ai: off` databases are not offered to AI assistants at all (ADR 0033)
            // and neither are databases switched off on this device (ADR 0053)
            let sources: Vec<DatabaseSource> = server
                .database_sources()
                .into_iter()
                .filter(|s| s.ai != AiAccess::Off && !settings.module_off(&server.id, &s.label))
                .collect();
            let several = sources.len() > 1;
            for source in sources {
                let engine = source.engine;
                let suffix = &source.id[server.id.len()..];
                let aliases: Vec<String> = server.names.iter().map(|n| format!("{n}{suffix}")).collect();
                let mut item = Map::new();
                item.insert("id".into(), json!(source.id));
                item.insert("group".into(), json!(server.group));
                item.insert("aliases".into(), json!(aliases));
                item.insert("explicit".into(), json!(source.ai == AiAccess::Named));
                item.insert("engine".into(), json!(engine.title()));
                item.insert("connect".into(), json!(connect));
                item.insert("module".into(), json!(source.label)); // glossary scopes (ADR 0042)
                if several {
                    item.insert("forward".into(), json!(source.label));
                }
                let login = logins::login_for(&settings, &source.id);
                let database = login.map(|l| l.database.trim().to_owned()).unwrap_or_default();
                if !database.is_empty() {
                    item.insert("database".into(), json!(database));
                } else if engine == DatabaseEngine::Postgresql {
                    item.insert("database".into(), json!("postgres"));
                }
                if let Some(port) = db::source_port(self.app.as_ref(), &source) {
                    item.insert("port".into(), json!(port));
                }
                let status = crate::db::source_state(self.app.as_ref(), &source);
                item.insert("status".into(), json!(status.name()));
                if settings.ai_blocked.contains_key(&catalog.connection_id(&server.id)) {
                    item.insert("blocked".into(), json!(true));
                }
                if let Some(detail) = status.detail() {
                    item.insert("detail".into(), json!(detail));
                }
                servers.push(Value::Object(item));
            }
        }
        // every glossary file (ADR 0044); `glossary` = the main one, for `--mcp` processes of a former build
        let glossaries = glossary_store::all_paths(settings.glossary_path.as_deref(), &settings.glossary_extra_paths);
        let paths: Vec<String> = glossaries.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        json!({
            "ok": true,
            "enabled": settings.mcp_enabled,
            "user": view.user(),
            "glossary": paths.first(),
            "glossaries": paths,
            "servers": servers,
        })
    }
}

// MARK: Requester name

/// Launch helpers between the MCP client and the MCP process (Claude starts MCP servers through `disclaimer`).
const HELPERS: &[&str] = &[
    "disclaimer",
    "sh",
    "bash",
    "zsh",
    "fish",
    "env",
    "npx",
    "node",
    "timeout",
    "nohup",
    "setsid",
    "stdbuf",
    "uv",
    "uvx",
];

/// A launcher between the client and the MCP process: the names above, and an AppImage's runtime (the AppImage file
/// itself is the parent of its app – MCP clients start `molecp.AppImage --mcp`, ADR 0015 update 2026-11-29).
fn is_helper(name: &str) -> bool {
    HELPERS.contains(&name) || name.to_lowercase().ends_with(".appimage")
}

/// Coding agents that are Node.js scripts – `node` is a launcher otherwise, and the dialog named the terminal instead
/// of the agent (seen 2026-12-23).
fn node_agent(name: &str, argv: &[String]) -> Option<&'static str> {
    if name.trim_end_matches(".exe") != "node" {
        return None;
    }
    let script = argv.iter().skip(1).find(|a| !a.starts_with('-'))?.replace('\\', "/");
    let file = script.rsplit('/').next().unwrap_or(&script);
    if file == "gemini" || script.contains("/@google/gemini-cli/") {
        Some("Gemini CLI")
    } else if file == "copilot" || script.contains("/@github/copilot") {
        Some("GitHub Copilot CLI")
    } else {
        None
    }
}

/// A script interpreter is named by its script: `mcp_drive.py (python3.14)` instead of `python3.14` (seen
/// 2026-11-29 – a test script showed only the interpreter).
fn interpreter_label(name: &str, argv: &[String]) -> Option<String> {
    let interpreter = name.starts_with("python") || ["ruby", "perl", "deno", "bun"].contains(&name);
    if !interpreter {
        return None;
    }
    let mut args = argv.iter().skip(1);
    while let Some(arg) = args.next() {
        if arg == "-m" {
            return args.next().map(|module| format!("{module} ({name})"));
        }
        if arg.starts_with('-') {
            continue;
        }
        let script = arg.rsplit('/').next().unwrap_or(arg);
        return Some(format!("{script} ({name})"));
    }
    None
}

/// Grok Build (renamed from Cursor 2026-11-30) – "(Cursor)" keeps it recognizable for users of the former name.
pub const GROK_BUILD: &str = "Grok Build (Cursor)";

/// The Claude Code CLI is called "claude"; app helpers (e.g. "Cursor Helper (Plugin)") get the name of their app.
pub fn display_name(path: &str, executable: &str) -> String {
    if executable == "claude" {
        return "Claude Code".to_owned();
    }
    // Linux packages of the desktop apps (macOS takes the name of the .app below)
    if executable == "claude-desktop" {
        return "Claude Desktop".to_owned();
    }
    if executable == "cursor" {
        return GROK_BUILD.to_owned();
    }
    if let Some(index) = path.find(".app/") {
        let app = &path[..index];
        let name = app.rsplit('/').next().unwrap_or(app);
        if name == "Cursor" || name == "Grok Build" {
            return GROK_BUILD.to_owned();
        }
        return name.to_owned();
    }
    executable.to_owned()
}

/// Name of the program that started the MCP process – shown in the approval dialog: "Claude Code", "Claude",
/// "Grok Build (Cursor)", …
pub fn requester_name(stream: &LocalStream) -> Option<String> {
    let mut current = peer::peer_pid(stream).filter(|p| *p > 0)?;
    for _ in 0..5 {
        let parent = peer::parent_pid(current).filter(|p| *p > 1)?;
        let path = peer::executable_path(parent)?;
        let path = path.to_string_lossy().into_owned();
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        let argv = molecp_platform::procs::arguments(parent).unwrap_or_default();
        if let Some(agent) = node_agent(&name, &argv) {
            return Some(agent.to_owned());
        }
        if !is_helper(&name) {
            return Some(interpreter_label(&name, &argv).unwrap_or_else(|| display_name(&path, &name)));
        }
        current = parent;
    }
    None
}

// MARK: Listener

/// The listening control socket; `stop` (or drop) ends the accept loop and removes the socket file if it is still
/// ours.
#[derive(Debug)]
pub struct ControlServer {
    path: PathBuf,
    identity: SocketIdentity,
    stopped: Arc<AtomicBool>,
    /// Open MCP sessions (ADR 0069) – shut down by `stop`, so switching MCP access off ends them at once.
    sessions: Sessions,
}

/// The connections that carry an MCP session (id → a clone of the stream).
type Sessions = Arc<Mutex<HashMap<u64, LocalStream>>>;

/// Which relay protocol this app serves (`{"op":"mcpSession","relay":1}`). The relay only moves lines, so this
/// changes only when that changes – a relay of another version gets an answer that says to restart the assistant.
pub const RELAY_VERSION: i64 = 1;

impl ControlServer {
    /// Listens on `path` (0600). A socket another process answers on (e.g. a second instance) is
    /// **not** taken over (`BindError::AlreadyServed`). Tests must pass their own short path – never the default.
    pub fn start(path: &Path, handler: Arc<ControlHandler>) -> Result<Self, BindError> {
        let (listener, identity) = peer::bind_private(path)?;
        let stopped = Arc::new(AtomicBool::new(false));
        let sessions: Sessions = Arc::default();
        let flag = Arc::clone(&stopped);
        let open = Arc::clone(&sessions);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if flag.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let handler = Arc::clone(&handler);
                let open = Arc::clone(&open);
                std::thread::spawn(move || serve(stream, &handler, &open));
            }
        });
        Ok(Self {
            path: path.to_owned(),
            identity,
            stopped,
            sessions,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        // wake the accept loop so it sees the flag
        let _ = LocalStream::connect(&self.path);
        peer::remove_own_socket(&self.path, self.identity);
        // the relays see the end and answer "not running" until the access is on again
        for stream in locked(&self.sessions).values() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }

    /// How many MCP sessions are open (relays connected).
    pub fn session_count(&self) -> usize {
        locked(&self.sessions).len()
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn serve(stream: LocalStream, handler: &Arc<ControlHandler>, sessions: &Sessions) {
    // Only processes of this user (backlog 2026-11-29): the 0600 socket in the user's folder is the first line, the
    // peer's uid the second – a root process or a changed folder mode must not reach the databases. No answer: the
    // peer learns nothing.
    if !peer::is_same_user(&stream) {
        return;
    }
    let requester = requester_name(&stream);
    let pid = peer::peer_pid(&stream);
    let Ok(reader_stream) = stream.try_clone() else { return };
    let mut reader = BufReader::new(reader_stream);
    let Some(line) = read_line_limited(&mut reader, MAX_REQUEST_LINE) else {
        return;
    };
    let Ok(request) = serde_json::from_str::<Value>(&line) else {
        return;
    };
    if !request.is_object() {
        return;
    }
    if request.get("op").and_then(Value::as_str) == Some("mcpSession") {
        mcp_session(stream, reader, &request, handler, requester, pid, sessions);
        return;
    }
    if request.get("op").and_then(Value::as_str) == Some("taskHook") {
        handler.task_hook(pid);
        let mut stream = stream;
        let _ = stream.write_all(b"{\"ok\":true}\n");
        return;
    }
    let response = handler.handle_call(&request, Caller::process(requester.as_deref(), pid));
    let mut stream = stream;
    // the peer may be gone (MCP client cancelled): BrokenPipe is "peer gone"
    let _ = stream.write_all(format!("{response}\n").as_bytes());
    let _ = stream.flush();
}

/// One MCP session on a relay connection (ADR 0069): `mcp_stdio::run` reads the client's lines from the relay and
/// writes the replies back, until the relay closes the connection or the server stops.
/// Tells once that the assistant is gone (end of its input or a read error).
struct EndOfInput<'a, R> {
    inner: R,
    end: Option<Box<dyn FnOnce() + 'a>>,
}

impl<R> EndOfInput<'_, R> {
    fn ended(&mut self) {
        if let Some(end) = self.end.take() {
            end();
        }
    }
}

impl<R: std::io::Read> std::io::Read for EndOfInput<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let result = self.inner.read(buf);
        if !buf.is_empty() && !matches!(&result, Ok(n) if *n > 0) {
            self.ended();
        }
        result
    }
}

impl<R: std::io::BufRead> std::io::BufRead for EndOfInput<'_, R> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        let ended = !matches!(self.inner.fill_buf(), Ok(data) if !data.is_empty());
        if ended {
            self.ended();
        }
        self.inner.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.inner.consume(amount);
    }
}

fn mcp_session(
    stream: LocalStream,
    reader: BufReader<LocalStream>,
    request: &Value,
    handler: &Arc<ControlHandler>,
    requester: Option<String>,
    pid: Option<i32>,
    sessions: &Sessions,
) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let mut stream = stream;
    let relay = json_int(request.get("relay"));
    if relay != Some(RELAY_VERSION) {
        let answer = error(format!(
            "This MoleCP speaks relay version {RELAY_VERSION}, the assistant's MoleCP process another one – restart \
             the assistant (or its MCP connection) once."
        ));
        let _ = stream.write_all(format!("{answer}\n").as_bytes());
        return;
    }
    if stream.write_all(b"{\"ok\":true}\n").is_err() {
        return;
    }
    let Ok(writer) = stream.try_clone() else { return };
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    locked(sessions).insert(id, stream);
    handler.session_started(id, pid);
    let settings = handler.app.settings();
    let glossaries = glossary_store::all_paths(settings.glossary_path.as_deref(), &settings.glossary_extra_paths);
    let session = pid.and_then(|p| u32::try_from(p).ok()).unwrap_or_default();
    let env = crate::mcp_stdio::McpEnv::in_app(Arc::clone(handler), requester, session, id, glossaries);
    // the end of the input ends the session before its running calls are waited for – one may be waiting for a dialog
    let reader = EndOfInput {
        inner: reader,
        end: Some(Box::new(|| handler.session_ended(id))),
    };
    let _ = crate::mcp_stdio::run(reader, writer, &env);
    // a call that was still running may have been allowed something meanwhile
    handler.session_ended(id);
    locked(sessions).remove(&id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_run_by_node() {
        let argv = |script: &str| {
            vec![
                "node".to_owned(),
                "--max-old-space-size=8192".to_owned(),
                script.to_owned(),
            ]
        };
        assert_eq!(
            node_agent("node", &argv("/opt/homebrew/bin/gemini")),
            Some("Gemini CLI")
        );
        assert_eq!(
            node_agent("node.exe", &argv(r"C:\x\node_modules\@github\copilot\index.js")),
            Some("GitHub Copilot CLI")
        );
        assert_eq!(node_agent("node", &argv("/x/server.js")), None);
        assert_eq!(node_agent("zsh", &argv("gemini")), None);
    }

    #[test]
    fn names_and_lines() {
        assert_eq!(display_name("/usr/local/bin/claude", "claude"), "Claude Code");
        assert_eq!(
            display_name(
                "/Applications/Cursor.app/Contents/Frameworks/Cursor Helper (Plugin)",
                "Cursor Helper (Plugin)"
            ),
            "Grok Build (Cursor)"
        );
        assert_eq!(
            display_name(
                "/Applications/Grok Build.app/Contents/Frameworks/Grok Build Helper (Plugin)",
                "Grok Build Helper (Plugin)"
            ),
            "Grok Build (Cursor)"
        );
        assert_eq!(
            display_name("/usr/share/cursor/cursor", "cursor"),
            "Grok Build (Cursor)"
        );
        assert_eq!(display_name("/usr/bin/python3", "python3"), "python3");
        assert_eq!(
            display_name("/usr/lib/claude-desktop/claude-desktop", "claude-desktop"),
            "Claude Desktop"
        );
        let argv = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            interpreter_label(
                "python3.14",
                &argv(&["python3", "-I", "/tmp/x/mcp_drive.py", "parallel"])
            )
            .as_deref(),
            Some("mcp_drive.py (python3.14)")
        );
        assert_eq!(
            interpreter_label("python3", &argv(&["python3", "-m", "agent"])).as_deref(),
            Some("agent (python3)")
        );
        assert_eq!(interpreter_label("claude", &argv(&["claude"])), None);
        assert!(is_helper("timeout") && is_helper("molecp.AppImage") && !is_helper("cursor"));
        let mut input = std::io::Cursor::new(b"{\"op\":1}\nrest".to_vec());
        assert_eq!(read_line_limited(&mut input, 100).as_deref(), Some("{\"op\":1}"));
        assert_eq!(read_line_limited(&mut input, 100), None); // no newline
        let mut long = std::io::Cursor::new(vec![b'a'; 20].into_iter().chain([b'\n']).collect::<Vec<u8>>());
        assert_eq!(read_line_limited(&mut long, 10), None);
        assert_eq!(json_int(Some(&json!(5.0))), Some(5));
        assert_eq!(json_int(Some(&json!("5"))), None);
    }
}
