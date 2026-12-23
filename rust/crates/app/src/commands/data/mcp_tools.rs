//! Remote MCP servers in the Data tab (ADR 0036): what the Data tab can do with a server (table list, structure,
//! query – from the tools confirmed for read) and the tool browser (form from the input schema, run, answer as table
//! or text). Login, review and write access stay in AI Assistants → Sources; tokens never leave Rust.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use molecp_catalog::remote::{Access, ToolState, valid_tool_name};
use molecp_catalog::remote_data::{self, FormField};
use molecp_data::TunnelStatus;
use molecp_data::browser::ExportSource;
use molecp_data::mcp_data::{self, DataRole, McpSource};
use molecp_data::remote::{Endpoint, Progress, RemoteError};
use molecp_sql::kind::ColumnKind;
use molecp_sql::tabular::TabularResult;
use serde::Serialize;
use tauri::State;

use super::cache::KeptResult;
use super::dto::{DataErrorDto, Empty, TabularDto, TunnelDto};
use super::recent::Recent;
use super::{CmdResult, CommandError, Data, DataState, blocking, locked, validate};

/// What the Data tab can do with an MCP server (`DataServer.mcp`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // flags of the JSON contract (`McpInfo` in api-data.ts)
pub struct McpInfoDto {
    /// Endpoint key (login and review commands of the MCP / Connections).
    pub key: String,
    /// Tools recognized for the table list / structure / Query tab (among the tools confirmed for read).
    pub tables: Option<String>,
    pub structure: Option<String>,
    pub query: Option<String>,
    /// Tools waiting for the review in AI Assistants → Sources.
    pub pending: usize,
    pub tool_count: usize,
    /// The login runs in the browser (the server's own OAuth, OAuth code / OIDC / device code).
    pub oauth: bool,
    pub logged_in: bool,
    /// The SQL dialect is assumed (MySQL) – no tool names one.
    pub engine_guessed: bool,
    /// When the tools were fetched ("" = never).
    pub fetched: String,
    /// Reached by its URL without a tunnel (MCP-only connection) – the UI must not call it "tunnel connected".
    pub direct: bool,
}

pub fn info(state: &DataState, source: &McpSource) -> McpInfoDto {
    let tool = |call: &Option<remote_data::ToolCall>| call.as_ref().map(|c| c.tool.clone());
    McpInfoDto {
        key: source.endpoint.key.clone(),
        tables: tool(&source.data.list_tables),
        structure: tool(&source.data.describe),
        query: tool(&source.data.query),
        pending: source.pending(),
        tool_count: source.tools.len(),
        oauth: source.endpoint.login.auth.needs_browser(),
        logged_in: state
            .data
            .remote
            .logged_in(state.data.secrets.as_ref(), &source.endpoint),
        engine_guessed: source.engine_guessed,
        fetched: source.fetched.clone(),
        direct: source.tunnel().is_none(),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpFieldDto {
    pub name: String,
    /// `text`, `multiline`, `integer`, `number`, `boolean`, `choice`, `json`.
    pub kind: &'static str,
    pub required: bool,
    pub description: String,
    pub default_value: Option<String>,
    pub options: Vec<String>,
}

impl From<&FormField> for McpFieldDto {
    fn from(f: &FormField) -> Self {
        Self {
            name: f.name.clone(),
            kind: f.kind.name(),
            required: f.required,
            description: f.description.clone(),
            default_value: f.default.clone(),
            options: f.options.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolDto {
    pub name: String,
    pub description: String,
    /// `new`, `changed`, `confirmed` (review in AI Assistants → Sources).
    pub state: &'static str,
    /// Decision (confirmed / changed) or suggestion (new).
    pub access: Access,
    /// Confirmed for read – the tool browser may call it.
    pub runnable: bool,
    /// What the Data tab uses it for: `tables`, `structure`, `query` or null.
    pub role: Option<&'static str>,
    /// Could be chosen as the table list / query tool ("Use as …", ADR 0075).
    pub can_list: bool,
    pub can_query: bool,
    pub fields: Vec<McpFieldDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolsDto {
    pub server_id: String,
    pub title: String,
    /// Endpoint key for AI Assistants → Sources's commands (login, review) – `<connection id>/<module>`.
    pub key: String,
    pub info: McpInfoDto,
    pub tunnel: TunnelDto,
    pub tools: Vec<McpToolDto>,
}

/// How long a Connect waits for the MCP server's tunnel (jump host, PIN and touch of a security key).
const TUNNEL_WAIT: Duration = Duration::from_secs(5 * 60);

/// "Connect" of an MCP server in the Data tab (the user clicked, ADR 0036 addendum 2026-11-27): its tunnel (if any)
/// → the login in the browser when the server needs one and none is saved → session + `tools/list`. Runs on its own
/// thread; progress and failure are the source's state (`Remote::progress`). One Connect per server at a time.
pub fn connect(state: &Arc<DataState>, source: McpSource) {
    let ep = source.endpoint;
    if matches!(state.data.remote.progress(&ep), Some(Progress::Connecting(_))) {
        return;
    }
    state
        .data
        .remote
        .set_progress(&ep, Some(Progress::Connecting("Connecting…".into())));
    let state = Arc::clone(state);
    std::thread::spawn(move || {
        let outcome = connect_now(&state, &ep);
        state.data.remote.set_progress(&ep, outcome.err().map(Progress::Failed));
    });
}

fn connect_now(state: &DataState, ep: &Endpoint) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt as _;
    let info = state.tunnel_info();
    let remote = &state.data.remote;
    let secrets = state.data.secrets.as_ref();
    if let Some((_, _, key)) = &ep.tunnel {
        wait_for_tunnel(info, key)?;
    }
    let connecting = || Some(Progress::Connecting(format!("Connecting to {}…", ep.title())));
    remote.set_progress(ep, connecting());
    match remote.refresh_tools(info, secrets, ep) {
        Ok(_) => Ok(()),
        // the user clicked Connect: the browser login is theirs to finish (ADR 0034 – never without a click)
        Err(RemoteError::NeedsLogin) if ep.login.auth.needs_browser() => {
            remote.set_progress(ep, Some(Progress::Connecting("Log in in your browser…".into())));
            let open = |url: &str| -> Result<(), String> {
                state
                    .app
                    .opener()
                    .open_url(url, None::<&str>)
                    .map_err(|e| format!("Could not open the browser: {e}"))
            };
            let show = |_code: &str, url: &str| {
                let _ = open(url);
            };
            remote.login(info, secrets, ep, &open, &show)?;
            remote.set_progress(ep, connecting());
            remote
                .refresh_tools(info, secrets, ep)
                .map(|_| ())
                .map_err(|e| e.text(ep))
        }
        Err(e) => Err(e.text(ep)),
    }
}

/// Starts the tunnel through the normal path and waits until it is up. A `Failed` state counts only after the
/// attempt was seen running (or after a moment) – right after `connect` the previous attempt's failure may still
/// be the state.
fn wait_for_tunnel(info: &dyn molecp_data::TunnelInfo, key: &str) -> Result<(), String> {
    info.note_user(key);
    if info.tunnel_state(key) == TunnelStatus::Connected {
        return Ok(());
    }
    if let Some(blocker) = info.connection_blocker() {
        return Err(blocker);
    }
    info.connect(key);
    let started = Instant::now();
    let mut running = false;
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let settled = running || started.elapsed() > Duration::from_secs(3);
        match info.tunnel_state(key) {
            TunnelStatus::Connected => return Ok(()),
            TunnelStatus::Connecting(_) => running = true,
            TunnelStatus::Failed(text) if settled => return Err(text),
            TunnelStatus::Disconnected if settled && !info.is_active(key) => {
                return Err("The tunnel was closed.".into());
            }
            _ => {}
        }
        if started.elapsed() > TUNNEL_WAIT {
            return Err("The tunnel did not connect within 5 minutes.".into());
        }
    }
}

fn tools_dto(state: &DataState, source: &McpSource) -> McpToolsDto {
    let info_dto = info(state, source);
    let role = |name: &str| -> Option<&'static str> {
        let is = |call: &Option<remote_data::ToolCall>| call.as_ref().is_some_and(|c| c.tool == name);
        if is(&source.data.query) {
            Some("query")
        } else if is(&source.data.list_tables) {
            Some("tables")
        } else if is(&source.data.describe) {
            Some("structure")
        } else {
            None
        }
    };
    let tools = source
        .tools
        .iter()
        .map(|(tool, tool_state)| {
            let (name, access) = match *tool_state {
                ToolState::New(a) => ("new", a),
                ToolState::Changed(a) => ("changed", a),
                ToolState::Confirmed(a) => ("confirmed", a),
            };
            McpToolDto {
                name: tool.name.clone(),
                description: tool.description.clone(),
                state: name,
                access,
                runnable: *tool_state == ToolState::Confirmed(Access::Read),
                role: role(&tool.name),
                can_list: remote_data::list_call(tool).is_some(),
                can_query: remote_data::query_call(tool).is_some(),
                fields: remote_data::form(&tool.schema).iter().map(McpFieldDto::from).collect(),
            }
        })
        .collect();
    let info = state.tunnel_info();
    McpToolsDto {
        server_id: source.id.clone(),
        title: source.title(),
        key: source.endpoint.key.clone(),
        info: info_dto,
        tunnel: TunnelDto::new(mcp_data::connection_state(info, &state.data.remote, source), || {
            info.connection_blocker()
        }),
        tools,
    }
}

fn mcp(state: &DataState, server_id: &str) -> CmdResult<McpSource> {
    match validate::data_source(&state.data, server_id)? {
        validate::AnySource::Mcp(source) => Ok(*source),
        validate::AnySource::Database(_) => Err(CommandError::input(format!("{server_id} is not an MCP server"))),
    }
}

/// The tools of an MCP server for the tool browser.
#[tauri::command]
pub async fn data_mcp_tools(data: State<'_, Data>, server_id: String) -> CmdResult<McpToolsDto> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let source = mcp(&state, &server_id)?;
        Ok(tools_dto(&state, &source))
    })
    .await?
}

/// Fetches `tools/list` again (the user clicked; the tunnel must be connected, OAuth servers need a login).
#[tauri::command]
pub async fn data_mcp_refresh_tools(data: State<'_, Data>, server_id: String) -> CmdResult<McpToolsDto> {
    let state = Arc::clone(&data.0);
    blocking(move || {
        let source = mcp(&state, &server_id)?;
        state
            .data
            .remote
            .refresh_tools(state.tunnel_info(), state.data.secrets.as_ref(), &source.endpoint)
            .map_err(|e| CommandError::failed(e.text(&source.endpoint)))?;
        let source = mcp(&state, &server_id)?;
        Ok(tools_dto(&state, &source))
    })
    .await?
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolRunDto {
    /// The arguments as sent (JSON) – shown above the answer.
    pub arguments: String,
    /// The answer as a table when it has a known shape.
    pub result: Option<TabularDto>,
    /// Text after the table ("… more than 500 rows").
    pub note: Option<String>,
    pub text: String,
    /// Structured or JSON answer, pretty printed.
    pub json: Option<String>,
    pub error: Option<DataErrorDto>,
    pub elapsed_ms: Option<u64>,
    /// Export of the shown rows.
    pub result_id: Option<String>,
}

/// Tool browser: one call of a tool confirmed for read, arguments from the form (checked against the input schema).
#[tauri::command]
pub async fn data_mcp_tool_run(
    data: State<'_, Data>,
    window_id: String,
    server_id: String,
    tool: String,
    values: BTreeMap<String, String>,
) -> CmdResult<McpToolRunDto> {
    validate::window_id(&window_id)?;
    if !valid_tool_name(&tool) {
        return Err(CommandError::input(format!("Invalid tool name: {tool:?}")));
    }
    validate::arguments(&values)?;
    let state = Arc::clone(&data.0);
    blocking(move || {
        let source = mcp(&state, &server_id)?;
        let Some((remote_tool, _)) = source.tools.iter().find(|(t, _)| t.name == tool) else {
            return Err(CommandError::input(format!(
                "Unknown tool {tool} – fetch the tools again"
            )));
        };
        let fields = remote_data::form(&remote_tool.schema);
        let arguments = match remote_data::arguments(&fields, &values) {
            Ok(a) => a,
            Err(message) => {
                return Ok(McpToolRunDto {
                    arguments: String::new(),
                    result: None,
                    note: None,
                    text: String::new(),
                    json: None,
                    error: Some(DataErrorDto::input(message)),
                    elapsed_ms: None,
                    result_id: None,
                });
            }
        };
        let run = state.data.mcp_run_tool(&server_id, &tool, &arguments);
        let mut dto = McpToolRunDto {
            arguments: serde_json::to_string_pretty(&arguments).unwrap_or_default(),
            result: None,
            note: None,
            text: String::new(),
            json: None,
            error: None,
            elapsed_ms: u64::try_from(run.elapsed.as_millis()).ok(),
            result_id: None,
        };
        match run.answer {
            Ok(answer) => {
                let rows = answer.table.as_ref().map(|t| t.rows.len());
                locked(&state.recent).record(&server_id, &tool, &values, rows, molecp_platform::time::unix_now());
                if let Some(rows) = answer.table {
                    let result = TabularResult::new(rows.columns, rows.rows);
                    let kinds = ColumnKind::kinds(&result.columns, &result.rows, &HashMap::new());
                    dto.result = Some(TabularDto::new(&result, &kinds));
                    dto.note = rows.note;
                    let kept = KeptResult {
                        server: server_id,
                        engine: source.engine,
                        result,
                        kinds,
                        source: ExportSource::Shown,
                    };
                    dto.result_id = Some(locked(&state.results).insert(kept));
                }
                dto.text = answer.text;
                dto.json = answer.json;
            }
            Err(error) => dto.error = Some(DataErrorDto::from(&error)),
        }
        Ok(dto)
    })
    .await?
}

/// Earlier arguments of a tool in this app run, newest first ("Recent" next to Run).
#[tauri::command]
pub fn data_mcp_recent(data: State<'_, Data>, server_id: String, tool: String) -> CmdResult<Vec<Recent>> {
    validate::data_source(&data.0.data, &server_id)?;
    Ok(locked(&data.0.recent).list(&server_id, &tool))
}

#[tauri::command]
pub fn data_mcp_recent_clear(data: State<'_, Data>, server_id: String, tool: String) -> CmdResult<()> {
    validate::data_source(&data.0.data, &server_id)?;
    locked(&data.0.recent).clear(&server_id, &tool);
    Ok(())
}

/// "Use as Table List" / "Not a Table List" (and the query tool): only for tools confirmed for read. A table list is
/// called once first – when its answer is no list, nothing changes and the reason is the error.
#[tauri::command]
pub async fn data_mcp_set_role(
    data: State<'_, Data>,
    server_id: String,
    tool: String,
    role: DataRole,
    on: bool,
) -> CmdResult<McpToolsDto> {
    if !valid_tool_name(&tool) {
        return Err(CommandError::input(format!("Invalid tool name: {tool:?}")));
    }
    let state = Arc::clone(&data.0);
    blocking(move || {
        let source = mcp(&state, &server_id)?;
        state
            .data
            .mcp_set_role(&source, &tool, role, on)
            .map_err(|e| CommandError::failed(e.to_string()))?;
        state.emit("data-servers-changed", Empty {});
        let source = mcp(&state, &server_id)?;
        Ok(tools_dto(&state, &source))
    })
    .await?
}
