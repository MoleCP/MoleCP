//! MCP activity log, pure part (ADR 0040): what one tool call records, the JSON Lines format of the day files and
//! which day files the retention removes. Requests and outcome – never the text of an answer; of a failed call the
//! error text (capped, without the team rules the MCP process puts in front – user, 2026-11-29: errors belong in the
//! log). File I/O, live events and call ids are in `molecp_data::mcp_log`.

use std::collections::{BTreeMap, BTreeSet};

use molecp_core::search::SearchQuery;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Request texts (SQL, search words, remote arguments) are cut here – an assistant may send huge statements.
pub const MAX_REQUEST_CHARS: usize = 8_000;
/// A day file stops growing here (one marker line) – an assistant in a loop must not fill the disk.
pub const MAX_DAY_BYTES: u64 = 20_000_000;
/// Entries the app keeps in memory for the live view.
pub const RECENT_ENTRIES: usize = 500;
/// A call without `logEnd` (MCP process killed) is written as `unfinished` after this long.
pub const UNFINISHED_AFTER_MS: i64 = 15 * 60 * 1000;
/// Retention in days: default and allowed range (`mcpLogDays`). Default 1 = today only (user 2026-12-03 – the
/// requests may hold personal data; a stored value of earlier builds stays).
pub const DEFAULT_DAYS: u32 = 1;
/// The choices AI Assistants → Access and the setup wizard offer.
pub const DAY_CHOICES: [u32; 5] = [1, 3, 7, 14, 30];
pub const MAX_DAYS: u32 = 365;
/// Error texts are cut here (a database error may quote the statement).
pub const MAX_ERROR_CHARS: usize = 2_000;
/// Marker appended to a cut request text.
pub const TRUNCATED: &str = " … (truncated)";
/// The tray shows a call this long after it ended: a short call would only flash, a burst of calls would flicker.
pub const BUSY_LINGER_MS: i64 = 2_000;

/// The tray's MCP badge (user 2026-11-29): a call runs, or one ended less than [`BUSY_LINGER_MS`] before `now`
/// (Unix milliseconds). Unfinished calls (no end reported) count as ended at their start.
pub fn busy<'a>(entries: impl IntoIterator<Item = &'a Entry>, now: i64) -> bool {
    entries.into_iter().any(|e| {
        e.is_running()
            || e.ms.is_some_and(|ms| {
                e.time.saturating_add(i64::try_from(ms).unwrap_or(i64::MAX)) > now.saturating_sub(BUSY_LINGER_MS)
            })
    })
}

/// Detail of a call the user stopped on the Activity page – its end is recorded as [`Status::Cancelled`].
pub const CANCELLED_DETAIL: &str = "cancelled";

/// What a call works on – the flow view groups its targets by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Glossary and data catalog, answered by the MCP process itself (`list_servers`, `find_data`, `describe_table` –
    /// its live keys come from the app).
    Catalog,
    /// A database: `connect_server`, `query`, `browse_table`.
    Database,
    /// File sources (ADR 0037).
    Files,
    /// Tools of a remote MCP server (ADR 0034).
    Remote,
    /// Web page checks (Monitor, ADR 0058).
    Monitor,
    /// REST APIs (ADR 0060).
    Api,
    /// Configuration changes proposed by AI assistants (ADR 0065): `read_config`, `propose_config_change`.
    Config,
    /// Server logs (ADR 0062): `list_log_sources`, `access_logs`, `search_logs`, `aggregate_logs`, `tail_log`.
    Logs,
    /// Several calls at once (ADR 0068): `run_parallel`, `run_parallel_result` – its parts are entries of their own.
    Batch,
    /// A tool this build does not know.
    Other,
}

/// Outcome of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    Ok,
    Error,
    /// The user said no (tunnel, file access, remote write or login).
    Denied,
    /// The read-only check refused the statement.
    Rejected,
    /// The request went to an excluded operation and was refused before it left the app (ADR 0060) – the assistant
    /// got the same answer as for an unknown name.
    Excluded,
    /// No end was reported (the MCP process ended during the call).
    Unfinished,
    /// The user stopped the call on the Activity page ([`CANCELLED_DETAIL`]).
    Cancelled,
}

impl Status {
    /// A detail the app saw (denied, rejected) wins over the generic error the MCP process reports.
    fn rank(self) -> u8 {
        match self {
            Self::Running => 0,
            Self::Ok => 1,
            Self::Error | Self::Unfinished => 2,
            Self::Denied | Self::Rejected | Self::Excluded | Self::Cancelled => 3,
        }
    }
}

/// One tool call. Field names are the JSON Lines format of the day files (`mcp-YYYY-MM-DD.jsonl`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Call id given by the app (`<session>-<n>`).
    pub id: String,
    /// Start, Unix milliseconds.
    pub time: i64,
    /// AI client as the app found it ("Claude Code", "Cursor", …); empty = unknown.
    #[serde(default)]
    pub client: String,
    /// Process id of the MCP process (one per client session).
    #[serde(default)]
    pub session: u32,
    pub tool: String,
    pub kind: Kind,
    /// Server / database source / file source / remote server; `None` = no single target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The request: SQL as sent, search words, path, remote arguments (capped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    /// What the app executed: `database`, `approval`, `size`, `sha256`, `write`, …
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub details: BTreeMap<String, String>,
    pub status: Status,
    /// Duration in milliseconds (`None` while running).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// Size of the answer the client received, in bytes (the JSON-RPC result – not its content).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Error text of a failed call (capped, [`error_text`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Batch of parallel calls (ADR 0068) this entry belongs to: the `run_parallel` call and each of its parts carry
    /// the same id (unique per MCP process – `session` + `batch` name the batch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    /// Number of the part in its batch (1…); `None` for the batch call itself and for single calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<u32>,
    /// Time the call waited for a free place (limits of parallel calls) before it ran – part of `ms`.
    #[serde(default, rename = "waitedMs", skip_serializing_if = "Option::is_none")]
    pub waited_ms: Option<u64>,
    /// The user's task this call belongs to: Unix ms of the last report of the coding agent's hook (ADR 0076, 0087).
    /// `None` = the client did not report one – such calls are grouped by session, never by pauses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<i64>,
    /// The connection the target belongs to (its name) – what "End Access" and "Block" act on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    /// An applied configuration change with the item before and after it (ADR 0087).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<Box<Change>>,
}

/// A configuration change the user applied: one item in its file format – these files hold no login values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// `connections`, `monitor`, `glossary`.
    pub area: String,
    /// The item's id (the term of a glossary entry).
    pub item: String,
    /// Empty = the change added the item.
    pub before: String,
    pub after: String,
}

/// Client name of what the user did on the Activity page (undo of a change); its session is 0.
pub const USER: &str = "You";
/// Tools of the user's own entries.
pub const UNDO_TOOL: &str = "undo_change";
pub const REDO_TOOL: &str = "apply_again";
/// Detail of such an entry: the id of the assistant's call it belongs to.
pub const UNDOES_DETAIL: &str = "of call";

impl Entry {
    /// A new running call: kind, target and request come from the tool's arguments ([`describe`]).
    pub fn start(id: String, time: i64, client: String, session: u32, tool: &str, arguments: &Value) -> Self {
        let (kind, target, request) = describe(tool, arguments);
        Self {
            id,
            time,
            client,
            session,
            tool: tool.to_owned(),
            kind,
            target,
            request,
            details: BTreeMap::new(),
            status: Status::Running,
            ms: None,
            bytes: None,
            error: None,
            batch: None,
            part: None,
            waited_ms: None,
            task: None,
            connection: None,
            change: None,
        }
    }

    /// Something the user did on the Activity page itself – finished, no assistant's call.
    pub fn by_user(id: String, time: i64, tool: &str, target: &str) -> Self {
        let mut entry = Self::start(id, time, USER.to_owned(), 0, tool, &Value::Null);
        entry.kind = Kind::Config;
        entry.set_target(target);
        entry.finish(None, 0, None);
        entry
    }

    /// Not OK (denied and rejected ones too) – what the red badge and the filter "Problems" count.
    pub fn is_problem(&self) -> bool {
        !matches!(self.status, Status::Running | Status::Ok | Status::Cancelled)
    }

    /// The client's name as the Activity page shows it.
    pub fn client_title(&self) -> &str {
        if self.client.is_empty() {
            "AI assistant"
        } else {
            &self.client
        }
    }

    /// Key of the target in filters and the overview: `<kind>:<target>`, one for all catalog calls (`targetKey` in
    /// `stores/mcpActivity.ts`).
    pub fn target_key(&self) -> String {
        if self.kind == Kind::Catalog {
            return "catalog:".to_owned();
        }
        let kind = serde_json::to_value(self.kind).ok();
        format!(
            "{}:{}",
            kind.as_ref().and_then(Value::as_str).unwrap_or_default(),
            self.target.as_deref().unwrap_or_default()
        )
    }

    /// Marks the entry as a part of batch `batch` (`part` = `None`: the batch call itself).
    pub fn in_batch(&mut self, batch: &str, part: Option<u32>) {
        self.batch = Some(cap_at(batch, 64));
        self.part = part;
    }

    /// The end reported by the MCP process: `error` = the text of a failed call. A denial / rejection the app
    /// recorded stays.
    pub fn finish(&mut self, error: Option<&str>, ms: u64, bytes: Option<u64>) {
        self.set_status(if error.is_some() { Status::Error } else { Status::Ok });
        if self.details.contains_key(CANCELLED_DETAIL) {
            self.set_status(Status::Cancelled);
        }
        self.error = error.map(error_text).filter(|e| !e.is_empty());
        self.ms = Some(ms);
        self.bytes = bytes;
    }

    /// Sets the status unless a more specific one is already recorded (denied/rejected beat error, error beats ok).
    pub fn set_status(&mut self, status: Status) {
        if status.rank() >= self.status.rank() {
            self.status = status;
        }
    }

    /// A detail the app saw while executing the call (capped like a request).
    pub fn detail(&mut self, key: &str, value: &str) {
        self.details.insert(key.to_owned(), cap(value));
    }

    /// The statement actually sent replaces the requested one (after `SET @var` substitution and the database
    /// prefix the two differ).
    pub fn set_request(&mut self, request: &str) {
        self.request = Some(cap(request));
    }

    /// The target the app resolved (e.g. the remote server's title instead of the gateway prefix).
    pub fn set_target(&mut self, target: &str) {
        self.target = Some(cap(target));
    }

    /// No end reported yet. The status alone does not tell: the app may record a denial or rejection while the call
    /// still runs (seen in the end-to-end test – the end of a rejected query was dropped).
    pub fn is_running(&self) -> bool {
        self.ms.is_none() && self.status != Status::Unfinished
    }
}

fn text(arguments: &Value, key: &str) -> Option<String> {
    arguments
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(cap)
}

/// Cuts a request text at [`MAX_REQUEST_CHARS`] characters (marked).
pub fn cap(value: &str) -> String {
    cap_at(value, MAX_REQUEST_CHARS)
}

fn cap_at(value: &str, max: usize) -> String {
    match value.char_indices().nth(max) {
        Some((index, _)) => format!("{}{TRUNCATED}", &value[..index]),
        None => value.to_owned(),
    }
}

/// The error of a failed call as the log keeps it: without the team rules block the MCP process puts in front of
/// its answers ("TEAM RULES …" up to the first blank line), trimmed, at most [`MAX_ERROR_CHARS`] characters.
pub fn error_text(answer: &str) -> String {
    let text = answer.trim_start();
    let text = if text.starts_with("TEAM RULES") {
        text.split_once("\n\n").map_or("", |(_, rest)| rest)
    } else {
        text
    };
    // the mysql client echoes the statement between dashed lines before its error – the request field holds it
    let text = text.trim_start();
    let text = match text
        .strip_prefix("--------------\n")
        .and_then(|t| t.split_once("\n--------------\n"))
    {
        Some((_, rest)) => rest,
        None => text,
    };
    cap_at(text.trim(), MAX_ERROR_CHARS)
}

/// Kind, target and request of a call from its arguments – only what tells *what* was asked. A summary an assistant
/// saves is not copied (it is stored in the file catalog already); unknown tools log their name only.
pub fn describe(tool: &str, arguments: &Value) -> (Kind, Option<String>, Option<String>) {
    let server = || text(arguments, "server");
    let source = || text(arguments, "source");
    let path = || text(arguments, "path");
    match tool {
        "list_servers" => (Kind::Catalog, None, None),
        "find_data" => (Kind::Catalog, server(), text(arguments, "keywords")),
        "find_tools" => (Kind::Catalog, None, text(arguments, "keywords")),
        "describe_table" => (Kind::Catalog, server(), text(arguments, "table")),
        "connect_server" => {
            let names: Vec<&str> = arguments
                .get("servers")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(Value::as_str).take(20).collect())
                .unwrap_or_default();
            let target = if names.is_empty() {
                server()
            } else {
                Some(names.join(", "))
            };
            (Kind::Database, target, None)
        }
        "refresh_catalog" => (Kind::Database, server(), None),
        "query" => (Kind::Database, server(), text(arguments, "sql")),
        // the app replaces the request with the statement it built and sent
        "browse_table" => (Kind::Database, server(), text(arguments, "table")),
        "list_file_sources" => (Kind::Files, None, None),
        // no single target – "all checks" names the flow view's node (a nameless node was hard to read)
        "monitor_status" => (Kind::Monitor, Some("all checks".to_owned()), text(arguments, "search")),
        "monitor_page" => (Kind::Monitor, text(arguments, "check"), None),
        "find_files" => (Kind::Files, source(), text(arguments, "keywords")),
        "access_files" => (Kind::Files, source(), None),
        "list_files" | "file_info" | "read_file" | "refresh_files" | "save_file_summary" => {
            (Kind::Files, source(), path())
        }
        // API tools (ADR 0060): API id and operation only – never parameter values or bodies
        "api_list" => (Kind::Api, text(arguments, "api"), text(arguments, "search")),
        "api_describe" | "api_call" => (Kind::Api, text(arguments, "api"), text(arguments, "operation")),
        // configuration changes (ADR 0065): area and action – the item's name is set by the app, the YAML is not
        // copied (the decision and the differences are recorded instead)
        "read_config" => (Kind::Config, text(arguments, "area"), text(arguments, "name")),
        "propose_config_change" => (Kind::Config, text(arguments, "area"), text(arguments, "action")),
        // log tools (ADR 0062): the source and what was asked of it – conditions, window, grouping; never log lines
        "list_log_sources" => (Kind::Logs, None, None),
        "access_logs" => (Kind::Logs, source(), None),
        "search_logs" | "aggregate_logs" | "tail_log" => (Kind::Logs, source(), log_request(arguments)),
        // parallel calls (ADR 0068): what runs how often – the parts are logged one by one
        "run_parallel" => (Kind::Batch, None, batch_request(arguments)),
        "run_parallel_result" => (Kind::Batch, None, text(arguments, "batch")),
        _ if tool.contains("__") => {
            // `<connection>__<module>__<tool>` (gateway name) – the app replaces the target with the server's title
            let mut parts = tool.splitn(3, "__");
            let target = match (parts.next(), parts.next()) {
                (Some(connection), Some(module)) if !connection.is_empty() => Some(format!("{connection} · {module}")),
                _ => None,
            };
            let request = arguments
                .as_object()
                .filter(|o| !o.is_empty())
                .map(|_| cap(&arguments.to_string()));
            (Kind::Remote, target, request)
        }
        _ => (Kind::Other, None, None),
    }
}

/// A log call's request as one readable line (user 2026-12-15: the tool name alone said nothing):
/// `status = 404 · text "timeout" · from 24h · count by remote_addr · top 10`. The arguments are the assistant's –
/// unknown shapes are shown as JSON rather than dropped.
fn log_request(arguments: &Value) -> Option<String> {
    let plain = |v: &Value| match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let list = |key: &str| match arguments.get(key) {
        Some(Value::Array(items)) if !items.is_empty() => Some(items.iter().map(plain).collect::<Vec<_>>().join(", ")),
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        _ => None,
    };
    let mut parts = Vec::new();
    if let Some(Value::Array(conditions)) = arguments.get("conditions") {
        for c in conditions {
            let field = c.get("field").and_then(Value::as_str);
            let value = c.get("value");
            match (field, value) {
                (Some(field), Some(value)) => {
                    let op = c.get("op").and_then(Value::as_str).unwrap_or("=");
                    let value = if value.is_string() {
                        format!("{value}")
                    } else {
                        plain(value)
                    };
                    parts.push(format!("{field} {op} {value}"));
                }
                _ => parts.push(c.to_string()),
            }
        }
    }
    if let Some(t) = text(arguments, "text") {
        parts.push(format!("text {}", Value::String(t)));
    }
    for key in ["from", "to"] {
        if let Some(t) = text(arguments, key) {
            parts.push(format!("{key} {t}"));
        }
    }
    let metric = text(arguments, "metric");
    let group = list("group_by");
    let bucket = text(arguments, "bucket");
    if metric.is_some() || group.is_some() || bucket.is_some() {
        let mut aggregate = match (metric.as_deref().unwrap_or("count"), text(arguments, "metric_field")) {
            (name, Some(field)) => format!("{name}({field})"),
            (name, None) => name.to_owned(),
        };
        if let Some(group) = group {
            aggregate.push_str(" by ");
            aggregate.push_str(&group);
        }
        if let Some(bucket) = bucket {
            aggregate.push_str(" per ");
            aggregate.push_str(&bucket);
        }
        parts.push(aggregate);
    }
    if let Some(fields) = list("fields") {
        parts.push(format!("fields {fields}"));
    }
    for (key, label) in [("top", "top"), ("limit", "limit"), ("lines", "lines")] {
        if let Some(n) = arguments.get(key).filter(|v| !v.is_null()) {
            parts.push(format!("{label} {}", plain(n)));
        }
    }
    (!parts.is_empty()).then(|| cap(&parts.join(" · ")))
}

/// `run_parallel`: the tools of the batch with their count (`search_logs × 6, query × 2`).
fn batch_request(arguments: &Value) -> Option<String> {
    let calls = arguments.get("calls")?.as_array()?;
    let mut counts: Vec<(String, usize)> = Vec::new();
    for call in calls {
        let tool = call.get("tool").and_then(Value::as_str).unwrap_or("?").to_owned();
        match counts.iter_mut().find(|(t, _)| *t == tool) {
            Some((_, n)) => *n += 1,
            None => counts.push((tool, 1)),
        }
    }
    let text = counts
        .iter()
        .map(|(tool, n)| format!("{tool} × {n}"))
        .collect::<Vec<_>>()
        .join(", ");
    (!text.is_empty()).then(|| cap(&text))
}

// MARK: Filter and overview of a day (ADR 0087)

/// The quick filters of the Activity page (twin: `CHIPS` in `lib/activityFilter.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Chip {
    Problems,
    Running,
    /// Write calls the user was asked about.
    Writes,
    /// Proposed configuration changes and their undo.
    Changes,
}

impl Chip {
    pub fn matches(self, e: &Entry) -> bool {
        match self {
            Self::Problems => e.is_problem(),
            Self::Running => e.is_running(),
            Self::Writes => e.details.contains_key("write"),
            Self::Changes => e.kind == Kind::Config && e.tool != "read_config",
        }
    }
}

/// What the list of a day shows; empty = everything. Applied to the whole day before it is cut into pages.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filter {
    pub text: String,
    pub chip: Option<Chip>,
    pub clients: Vec<String>,
    /// [`Entry::target_key`].
    pub targets: Vec<String>,
    /// Start time from / before (Unix ms).
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// Exactly this request.
    pub request: Option<String>,
}

impl Filter {
    fn matches(&self, query: &SearchQuery, e: &Entry) -> bool {
        self.chip.is_none_or(|c| c.matches(e))
            && (self.clients.is_empty() || self.clients.iter().any(|c| c == e.client_title()))
            && (self.targets.is_empty() || self.targets.contains(&e.target_key()))
            && self.from.is_none_or(|t| e.time >= t)
            && self.to.is_none_or(|t| e.time < t)
            && self.request.as_ref().is_none_or(|r| e.request.as_ref() == Some(r))
            && (query.is_empty() || {
                let mut fields = vec![
                    e.tool.as_str(),
                    e.target.as_deref().unwrap_or_default(),
                    e.request.as_deref().unwrap_or_default(),
                    e.client_title(),
                    e.error.as_deref().unwrap_or_default(),
                ];
                fields.extend(e.details.values().map(String::as_str));
                query.matches(&fields)
            })
    }

    /// The entries it shows, in their order. A batch that matches brings its calls along (the list folds them under it).
    pub fn apply(&self, entries: Vec<Entry>) -> Vec<Entry> {
        let query = SearchQuery::words(&self.text);
        let batches: BTreeSet<(u32, String)> = entries
            .iter()
            .filter(|e| e.part.is_none() && self.matches(&query, e))
            .filter_map(|e| Some((e.session, e.batch.clone()?)))
            .collect();
        entries
            .into_iter()
            .filter(|e| {
                self.matches(&query, e)
                    || e.part.is_some()
                        && e.batch
                            .as_ref()
                            .is_some_and(|b| batches.contains(&(e.session, b.clone())))
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Hour {
    pub ok: usize,
    pub problems: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Count {
    pub name: String,
    pub count: u64,
}

/// The same request again and again – counted, not judged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repeat {
    pub client: String,
    pub tool: String,
    /// [`Entry::target_key`].
    pub target: String,
    pub request: String,
    pub count: usize,
    /// From the first to the last of them.
    pub span_ms: i64,
}

/// A day at a glance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub calls: usize,
    pub problems: usize,
    pub writes: usize,
    pub changes: usize,
    /// By local hour, 0–23.
    pub hours: Vec<Hour>,
    /// Target keys with their calls, most first.
    pub targets: Vec<Count>,
    /// Client titles with the size of their answers, most first.
    pub clients: Vec<Count>,
    /// Longest first.
    pub slowest: Vec<Entry>,
    pub repeated: Option<Repeat>,
}

/// Rows of each list in the overview.
const TOP: usize = 5;
/// Identical requests of one session from which on the overview mentions them.
pub const REPEATED_FROM: usize = 10;

fn top(counts: BTreeMap<String, u64>) -> Vec<Count> {
    let mut list: Vec<Count> = counts.into_iter().map(|(name, count)| Count { name, count }).collect();
    list.sort_by_key(|c| std::cmp::Reverse(c.count));
    list.truncate(TOP);
    list
}

/// `hour`: the local hour (0–23) of a Unix time in ms.
pub fn overview(entries: &[Entry], hour: impl Fn(i64) -> usize) -> Overview {
    let count = |chip: Chip| entries.iter().filter(|e| chip.matches(e)).count();
    let mut out = Overview {
        calls: entries.len(),
        problems: count(Chip::Problems),
        writes: count(Chip::Writes),
        changes: count(Chip::Changes),
        hours: vec![Hour::default(); 24],
        ..Overview::default()
    };
    for e in entries {
        if let Some(slot) = out.hours.get_mut(hour(e.time)) {
            if e.is_problem() {
                slot.problems += 1;
            } else {
                slot.ok += 1;
            }
        }
    }
    let mut targets = BTreeMap::new();
    let mut clients = BTreeMap::new();
    let mut repeats: BTreeMap<(u32, &str, String, &str), Vec<&Entry>> = BTreeMap::new();
    // a batch call only repeats the time and size of its parts, and the user's own undo is no assistant's call
    let calls: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.kind != Kind::Batch && e.session != 0)
        .collect();
    for e in &calls {
        *targets.entry(e.target_key()).or_insert(0) += 1;
        *clients.entry(e.client_title().to_owned()).or_insert(0) += e.bytes.unwrap_or_default();
        if let Some(request) = &e.request {
            repeats
                .entry((e.session, &e.tool, e.target_key(), request))
                .or_default()
                .push(e);
        }
    }
    out.targets = top(targets);
    out.clients = top(clients);
    let mut slowest = calls;
    slowest.sort_by_key(|e| std::cmp::Reverse(e.ms));
    out.slowest = slowest.into_iter().take(TOP).cloned().collect();
    out.repeated = repeats
        .into_iter()
        .filter(|(_, list)| list.len() >= REPEATED_FROM)
        .max_by_key(|(_, list)| list.len())
        .and_then(|((_, tool, target, request), list)| {
            let times = list.iter().map(|e| e.time);
            Some(Repeat {
                client: list.first()?.client_title().to_owned(),
                tool: tool.to_owned(),
                target,
                request: request.to_owned(),
                count: list.len(),
                span_ms: times.clone().max()? - times.min()?,
            })
        });
    out
}

// MARK: Day files

/// File name of a day (`mcp-2026-11-28.jsonl`).
pub fn day_file_name(day: &str) -> String {
    format!("mcp-{day}.jsonl")
}

/// The day of a log file name (`YYYY-MM-DD`), `None` for any other file.
pub fn day_of_file(name: &str) -> Option<&str> {
    let day = name.strip_prefix("mcp-")?.strip_suffix(".jsonl")?;
    civil_days(day).map(|_| day)
}

/// Days since 1970-01-01 of a `YYYY-MM-DD` date (proleptic Gregorian) – for the retention arithmetic.
pub fn civil_days(day: &str) -> Option<i64> {
    let b = day.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = day.get(range)?;
        if part.bytes().all(|c| c.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let month_days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&m) || d < 1 || d > month_days[usize::try_from(m - 1).ok()?] {
        return None;
    }
    // days from civil (Howard Hinnant's algorithm)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// The retention in days as the settings hold it, clamped to 1…[`MAX_DAYS`].
pub fn retention_days(setting: u32) -> u32 {
    setting.clamp(1, MAX_DAYS)
}

/// Whether the retention removes a day file: today and the `days - 1` days before are kept. Files that are no day
/// files are never expired (they are not the log's).
pub fn expired(name: &str, today: &str, days: u32) -> bool {
    let (Some(day), Some(today)) = (day_of_file(name).and_then(civil_days), civil_days(today)) else {
        return false;
    };
    today - day >= i64::from(retention_days(days))
}

/// One line of a day file (without the newline).
pub fn encode(entry: &Entry) -> String {
    serde_json::to_string(entry).unwrap_or_default()
}

/// The entries of a day file, oldest first; lines that are no entry (the "log full" marker, a damaged line) are
/// skipped.
pub fn decode(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|line| serde_json::from_str::<Entry>(line).ok())
        .collect()
}

/// The line written once when a day file reached [`MAX_DAY_BYTES`].
pub fn full_marker() -> String {
    format!(
        "{{\"marker\":\"log full\",\"limit\":{MAX_DAY_BYTES},\"note\":\"further calls of this day are not recorded\"}}"
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn describes_requests_not_answers() {
        let (kind, target, request) = describe("query", &json!({"server": "db1", "sql": "SELECT 1"}));
        assert_eq!(
            (kind, target.as_deref(), request.as_deref()),
            (Kind::Database, Some("db1"), Some("SELECT 1"))
        );
        let (kind, target, request) = describe(
            "save_file_summary",
            &json!({"source": "files:a", "path": "x.csv", "sha256": "ab", "summary": "secret text"}),
        );
        assert_eq!(
            (kind, target.as_deref(), request.as_deref()),
            (Kind::Files, Some("files:a"), Some("x.csv"))
        );
        let (kind, target, request) = describe(
            "api_call",
            &json!({"api": "shop/billing", "operation": "getInvoice", "params": {"id": "secret 42"}}),
        );
        assert_eq!(
            (kind, target.as_deref(), request.as_deref()),
            (Kind::Api, Some("shop/billing"), Some("getInvoice")),
            "parameter values never reach the log"
        );
        let (kind, target, request) = describe("shop__common__search", &json!({"q": "refunds"}));
        assert_eq!(kind, Kind::Remote);
        assert_eq!(target.as_deref(), Some("shop · common"));
        assert_eq!(request.as_deref(), Some(r#"{"q":"refunds"}"#));
        assert_eq!(describe("list_servers", &json!({"x": 1})), (Kind::Catalog, None, None));
        assert_eq!(describe("unknown", &json!({"sql": "x"})), (Kind::Other, None, None));
        assert_eq!(describe("list_log_sources", &json!({})), (Kind::Logs, None, None));
        assert_eq!(
            describe("access_logs", &json!({"source": "log:web/access"})),
            (Kind::Logs, Some("log:web/access".into()), None)
        );
        assert_eq!(
            describe(
                "aggregate_logs",
                &json!({"source": "log:web/access", "group_by": ["remote_addr"], "top": 10,
                        "conditions": [{"field": "status", "value": 404}, {"field": "path", "op": "contains", "value": "/api"}],
                        "from": "24h", "text": "timeout"})
            ),
            (
                Kind::Logs,
                Some("log:web/access".into()),
                Some(r#"status = 404 · path contains "/api" · text "timeout" · from 24h · count by remote_addr · top 10"#.into())
            )
        );
        assert_eq!(
            describe(
                "aggregate_logs",
                &json!({"source": "log:a/b", "metric": "avg", "metric_field": "ms", "bucket": "hour"})
            )
            .2
            .as_deref(),
            Some("avg(ms) per hour")
        );
        assert_eq!(
            describe(
                "search_logs",
                &json!({"source": "log:a/b", "fields": ["path", "status"], "limit": 50})
            )
            .2
            .as_deref(),
            Some("fields path, status · limit 50")
        );
        assert_eq!(describe("tail_log", &json!({"source": "log:a/b"})).2, None);
        assert_eq!(
            describe("tail_log", &json!({"source": "log:a/b", "lines": 20}))
                .2
                .as_deref(),
            Some("lines 20")
        );
        assert_eq!(
            describe(
                "browse_table",
                &json!({"server": "db1", "table": "shop.orders", "filter": "id = 1"})
            ),
            (Kind::Database, Some("db1".into()), Some("shop.orders".into()))
        );
    }

    #[test]
    fn error_text_without_team_rules() {
        let answer = "TEAM RULES (from the glossary – always follow them):\n- Exclude test rows\n\n\
                      ERROR 1054 (42S22) at line 4: Unknown column 'status'";
        assert_eq!(
            error_text(answer),
            "ERROR 1054 (42S22) at line 4: Unknown column 'status'"
        );
        assert_eq!(error_text("  Rejected: only SELECT  "), "Rejected: only SELECT");
        assert_eq!(
            error_text(
                "--------------\nSELECT x FROM t\n--------------\n\nERROR 1054 (42S22) at line 4: Unknown column 'x'"
            ),
            "ERROR 1054 (42S22) at line 4: Unknown column 'x'",
            "mysql's statement echo goes"
        );
        assert!(error_text(&"x".repeat(MAX_ERROR_CHARS * 2)).ends_with(TRUNCATED));
        let mut entry = Entry::start("1".into(), 0, String::new(), 1, "query", &json!({"sql": "SELECT 1"}));
        entry.finish(Some(answer), 5, Some(120));
        assert_eq!(entry.status, Status::Error);
        assert_eq!(
            entry.error.as_deref(),
            Some("ERROR 1054 (42S22) at line 4: Unknown column 'status'")
        );
        let mut ok = Entry::start("2".into(), 0, String::new(), 1, "query", &json!({}));
        ok.finish(None, 5, Some(120));
        assert_eq!((ok.error, ok.bytes), (None, Some(120)));
    }

    #[test]
    fn caps_long_requests() {
        let long = "é".repeat(MAX_REQUEST_CHARS + 5);
        let capped = cap(&long);
        assert!(capped.ends_with(TRUNCATED));
        assert_eq!(capped.chars().count(), MAX_REQUEST_CHARS + TRUNCATED.chars().count());
        assert_eq!(cap("short"), "short");
    }

    #[test]
    fn status_and_round_trip() {
        let mut entry = Entry::start(
            "1-1".into(),
            5,
            "Claude Code".into(),
            42,
            "connect_server",
            &json!({"server": "a"}),
        );
        entry.set_status(Status::Denied);
        entry.finish(Some("The user did not allow it."), 12, Some(80));
        assert_eq!(
            entry.status,
            Status::Denied,
            "the user's no is kept over the generic error"
        );
        let mut ok = Entry::start(
            "1-2".into(),
            6,
            String::new(),
            42,
            "find_data",
            &json!({"keywords": "x"}),
        );
        ok.finish(None, 3, Some(10));
        assert_eq!(ok.status, Status::Ok);
        let text = format!("{}\n{}\nnot json\n{}\n", encode(&entry), full_marker(), encode(&ok));
        assert_eq!(decode(&text), vec![entry, ok]);
    }

    fn done(id: u32, time: i64, tool: &str, arguments: &Value, error: Option<&str>) -> Entry {
        let mut e = Entry::start(format!("7-{id}"), time, "Claude Code".into(), 7, tool, arguments);
        e.finish(error, u64::from(id) * 10, Some(100));
        e
    }

    #[test]
    fn a_day_is_filtered_as_a_whole() {
        let sql = |s: &str| json!({"server": "db1", "sql": s});
        let mut batch = done(3, 3_000, "run_parallel", &json!({"calls": [{"tool": "query"}]}), None);
        batch.in_batch("b1", None);
        let mut part = done(4, 3_001, "query", &sql("SELECT 4"), None);
        part.in_batch("b1", Some(1));
        let all = vec![
            done(1, 1_000, "query", &sql("SELECT 1"), None),
            done(2, 2_000, "query", &sql("SELECT x"), Some("Unknown column 'x'")),
            batch,
            part,
        ];
        let ids = |f: Filter| -> Vec<String> { f.apply(all.clone()).into_iter().map(|e| e.id).collect() };
        let text = |t: &str| Filter {
            text: t.into(),
            ..Filter::default()
        };
        assert_eq!(ids(Filter::default()).len(), 4);
        assert_eq!(ids(text("unknown COLUMN")), ["7-2"], "error texts are searched");
        assert_eq!(
            ids(text("run_parallel")),
            ["7-3", "7-4"],
            "a batch brings its calls along"
        );
        let problems: Filter = serde_json::from_value(json!({"chip": "problems"})).unwrap();
        assert_eq!(ids(problems), ["7-2"]);
        let part_of_day = Filter {
            from: Some(1_000),
            to: Some(2_000),
            targets: vec!["database:db1".into()],
            clients: vec!["Claude Code".into()],
            ..Filter::default()
        };
        assert_eq!(ids(part_of_day), ["7-1"]);
    }

    #[test]
    fn overview_counts_a_day() {
        let sql = json!({"server": "db1", "sql": "SELECT 1"});
        let mut all: Vec<Entry> = (1..=12)
            .map(|i| done(i, i64::from(i) * 1_000, "query", &sql, None))
            .collect();
        all.push(done(50, 3_600_000, "find_data", &json!({"keywords": "a"}), Some("no")));
        let mut batch = done(99, 3_600_001, "run_parallel", &json!({}), None);
        batch.in_batch("b1", None);
        all.push(batch);
        all.push(Entry::by_user(
            "0-1".into(),
            3_600_002,
            "undo_change",
            "Connections · a",
        ));
        let o = overview(&all, |ms| usize::try_from(ms / 3_600_000).unwrap());
        assert_eq!((o.calls, o.problems, o.changes), (15, 1, 1));
        assert_eq!((o.hours[0].ok, o.hours[1].ok, o.hours[1].problems), (12, 2, 1));
        assert_eq!((o.targets[0].name.as_str(), o.targets[0].count), ("database:db1", 12));
        assert_eq!(o.slowest[0].id, "7-50", "the batch call repeats the time of its parts");
        assert_eq!(o.clients.len(), 1, "the user is no assistant");
        let repeated = o.repeated.unwrap();
        assert_eq!((repeated.count, repeated.span_ms), (12, 11_000));
        assert_eq!(overview(&[], |_| 0).repeated, None);
    }

    #[test]
    fn entries_of_former_builds_still_read() {
        let line = r#"{"id":"1-1","time":5,"tool":"query","kind":"database","status":"ok","ms":3}"#;
        let entries = decode(line);
        assert_eq!(entries.len(), 1);
        assert_eq!((entries[0].task, entries[0].change.is_none()), (None, true));
    }

    #[test]
    fn retention_by_file_date() {
        assert_eq!(civil_days("1970-01-01"), Some(0));
        assert_eq!(civil_days("2000-03-01"), Some(11_017));
        assert_eq!(civil_days("2026-02-29"), None);
        assert_eq!(civil_days("2024-02-29").map(|d| d + 1), civil_days("2024-03-01"));
        assert_eq!(day_of_file("mcp-2026-11-28.jsonl"), Some("2026-11-28"));
        assert_eq!(day_of_file("mcp-2026-13-01.jsonl"), None);
        assert_eq!(day_of_file("tunnel-a.log"), None);
        assert!(!expired("mcp-2026-11-28.jsonl", "2026-11-28", 1), "today is kept");
        assert!(expired("mcp-2026-11-27.jsonl", "2026-11-28", 1));
        assert!(!expired("mcp-2026-11-22.jsonl", "2026-11-28", 7));
        assert!(expired("mcp-2026-11-21.jsonl", "2026-11-28", 7));
        assert!(!expired("mcp-2025-12-31.jsonl", "2026-01-01", 7), "across the year");
        assert!(
            !expired("notes.jsonl", "2026-11-28", 1),
            "foreign files are never touched"
        );
        assert_eq!(retention_days(0), 1);
        assert_eq!(retention_days(10_000), MAX_DAYS);
    }
}
