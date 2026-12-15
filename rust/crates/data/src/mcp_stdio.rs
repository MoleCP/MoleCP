//! `--mcp`: MCP server over stdio (JSON-RPC 2.0, one message per line) for Claude Code, Claude Desktop and Cursor.
//! Read-only: the tools answer from the glossary and the catalog files; tunnels and
//! queries are *requests* to the running app over the control socket (approval dialog, read-only check, the database
//! login's password stays in the app – ADR 0015, 0019, 0025). Tool texts and scope rules: `molecp_catalog::mcp`.
//!
//! Every `tools/call` runs on a thread of its own (ADR 0066): an assistant that sends several calls in one turn gets
//! them in parallel, within the user's limits (`Gate`: calls at once overall, per server, one per target); calls that
//! wait for the user (`connect_server` waits up to 3 minutes for the tunnel) take no place. `run_parallel` runs a
//! batch of reading calls and answers with all of them (or the finished ones after `wait` seconds).
//! All output goes through one locked writer; a closed stdout (`BrokenPipe`) ends the loop quietly.
//!
//! Remote tools (gateway, ADR 0034) change while a session runs – login, review, write access. The client reads
//! `tools/list` once at its start, so a watcher thread compares the reviewed tools with the last listed ones and sends
//! `notifications/tools/list_changed` (capability `listChanged`); seen 2026-11-26: tools confirmed after the
//! assistant's start never reached it ("not available in this session").
//!
//! MCP activity log (ADR 0040): every `tools/call` is announced to the app (`logStart`) and finished (`logEnd`); the
//! app answers with a call id only while the log is on, and the control requests of that call carry it. The answer
//! itself never leaves this process for the log – only its size in bytes, and the text of a failed call.
//!
//! Heartbeat (ADR 0040 addendum 2026-11-30): a `hello` to the app at start and every 30 s. Every control request
//! carries this build (`control::send`), so after an app update the app lists this process as outdated even while
//! the assistant is idle – before, only processes that happened to make a request were found and "End Old Sessions"
//! missed the quiet ones.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use molecp_catalog::mcp::{self, CallContext, ToolCall};
use molecp_catalog::parallel;
use molecp_catalog::search::Answer;
use serde_json::{Value, json};

use crate::catalog_store::CatalogStore;
use crate::control;
use crate::glossary_store;
use crate::updater::date_text;

/// Where the MCP process finds the app and the files.
#[derive(Debug, Clone)]
pub struct McpEnv {
    pub control_socket: PathBuf,
    pub catalog: CatalogStore,
    /// Glossary files of the settings (`glossaryPath` or the own copy, then `glossaryExtraPaths`) – used for the
    /// `initialize` instructions and when the app does not name its glossaries.
    pub default_glossaries: Vec<PathBuf>,
    /// `serverInfo.version`.
    pub version: String,
    /// Poll interval while waiting for an approved tunnel (0.5 s).
    pub poll_interval: Duration,
    /// How long `connect_server` waits for the tunnel (180 s).
    pub connect_timeout: Duration,
    /// How often the remote tools are compared with the listed ones (5 s); `None` = no watcher (tests).
    pub tool_watch: Option<Duration>,
    /// How often this process says `hello` to the app (30 s); `None` = no heartbeat (tests).
    pub heartbeat: Option<Duration>,
}

impl McpEnv {
    /// Defaults of the real app: control socket, catalog folder, `glossaries` = the settings' glossary files.
    pub fn new(default_glossaries: Vec<PathBuf>, version: &str) -> Self {
        Self {
            control_socket: control::default_socket_path(),
            catalog: CatalogStore::default(),
            default_glossaries,
            version: version.to_owned(),
            poll_interval: Duration::from_millis(500),
            connect_timeout: Duration::from_secs(mcp::CONNECT_TIMEOUT_SECS),
            tool_watch: Some(Duration::from_secs(5)),
            heartbeat: Some(Duration::from_secs(30)),
        }
    }
}

/// One locked writer for every JSON-RPC message.
struct Output<W: Write> {
    writer: Mutex<W>,
}

impl<W: Write> Output<W> {
    /// `false` = stdout is gone (`BrokenPipe` or another write error) – stop.
    fn send(&self, message: &Value) -> bool {
        let mut writer = self.writer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        writer
            .write_all(format!("{message}\n").as_bytes())
            .and_then(|()| writer.flush())
            .is_ok()
    }
}

/// The remote tools the client saw last (`tools/list`) and whether it was told that they changed since.
#[derive(Debug, Default)]
struct ToolWatch {
    listed: Option<String>,
    notified: bool,
}

impl ToolWatch {
    fn listed(&mut self, signature: String) {
        self.listed = Some(signature);
        self.notified = false;
    }

    /// `true` once per change: the client listed tools before, and the current ones differ.
    fn changed(&mut self, signature: &str) -> bool {
        let changed = !self.notified && self.listed.as_deref().is_some_and(|listed| listed != signature);
        self.notified |= changed;
        changed
    }
}

/// What `tools/list` compares: the reviewed remote tools as the app reports them.
fn signature(remote: &[Value]) -> String {
    serde_json::to_string(remote).unwrap_or_default()
}

/// Runs the server until stdin ends (or stdout is closed). Calls run on threads of their own (ADR 0066), so the
/// loop keeps answering `tools/list` and `ping` while a call waits for a dialog; the replies share one writer.
pub fn run(input: impl BufRead, output: impl Write + Send, env: &McpEnv) -> std::io::Result<()> {
    let ctx = Ctx {
        env,
        output: Output {
            writer: Mutex::new(output),
        },
        watch: Mutex::new(ToolWatch::default()),
        gate: Gate::default(),
        batches: Batches::default(),
    };
    let done = AtomicBool::new(false);
    let (ctx, done) = (&ctx, &done);
    std::thread::scope(|scope| {
        if let Some(interval) = env.tool_watch {
            scope.spawn(move || watch_tools(interval, env, &ctx.output, &ctx.watch, done));
        }
        if let Some(interval) = env.heartbeat {
            scope.spawn(move || heartbeat(interval, env, done));
        }
        let result = serve(input, ctx, scope);
        done.store(true, Ordering::SeqCst);
        result
    })
}

/// What the loop and the call threads share.
struct Ctx<'a, W: Write> {
    env: &'a McpEnv,
    output: Output<W>,
    watch: Mutex<ToolWatch>,
    gate: Gate,
    batches: Batches,
}

/// `hello` to the app at start and every `interval` until stdin ends – the app learns this process and its build
/// (`mcp_sessions`). No app running: the request just fails.
fn heartbeat(interval: Duration, env: &McpEnv, done: &AtomicBool) {
    let step = Duration::from_millis(250);
    let mut waited = interval;
    while !done.load(Ordering::SeqCst) {
        if waited >= interval {
            waited = Duration::ZERO;
            let _ = control::send(&env.control_socket, &json!({"op": "hello"}));
        }
        std::thread::sleep(step);
        waited += step;
    }
}

/// Tells the client when the reviewed remote tools differ from the ones it listed (until stdin ends).
fn watch_tools<W: Write>(
    interval: Duration,
    env: &McpEnv,
    output: &Output<W>,
    watch: &Mutex<ToolWatch>,
    done: &AtomicBool,
) {
    let step = Duration::from_millis(250);
    let mut waited = Duration::ZERO;
    while !done.load(Ordering::SeqCst) {
        std::thread::sleep(step);
        waited += step;
        if waited < interval {
            continue;
        }
        waited = Duration::ZERO;
        let waiting = {
            let w = watch.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            w.listed.is_some() && !w.notified
        };
        if !waiting {
            continue;
        }
        let current = signature(&remote_tools(env));
        let changed = watch
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .changed(&current);
        if changed && !output.send(&json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"})) {
            return;
        }
    }
}

fn serve<'scope, 'env, W: Write + Send>(
    mut input: impl BufRead,
    ctx: &'env Ctx<'env, W>,
    scope: &'scope std::thread::Scope<'scope, 'env>,
) -> std::io::Result<()> {
    let env = ctx.env;
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        if input.read_until(b'\n', &mut buffer)? == 0 {
            return Ok(());
        }
        let line = String::from_utf8_lossy(&buffer);
        if line.trim().is_empty() {
            continue;
        }
        let Ok(Value::Object(message)) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = message.get("id").cloned() else { continue }; // notifications need no answer
        let method = message.get("method").and_then(Value::as_str).unwrap_or_default();
        let params = message
            .get("params")
            .filter(|p| p.is_object())
            .cloned()
            .unwrap_or_else(|| json!({}));
        let reply = match method {
            "initialize" => {
                let requested = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let glossary = glossary_store::load_for_mcp(&env.default_glossaries);
                json!({"jsonrpc": "2.0", "id": id, "result": {
                    "protocolVersion": mcp::negotiate_protocol(requested),
                    "capabilities": {"tools": {"listChanged": true}},
                    "serverInfo": {"name": crate::registration::NAME, "version": env.version},
                    "instructions": mcp::instructions(&glossary.entries),
                }})
            }
            "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
            "tools/list" => {
                // the app's own tools, the parallel tools (ADR 0066), the file tools (ADR 0037), then the reviewed
                // tools of remote MCP servers (gateway, ADR 0034)
                let mut tools = mcp::tools();
                let remote = remote_tools(env);
                ctx.watch
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .listed(signature(&remote));
                if let Some(list) = tools.as_array_mut() {
                    list.extend(parallel::tools());
                    list.extend(remote.into_iter().map(|mut t| {
                        if let Some(o) = t.as_object_mut() {
                            o.remove("write");
                        }
                        t
                    }));
                }
                json!({"jsonrpc": "2.0", "id": id, "result": {"tools": tools}})
            }
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let arguments = params
                    .get("arguments")
                    .filter(|a| a.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                // its own thread: the limits decide how many run at once (ADR 0066)
                scope.spawn(move || {
                    let result = tool_call(&name, &arguments, ctx, scope);
                    ctx.output.send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
                });
                continue;
            }
            _ => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("Method not found: {method}")}})
            }
        };
        if !ctx.output.send(&reply) {
            return Ok(());
        }
    }
}

/// One `tools/call`: logged (ADR 0040), run within the limits (unless it waits for the user), answered.
fn tool_call<'scope, 'env, W: Write + Send>(
    name: &str,
    arguments: &Value,
    ctx: &'env Ctx<'env, W>,
    scope: &'scope std::thread::Scope<'scope, 'env>,
) -> Value {
    let env = ctx.env;
    let started = Instant::now();
    let batch = (name == parallel::RUN).then(|| ctx.batches.new_id());
    let log_call = log_start(name, arguments, env, batch.as_deref().map(|b| (b, None)));
    let tag = log_call.as_deref();
    let mut waited = Duration::ZERO;
    let result = if let Some(batch) = &batch {
        run_parallel(batch, arguments, ctx, scope)
    } else if name == parallel::RESULT {
        collect_parallel(arguments, ctx)
    } else if parallel::waits_for_user(name) {
        dispatch(name, arguments, env, tag)
    } else {
        let limits = limits(env);
        let permit = ctx.gate.acquire(parallel::slot(name, arguments), limits);
        waited = permit.waited;
        let result = dispatch(name, arguments, env, tag);
        drop(permit);
        result
    };
    if let Some(call) = &log_call {
        log_end(call, &result, started.elapsed(), waited, env);
    }
    result
}

/// The tool call itself – one route per tool family.
fn dispatch(name: &str, arguments: &Value, env: &McpEnv, tag: Option<&str>) -> Value {
    if name.contains("__") {
        remote_call(name, arguments, env, tag)
    } else if molecp_catalog::files::is_file_tool(name) {
        file_call(name, arguments, env, tag)
    } else if matches!(name, "monitor_status" | "monitor_page") {
        monitor_call(name, arguments, env, tag)
    } else if crate::proposals::is_config_tool(name) {
        app_text_call("config", name, arguments, env, tag)
    } else if molecp_api::tools::is_api_tool(name) {
        api_call(name, arguments, env, tag)
    } else if molecp_logs::tools::is_log_tool(name) {
        log_tool_call(name, arguments, env, tag)
    } else {
        let mut answer = call_tagged(name, arguments, env, tag);
        if name == "find_data" && !answer.is_error {
            answer.text.push_str(&remote_hint(arguments, env));
            answer.text.push_str(&api_hint(arguments, env));
            answer.text.push_str(&log_hint(arguments, env));
        }
        if name == "list_servers" && !answer.is_error {
            answer.text.push_str(&log_overview(env));
        }
        json!({
            "content": [{"type": "text", "text": answer.text}],
            "isError": answer.is_error,
        })
    }
}

// MARK: Parallel calls (ADR 0066)

/// The user's limits, read from the app before every call (a change applies to the next call).
fn limits(env: &McpEnv) -> parallel::Limits {
    parallel::Limits::from_reply(control::send(&env.control_socket, &json!({"op": "parallel"})).as_ref())
}

#[derive(Debug, Default)]
struct GateState {
    running: u32,
    targets: HashMap<String, u32>,
    servers: HashMap<String, u32>,
}

/// The places for calls of this MCP process: `overall` at once, `per_server` per server, one per exact target (two
/// runs on one log source or database would share its session).
#[derive(Debug, Default)]
struct Gate {
    state: Mutex<GateState>,
    free: Condvar,
}

/// A place taken in the [`Gate`]; given back on drop.
struct Permit<'a> {
    gate: &'a Gate,
    slot: Option<parallel::Slot>,
    waited: Duration,
}

impl Gate {
    fn acquire(&self, slot: Option<parallel::Slot>, limits: parallel::Limits) -> Permit<'_> {
        let started = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            let free = state.running < limits.effective_overall()
                && slot.as_ref().is_none_or(|s| {
                    state.targets.get(&s.target).copied().unwrap_or(0) == 0
                        && state.servers.get(&s.server).copied().unwrap_or(0) < limits.per_server
                });
            if free {
                break;
            }
            state = self
                .free
                .wait_timeout(state, Duration::from_secs(1))
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        state.running += 1;
        if let Some(s) = &slot {
            *state.targets.entry(s.target.clone()).or_default() += 1;
            *state.servers.entry(s.server.clone()).or_default() += 1;
        }
        Permit {
            gate: self,
            slot,
            waited: started.elapsed(),
        }
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut state = self
            .gate
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.running = state.running.saturating_sub(1);
        if let Some(s) = &self.slot {
            let GateState { targets, servers, .. } = &mut *state;
            for (map, key) in [(targets, &s.target), (servers, &s.server)] {
                if let Some(n) = map.get_mut(key) {
                    *n = n.saturating_sub(1);
                    if *n == 0 {
                        map.remove(key);
                    }
                }
            }
        }
        drop(state);
        self.gate.free.notify_all();
    }
}

/// One call of a batch.
#[derive(Debug)]
struct Part {
    tool: String,
    arguments: Value,
    target: Option<String>,
    state: parallel::PartState,
    delivered: bool,
}

#[derive(Debug)]
struct Batch {
    parts: Vec<Part>,
    finished: Option<Instant>,
}

impl Batch {
    fn complete(&self) -> bool {
        self.parts
            .iter()
            .all(|p| matches!(p.state, parallel::PartState::Done { .. }))
    }

    /// The answer text; finished parts count as delivered from now on.
    fn answer(&mut self, id: &str, waited: Option<u32>) -> String {
        let views: Vec<parallel::PartView> = self
            .parts
            .iter()
            .map(|p| parallel::PartView {
                tool: p.tool.clone(),
                target: p.target.clone(),
                state: p.state.clone(),
                delivered: p.delivered,
            })
            .collect();
        for part in &mut self.parts {
            if matches!(part.state, parallel::PartState::Done { .. }) {
                part.delivered = true;
            }
        }
        parallel::answer_text(id, &views, waited)
    }
}

/// Batches of this MCP process until they are collected (kept at most [`BATCH_KEEP`] after they finished).
#[derive(Debug, Default)]
struct Batches {
    next: Mutex<u32>,
    list: Mutex<HashMap<String, Batch>>,
    changed: Condvar,
}

/// How long a finished batch waits to be collected.
const BATCH_KEEP: Duration = Duration::from_secs(30 * 60);

impl Batches {
    fn new_id(&self) -> String {
        let mut next = self.next.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *next += 1;
        format!("b{next}")
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Batch>> {
        self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Changes a part and wakes the waiting `run_parallel` / `run_parallel_result`.
    fn set(&self, batch: &str, index: usize, state: parallel::PartState) {
        let mut list = self.lock();
        if let Some(b) = list.get_mut(batch) {
            if let Some(part) = b.parts.get_mut(index) {
                part.state = state;
            }
            if b.complete() && b.finished.is_none() {
                b.finished = Some(Instant::now());
            }
        }
        drop(list);
        self.changed.notify_all();
    }

    /// Waits until every part of `batch` finished or `deadline` passed, then answers. `None` = no such batch.
    fn wait_and_answer(&self, batch: &str, wait: Duration) -> Option<String> {
        let started = Instant::now();
        let mut list = self.lock();
        loop {
            let b = list.get(batch)?;
            let left = wait.saturating_sub(started.elapsed());
            if b.complete() || left.is_zero() {
                break;
            }
            list = self
                .changed
                .wait_timeout(list, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        let b = list.get_mut(batch)?;
        let waited = (!b.complete()).then(|| u32::try_from(started.elapsed().as_secs()).unwrap_or(u32::MAX));
        let text = b.answer(batch, waited);
        // collected completely: forget it; also batches nobody collected for a long time
        if b.complete() && b.parts.iter().all(|p| p.delivered) {
            list.remove(batch);
        }
        list.retain(|_, b| b.finished.is_none_or(|f| f.elapsed() < BATCH_KEEP));
        Some(text)
    }
}

/// `run_parallel`: checks the calls, starts one thread per part (each waits for its place in the [`Gate`]) and
/// answers after all finished or after `wait` seconds.
fn run_parallel<'scope, 'env, W: Write + Send>(
    batch: &str,
    arguments: &Value,
    ctx: &'env Ctx<'env, W>,
    scope: &'scope std::thread::Scope<'scope, 'env>,
) -> Value {
    let env = ctx.env;
    let failed = |text: &str| json!({"content": [{"type": "text", "text": text}], "isError": true});
    let limits = limits(env);
    if !limits.enabled {
        return failed(parallel::SWITCHED_OFF);
    }
    let write_tools: Vec<String> = remote_tools(env)
        .iter()
        .filter(|t| t.get("write").and_then(Value::as_bool) == Some(true))
        .filter_map(|t| t.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let calls = match parallel::parse_calls(arguments, limits.max_calls, &write_tools) {
        Ok(calls) => calls,
        Err(e) => return failed(&e),
    };
    let parts: Vec<Part> = calls
        .into_iter()
        .map(|(tool, arguments)| Part {
            target: parallel::slot(&tool, &arguments).map(|s| s.target),
            tool,
            arguments,
            state: parallel::PartState::Waiting,
            delivered: false,
        })
        .collect();
    let count = parts.len();
    ctx.batches
        .lock()
        .insert(batch.to_owned(), Batch { parts, finished: None });
    for index in 0..count {
        let batch = batch.to_owned();
        scope.spawn(move || run_part(&batch, index, ctx));
    }
    let wait = Duration::from_secs(u64::from(parallel::wait_seconds(arguments, limits.wait_seconds)));
    match ctx.batches.wait_and_answer(batch, wait) {
        Some(text) => json!({"content": [{"type": "text", "text": text}], "isError": false}),
        None => failed("The batch was lost – run the calls again"),
    }
}

/// One part of a batch: logged with its batch and number, run within the limits like a single call.
fn run_part<W: Write + Send>(batch: &str, index: usize, ctx: &Ctx<'_, W>) {
    let env = ctx.env;
    let Some((tool, arguments)) = ctx
        .batches
        .lock()
        .get(batch)
        .and_then(|b| b.parts.get(index))
        .map(|p| (p.tool.clone(), p.arguments.clone()))
    else {
        return;
    };
    let started = Instant::now();
    let part = u32::try_from(index + 1).ok();
    let log_call = log_start(&tool, &arguments, env, Some((batch, part)));
    let permit = ctx.gate.acquire(parallel::slot(&tool, &arguments), limits(env));
    ctx.batches.set(batch, index, parallel::PartState::Running);
    let result = dispatch(&tool, &arguments, env, log_call.as_deref());
    let waited = permit.waited;
    drop(permit);
    if let Some(call) = &log_call {
        log_end(call, &result, started.elapsed(), waited, env);
    }
    let is_error = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let mut text = result_text(&result);
    if result
        .get("content")
        .and_then(Value::as_array)
        .is_some_and(|c| c.iter().any(|p| p.get("type").and_then(Value::as_str) != Some("text")))
    {
        text.push_str("\n(an image or file is not part of a batch answer – call the tool on its own for it)");
    }
    ctx.batches
        .set(batch, index, parallel::PartState::Done { text, is_error });
}

/// The text parts of a tool result, joined.
fn result_text(result: &Value) -> String {
    result
        .get("content")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// `run_parallel_result`: the parts finished since the last answer (waits for the rest up to `wait` seconds).
fn collect_parallel<W: Write + Send>(arguments: &Value, ctx: &Ctx<'_, W>) -> Value {
    let batch = arguments
        .get("batch")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let wait = Duration::from_secs(u64::from(parallel::wait_seconds(
        arguments,
        limits(ctx.env).wait_seconds,
    )));
    match ctx.batches.wait_and_answer(batch, wait) {
        Some(text) => json!({"content": [{"type": "text", "text": text}], "isError": false}),
        None => json!({"content": [{"type": "text", "text": format!(
            "Unknown batch {batch:?} – it was collected completely already, or it is older than 30 minutes (this \
             MoleCP session keeps a batch that long after it finished)"
        )}], "isError": true}),
    }
}

/// The file tools (ADR 0037), then the reviewed remote tools from the app (empty when the app does not run or MCP is
/// off). Both change at runtime (summaries "Never", reviews) – the watcher compares this list.
fn remote_tools(env: &McpEnv) -> Vec<Value> {
    let list = |op: &str| {
        control::send(&env.control_socket, &json!({"op": op}))
            .and_then(|r| r.get("tools").and_then(Value::as_array).cloned())
            .unwrap_or_default()
    };
    let mut tools = list("fileTools");
    tools.extend(list("monitorTools"));
    tools.extend(list("configTools"));
    tools.extend(list("apiTools"));
    tools.extend(list("logTools"));
    tools.extend(list("remoteTools"));
    tools
}

// MARK: Activity log (ADR 0040)

/// Announces a tool call to the app: the call id while the activity log is on, `None` otherwise (or no app).
/// `batch`: the batch id and the part's number (`None` = the `run_parallel` call itself) – ADR 0066.
fn log_start(name: &str, arguments: &Value, env: &McpEnv, batch: Option<(&str, Option<u32>)>) -> Option<String> {
    let mut request = json!({"op": "logStart", "tool": name, "arguments": arguments, "session": std::process::id()});
    if let (Some((batch, part)), Some(object)) = (batch, request.as_object_mut()) {
        object.insert("batch".to_owned(), json!(batch));
        if let Some(part) = part {
            object.insert("part".to_owned(), json!(part));
        }
    }
    control::send(&env.control_socket, &request)?
        .get("call")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The end of a logged call: duration, the bytes the client receives (the serialized result – never its content)
/// and, for a failed call, its text (the app keeps it without the team rules, capped).
/// `waited`: time spent waiting for a place (limits of parallel calls, ADR 0066) – part of `elapsed`.
fn log_end(call: &str, result: &Value, elapsed: Duration, waited: Duration, env: &McpEnv) {
    let failed = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let error = failed.then(|| {
        result
            .get("content")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    });
    let bytes = result.to_string().len();
    let ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
    let waited = u64::try_from(waited.as_millis()).unwrap_or(u64::MAX);
    let _ = control::send(
        &env.control_socket,
        &json!({"op": "logEnd", "call": call, "error": error, "ms": ms, "bytes": bytes, "waited": waited}),
    );
}

/// A control request carrying the call id of the activity log (the app attaches what it executes).
fn tagged(mut request: Value, call: Option<&str>) -> Value {
    if let (Some(call), Some(object)) = (call, request.as_object_mut()) {
        object.insert("call".to_owned(), json!(call));
    }
    request
}

/// A file tool call through the app (approval, login and reading happen there).
fn file_call(name: &str, arguments: &Value, env: &McpEnv, call: Option<&str>) -> Value {
    let Some(reply) = control::send(
        &env.control_socket,
        &tagged(json!({"op": "files", "name": name, "arguments": arguments}), call),
    ) else {
        return json!({"content": [{"type": "text", "text": mcp::NOT_RUNNING}], "isError": true});
    };
    let text = reply
        .get("text")
        .or_else(|| reply.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("MoleCP sent no answer");
    let is_error = reply.get("isError").and_then(Value::as_bool).unwrap_or(true)
        || reply.get("ok").and_then(Value::as_bool) == Some(false);
    let mut content = vec![json!({"type": "text", "text": text})];
    // read_file of an image / binary file (ADR 0037): the app built the MCP content part – only those two kinds pass
    if let Some(part) = reply
        .get("attachment")
        .filter(|p| matches!(p.get("type").and_then(Value::as_str), Some("image" | "resource")))
        && !is_error
    {
        content.push(part.clone());
    }
    json!({"content": content, "isError": is_error})
}

/// A tool answered by the app with one text (configuration changes, ADR 0065: the proposal waits for the user's
/// decision in the app's dialog).
fn app_text_call(op: &str, name: &str, arguments: &Value, env: &McpEnv, call: Option<&str>) -> Value {
    let Some(reply) = control::send(
        &env.control_socket,
        &tagged(json!({"op": op, "name": name, "arguments": arguments}), call),
    ) else {
        return json!({"content": [{"type": "text", "text": mcp::NOT_RUNNING}], "isError": true});
    };
    let text = reply
        .get("text")
        .or_else(|| reply.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("MoleCP sent no answer");
    let is_error = reply.get("isError").and_then(Value::as_bool).unwrap_or(true)
        || reply.get("ok").and_then(Value::as_bool) == Some(false);
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

/// A monitor tool (ADR 0058): answered by the app from the last results – never a new request.
fn monitor_call(name: &str, arguments: &Value, env: &McpEnv, call: Option<&str>) -> Value {
    let Some(reply) = control::send(
        &env.control_socket,
        &tagged(json!({"op": "monitor", "name": name, "arguments": arguments}), call),
    ) else {
        return json!({"content": [{"type": "text", "text": mcp::NOT_RUNNING}], "isError": true});
    };
    let text = reply
        .get("text")
        .or_else(|| reply.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("MoleCP sent no answer");
    let is_error = reply.get("isError").and_then(Value::as_bool).unwrap_or(true)
        || reply.get("ok").and_then(Value::as_bool) == Some(false);
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

/// An API tool (ADR 0060): answered by the app – the description, review, login and request stay there.
fn api_call(name: &str, arguments: &Value, env: &McpEnv, call: Option<&str>) -> Value {
    let Some(reply) = control::send(
        &env.control_socket,
        &tagged(json!({"op": "api", "name": name, "arguments": arguments}), call),
    ) else {
        return json!({"content": [{"type": "text", "text": mcp::NOT_RUNNING}], "isError": true});
    };
    let text = reply
        .get("text")
        .or_else(|| reply.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("MoleCP sent no answer");
    let is_error = reply.get("isError").and_then(Value::as_bool).unwrap_or(true)
        || reply.get("ok").and_then(Value::as_bool) == Some(false);
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

/// A remote tool call through the app (approval, tunnel, token stay there); the remote result goes back as it is.
fn remote_call(name: &str, arguments: &Value, env: &McpEnv, call: Option<&str>) -> Value {
    let text_result = |text: &str| json!({"content": [{"type": "text", "text": text}], "isError": true});
    let Some(reply) = control::send(
        &env.control_socket,
        &tagged(json!({"op": "remoteCall", "name": name, "arguments": arguments}), call),
    ) else {
        return text_result(mcp::NOT_RUNNING);
    };
    if let Some(result) = reply.get("result").filter(|r| r.get("content").is_some()) {
        return result.clone();
    }
    let text = reply
        .get("text")
        .or_else(|| reply.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("The remote MCP server sent no result");
    text_result(text)
}

/// "Remote MCP tools that may help" for a `find_data` answer.
fn remote_hint(arguments: &Value, env: &McpEnv) -> String {
    let keywords = arguments.get("keywords").and_then(Value::as_str).unwrap_or_default();
    let tools: Vec<(String, String)> = remote_tools(env)
        .iter()
        .filter(|t| t.get("name").and_then(Value::as_str).is_some_and(|n| n.contains("__")))
        .filter_map(|t| {
            Some((
                t.get("name")?.as_str()?.to_owned(),
                t.get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            ))
        })
        .collect();
    let hits = molecp_catalog::remote::matching_tools(keywords, &tools);
    if hits.is_empty() {
        return String::new();
    }
    let mut text = String::from("\n\nRemote MCP tools that may help (call them directly):");
    for (name, description) in hits.into_iter().take(8) {
        let short: String = description.chars().take(160).collect();
        let _ = write!(text, "\n- {name}: {short}");
    }
    text
}

/// "API operations that may help" for a `find_data` answer (ADR 0060) – only operations the assistant may use.
fn api_hint(arguments: &Value, env: &McpEnv) -> String {
    let keywords = arguments.get("keywords").and_then(Value::as_str).unwrap_or_default();
    if keywords.trim().is_empty() {
        return String::new();
    }
    let hits: Vec<(String, String)> =
        control::send(&env.control_socket, &json!({"op": "apiFind", "keywords": keywords}))
            .and_then(|r| r.get("hits").cloned())
            .and_then(|h| serde_json::from_value(h).ok())
            .unwrap_or_default();
    if hits.is_empty() {
        return String::new();
    }
    let mut text = String::from("\n\nAPI operations that may help (api_describe, then api_call):");
    for (api, line) in hits.into_iter().take(8) {
        let short: String = line.chars().take(160).collect();
        let _ = write!(text, "\n- {api}: {short}");
    }
    text
}

/// Log sources whose stored structure matches the keywords (ADR 0062) – appended to `find_data`.
fn log_hint(arguments: &Value, env: &McpEnv) -> String {
    let keywords = arguments.get("keywords").and_then(Value::as_str).unwrap_or_default();
    if keywords.trim().is_empty() {
        return String::new();
    }
    let hits: Vec<(String, String)> =
        control::send(&env.control_socket, &json!({"op": "logFind", "keywords": keywords}))
            .and_then(|r| r.get("hits").cloned())
            .and_then(|h| serde_json::from_value(h).ok())
            .unwrap_or_default();
    molecp_logs::tools::keyword_pointer(&hits)
}

/// "Server logs: n log sources" for `list_servers` – an assistant asked for logs looks there first.
fn log_overview(env: &McpEnv) -> String {
    control::send(&env.control_socket, &json!({"op": "logOverview"}))
        .and_then(|r| r.get("text").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default()
}

/// A log tool (ADR 0062): answered by the app – access, login and the run on the server stay there.
fn log_tool_call(name: &str, arguments: &Value, env: &McpEnv, call: Option<&str>) -> Value {
    let Some(reply) = control::send(
        &env.control_socket,
        &tagged(json!({"op": "logs", "name": name, "arguments": arguments}), call),
    ) else {
        return json!({"content": [{"type": "text", "text": mcp::NOT_RUNNING}], "isError": true});
    };
    let text = reply
        .get("text")
        .or_else(|| reply.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("MoleCP sent no answer");
    let is_error = reply.get("isError").and_then(Value::as_bool).unwrap_or(true)
        || reply.get("ok").and_then(Value::as_bool) == Some(false);
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

fn prefixed(prefix: &str, answer: &Answer) -> Answer {
    Answer {
        text: format!("{prefix}{}", answer.text),
        is_error: answer.is_error,
    }
}

/// `tools/call` (MCPServer.call).
pub fn call(name: &str, arguments: &Value, env: &McpEnv) -> Answer {
    call_tagged(name, arguments, env, None)
}

/// [`call`] with the activity log's call id on the control requests.
fn call_tagged(name: &str, arguments: &Value, env: &McpEnv, log_call: Option<&str>) -> Answer {
    let socket = &env.control_socket;
    let Some(info) = control::send(socket, &json!({"op": "servers", "all": true})) else {
        return Answer::error(mcp::NOT_RUNNING);
    };
    let glossary_paths: Vec<PathBuf> = match info.get("glossaries").and_then(Value::as_array) {
        Some(list) => list.iter().filter_map(Value::as_str).map(PathBuf::from).collect(),
        None => env.default_glossaries.clone(),
    };
    let glossary = glossary_store::load_for_mcp(&glossary_paths);
    let load = |id: &str| env.catalog.load(id);
    let ctx = CallContext {
        info: &info,
        glossary: &glossary,
        load_catalog: &load,
        date_text: &date_text,
    };
    match mcp::dispatch(name, arguments, &ctx) {
        ToolCall::Answer(answer) => answer,
        ToolCall::Connect { server, prefix } => prefixed(&prefix, &connect(&server, env, log_call)),
        ToolCall::Refresh { server } => {
            let id = server.get("id").and_then(Value::as_str).unwrap_or_default();
            match control::send(socket, &tagged(mcp::refresh_request(id), log_call)) {
                None => Answer::error(mcp::NOT_RUNNING),
                Some(reply) => mcp::refresh_answer(&reply),
            }
        }
        ToolCall::Browse { server, prefix } => {
            let answer = match mcp::browse_request(&server, arguments) {
                Err(answer) => answer,
                Ok(request) => match control::send(socket, &tagged(request, log_call)) {
                    None => Answer::error(mcp::NOT_RUNNING),
                    Some(reply) => mcp::query_answer(&reply),
                },
            };
            prefixed(&prefix, &answer)
        }
        ToolCall::Describe { answer, server, table } => {
            let reply = control::send(socket, &tagged(mcp::structure_request(&server, &table), log_call));
            mcp::with_structure(answer, &server, reply.as_ref())
        }
        ToolCall::Query { server, prefix } => {
            let answer = match mcp::query_request(&server, arguments) {
                Err(answer) => answer,
                Ok(request) => match control::send(socket, &tagged(request, log_call)) {
                    None => Answer::error(mcp::NOT_RUNNING),
                    Some(reply) => mcp::query_answer(&reply),
                },
            };
            prefixed(&prefix, &answer)
        }
    }
}

/// Asks the app to connect, then waits for the tunnel (the user approves and logs in with the security key).
fn connect(server: &Value, env: &McpEnv, log_call: Option<&str>) -> Answer {
    let id = server.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
    let Some(reply) = control::send(&env.control_socket, &tagged(mcp::connect_request(&id), log_call)) else {
        return Answer::error(mcp::NOT_RUNNING);
    };
    if let Some(done) = mcp::connect_answer(&id, &reply) {
        return done;
    }
    let deadline = Instant::now() + env.connect_timeout;
    let mut last = String::new();
    while Instant::now() < deadline {
        std::thread::sleep(env.poll_interval);
        let Some(info) = control::send(&env.control_socket, &json!({"op": "servers", "all": true})) else {
            continue;
        };
        let servers = info
            .get("servers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let Some(current) = mcp::find_server(Some(&json!(id)), &servers) else {
            continue;
        };
        if let Some(done) = mcp::connect_poll(&id, current, &mut last) {
            return done;
        }
    }
    mcp::still_connecting(&id, &last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_watch_notifies_once_per_change_after_a_listing() {
        let mut watch = ToolWatch::default();
        assert!(
            !watch.changed("a"),
            "nothing listed yet – the client reads the list anyway"
        );
        watch.listed("a".into());
        assert!(!watch.changed("a"), "unchanged");
        assert!(watch.changed("b"), "reviewed tools changed");
        assert!(!watch.changed("c"), "told once – the client lists again");
        watch.listed("c".into());
        assert!(!watch.changed("c"));
        assert!(watch.changed(""), "app quit or tools removed");
    }

    /// The gate keeps all three limits (ADR 0066): overall, per server, one per target.
    #[test]
    fn gate_keeps_the_limits() {
        use std::sync::atomic::AtomicU32;
        let gate = Gate::default();
        let limits = parallel::Limits {
            overall: 3,
            per_server: 2,
            ..parallel::Limits::default()
        };
        let slot = |target: &str| {
            Some(parallel::Slot {
                target: target.to_owned(),
                server: target.split('/').next().unwrap_or_default().to_owned(),
            })
        };
        let (running, most, same_target, most_web1) = (
            AtomicU32::new(0),
            AtomicU32::new(0),
            AtomicU32::new(0),
            AtomicU32::new(0),
        );
        let web1 = AtomicU32::new(0);
        std::thread::scope(|scope| {
            for target in ["web1/a", "web1/a", "web1/b", "web1/c", "web2/a", "web3/a", "web4/a"] {
                let (gate, running, most, same_target, web1, most_web1) =
                    (&gate, &running, &most, &same_target, &web1, &most_web1);
                scope.spawn(move || {
                    let permit = gate.acquire(slot(target), limits);
                    let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(now, Ordering::SeqCst);
                    if target == "web1/a" {
                        assert_eq!(same_target.fetch_add(1, Ordering::SeqCst), 0, "one call per target");
                    }
                    if target.starts_with("web1") {
                        let n = web1.fetch_add(1, Ordering::SeqCst) + 1;
                        most_web1.fetch_max(n, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(40));
                    if target == "web1/a" {
                        same_target.fetch_sub(1, Ordering::SeqCst);
                    }
                    if target.starts_with("web1") {
                        web1.fetch_sub(1, Ordering::SeqCst);
                    }
                    running.fetch_sub(1, Ordering::SeqCst);
                    drop(permit);
                });
            }
        });
        assert!(most.load(Ordering::SeqCst) <= 3);
        assert!(most.load(Ordering::SeqCst) >= 2, "calls did run in parallel");
        assert!(most_web1.load(Ordering::SeqCst) <= 2);
        let off = parallel::Limits {
            enabled: false,
            ..limits
        };
        let first = gate.acquire(None, off);
        assert_eq!(gate.state.lock().map(|s| s.running).unwrap_or_default(), 1);
        drop(first);
        assert_eq!(gate.state.lock().map(|s| s.running).unwrap_or_default(), 0);
    }

    #[test]
    fn signature_follows_the_tool_list() {
        assert_eq!(signature(&[]), "[]");
        assert_ne!(signature(&[json!({"name": "x"})]), signature(&[json!({"name": "y"})]));
    }
}
