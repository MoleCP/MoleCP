//! `molecp-cli --mcp` (ADR 0069): the process an AI client starts is only a **relay** between the client's stdio and
//! the running app. It opens a session on the control socket (`{"op":"mcpSession","relay":1}`) and moves JSON-RPC
//! lines both ways; the MCP server itself (`mcp_stdio`) runs inside the app. Seen 2026-11-29 / 2026-12-15: an
//! assistant keeps its `--mcp` process for days, and with the server in that process every app update left it on the
//! former code until the assistant was restarted (Claude Desktop restarts nothing, also not a process "End Old
//! Sessions" ended).
//!
//! Keep this file small and stable – an assistant may run a relay of an old build against a newer app for weeks:
//! - **App restarts / updates:** the relay connects again (every [`RelayEnv::retry`]), answers the requests that were
//!   in flight with "call it again", and tells the client `notifications/tools/list_changed` – also when the app
//!   starts only after the client listed the tools.
//! - **App not running (or MCP access off):** the relay answers itself – `initialize` and `tools/list` from what it
//!   saw last (or the built-in tool list), `ping`, and every tool call with [`mcp::NOT_RUNNING`] (or the app's
//!   refusal of this relay version).
//! - It reads ids and method names only; requests, arguments and answers pass unchanged and are never logged.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::Scope;
use std::time::Duration;

use molecp_catalog::{mcp, parallel, tool_finder};
use molecp_platform::peer::{self, LocalStream};
use serde_json::{Value, json};

use crate::control::{self, MAX_REQUEST_LINE, RELAY_VERSION, read_line_limited};

/// The answer to a call that was running when the app went away.
pub const RESTARTED: &str = "MoleCP was closed or restarted while this call ran – call the tool again.";

/// Where the relay finds the app.
#[derive(Debug, Clone)]
pub struct RelayEnv {
    pub socket: PathBuf,
    /// Pause between two attempts to reach the app (2 s).
    pub retry: Duration,
    /// `serverInfo.version` while the app does not answer.
    pub version: String,
}

impl RelayEnv {
    pub fn new(version: &str) -> Self {
        Self {
            socket: control::default_socket_path(),
            retry: Duration::from_secs(2),
            version: version.to_owned(),
        }
    }
}

/// A request sent to the app and not answered yet.
#[derive(Debug)]
struct Pending {
    id: Value,
    method: String,
    /// Claude Code's hook (ADR 0076) – never answered with an error.
    hook: bool,
}

#[derive(Debug, Default)]
struct State {
    /// The connection to the app (its number, a handle to write on).
    link: Option<(u64, LocalStream)>,
    generation: u64,
    pending: HashMap<String, Pending>,
    /// The app's last `initialize` / `tools/list` results – answered from here while it does not run.
    initialize: Option<Value>,
    tools: Option<Value>,
    /// The app refused this relay (another relay version): its text instead of "not running".
    refused: Option<String>,
    connected_before: bool,
    /// The client's tool list may differ from the app's: the relay answered `tools/list` itself, or this is another
    /// app run. Told once connected ([`Relay::announce`]).
    stale_list: bool,
}

struct Relay<'a, W: Write> {
    env: &'a RelayEnv,
    out: Mutex<W>,
    state: Mutex<State>,
    connecting: Mutex<()>,
    done: AtomicBool,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn key(id: &Value) -> String {
    id.to_string()
}

impl<W: Write + Send> Relay<'_, W> {
    fn send_out(&self, line: &str) {
        let mut out = locked(&self.out);
        let _ = out
            .write_all(line.as_bytes())
            .and_then(|()| out.write_all(b"\n"))
            .and_then(|()| out.flush());
    }

    fn send_value(&self, message: &Value) {
        self.send_out(&message.to_string());
    }

    /// Connects to the app unless connected; `true` = connected now.
    fn ensure<'scope>(&'scope self, scope: &'scope Scope<'scope, '_>) -> bool {
        let _one = locked(&self.connecting);
        if locked(&self.state).link.is_some() {
            return true;
        }
        let Ok(mut stream) = peer::connect_own(&self.env.socket) else {
            return false;
        };
        let header = json!({"op": "mcpSession", "relay": RELAY_VERSION});
        if stream.write_all(format!("{header}\n").as_bytes()).is_err() {
            return false;
        }
        let Ok(read_half) = stream.try_clone() else {
            return false;
        };
        let mut reader = BufReader::new(read_half);
        let answer = read_line_limited(&mut reader, MAX_REQUEST_LINE)
            .and_then(|line| serde_json::from_str::<Value>(&line).ok())
            .unwrap_or_default();
        if answer.get("ok").and_then(Value::as_bool) != Some(true) {
            locked(&self.state).refused = answer.get("error").and_then(Value::as_str).map(str::to_owned);
            return false;
        }
        let generation = {
            let mut state = locked(&self.state);
            state.generation += 1;
            state.refused = None;
            state.link = Some((state.generation, stream));
            // another app run: its tools may differ from the ones the client listed
            state.stale_list |= state.connected_before;
            state.connected_before = true;
            state.generation
        };
        scope.spawn(move || self.read_app(generation, reader));
        self.announce();
        true
    }

    /// Tells the client once to list the tools again. Also after the **first** connection when the relay answered
    /// `tools/list` before: an assistant that started before the app (both at login) kept the built-in list and
    /// never saw a remote MCP server (2026-12-22) – the app cannot know, this session never listed anything there.
    fn announce(&self) {
        let stale = {
            let mut state = locked(&self.state);
            state.link.is_some() && std::mem::take(&mut state.stale_list)
        };
        if stale {
            self.send_value(&json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
        }
    }

    /// Copies the app's lines to the client until the connection ends, then answers what was in flight.
    fn read_app(&self, generation: u64, mut reader: BufReader<LocalStream>) {
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&buffer);
            let line = line.trim_end_matches(['\n', '\r']);
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(Value::Object(message)) = serde_json::from_str::<Value>(line)
                && let Some(id) = message.get("id")
            {
                let mut state = locked(&self.state);
                let done = state.pending.remove(&key(id));
                if let (Some(done), Some(result)) = (done, message.get("result")) {
                    match done.method.as_str() {
                        "initialize" => state.initialize = Some(result.clone()),
                        "tools/list" => state.tools = Some(result.clone()),
                        _ => {}
                    }
                }
            }
            self.send_out(line);
        }
        let orphaned: Vec<Pending> = {
            let mut state = locked(&self.state);
            if state.link.as_ref().is_some_and(|(g, _)| *g == generation) {
                state.link = None;
            }
            state.pending.drain().map(|(_, p)| p).collect()
        };
        for pending in orphaned {
            self.send_value(&if pending.hook {
                crate::mcp_stdio::task_answer(&pending.id)
            } else {
                failure(&pending.id, &pending.method, RESTARTED)
            });
        }
    }

    /// Ends the connection after a failed write (the reader then answers what was in flight).
    fn drop_link(&self) {
        if let Some((_, stream)) = locked(&self.state).link.take() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }

    /// One line from the client: to the app, or answered here while the app does not run.
    fn client_line<'scope>(&'scope self, line: &str, scope: &'scope Scope<'scope, '_>) {
        let Ok(Value::Object(message)) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let id = message.get("id").cloned();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if self.ensure(scope) {
            let stream = {
                let mut state = locked(&self.state);
                if let (Some(id), false) = (&id, method.is_empty()) {
                    state.pending.insert(
                        key(id),
                        Pending {
                            id: id.clone(),
                            method: method.clone(),
                            hook: is_hook(&method, message.get("params")),
                        },
                    );
                }
                state.link.as_ref().and_then(|(_, s)| s.try_clone().ok())
            };
            if let Some(mut stream) = stream
                && stream.write_all(format!("{line}\n").as_bytes()).is_ok()
            {
                return;
            }
            if let Some(id) = &id {
                locked(&self.state).pending.remove(&key(id));
            }
            self.drop_link();
        }
        if let (Some(id), false) = (id, method.is_empty()) {
            let answer = self.local_answer(&id, &method, message.get("params"));
            self.send_value(&answer);
            if method == "tools/list" {
                locked(&self.state).stale_list = true;
                self.announce(); // the retry thread may have connected meanwhile
            }
        }
    }

    /// What the relay answers while the app does not run.
    fn local_answer(&self, id: &Value, method: &str, params: Option<&Value>) -> Value {
        let state = locked(&self.state);
        let text = state.refused.clone().unwrap_or_else(|| mcp::NOT_RUNNING.to_owned());
        let result = match method {
            "initialize" => state.initialize.clone().unwrap_or_else(|| {
                let requested = params
                    .and_then(|p| p.get("protocolVersion"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                json!({
                    "protocolVersion": mcp::negotiate_protocol(requested),
                    "capabilities": {"tools": {"listChanged": true}},
                    "serverInfo": {"name": crate::registration::NAME, "version": self.env.version},
                    "instructions": text,
                })
            }),
            "ping" => json!({}),
            "tools/list" => state.tools.clone().unwrap_or_else(|| {
                let mut tools = mcp::tools();
                if let Some(list) = tools.as_array_mut() {
                    list.extend(parallel::tools());
                    list.extend(tool_finder::tools());
                }
                json!({"tools": tools})
            }),
            // no task to end while no app runs – an error would show up in Claude Code after every message
            _ if is_hook(method, params) => return crate::mcp_stdio::task_answer(id),
            _ => return failure(id, method, &text),
        };
        json!({"jsonrpc": "2.0", "id": id, "result": result})
    }
}

/// A failed request: a tool call gets an error result the assistant reads, anything else a JSON-RPC error.
fn is_hook(method: &str, params: Option<&Value>) -> bool {
    method == "tools/call"
        && params.and_then(|p| p.get("name")).and_then(Value::as_str) == Some(molecp_catalog::ai_access::TASK_TOOL)
}

fn failure(id: &Value, method: &str, text: &str) -> Value {
    if method == "tools/call" {
        json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": text}], "isError": true}})
    } else {
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": text}})
    }
}

/// Relays until stdin ends (or stdout is closed).
pub fn run(mut input: impl BufRead, output: impl Write + Send, env: &RelayEnv) -> std::io::Result<()> {
    let relay = Relay {
        env,
        out: Mutex::new(output),
        state: Mutex::new(State::default()),
        connecting: Mutex::new(()),
        done: AtomicBool::new(false),
    };
    let relay = &relay;
    std::thread::scope(|scope| {
        // reaches the app again after a restart, also while the client is quiet (it then hears list_changed)
        scope.spawn(move || {
            let step = Duration::from_millis(100);
            let mut waited = Duration::ZERO;
            while !relay.done.load(Ordering::SeqCst) {
                if waited >= relay.env.retry {
                    waited = Duration::ZERO;
                    relay.ensure(scope);
                }
                std::thread::sleep(step);
                waited += step;
            }
        });
        let mut buffer = Vec::new();
        let result = loop {
            buffer.clear();
            match input.read_until(b'\n', &mut buffer) {
                Ok(0) => break Ok(()),
                Ok(_) => {}
                Err(e) => break Err(e),
            }
            let line = String::from_utf8_lossy(&buffer);
            let line = line.trim_end_matches(['\n', '\r']);
            if !line.trim().is_empty() {
                relay.client_line(line, scope);
            }
        };
        relay.done.store(true, Ordering::SeqCst);
        relay.drop_link();
        result
    })
}
