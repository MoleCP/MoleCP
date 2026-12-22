//! Parallel requests of AI assistants (ADR 0068), pure part: the `run_parallel` / `run_parallel_result` tools, which
//! tools may be part of a batch, the server a call works on (the per-server limit), and the batch answer text.
//!
//! An assistant can already send several tool calls in one turn; before this, the MCP process answered them one
//! after the other. The scheduling (limits, threads) is in `molecp_data::mcp_stdio`; every part of a batch runs
//! through exactly the same path as a single call (approval, read-only check, limits).

use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::mcp_log;

/// Tool that runs several calls at once.
pub const RUN: &str = "run_parallel";
/// Tool that collects the parts of a batch that were not finished when `run_parallel` answered.
pub const RESULT: &str = "run_parallel_result";

/// Defaults and ranges of the settings (AI Assistants → Access → Parallel requests).
pub const DEFAULT_OVERALL: u32 = 4;
pub const MAX_OVERALL: u32 = 8;
pub const DEFAULT_PER_SERVER: u32 = 2;
pub const MAX_PER_SERVER: u32 = 4;
pub const DEFAULT_MAX_CALLS: u32 = 16;
pub const MAX_MAX_CALLS: u32 = 32;
pub const DEFAULT_WAIT_SECONDS: u32 = 60;
pub const MIN_WAIT_SECONDS: u32 = 5;
pub const MAX_WAIT_SECONDS: u32 = 600;
/// Characters of all parts' answers together – each part gets an equal share (at least [`MIN_PART_CHARS`]).
pub const ANSWER_CHARS: usize = 400_000;
pub const MIN_PART_CHARS: usize = 4_000;

/// The limits as the app hands them to the MCP process (`{"op":"parallel"}`), already clamped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Off = one call at a time (the behaviour before ADR 0068) and `run_parallel` refuses.
    pub enabled: bool,
    pub overall: u32,
    pub per_server: u32,
    pub max_calls: u32,
    pub wait_seconds: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            enabled: true,
            overall: DEFAULT_OVERALL,
            per_server: DEFAULT_PER_SERVER,
            max_calls: DEFAULT_MAX_CALLS,
            wait_seconds: DEFAULT_WAIT_SECONDS,
        }
    }
}

impl Limits {
    /// Every value inside its range – the settings file is the user's, an app answer may come from another build.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            enabled: self.enabled,
            overall: self.overall.clamp(1, MAX_OVERALL),
            per_server: self.per_server.clamp(1, MAX_PER_SERVER),
            max_calls: self.max_calls.clamp(2, MAX_MAX_CALLS),
            wait_seconds: self.wait_seconds.clamp(MIN_WAIT_SECONDS, MAX_WAIT_SECONDS),
        }
    }

    /// How many calls may run at once: one while switched off.
    pub fn effective_overall(self) -> u32 {
        if self.enabled { self.overall } else { 1 }
    }

    /// The app's answer to `{"op":"parallel"}`; `None` (no app, an older build) = the defaults.
    pub fn from_reply(reply: Option<&Value>) -> Self {
        let Some(r) = reply.filter(|r| r.get("ok").and_then(Value::as_bool) == Some(true)) else {
            return Self::default();
        };
        let d = Self::default();
        let num = |key: &str, default: u32| {
            r.get(key)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(default)
        };
        Self {
            enabled: r.get("enabled").and_then(Value::as_bool).unwrap_or(d.enabled),
            overall: num("overall", d.overall),
            per_server: num("perServer", d.per_server),
            max_calls: num("maxCalls", d.max_calls),
            wait_seconds: num("waitSeconds", d.wait_seconds),
        }
        .clamped()
    }

    pub fn to_reply(self) -> Value {
        json!({
            "ok": true,
            "enabled": self.enabled,
            "overall": self.overall,
            "perServer": self.per_server,
            "maxCalls": self.max_calls,
            "waitSeconds": self.wait_seconds,
        })
    }
}

/// Tools that wait for the user (a dialog that may stay open for minutes) or start further calls: never part of a
/// batch, and outside the limits when called alone – a waiting dialog must not hold a slot.
pub fn waits_for_user(tool: &str) -> bool {
    matches!(
        tool,
        "connect_server" | "propose_config_change" | "access_files" | "access_logs" | RUN | RESULT
    )
}

/// Why a tool may not be part of a batch (`None` = it may). `write_tools`: remote tools the user marked as writing.
/// A batch is for reading: no tunnel requests, nothing that waits for a decision, nothing that changes data.
pub fn refused(tool: &str, write_tools: &[String]) -> Option<String> {
    if tool == RUN || tool == RESULT {
        return Some(format!("{tool} cannot be part of a batch"));
    }
    if tool == crate::tool_finder::CALL {
        return Some(format!(
            "{tool} is not needed in a batch – name the tool itself in `tool`"
        ));
    }
    if waits_for_user(tool) {
        return Some(format!(
            "{tool} asks the user – call it on its own first, then run the reading calls in a batch"
        ));
    }
    if tool == "save_file_summary" || write_tools.iter().any(|w| w == tool) {
        return Some(format!("{tool} changes data – call it on its own"));
    }
    None
}

/// The calls of a `run_parallel` request: `calls` = `[{tool, arguments}]`, 2…`max_calls`, every tool allowed.
pub fn parse_calls(arguments: &Value, max_calls: u32, write_tools: &[String]) -> Result<Vec<(String, Value)>, String> {
    let list = arguments
        .get("calls")
        .and_then(Value::as_array)
        .ok_or("`calls` must be a list of {\"tool\": …, \"arguments\": {…}}")?;
    let max = usize::try_from(max_calls).unwrap_or(usize::MAX);
    if list.len() < 2 {
        return Err("A batch needs at least two calls – call a single tool directly".into());
    }
    if list.len() > max {
        return Err(format!(
            "At most {max} calls per batch (the user's setting) – split the work into several batches"
        ));
    }
    let mut calls = Vec::with_capacity(list.len());
    for (index, item) in list.iter().enumerate() {
        let tool = item
            .get("tool")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| format!("Call {} has no `tool`", index + 1))?;
        if let Some(why) = refused(tool, write_tools) {
            return Err(format!("Call {}: {why}", index + 1));
        }
        let arguments = match item.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(a @ Value::Object(_)) => a.clone(),
            Some(_) => return Err(format!("Call {}: `arguments` must be an object", index + 1)),
        };
        calls.push((tool.to_owned(), arguments));
    }
    Ok(calls)
}

/// The `wait` argument in seconds, inside the allowed range; absent = the user's default.
pub fn wait_seconds(arguments: &Value, default: u32) -> u32 {
    arguments
        .get("wait")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(default)
        .clamp(MIN_WAIT_SECONDS, MAX_WAIT_SECONDS)
}

/// What a call works on, for the limits: the exact target and its server (at most `per_server` at a time).
/// `None` = no target (catalog answers, lists) – only the overall limit applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub target: String,
    pub server: String,
    /// One call at a time on the target: two runs on the same log source, database or file source would share one
    /// session. Remote MCP servers and API modules take each call as an HTTP request of its own (ADR 0068 addendum
    /// 2026-12-16 – nine calls to one MCP server ran one after another) and are limited per server only.
    pub exclusive: bool,
}

pub fn slot(tool: &str, arguments: &Value) -> Option<Slot> {
    let (kind, target, _) = mcp_log::describe(tool, arguments);
    let target = target?;
    // `web1/access`, `db1/postgres`, `web1 · access` (remote gateway): the connection comes first
    let server = target
        .split(['/', ' '])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(&target)
        .to_owned();
    let exclusive = !matches!(kind, mcp_log::Kind::Remote | mcp_log::Kind::Api);
    Some(Slot {
        target,
        server,
        exclusive,
    })
}

/// One part of a batch as the answer shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartState {
    Waiting,
    Running,
    Done { text: String, is_error: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartView {
    pub tool: String,
    pub target: Option<String>,
    pub state: PartState,
    /// The finished answer went to the assistant already (by `run_parallel` or an earlier `run_parallel_result`).
    pub delivered: bool,
}

/// Cuts a part's answer at `max` characters (marked).
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((index, _)) => format!(
            "{}\n… (cut: the batch answer is shared by its parts – run this call alone for the whole answer)",
            &text[..index]
        ),
        None => text.to_owned(),
    }
}

/// The batch answer: a status line, then every part – finished ones not delivered before with their answer,
/// delivered ones as a reference, unfinished ones with their state – and how to collect the rest.
pub fn answer_text(batch: &str, parts: &[PartView], waited_seconds: Option<u32>) -> String {
    let done = parts
        .iter()
        .filter(|p| matches!(p.state, PartState::Done { .. }))
        .count();
    let failed = parts
        .iter()
        .filter(|p| matches!(p.state, PartState::Done { is_error: true, .. }))
        .count();
    let total = parts.len();
    let fresh = parts
        .iter()
        .filter(|p| !p.delivered && matches!(p.state, PartState::Done { .. }))
        .count()
        .max(1);
    let share = (ANSWER_CHARS / fresh).max(MIN_PART_CHARS);
    let mut text = if done == total {
        format!("Batch {batch} – all {total} calls finished")
    } else {
        match waited_seconds {
            Some(s) => format!("Batch {batch} – {done} of {total} calls finished after {s} s"),
            None => format!("Batch {batch} – {done} of {total} calls finished"),
        }
    };
    if failed > 0 {
        let _ = write!(text, " ({failed} failed)");
    }
    text.push('.');
    for (index, part) in parts.iter().enumerate() {
        let target = part.target.as_deref().map(|t| format!(" {t}")).unwrap_or_default();
        let head = format!("\n\n[{}] {}{target}", index + 1, part.tool);
        text.push_str(&head);
        match &part.state {
            PartState::Waiting => text.push_str(" – waiting (limit of parallel calls)"),
            PartState::Running => text.push_str(" – still running"),
            PartState::Done { .. } if part.delivered => text.push_str(" – finished, answer sent before"),
            PartState::Done { text: answer, is_error } => {
                text.push_str(if *is_error { " – error:\n" } else { " – ok:\n" });
                text.push_str(&cut(answer.trim_end(), share));
            }
        }
    }
    if done < total {
        let _ = write!(
            text,
            "\n\nThe other calls keep running. Call {RESULT} {{\"batch\": \"{batch}\"}} to collect them \
             (it waits for them up to `wait` seconds)."
        );
    }
    text
}

/// The two tool definitions. Always listed – also while the user switched parallel requests off (the call then
/// says so): Claude Desktop does not read the tool list again during a session (ADR 0068), a tool that appears later
/// would never reach it.
pub fn tools() -> Vec<Value> {
    vec![
        json!({
            "name": RUN,
            "description": "Runs several of MoleCP's reading tool calls at the same time and answers with all results – \
                use it when one question needs the same kind of request on many sources (e.g. search_logs on every \
                access log, the same query on several databases, find_files in several sources). MoleCP runs them \
                in parallel within the user's limits (calls at once overall and per server) and answers after all \
                finished or after `wait` seconds with the finished ones; the rest keeps running and is collected \
                with run_parallel_result. Every call is checked exactly like a single call. Not allowed in a batch: \
                connect_server, access_files / access_logs and other calls that ask the user (call those first, on \
                their own), and anything that writes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "calls": {
                        "type": "array",
                        "minItems": 2,
                        "description": "The calls: {\"tool\": name, \"arguments\": {…}} – the same arguments as \
                            calling the tool directly.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "tool": {"type": "string"},
                                "arguments": {"type": "object"},
                            },
                            "required": ["tool"],
                        },
                    },
                    "wait": {
                        "type": "integer",
                        "description": "Seconds to wait for the calls before answering with the finished ones \
                            (5–600, default the user's setting, usually 60).",
                    },
                },
                "required": ["calls"],
            },
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": RESULT,
            "description": "Collects the calls of a run_parallel batch that had not finished when it answered: waits \
                up to `wait` seconds for them and returns the ones finished since.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "batch": {"type": "string", "description": "The batch id from the run_parallel answer"},
                    "wait": {"type": "integer", "description": "Seconds to wait (5–600, default the user's setting)"},
                },
                "required": ["batch"],
            },
            "annotations": {"readOnlyHint": true},
        }),
    ]
}

/// The text of a refused `run_parallel` while the user switched parallel requests off.
pub const SWITCHED_OFF: &str = "Parallel requests are switched off in MoleCP (AI Assistants → Access → Parallel \
    requests) – call the tools one by one.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_checked_before_anything_runs() {
        let two = json!({"calls": [
            {"tool": "search_logs", "arguments": {"source": "web1/access", "text": "x"}},
            {"tool": "query", "arguments": {"server": "db1", "sql": "SELECT 1"}},
        ]});
        let calls = parse_calls(&two, 16, &[]).unwrap_or_default();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "search_logs");
        assert!(
            parse_calls(&json!({"calls": [{"tool": "query"}]}), 16, &[]).is_err(),
            "one call"
        );
        assert!(parse_calls(&two, 1, &[]).is_err(), "more than the limit");
        for bad in [
            "connect_server",
            "access_logs",
            "run_parallel",
            "call_tool",
            "propose_config_change",
            "save_file_summary",
        ] {
            let batch = json!({"calls": [{"tool": bad}, {"tool": "find_data"}]});
            assert!(parse_calls(&batch, 16, &[]).is_err(), "{bad}");
        }
        let write = json!({"calls": [{"tool": "shop__mcp__delete"}, {"tool": "find_data"}]});
        assert!(parse_calls(&write, 16, &["shop__mcp__delete".to_owned()]).is_err());
        assert!(
            parse_calls(
                &json!({"calls": [{"tool": "a", "arguments": 3}, {"tool": "b"}]}),
                16,
                &[]
            )
            .is_err()
        );
    }

    #[test]
    fn limits_stay_in_range() {
        let l = Limits {
            enabled: true,
            overall: 99,
            per_server: 0,
            max_calls: 1,
            wait_seconds: 1,
        }
        .clamped();
        assert_eq!((l.overall, l.per_server, l.max_calls, l.wait_seconds), (8, 1, 2, 5));
        assert_eq!(Limits::from_reply(None), Limits::default());
        let off = Limits::from_reply(Some(&json!({"ok": true, "enabled": false, "overall": 6})));
        assert_eq!((off.overall, off.effective_overall()), (6, 1));
        assert_eq!(
            Limits::from_reply(Some(&Limits::default().to_reply())),
            Limits::default()
        );
    }

    #[test]
    fn slots_name_target_and_server() {
        let s = slot("search_logs", &json!({"source": "web1/access"}));
        assert_eq!(
            s.map(|s| (s.target, s.server)),
            Some(("web1/access".into(), "web1".into()))
        );
        assert_eq!(
            slot("query", &json!({"server": "db1"})).map(|s| s.server),
            Some("db1".into())
        );
        assert_eq!(slot("list_servers", &json!({})), None);
        assert_eq!(
            slot("shop__common__search", &json!({})).map(|s| (s.server, s.exclusive)),
            Some(("shop".into(), false))
        );
        assert_eq!(
            slot("api_call", &json!({"api": "shop/billing", "operation": "getInvoice"}))
                .map(|s| (s.server, s.exclusive)),
            Some(("shop".into(), false))
        );
        assert!(slot("query", &json!({"server": "db1"})).is_some_and(|s| s.exclusive));
        assert!(slot("read_file", &json!({"source": "files:web1"})).is_some_and(|s| s.exclusive));
    }

    #[test]
    fn answer_shares_the_budget_and_names_the_rest() {
        let parts = vec![
            PartView {
                tool: "search_logs".into(),
                target: Some("web1/access".into()),
                state: PartState::Done {
                    text: "3 matches".into(),
                    is_error: false,
                },
                delivered: false,
            },
            PartView {
                tool: "search_logs".into(),
                target: Some("api1/nginx".into()),
                state: PartState::Done {
                    text: "Permission denied".into(),
                    is_error: true,
                },
                delivered: false,
            },
            PartView {
                tool: "search_logs".into(),
                target: Some("shop2/access".into()),
                state: PartState::Running,
                delivered: false,
            },
        ];
        let text = answer_text("b1", &parts, Some(60));
        assert!(
            text.starts_with("Batch b1 – 2 of 3 calls finished after 60 s (1 failed)."),
            "{text}"
        );
        assert!(text.contains("[1] search_logs web1/access – ok:\n3 matches"));
        assert!(text.contains("[2] search_logs api1/nginx – error:\nPermission denied"));
        assert!(text.contains("[3] search_logs shop2/access – still running"));
        assert!(text.contains("run_parallel_result {\"batch\": \"b1\"}"));
        let mut again = parts;
        again[0].delivered = true;
        again[2].state = PartState::Done {
            text: "0 matches".into(),
            is_error: false,
        };
        let text = answer_text("b1", &again, None);
        assert!(text.starts_with("Batch b1 – all 3 calls finished"));
        assert!(text.contains("[1] search_logs web1/access – finished, answer sent before"));
        assert!(!text.contains("run_parallel_result"));
        let long = "x".repeat(ANSWER_CHARS + 10);
        assert!(cut(&long, MIN_PART_CHARS).contains("(cut:"));
    }
}
