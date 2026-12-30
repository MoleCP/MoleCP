//! Configuration changes proposed by AI assistants (ADR 0065): the tools `read_config` and `propose_config_change`
//! for connections, Monitor checks and glossary terms. An assistant never writes – it proposes one item in the file
//! format; the app checks it exactly like an import of a foreign file, computes the difference
//! (`molecp_core::proposal`) and asks the user in a dialog. Only the user's click applies it.
//!
//! - Off by default, per area (AI Assistants → Access → Changes, `aiChanges`); an area that is off is not offered.
//! - An invalid proposal never opens a dialog: the assistant gets the problems at once and can fix them.
//! - `change` needs the revision the assistant read – a proposal on an outdated item is refused instead of undoing the
//!   user's edit; the item is checked again when the user applies (changed meanwhile → the dialog says so).
//! - One dialog at a time; at most [`MAX_WAITING`] proposals of one assistant wait; no answer in [`TIMEOUT`] =
//!   nothing changes.
//! - Never delete (user, 2026-12-14). Never login values or device settings: the files hold none.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use molecp_catalog::glossary::{self, GlossaryEntry, GlossaryFile};
use molecp_catalog::mcp_log;
use molecp_core::connections::{self, Connection, ConnectionsFile};
use molecp_core::data_rule;
use molecp_core::monitor::{self as pure_monitor, Check, MonitorFile};
use molecp_core::proposal::{self, ChangeKind, Diff, Line, State};
use molecp_core::text::{has_control_characters, trim_blank};
use molecp_engine::settings::Settings;
use serde_json::{Value, json};

use crate::access::{Approver, ProposalAnswer, ProposalDecision, TunnelInfo};
use crate::glossary_store;
use crate::monitor::Monitor;

/// A proposal without an answer after this long changes nothing.
pub const TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Proposals of one assistant that may wait for the user at the same time.
pub const MAX_WAITING: usize = 5;
/// Largest `yaml` accepted (a connection item is a few KB).
pub const MAX_YAML: usize = 64 * 1024;
/// Largest `reason` shown (longer ones are cut).
pub const MAX_REASON: usize = 600;

pub const READ_TOOL: &str = "read_config";
pub const PROPOSE_TOOL: &str = "propose_config_change";

pub fn is_config_tool(name: &str) -> bool {
    matches!(name, READ_TOOL | PROPOSE_TOOL)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What an assistant may propose changes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Connections,
    Monitor,
    Glossary,
}

impl Area {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connections => "connections",
            Self::Monitor => "monitor",
            Self::Glossary => "glossary",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "connections" => Some(Self::Connections),
            "monitor" => Some(Self::Monitor),
            "glossary" => Some(Self::Glossary),
            _ => None,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Connections => "Connections",
            Self::Monitor => "Monitor",
            Self::Glossary => "Glossary",
        }
    }

    /// How items of the area are compared.
    pub fn layout(self) -> &'static proposal::Layout {
        match self {
            Self::Connections => &proposal::CONNECTIONS,
            Self::Monitor => &proposal::MONITOR,
            Self::Glossary => &proposal::GLOSSARY,
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Self::Connections => "connection",
            Self::Monitor => "Monitor check",
            Self::Glossary => "glossary term",
        }
    }
}

/// The areas switched on (MCP on, the area's switch on; Monitor also needs Monitor itself).
pub fn enabled_areas(settings: &Settings) -> Vec<Area> {
    if !settings.mcp_enabled {
        return Vec::new();
    }
    let a = settings.ai_changes;
    let mut out = Vec::new();
    if a.connections {
        out.push(Area::Connections);
    }
    if a.monitor && settings.monitor_enabled {
        out.push(Area::Monitor);
    }
    if a.glossary {
        out.push(Area::Glossary);
    }
    out
}

/// The two tools, with `area` limited to the areas switched on; none while every area is off.
pub fn tools(settings: &Settings) -> Vec<Value> {
    let areas: Vec<&str> = enabled_areas(settings).into_iter().map(Area::as_str).collect();
    if areas.is_empty() {
        return Vec::new();
    }
    vec![
        json!({
            "name": READ_TOOL,
            "description": "Read MoleCP's configuration – connections (servers) with their modules (MCP servers, APIs, \
                databases, port forwards, files, logs), Monitor checks, glossary terms – before adding or changing \
                one. Without `name`: a compact list of the \
                items of the area (connections with host and modules, Monitor checks, glossary terms). With `name`: one \
                item in its file format (YAML) plus its `revision` – send both back with propose_config_change \
                (action change). Contains no passwords or keys – MoleCP's files hold none.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "area": {"type": "string", "enum": areas},
                    "name": {"type": "string", "description": "Connection name, check name or glossary term"},
                },
                "required": ["area"],
            },
        }),
        json!({
            "name": PROPOSE_TOOL,
            "description": "Add or change a connection (server) or one of its modules – an MCP server, an API, a \
                database, a port forward –, a Monitor check or a glossary term in MoleCP: propose it, the user sees the proposal \
                with its differences and risks in a dialog and decides; nothing changes without their click (the call \
                waits for the decision, up to 10 minutes). Invalid proposals are refused at once with the problems – fix \
                them and propose again. `yaml`: ONE item in the file format exactly as read_config shows it (a list item \
                `- name: …` / `- term: …`). For `change` send the complete item with its `id` (connections, checks) and \
                the `revision` read_config gave. Items cannot be deleted. Never put passwords, tokens or key contents \
                into a proposal – login values are entered by the user in MoleCP (Connections → the module → Your \
                settings). read_config without `name` shows the format of new connections and modules.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "area": {"type": "string", "enum": areas},
                    "action": {"type": "string", "enum": ["add", "change"]},
                    "yaml": {"type": "string", "description": "One item in the file format"},
                    "revision": {"type": "string", "description": "From read_config – required for change"},
                    "reason": {"type": "string", "description": "One or two sentences for the user: why this change"},
                },
                "required": ["area", "action", "yaml", "reason"],
            },
        }),
    ]
}

/// What a call answers, plus what the activity log records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub text: String,
    pub is_error: bool,
    /// "Connections · shop-web2".
    pub target: Option<String>,
    /// `add` / `extend` / `change`.
    pub change: Option<&'static str>,
    /// `applied`, `declined`, `editor`, `expired`, `refused`, `read`.
    pub result: &'static str,
    /// What changes ("host", "adds Forward “grafana”").
    pub labels: Vec<String>,
    /// The item before and after an applied change – shown and undone on the Activity page (ADR 0087).
    pub record: Option<mcp_log::Change>,
}

impl Outcome {
    fn read(text: String, target: Option<String>) -> Self {
        Self {
            text,
            is_error: false,
            target,
            change: None,
            result: "read",
            labels: Vec::new(),
            record: None,
        }
    }

    fn refused(problems: &[String], target: Option<String>) -> Self {
        let mut text = String::from("Refused – nothing was shown to the user:");
        for p in problems {
            text.push_str("\n• ");
            text.push_str(p);
        }
        Self {
            text,
            is_error: true,
            target,
            change: None,
            result: "refused",
            labels: Vec::new(),
            record: None,
        }
    }

    fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
            target: None,
            change: None,
            result: "refused",
            labels: Vec::new(),
            record: None,
        }
    }
}

/// What the call needs from the app.
pub struct Context<'a> {
    pub app: &'a dyn TunnelInfo,
    pub approver: &'a dyn Approver,
    pub monitor: Option<Arc<Monitor>>,
    /// One dialog at a time – shared with the other approvals of the control socket.
    pub dialog: &'a Mutex<()>,
    pub client: Option<&'a str>,
}

impl std::fmt::Debug for Context<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Context")
            .field("client", &self.client)
            .finish_non_exhaustive()
    }
}

/// Waiting proposals per assistant and "Decline All".
#[derive(Debug, Default)]
pub struct Proposals {
    waiting: Mutex<HashMap<String, usize>>,
    declined: Mutex<HashSet<String>>,
}

fn text_arg<'a>(arguments: &'a Value, key: &str) -> Option<&'a str> {
    arguments.get(key).and_then(Value::as_str)
}

impl Proposals {
    pub fn call(&self, ctx: &Context<'_>, name: &str, arguments: &Value) -> Outcome {
        let settings = ctx.app.settings();
        let enabled = enabled_areas(&settings);
        let area = match text_arg(arguments, "area").map(Area::parse) {
            Some(Some(area)) if enabled.contains(&area) => area,
            Some(Some(area)) => {
                return Outcome::error(format!(
                    "Changes to {} are not allowed – the user can switch them on in MoleCP (AI Assistants → Access).",
                    area.title()
                ));
            }
            _ => {
                let names: Vec<&str> = enabled.iter().map(|a| a.as_str()).collect();
                return Outcome::error(format!("Unknown area – use one of: {}", names.join(", ")));
            }
        };
        match name {
            READ_TOOL => read(
                ctx,
                area,
                text_arg(arguments, "name").map(trim_blank).filter(|n| !n.is_empty()),
            ),
            PROPOSE_TOOL => self.propose(ctx, area, arguments),
            _ => Outcome::error(format!("Unknown tool {name}")),
        }
    }

    fn propose(&self, ctx: &Context<'_>, area: Area, arguments: &Value) -> Outcome {
        let add = match text_arg(arguments, "action") {
            Some("add") => true,
            Some("change") => false,
            _ => return Outcome::error("“action” must be add or change (items cannot be deleted)"),
        };
        let Some(yaml) = text_arg(arguments, "yaml") else {
            return Outcome::error("“yaml” is missing: one item in the file format");
        };
        if yaml.len() > MAX_YAML {
            return Outcome::error("“yaml” is too large – one item only");
        }
        let revision = text_arg(arguments, "revision")
            .map(trim_blank)
            .filter(|r| !r.is_empty());
        let reason = reason_text(text_arg(arguments, "reason").unwrap_or_default());
        let item = as_item(yaml);
        let prepared = match prepare(ctx, area, add, &item, revision) {
            Ok(p) => p,
            Err((problems, target)) => return Outcome::refused(&problems, target),
        };
        let client = ctx.client.unwrap_or("AI assistant").to_owned();
        // queue: at most MAX_WAITING per assistant; one dialog at a time
        {
            let mut waiting = locked(&self.waiting);
            let n = waiting.entry(client.clone()).or_default();
            if *n >= MAX_WAITING {
                return Outcome::refused(
                    &["Too many open proposals – wait for the user's decisions first".to_owned()],
                    Some(prepared.target()),
                );
            }
            *n += 1;
        }
        let outcome = {
            let _turn = locked(ctx.dialog);
            // "n more from <assistant>": that assistant's proposals behind this one ("Decline All" ends them)
            let others = locked(&self.waiting)
                .get(&client)
                .copied()
                .unwrap_or(1)
                .saturating_sub(1);
            if locked(&self.declined).contains(&client) {
                prepared.outcome(
                    "declined",
                    "Declined by the user (together with the other waiting proposals).",
                )
            } else {
                self.decide(ctx, &prepared, &reason, others, &client)
            }
        };
        let mut waiting = locked(&self.waiting);
        if let Some(n) = waiting.get_mut(&client) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                waiting.remove(&client);
                locked(&self.declined).remove(&client);
            }
        }
        outcome
    }

    /// Shows the dialog (again when the item changed while it was open) and applies the decision.
    fn decide(&self, ctx: &Context<'_>, prepared: &Prepared, reason: &str, others: usize, client: &str) -> Outcome {
        let mut view = prepared.view(ctx.client, reason, others);
        loop {
            let answer: ProposalAnswer = ctx.approver.ask_config_change(&view, TIMEOUT);
            let note = answer
                .note
                .as_deref()
                .map(trim_blank)
                .filter(|n| !n.is_empty() && !has_control_characters(n))
                .map(|n| n.chars().take(500).collect::<String>());
            let with_note = |text: &str| match &note {
                Some(n) => format!("{text}\nNote from the user: {n}"),
                None => text.to_owned(),
            };
            match answer.decision {
                ProposalDecision::Expired => {
                    return prepared.outcome("expired", "No decision within 10 minutes – nothing was changed.");
                }
                ProposalDecision::DeclineAll => {
                    locked(&self.declined).insert(client.to_owned());
                    return prepared.outcome("declined", "Declined by the user (with all waiting proposals).");
                }
                ProposalDecision::Decline => {
                    return prepared.outcome("declined", &with_note("Declined by the user."));
                }
                ProposalDecision::Editor => {
                    // only connections have an editor that takes a draft (`editor` in the view)
                    if !matches!(prepared.apply, Apply::Connection { .. }) {
                        return prepared.outcome("declined", "Not applied.");
                    }
                    return match ctx.approver.open_proposal_in_editor(&prepared.new_block) {
                        Ok(()) => prepared.outcome(
                            "editor",
                            &with_note(
                                "The user opened your proposal in the Connections editor to adjust it – it is saved \
                                 only when they save there. Call read_config later to see the result.",
                            ),
                        ),
                        Err(e) => prepared.outcome("declined", &format!("Not applied: {e}")),
                    };
                }
                ProposalDecision::Apply if view.get("conflict").is_some_and(|c| !c.is_null()) => {
                    return prepared.outcome("declined", &with_note("Not applied – the item changed meanwhile."));
                }
                ProposalDecision::Apply => match apply(ctx, prepared, answer.option) {
                    Ok(text) => {
                        return Outcome {
                            record: Some(prepared.record()),
                            ..prepared.outcome("applied", &with_note(&text))
                        };
                    }
                    Err(Failure::Conflict(text)) => {
                        view["conflict"] = json!(text);
                    }
                    Err(Failure::Error(text)) => {
                        return prepared.outcome("declined", &format!("Not applied – {text}"));
                    }
                },
            }
        }
    }
}

fn reason_text(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_REASON)
        .collect();
    trim_blank(&flat).to_owned()
}

/// The assistant's YAML as a list item at column 0: a leading `---`, comments and a common indentation are dropped; a
/// plain map (`name: x`) becomes `- name: x`.
pub fn as_item(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| l.trim() != "---" && !l.trim_start().starts_with('#'))
        .collect();
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start_matches(' ').len())
        .min()
        .unwrap_or(0);
    let lines: Vec<&str> = lines
        .iter()
        .map(|l| {
            if l.len() >= indent {
                &l[indent..]
            } else {
                l.trim_start()
            }
        })
        .collect();
    let first = lines.iter().find(|l| !l.trim().is_empty()).copied().unwrap_or_default();
    let mut out = String::new();
    if first.starts_with("- ") {
        for l in lines {
            out.push_str(l);
            out.push('\n');
        }
    } else {
        let mut started = false;
        for l in lines {
            if !started && l.trim().is_empty() {
                continue;
            }
            out.push_str(if started { "  " } else { "- " });
            started = true;
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

// MARK: items in the file format

/// One check in the file format – without its folder: folders are the user's order, an assistant neither sees nor
/// sets them (a proposed change keeps the check's folder, a new check starts without one).
fn check_block(c: &Check) -> String {
    let text = pure_monitor::render(&MonitorFile {
        folders: Vec::new(),
        checks: vec![Check {
            folder: None,
            ..c.clone()
        }],
    });
    let body = text.split_once("checks:\n").map_or("", |(_, b)| b);
    dedent(body, 2)
}

fn dedent(text: &str, n: usize) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let cut = line.char_indices().take_while(|(i, c)| *i < n && *c == ' ').count();
        out.push_str(&line[cut..]);
        out.push('\n');
    }
    out
}

fn parse_check(item: &str) -> Result<Check, String> {
    let mut text = format!(
        "format: {}\nversion: {}\nchecks:\n",
        pure_monitor::FORMAT,
        pure_monitor::VERSION
    );
    for line in item.lines() {
        text.push_str("  ");
        text.push_str(line);
        text.push('\n');
    }
    let file = pure_monitor::parse(&text, &mut molecp_platform::ids::new_uuid)?;
    match file.checks.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err("The YAML contains no check".into()),
        _ => Err("The YAML contains more than one check – propose one at a time".into()),
    }
}

fn term_block(e: &GlossaryEntry) -> String {
    let text = glossary::render(&GlossaryFile {
        scopes: Vec::new(),
        entries: vec![e.clone()],
    });
    let mut out = String::new();
    for line in text.lines().filter(|l| *l != "---" && !l.starts_with('#')) {
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn parse_term(item: &str) -> Result<GlossaryEntry, String> {
    let file = glossary::load(item).map_err(|e| e.to_string())?;
    match file.entries.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err("The YAML contains no term".into()),
        _ => Err("The YAML contains more than one term – propose one at a time".into()),
    }
}

fn same_name(a: &str, b: &str) -> bool {
    trim_blank(a).to_lowercase() == trim_blank(b).to_lowercase()
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Every glossary file with its terms (unreadable ones left out – they are never written).
fn glossaries(settings: &Settings) -> Vec<(PathBuf, GlossaryFile)> {
    glossary_store::all_paths(settings.glossary_path.as_deref(), &settings.glossary_extra_paths)
        .into_iter()
        .filter_map(|p| glossary_store::load(&p).ok().map(|f| (p, f)))
        .collect()
}

fn monitor_file(ctx: &Context<'_>) -> Result<MonitorFile, String> {
    ctx.monitor
        .as_ref()
        .ok_or_else(|| "Monitor is not available in this MoleCP".to_owned())?
        .file()
}

fn connections_file(ctx: &Context<'_>) -> Result<ConnectionsFile, String> {
    let catalog = ctx.app.servers();
    match &catalog.load_error {
        Some(e) => Err(format!(
            "The connections file cannot be changed while it is broken – {e}"
        )),
        None => Ok(catalog.file.clone()),
    }
}

// MARK: read_config

fn read(ctx: &Context<'_>, area: Area, name: Option<&str>) -> Outcome {
    let result = match area {
        Area::Connections => read_connections(ctx, name),
        Area::Monitor => read_monitor(ctx, name),
        Area::Glossary => Ok(read_glossary(&ctx.app.settings(), name)),
    };
    let target = Some(match name {
        Some(n) => format!("{} · {n}", area.title()),
        None => area.title().to_owned(),
    });
    match result {
        Ok(text) => Outcome::read(text, target),
        Err(e) => Outcome {
            target,
            ..Outcome::error(e)
        },
    }
}

fn item_answer(block: &str, extra: &str) -> String {
    format!(
        "revision: {}\n{extra}\n```yaml\n{}```",
        proposal::revision(block),
        block
    )
}

fn read_connections(ctx: &Context<'_>, name: Option<&str>) -> Result<String, String> {
    let file = connections_file(ctx)?;
    if let Some(name) = name {
        let c = file
            .connections
            .iter()
            .find(|c| c.names.iter().any(|n| same_name(n, name)))
            .ok_or_else(|| format!("No connection “{name}” – call read_config without a name for the list"))?;
        // the data rules are the user's business (ADR 0083) – an assistant neither sees nor changes them
        return Ok(item_answer(
            &connections::render_block(&data_rule::hidden_in(c)),
            "Keep the `id` when you propose a change.",
        ));
    }
    let mut out = format!("{} connections:\n", file.connections.len());
    for c in connections::grouped(&file.connections) {
        let mut line = format!("- {}", c.names.join(" "));
        if !c.group.is_empty() {
            let _ = write!(line, " · group {}", c.group);
        }
        if c.has_ssh() {
            let _ = write!(line, " · {}", c.host);
            if let Some(port) = c.port {
                let _ = write!(line, ":{port}");
            }
        }
        if let Some(via) = &c.via {
            let _ = write!(line, " via {via}");
        }
        if c.jump_host {
            line.push_str(" · jump host");
        }
        if !c.teams.is_empty() {
            let _ = write!(line, " · teams {}", c.teams.join(", "));
        }
        let modules = proposal::module_summary(c);
        if !modules.is_empty() {
            let _ = write!(line, " · modules: {modules}");
        }
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str(NEW_CONNECTION_FORMAT);
    let mut ports: Vec<i64> = file
        .servers()
        .iter()
        .flat_map(|s| s.forwards.iter().filter_map(|f| f.port))
        .collect();
    ports.sort_unstable();
    ports.dedup();
    if !ports.is_empty() {
        let list: Vec<String> = ports.iter().map(ToString::to_string).collect();
        let _ = writeln!(
            out,
            "Local ports in use: {} (conventions: MySQL 33xxx, other services 48xxx, remote MCP 489xx)",
            list.join(", ")
        );
    }
    Ok(out)
}

/// How a new connection and its modules look (connections.yaml, `.ai/rules/40-connections.md`) – assistants guessed
/// keys before (seen 2026-12-15: an MCP server with an `x-api-key` header). Only what a proposal may contain: never
/// login values. Every key here must load – `format_reference_loads` checks it.
const NEW_CONNECTION_FORMAT: &str = "
Format of a new connection (propose_config_change, action add – one list item, no id needed):
- name: billing-tools             # letters digits . _ - ; no host = reached by URL (MCP servers, APIs, local folders)
  group: tools                    # optional
  host: app1.example.com          # optional: SSH login; then `user`, `port`, `via` (a jump host) may follow
  modules:
    - type: mcp                   # remote MCP server
      name: common
      url: https://mcp.example.com/mcp
      local-port: 48980           # optional, only with host: through a tunnel of this connection
      auth: api-key               # none | oauth (the server's own) | api-key | bearer | basic | digest | ntlm |
                                  # negotiate | oauth-client | oauth-code | oauth-device | oidc | aws-sigv4
      key-in: header              # api-key: header | query | cookie
      key-name: x-api-key         # api-key: the header / parameter / cookie name
    - type: api                   # REST API from an OpenAPI / Swagger description
      name: billing
      base-url: https://api.example.com/v2
      spec: /openapi.json         # path on the API, an https URL, or file
      auth: bearer                # same kinds as above except oauth
      ai: auto                    # auto | named | off
  Further login keys: user (basic, digest, ntlm), token-url, client-id, scopes (oauth-client, oauth-code,
  oauth-device), authorization-url, device-url, discovery-url (oidc), region + service (aws-sigv4), mtls: yes;
  a browser login (oauth, oauth-code, oidc) also takes client-id (oauth: a registered client instead of a dynamic
  registration) and callback-port (the fixed port of its redirect URI http://localhost:<port>/callback).
  Other module types: terminal, files, mount, database, forward, logs, folder – read a connection that has one.
  The key, token or password itself is never part of a proposal: after the user applied it, they enter it in
  MoleCP (Connections → the module → Your settings) and can check it with Test Login there.
";

fn read_monitor(ctx: &Context<'_>, name: Option<&str>) -> Result<String, String> {
    let file = monitor_file(ctx)?;
    if let Some(name) = name {
        let c = file
            .checks
            .iter()
            .find(|c| same_name(&c.name, name))
            .ok_or_else(|| format!("No check “{name}” – call read_config without a name for the list"))?;
        return Ok(item_answer(&check_block(c), "Keep the `id` when you propose a change."));
    }
    let mut out = format!("{} checks:\n", file.checks.len());
    for c in &file.checks {
        let _ = writeln!(
            out,
            "- {} · {} · every {}{}",
            c.name,
            c.url,
            proposal::interval_text(c.interval),
            if c.active { "" } else { " · paused" }
        );
    }
    Ok(out)
}

fn read_glossary(settings: &Settings, name: Option<&str>) -> String {
    let files = glossaries(settings);
    if let Some(name) = name {
        for (path, file) in &files {
            if let Some(e) = file.entries.iter().find(|e| same_name(&e.term, name)) {
                return item_answer(&term_block(e), &format!("file: {}", file_name(path)));
            }
        }
        return format!("No term “{name}” – call read_config without a name for the list");
    }
    let mut out = String::new();
    for (path, file) in &files {
        let scope = if file.scopes.is_empty() {
            String::new()
        } else {
            format!(" (scope {})", file.scopes.join(", "))
        };
        let _ = writeln!(out, "{}{scope}: {} terms", file_name(path), file.entries.len());
        for e in &file.entries {
            let mut line = format!("- {}", trim_blank(&e.term));
            if !e.topic.is_empty() {
                let _ = write!(line, " · topic {}", e.topic);
            }
            if !e.scopes.is_empty() {
                let _ = write!(line, " · scope {}", e.scopes.join(", "));
            }
            if e.always {
                line.push_str(" · team rule");
            }
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

// MARK: propose

/// How a confirmed proposal is written.
#[derive(Debug, Clone)]
enum Apply {
    Connection {
        connection: Box<Connection>,
        /// The id of the connection it replaces.
        replace: Option<String>,
        renames: BTreeMap<String, String>,
    },
    Check {
        check: Box<Check>,
        replace: Option<String>,
    },
    Term {
        entry: Box<GlossaryEntry>,
        path: PathBuf,
        replace: Option<String>,
    },
}

#[derive(Debug, Clone)]
struct Prepared {
    area: Area,
    name: String,
    old_block: Option<String>,
    new_block: String,
    diff: Diff,
    risks: Vec<String>,
    notes: Vec<String>,
    apply: Apply,
}

enum Failure {
    /// The item changed after the proposal was checked.
    Conflict(String),
    Error(String),
}

type Refusal = (Vec<String>, Option<String>);

fn refuse(problem: impl Into<String>) -> Refusal {
    (vec![problem.into()], None)
}

fn check_revision(old_block: &str, revision: Option<&str>, name: &str) -> Result<(), Refusal> {
    match revision {
        None => Err(refuse(format!(
            "“revision” is missing – call read_config with name “{name}” first and send its revision"
        ))),
        Some(r) if r != proposal::revision(old_block) => Err(refuse(format!(
            "“{name}” changed since you read it – call read_config again and propose on the current version"
        ))),
        Some(_) => Ok(()),
    }
}

fn prepare(ctx: &Context<'_>, area: Area, add: bool, item: &str, revision: Option<&str>) -> Result<Prepared, Refusal> {
    let mut prepared = match area {
        Area::Connections => prepare_connection(ctx, add, item, revision)?,
        Area::Monitor => prepare_check(ctx, add, item, revision)?,
        Area::Glossary => prepare_term(&ctx.app.settings(), add, item, revision)?,
    };
    if prepared.diff.is_empty() {
        return Err((
            vec![format!(
                "Nothing would change – “{}” is already like this",
                prepared.name
            )],
            Some(prepared.target()),
        ));
    }
    // a change proposed as add of an existing item is refused above; keep the dialog's wording honest
    if add {
        prepared.diff.kind = ChangeKind::Add;
    }
    Ok(prepared)
}

fn prepare_connection(ctx: &Context<'_>, add: bool, item: &str, revision: Option<&str>) -> Result<Prepared, Refusal> {
    let store = connections_file(ctx).map_err(refuse)?;
    let mut new = connections::parse_block(item).map_err(|e| refuse(e.to_string()))?;
    let name = new.name().to_owned();
    let existing = if add {
        if let Some(c) = store
            .connections
            .iter()
            .find(|c| c.names.iter().any(|n| new.names.contains(n)))
        {
            return Err(refuse(format!(
                "A connection named “{}” exists already – use action change (read_config with its name first)",
                c.name()
            )));
        }
        new.id = molecp_platform::ids::new_uuid();
        None
    } else {
        let found = store
            .connections
            .iter()
            .find(|c| !new.id.is_empty() && c.id == new.id)
            .or_else(|| store.connections.iter().find(|c| c.name() == name))
            .ok_or_else(|| {
                refuse(format!(
                    "No connection “{name}” to change – keep the `id` read_config gave, or use action add"
                ))
            })?;
        new.id.clone_from(&found.id);
        Some(found.clone())
    };
    if let Some(old) = &existing {
        let seen = connections::render_block(&data_rule::hidden_in(old));
        check_revision(&seen, revision, old.name())?;
    }
    data_rule::keep(existing.as_ref(), &mut new).map_err(refuse)?;
    let old_block = existing.as_ref().map(connections::render_block);
    let mut candidate = store.clone();
    match existing
        .as_ref()
        .and_then(|e| candidate.connections.iter().position(|c| c.id == e.id))
    {
        Some(i) => candidate.connections[i] = new.clone(),
        None => candidate.connections.push(new.clone()),
    }
    if let Some(problem) = candidate.problem() {
        return Err(refuse(problem));
    }
    let mut renames = BTreeMap::new();
    if let Some(e) = &existing
        && e.name() != new.name()
    {
        renames.insert(e.name().to_owned(), new.name().to_owned());
    }
    let new_block = connections::render_block(&new);
    let diff = proposal::diff(old_block.as_deref(), &new_block, &proposal::CONNECTIONS).map_err(refuse)?;
    let mut notes = Vec::new();
    if let Some(old) = renames.keys().next() {
        notes.push(format!(
            "Renames “{old}” – your settings for it (Connect selection, favorites, logins) follow"
        ));
    }
    if existing.is_none() {
        notes.extend(molecp_core::merge::hint(&new, &store.connections, &[]));
    }
    Ok(Prepared {
        area: Area::Connections,
        name,
        risks: proposal::connection_risks(existing.as_ref(), &new),
        old_block,
        new_block,
        diff,
        notes,
        apply: Apply::Connection {
            replace: existing.map(|e| e.id),
            connection: Box::new(new),
            renames,
        },
    })
}

fn prepare_check(ctx: &Context<'_>, add: bool, item: &str, revision: Option<&str>) -> Result<Prepared, Refusal> {
    let store = monitor_file(ctx).map_err(refuse)?;
    let mut new = parse_check(item).map_err(refuse)?;
    let name = new.name.clone();
    let existing = if add {
        if store.checks.iter().any(|c| same_name(&c.name, &name)) {
            return Err(refuse(format!(
                "A check named “{name}” exists already – use action change (read_config with its name first)"
            )));
        }
        new.id = molecp_platform::ids::new_uuid();
        new.active = false;
        new.mcp = pure_monitor::McpAccess::Off;
        None
    } else {
        let found = store
            .checks
            .iter()
            .find(|c| c.id == new.id)
            .or_else(|| store.checks.iter().find(|c| same_name(&c.name, &name)))
            .ok_or_else(|| refuse(format!("No check “{name}” to change – keep the `id` read_config gave")))?;
        new.id.clone_from(&found.id);
        new.mcp = found.mcp;
        new.active = found.active && found.hosts() == new.hosts();
        new.folder.clone_from(&found.folder);
        Some(found.clone())
    };
    let old_block = existing.as_ref().map(check_block);
    if let Some(old) = &old_block {
        check_revision(old, revision, &name)?;
    }
    let mut candidate = store.clone();
    match existing
        .as_ref()
        .and_then(|e| candidate.checks.iter().position(|c| c.id == e.id))
    {
        Some(i) => candidate.checks[i] = new.clone(),
        None => candidate.checks.push(new.clone()),
    }
    if let Some(problem) = candidate.problem() {
        return Err(refuse(problem));
    }
    let new_block = check_block(&new);
    let diff = proposal::diff(old_block.as_deref(), &new_block, &proposal::MONITOR).map_err(refuse)?;
    let mut notes = Vec::new();
    if let Some(e) = &existing
        && e.active
        && !new.active
    {
        notes.push("The check calls another host now, so it is paused – switch it on in Monitor".to_owned());
    }
    Ok(Prepared {
        area: Area::Monitor,
        name,
        risks: proposal::check_risks(existing.as_ref(), &new, false),
        old_block,
        new_block,
        diff,
        notes,
        apply: Apply::Check {
            replace: existing.map(|e| e.id),
            check: Box::new(new),
        },
    })
}

fn prepare_term(settings: &Settings, add: bool, item: &str, revision: Option<&str>) -> Result<Prepared, Refusal> {
    let mut new = parse_term(item).map_err(refuse)?;
    let name = trim_blank(&new.term).to_owned();
    let files = glossaries(settings);
    let found = files.iter().find_map(|(path, file)| {
        file.entries
            .iter()
            .find(|e| same_name(&e.term, &name))
            .map(|e| (path.clone(), file.clone(), e.clone()))
    });
    let (path, file, existing) = match (add, found) {
        (true, Some(_)) => {
            return Err(refuse(format!(
                "The term “{name}” exists already – use action change (read_config with the term first)"
            )));
        }
        (false, None) => return Err(refuse(format!("No term “{name}” to change – use action add"))),
        (false, Some((path, file, e))) => (path, file, Some(e)),
        (true, None) => {
            // a term scoped to a connection goes into the further file dedicated to it, else into the main file
            let dedicated = files.iter().skip(1).find(|(_, f)| {
                !f.scopes.is_empty()
                    && !new.scopes.is_empty()
                    && glossary::outside_file_scope(&new, &f.scopes).is_empty()
            });
            if let Some((p, f)) = dedicated.or_else(|| files.first()) {
                (p.clone(), f.clone(), None)
            } else {
                let path = glossary_store::current_path(settings.glossary_path.as_deref());
                (path, GlossaryFile::default(), None)
            }
        }
    };
    let old_block = existing.as_ref().map(term_block);
    if let Some(old) = &old_block {
        check_revision(old, revision, &name)?;
    }
    if let Some(e) = &existing {
        new.id = e.id;
    }
    let mut entries = file.entries.clone();
    match existing
        .as_ref()
        .and_then(|e| entries.iter().position(|x| x.id == e.id))
    {
        Some(i) => entries[i] = new.clone(),
        None => entries.push(new.clone()),
    }
    let mut problems = new.problems(&entries);
    problems.extend(glossary::outside_file_scope(&new, &file.scopes));
    if !problems.is_empty() {
        return Err((problems, Some(format!("Glossary · {name}"))));
    }
    let new_block = term_block(&new);
    let diff = proposal::diff(old_block.as_deref(), &new_block, &proposal::GLOSSARY).map_err(refuse)?;
    let mut risks = Vec::new();
    let scope = if new.scopes.is_empty() {
        String::new()
    } else {
        format!(" on {}", new.scopes.join(", "))
    };
    if new.always
        && existing
            .as_ref()
            .is_none_or(|e| !e.always || e.instructions != new.instructions)
    {
        risks.push(format!(
            "Team rule (always: yes) – every assistant gets this text with each request{scope}"
        ));
    } else if !new.instructions.is_empty() && existing.as_ref().is_none_or(|e| e.instructions != new.instructions) {
        risks.push("Instructions AI assistants follow whenever this term comes up".to_owned());
    }
    let mut notes = vec![if file.scopes.is_empty() {
        format!("File: {}", file_name(&path))
    } else {
        format!("File: {} (scope {})", file_name(&path), file.scopes.join(", "))
    }];
    if existing.is_none() && files.first().is_some_and(|(p, _)| *p == path) {
        notes[0].push_str(" – the main glossary");
    }
    Ok(Prepared {
        area: Area::Glossary,
        name: name.clone(),
        risks,
        old_block,
        new_block,
        diff,
        notes,
        apply: Apply::Term {
            entry: Box::new(new),
            path,
            replace: existing.map(|_| name),
        },
    })
}

/// A line diff as the web view gets it (`DiffLine` in `ui/src/lib/api.ts`) – the proposal dialog and the versions of
/// connections.yaml (ADR 0082).
pub fn line_views(lines: &[Line]) -> Vec<Value> {
    lines
        .iter()
        .map(|l| match l {
            Line::Same(t) => json!({"state": "same", "text": t}),
            Line::Added(t) => json!({"state": "added", "text": t}),
            Line::Removed(t) => json!({"state": "removed", "text": t}),
            Line::Gap(n) => json!({"state": "gap", "count": n}),
        })
        .collect()
}

/// Fields as the web view gets them (`DiffField`).
pub fn field_views(fields: &[proposal::FieldChange]) -> Vec<Value> {
    let part = |p: &proposal::Part| json!({"state": p.state.as_str(), "text": p.text});
    fields
        .iter()
        .map(|f| {
            json!({
                "field": f.field, "before": f.before, "after": f.after, "state": f.state.as_str(),
                "words": f.words.iter().map(part).collect::<Vec<_>>(),
            })
        })
        .collect()
}

/// Modules / rules as the web view gets them (`ConfigChange.items`).
pub fn item_views(items: &[proposal::ItemChange]) -> Vec<Value> {
    items
        .iter()
        .map(|i| {
            json!({
                "kind": i.kind, "label": i.label, "state": i.state.as_str(), "detail": i.detail,
                "fields": field_views(&i.fields),
            })
        })
        .collect()
}

impl Prepared {
    fn record(&self) -> mcp_log::Change {
        mcp_log::Change {
            area: self.area.as_str().to_owned(),
            item: match &self.apply {
                Apply::Connection { connection, .. } => connection.id.clone(),
                Apply::Check { check, .. } => check.id.clone(),
                Apply::Term { .. } => self.name.clone(),
            },
            before: self.old_block.clone().unwrap_or_default(),
            after: self.new_block.clone(),
        }
    }

    fn target(&self) -> String {
        format!("{} · {}", self.area.title(), self.name)
    }

    fn outcome(&self, result: &'static str, text: &str) -> Outcome {
        Outcome {
            text: text.to_owned(),
            is_error: false,
            target: Some(self.target()),
            change: Some(self.diff.kind.as_str()),
            result,
            labels: self.diff.labels(),
            record: None,
        }
    }

    /// The dialog's content (`configChange` in `ui/src/lib/api.ts`).
    fn view(&self, client: Option<&str>, reason: &str, others: usize) -> Value {
        let lines = line_views(&self.diff.lines);
        let option = match (&self.apply, self.diff.kind) {
            (Apply::Connection { .. }, ChangeKind::Add) => {
                json!({"label": "Use in Connect and the menu bar", "value": true})
            }
            (Apply::Check { .. }, ChangeKind::Add) => json!({"label": "Start checking right away", "value": false}),
            _ => Value::Null,
        };
        let changed = self.diff.fields.len() + self.diff.items.iter().filter(|i| i.state != State::Same).count();
        json!({
            "kind": "configChange",
            "requester": client,
            "area": self.area.as_str(),
            "areaTitle": self.area.title(),
            "noun": self.area.noun(),
            "item": self.name,
            "change": self.diff.kind.as_str(),
            "differences": changed,
            "reason": if reason.is_empty() { Value::Null } else { json!(reason) },
            "risks": self.risks,
            "notes": self.notes,
            "fields": field_views(&self.diff.fields),
            "itemsTitle": match self.area { Area::Connections => "Modules", Area::Monitor => "Rules", Area::Glossary => "" },
            "items": item_views(&self.diff.items),
            "lines": lines,
            "option": option,
            "editor": matches!(self.apply, Apply::Connection { .. }),
            "waiting": others,
            "conflict": Value::Null,
        })
    }
}

/// Writes a confirmed proposal – against the item as it is now (the user may have saved it while the dialog was
/// open). `option`: the dialog's checkbox.
fn apply(ctx: &Context<'_>, prepared: &Prepared, option: bool) -> Result<String, Failure> {
    let changed = || {
        Failure::Conflict(format!(
            "“{}” was changed while this dialog was open. Applying would undo that change – decline, and let the \
             assistant read it again.",
            prepared.name
        ))
    };
    match &prepared.apply {
        Apply::Connection {
            connection,
            replace,
            renames,
        } => {
            let mut file = connections_file(ctx).map_err(Failure::Error)?;
            let now = replace
                .as_ref()
                .and_then(|id| file.connections.iter().position(|c| &c.id == id));
            match (now, &prepared.old_block) {
                (Some(i), Some(old)) if connections::render_block(&file.connections[i]) == *old => {
                    file.connections[i] = (**connection).clone();
                }
                (None, None)
                    if !file
                        .connections
                        .iter()
                        .any(|c| c.names.iter().any(|n| connection.names.contains(n))) =>
                {
                    file.connections.push((**connection).clone());
                }
                _ => return Err(changed()),
            }
            if let Some(problem) = file.problem() {
                return Err(Failure::Error(problem));
            }
            ctx.app.save_connections(&file, renames).map_err(Failure::Error)?;
            let name = connection.name().to_owned();
            let connect = replace.is_none() && option && connection.server().is_some();
            if connect {
                ctx.app.update_settings(&mut |s| {
                    s.connect_servers.insert(name.clone());
                });
            }
            let block = connections::render_block(connection);
            let what = if replace.is_some() { "changed" } else { "added" };
            let used = if connect {
                " It is used in Connect."
            } else if replace.is_none() {
                " It is not ticked in Connect."
            } else {
                ""
            };
            Ok(format!(
                "Applied: connection “{name}” {what}.{used}\n{}",
                item_answer(&block, "")
            ))
        }
        Apply::Check { check, replace } => {
            let monitor = ctx
                .monitor
                .as_ref()
                .ok_or_else(|| Failure::Error("Monitor is not available".into()))?;
            let file = monitor.file().map_err(Failure::Error)?;
            match (replace.as_deref().and_then(|id| file.find(id)), &prepared.old_block) {
                (Some(c), Some(old)) if check_block(c) == *old => {}
                (None, None) if !file.checks.iter().any(|c| same_name(&c.name, &check.name)) => {}
                _ => return Err(changed()),
            }
            let id = monitor
                .apply_proposal((**check).clone(), replace.as_deref(), option)
                .map_err(Failure::Error)?;
            let stored = monitor.file().ok().and_then(|f| f.find(&id).cloned());
            let state = match &stored {
                Some(c) if c.active => " It runs.",
                Some(_) => " It is paused – the user switches it on in Monitor.",
                None => "",
            };
            let block = stored.as_ref().map(check_block).unwrap_or_default();
            Ok(format!(
                "Applied: check “{}”.{state}\n{}",
                check.name,
                item_answer(&block, "")
            ))
        }
        Apply::Term { entry, path, replace } => {
            let mut file = glossary_store::load(path).map_err(Failure::Error)?;
            let now = replace
                .as_ref()
                .and_then(|t| file.entries.iter().position(|e| same_name(&e.term, t)));
            let mut entry = (**entry).clone();
            match (now, &prepared.old_block) {
                (Some(i), Some(old)) if term_block(&file.entries[i]) == *old => {
                    entry.id = file.entries[i].id;
                    file.entries[i] = entry.clone();
                }
                (None, None) if !file.entries.iter().any(|e| same_name(&e.term, &entry.term)) => {
                    file.entries.push(entry.clone());
                }
                _ => return Err(changed()),
            }
            if let Some(problem) = entry.problems(&file.entries).into_iter().next() {
                return Err(Failure::Error(problem));
            }
            glossary_store::write(&file.entries, &file.scopes, path)
                .map_err(|e| Failure::Error(format!("{}: {e}", file_name(path))))?;
            Ok(format!(
                "Applied: glossary term “{}” in {}.\n{}",
                trim_blank(&entry.term),
                file_name(path),
                item_answer(&term_block(&entry), "")
            ))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn yaml_from_an_assistant_becomes_one_list_item() {
        assert_eq!(as_item("name: a\nhost: b\n"), "- name: a\n  host: b\n");
        assert_eq!(as_item("---\n  - name: a\n    host: b\n"), "- name: a\n  host: b\n");
        assert_eq!(as_item("# shop\n- term: MRR\n"), "- term: MRR\n");
    }

    #[test]
    fn check_and_term_blocks_read_back() {
        let check = Check::new("C1", "Shop", "https://shop.example.com/health");
        let block = check_block(&check);
        assert!(block.starts_with("- id: C1\n"), "{block}");
        let parsed = parse_check(&block).unwrap();
        assert_eq!(parsed, check);
        let mut term = GlossaryEntry::new();
        term.term = "MRR".into();
        term.topic = "finance".into();
        term.description = "Monthly recurring revenue".into();
        let block = term_block(&term);
        assert!(block.starts_with("- term: MRR\n"), "{block}");
        let parsed = parse_term(&block).unwrap();
        assert_eq!(parsed.description, term.description);
        assert_eq!(parsed.topic, "finance");
    }

    #[test]
    fn format_reference_loads() {
        // the example of read_config must be a valid connection: what an assistant copies is accepted
        let start = NEW_CONNECTION_FORMAT.find("- name:").unwrap();
        let end = NEW_CONNECTION_FORMAT.find("  Further login keys").unwrap();
        let item = &NEW_CONNECTION_FORMAT[start..end];
        let file = format!("format: molecp-connections\nversion: 1\nconnections:\n{item}");
        let loaded = molecp_core::connections::load(&file).unwrap();
        assert_eq!(loaded.connections.len(), 1);
        assert_eq!(loaded.connections[0].modules.len(), 2);
    }

    #[test]
    fn reasons_are_one_capped_line() {
        assert_eq!(reason_text("  a\nb\u{7}c "), "a b c");
        assert_eq!(reason_text(&"x".repeat(2000)).len(), MAX_REASON);
    }
}
