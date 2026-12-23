//! Reports of coding agents that a task starts or ends (ADR 0076 + addendum): which file holds an agent's hooks, in
//! which form, and how a report finds the assistant's MCP session.
//!
//! - Claude Code calls our tool on the session's own MCP connection (hook type `mcp_tool`) – nothing here is needed at
//!   run time.
//! - Every other agent runs a **command**: `molecp-cli --agent-hook <agent> prompt|stop`. It passes on the event only –
//!   what the agent writes to its stdin (the user's message among it) is read for [`counts`] and dropped. The app finds
//!   the session by the processes: the hook and the session's relay were started by the same agent ([`reported_by`]).
//!
//! A report can only end access or a refusal, never grant anything – so a wrong match costs one more dialog at worst.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use molecp_catalog::ai_access::TASK_TOOL;
use molecp_platform::peer;
use serde_json::{Map, Value, json};

use crate::registration::{BACKUP_EXTENSION, NAME};

/// `molecp-cli --agent-hook <agent> add|remove|prompt|stop`.
pub const OPTION: &str = "--agent-hook";

/// The key of our hooks where the agent wants a name (Antigravity) and the name Gemini CLI lists them under.
const HOOK_NAME: &str = "molecp-task";

/// An agent whose hooks can report the end of a task. VS Code and the Copilot CLI read the same hook file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    ClaudeCode,
    Codex,
    Copilot,
    Cursor,
    Antigravity,
    GeminiCli,
    Windsurf,
    OpenCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The user sent a message (also after an interruption, which often reports no end).
    Prompt,
    /// The agent finished its answer.
    Stop,
}

impl Event {
    pub fn id(self) -> &'static str {
        match self {
            Self::Prompt => "prompt",
            Self::Stop => "stop",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [Self::Prompt, Self::Stop].into_iter().find(|e| e.id() == id)
    }
}

/// Where the handlers of an event stand in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// `hooks.<event>[].hooks[]`
    Groups,
    /// `hooks.<event>[]`
    Flat,
    /// `<name>.<event>[]`
    Named,
    /// A program file of our own.
    Plugin,
}

impl Agent {
    pub const ALL: [Self; 8] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Copilot,
        Self::Cursor,
        Self::Antigravity,
        Self::GeminiCli,
        Self::Windsurf,
        Self::OpenCode,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Copilot => "copilot",
            Self::Cursor => "cursor",
            Self::Antigravity => "antigravity",
            Self::GeminiCli => "gemini-cli",
            Self::Windsurf => "windsurf",
            Self::OpenCode => "opencode",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Copilot => "GitHub Copilot",
            Self::Cursor => "Grok Build (Cursor)",
            Self::Antigravity => "Antigravity",
            Self::GeminiCli => "Gemini CLI",
            Self::Windsurf => "Windsurf",
            Self::OpenCode => "OpenCode",
        }
    }

    /// The user-wide hook file.
    pub fn path(self) -> PathBuf {
        use crate::registration::{env_dir, opencode_dir};
        let home = molecp_platform::paths::home();
        match self {
            Self::ClaudeCode => home.join(".claude/settings.json"),
            Self::Codex => env_dir("CODEX_HOME")
                .unwrap_or_else(|| home.join(".codex"))
                .join("hooks.json"),
            Self::Copilot => env_dir("COPILOT_HOME")
                .unwrap_or_else(|| home.join(".copilot"))
                .join("hooks/molecp.json"),
            Self::Cursor => home.join(".cursor/hooks.json"),
            Self::Antigravity => home.join(".gemini/config/hooks.json"),
            Self::GeminiCli => home.join(".gemini/settings.json"),
            Self::Windsurf => home.join(".codeium/windsurf/hooks.json"),
            Self::OpenCode => opencode_dir().join("plugins/molecp.js"),
        }
    }

    fn shape(self) -> Shape {
        match self {
            Self::ClaudeCode | Self::Codex | Self::GeminiCli => Shape::Groups,
            Self::Copilot | Self::Cursor | Self::Windsurf => Shape::Flat,
            Self::Antigravity => Shape::Named,
            Self::OpenCode => Shape::Plugin,
        }
    }

    /// The file holds nothing but our hooks: removing them removes the file.
    fn own_file(self) -> bool {
        matches!(self, Self::Copilot | Self::OpenCode)
    }

    /// The agent's names of the two events.
    fn events(self) -> [(&'static str, Event); 2] {
        let (prompt, stop) = match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => ("UserPromptSubmit", "Stop"),
            Self::Copilot => ("userPromptSubmitted", "agentStop"),
            Self::Cursor => ("beforeSubmitPrompt", "stop"),
            // no event for a message: the first model call of an answer ([`counts`])
            Self::Antigravity => ("PreInvocation", "Stop"),
            Self::GeminiCli => ("BeforeAgent", "AfterAgent"),
            Self::Windsurf => ("pre_user_prompt", "post_cascade_response"),
        };
        [(prompt, Event::Prompt), (stop, Event::Stop)]
    }

    /// Our handler for one event. Five seconds are plenty: the command gives up on its own before that.
    fn handler(self, binary: &str, event: Event) -> Value {
        let command = format!("{} {OPTION} {} {}", command_path(binary), self.id(), event.id());
        match self {
            // over the connection the session already has – no program is started
            Self::ClaudeCode => {
                json!({"type": "mcp_tool", "server": NAME, "tool": TASK_TOOL, "input": {"event": event.id()}})
            }
            Self::Codex | Self::Antigravity => json!({"type": "command", "command": command, "timeout": 5}),
            Self::Copilot => json!({"type": "command", "command": command, "timeoutSec": 5}),
            Self::Cursor => json!({"command": command, "timeout": 5}),
            Self::Windsurf => json!({"command": command, "show_output": false}),
            // milliseconds
            Self::GeminiCli => json!({"name": HOOK_NAME, "type": "command", "command": command, "timeout": 5000}),
            Self::OpenCode => Value::Null,
        }
    }

    /// What the hook prints: nothing, or the neutral answer an agent expects.
    pub fn answer(self, event: Event) -> &'static str {
        match (self, event) {
            (Self::Cursor, Event::Prompt) => "{\"continue\":true}\n",
            (Self::Cursor | Self::Antigravity, _) => "{}\n",
            _ => "",
        }
    }

    /// What the user has to know (shown next to the client).
    pub fn note(self) -> Option<&'static str> {
        match self {
            Self::Codex => Some(
                "Codex asks once whether you trust the new hook (also under /hooks) – until you do, access ends after \
                 30 minutes.",
            ),
            _ => None,
        }
    }
}

/// The program in a hook's command line. The agents hand the line to `sh`, on Windows to `cmd` or `PowerShell` – a
/// quoted path means something else to each of those two, so it is quoted only when it has to be.
fn command_path(binary: &str) -> String {
    if cfg!(windows) {
        if binary.contains(' ') {
            format!("\"{binary}\"")
        } else {
            binary.to_owned()
        }
    } else {
        format!("'{}'", binary.replace('\'', r"'\''"))
    }
}

fn is_ours(handler: &Value) -> bool {
    let text = |key: &str| handler.get(key).and_then(Value::as_str);
    (text("server") == Some(NAME) && text("tool") == Some(TASK_TOOL))
        || text("command").is_some_and(|c| c.contains(&format!(" {OPTION} ")))
}

// MARK: The files

/// `OpenCode` has no hook commands but plugins: a small file that runs the same command. A subagent is a session with a
/// parent there – its messages and its end are not the user's.
fn plugin(binary: &str) -> String {
    let binary = Value::from(binary);
    format!(
        r#"// Written by MoleCP: tells MoleCP when a task starts and ends (AI Assistants → Access). It passes on the event only,
// never a message. Removed by MoleCP → Settings → General → Reset.
import {{ spawn }} from "node:child_process";

const report = (event) =>
  new Promise((done) => {{
    const child = spawn({binary}, ["{OPTION}", "opencode", event], {{ stdio: "ignore", timeout: 5000 }});
    child.on("close", done);
    child.on("error", done);
  }});

export const MoleCP = async ({{ client }}) => {{
  const isSubagent = async (id) => {{
    try {{
      return Boolean((await client.session.get({{ path: {{ id }} }})).data?.parentID);
    }} catch {{
      return false;
    }}
  }};
  return {{
    "chat.message": async ({{ sessionID }}) => {{
      if (!(await isSubagent(sessionID))) await report("prompt");
    }},
    event: async ({{ event }}) => {{
      if (event.type === "session.idle" && !(await isSubagent(event.properties.sessionID))) await report("stop");
    }},
  }};
}};
"#
    )
}

fn read_json(path: &Path) -> Option<Value> {
    let data = std::fs::read(path).ok()?;
    serde_json::from_slice(&data)
        .ok()
        .or_else(|| serde_json::from_str(&crate::registration::jsonc_to_json(&String::from_utf8_lossy(&data))).ok())
}

/// Both events run exactly our current handler (another path = the app moved).
pub fn installed_in(agent: Agent, path: &Path, binary: &str) -> bool {
    if agent.shape() == Shape::Plugin {
        return std::fs::read_to_string(path).is_ok_and(|text| text == plugin(binary));
    }
    let Some(json) = read_json(path) else { return false };
    let root = if agent.shape() == Shape::Named {
        HOOK_NAME
    } else {
        "hooks"
    };
    agent.events().into_iter().all(|(name, event)| {
        let wanted = agent.handler(binary, event);
        let entries = json.get(root).and_then(|h| h.get(name)?.as_array());
        entries.into_iter().flatten().any(|entry| match agent.shape() {
            Shape::Groups => entry
                .get("hooks")
                .and_then(Value::as_array)
                .is_some_and(|list| list.contains(&wanted)),
            _ => *entry == wanted,
        })
    })
}

pub fn installed(agent: Agent, binary: &str) -> bool {
    installed_in(agent, &agent.path(), binary)
}

/// Some part of our hooks is there (Reset).
pub fn has_entry(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| text.contains(TASK_TOOL) || text.contains(OPTION))
}

/// Adds or removes our hooks in an agent's file; every other key and hook stays, the previous content is kept as a
/// backup, a file that is not plain JSON is never written. Returns whether the file changed.
pub fn set(agent: Agent, path: &Path, binary: &str, on: bool) -> Result<bool, String> {
    let shown = path.display();
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("{shown}: {e}")),
    };
    if agent.own_file() && !on {
        if !has_entry(path) {
            return Ok(false);
        }
        return std::fs::remove_file(path)
            .map(|()| true)
            .map_err(|e| format!("{shown}: {e}"));
    }
    if agent.own_file() && !data.is_empty() && !has_entry(path) {
        return Err(format!("{shown} is not from MoleCP – left unchanged"));
    }
    let write =
        |text: &str| molecp_platform::fs::write_private(path, text.as_bytes()).map_err(|e| format!("{shown}: {e}"));
    if agent.shape() == Shape::Plugin {
        let text = plugin(binary);
        if data == text.as_bytes() {
            return Ok(false);
        }
        return write(&text).map(|()| true);
    }
    let before: Value = if data.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        serde_json::from_slice(&data).map_err(|_| {
            format!("{shown} is not plain JSON (comments count too) – left unchanged, fix it and try again")
        })?
    };
    let mut json = before.clone();
    let root = json
        .as_object_mut()
        .ok_or_else(|| format!("{shown} is no JSON object – left unchanged"))?;
    if agent.shape() == Shape::Named {
        if on {
            let events = agent
                .events()
                .map(|(name, event)| (name.to_owned(), json!([agent.handler(binary, event)])));
            root.insert(HOOK_NAME.to_owned(), Value::Object(events.into_iter().collect()));
        } else {
            root.remove(HOOK_NAME);
        }
    } else {
        edit_events(agent, root, binary, on).map_err(|e| format!("{shown}: {e} – left unchanged"))?;
    }
    if json == before {
        return Ok(false);
    }
    if !data.is_empty() && !agent.own_file() {
        // Gemini CLI: the same file holds the MCP entry, whose backup must not be replaced by the state in between
        let extra = if agent == Agent::GeminiCli { "-hooks" } else { "" };
        let backup = PathBuf::from(format!("{shown}.{BACKUP_EXTENSION}{extra}"));
        molecp_platform::fs::write_private(&backup, &data).map_err(|e| format!("{}: {e}", backup.display()))?;
    }
    let text = serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?;
    write(&format!("{text}\n")).map(|()| true)
}

/// `hooks.<event>` with or without groups.
fn edit_events(agent: Agent, root: &mut Map<String, Value>, binary: &str, on: bool) -> Result<(), String> {
    let groups = agent.shape() == Shape::Groups;
    if on {
        if matches!(agent, Agent::Copilot | Agent::Cursor) {
            root.entry("version").or_insert(json!(1));
        }
        root.entry("hooks").or_insert_with(|| json!({}));
    }
    let Some(hooks) = root.get_mut("hooks") else {
        return Ok(());
    };
    let hooks = hooks.as_object_mut().ok_or("“hooks” has an unknown form")?;
    for (name, event) in agent.events() {
        let handler = agent.handler(binary, event);
        let entry = if groups { json!({"hooks": [handler]}) } else { handler };
        let Some(entries) = hooks.get_mut(name) else {
            if on {
                hooks.insert(name.to_owned(), json!([entry]));
            }
            continue;
        };
        let entries = entries
            .as_array_mut()
            .ok_or_else(|| format!("the hooks of {name} have an unknown form"))?;
        entries.retain_mut(|e| {
            if !groups {
                return !is_ours(e);
            }
            let Some(list) = e.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let count = list.len();
            list.retain(|h| !is_ours(h));
            list.len() == count || !list.is_empty()
        });
        if on {
            entries.push(entry);
        } else if entries.is_empty() {
            hooks.remove(name);
        }
    }
    if hooks.is_empty() {
        root.remove("hooks");
    }
    Ok(())
}

// MARK: The command

/// Largest input read from the agent; it holds the user's message and may be long. More is cut off (and then ignored).
const MAX_INPUT: u64 = 16 * 1024 * 1024;

/// Whether the event is about the user's task. `input` is what the agent wrote to the hook (`Null` = nothing readable).
/// - A subagent's messages and ends carry `agent_id` (Codex, tested 2026-12-23; Claude Code's convention).
/// - Antigravity: `PreInvocation` runs before every model call – only the first of an answer is a new message; `Stop`
///   with `fullyIdle: false` = background work goes on.
pub fn counts(agent: Agent, event: Event, input: &Value) -> bool {
    if input.get("agent_id").is_some_and(|id| !id.is_null()) {
        return false;
    }
    match (agent, event) {
        (Agent::Antigravity, Event::Prompt) => input.get("invocationNum").and_then(Value::as_i64) == Some(0),
        (Agent::Antigravity, Event::Stop) => input.get("fullyIdle") != Some(&Value::Bool(false)),
        _ => true,
    }
}

/// `--agent-hook <agent> prompt|stop`: reports the event to the running app. Never fails and never takes long – the
/// agent waits for it before it goes on, and MoleCP not running is no problem of the user's task.
pub fn report(agent: Agent, event: Event, socket: &Path) {
    // the plugin gives no input; an agent that keeps its end open must not hold us up
    let (sender, receiver) = std::sync::mpsc::channel();
    if agent != Agent::OpenCode {
        std::thread::spawn(move || {
            let mut data = Vec::new();
            let _ = std::io::stdin().lock().take(MAX_INPUT).read_to_end(&mut data);
            let _ = sender.send(serde_json::from_slice::<Value>(&data).unwrap_or_default());
        });
    }
    let input = receiver.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    if !counts(agent, event, &input) {
        return;
    }
    let Ok(mut stream) = peer::connect_own(socket) else {
        return;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let request = json!({"op": "taskHook", "event": event.id()});
    if stream.write_all(format!("{request}\n").as_bytes()).is_ok() {
        // the app looks this process up: stay until it answered
        let _ = stream.read(&mut [0; 64]);
    }
}

// MARK: Which session

/// A process above the hook or the relay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ancestor {
    pub pid: i32,
    /// Its program; empty when it cannot be read.
    pub path: String,
}

/// The processes above `pid`, nearest first.
pub fn ancestors(pid: i32) -> Vec<Ancestor> {
    let mut list: Vec<Ancestor> = Vec::new();
    let mut current = pid;
    while list.len() < 16 {
        let Some(parent) = peer::parent_pid(current).filter(|p| *p > 1 && list.iter().all(|a| a.pid != *p)) else {
            break;
        };
        let path = peer::executable_path(parent).map_or_else(String::new, |p| p.to_string_lossy().replace('\\', "/"));
        list.push(Ancestor { pid: parent, path });
        current = parent;
    }
    list
}

/// Programs an agent puts between itself and a command or MCP server it starts, and our own AppImage's runtime.
const LAUNCHERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "fish",
    "env",
    "cmd",
    "powershell",
    "pwsh",
    "conhost",
    "disclaimer",
    "timeout",
    "molecp",
    "molecp-cli",
];

/// Everything of the user's session hangs below these – having them in common says nothing.
const SESSION: &[&str] = &["systemd", "launchd", "init", "explorer", "login", "sshd"];

fn program(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let cut = name.len().saturating_sub(4);
    match (name.get(..cut), name.get(cut..)) {
        (Some(stem), Some(extension)) if extension.eq_ignore_ascii_case(".exe") => stem,
        _ => name,
    }
}

/// `path` belongs to the program of `agent`: the same file, the same app bundle or a file below its own folder (editors
/// run hooks and MCP servers in helper processes). Script interpreters are not one program.
fn same_program(path: &str, agent: &str) -> bool {
    if path.is_empty() || ["node", "bun", "deno"].contains(&program(agent)) || program(agent).starts_with("python") {
        return false;
    }
    if let Some(end) = agent.find(".app/") {
        return path.starts_with(&agent[..end + 5]);
    }
    let folder = agent.rsplit_once('/').map_or("", |(folder, _)| folder);
    let own_folder = !folder.is_empty() && program(folder) != "bin";
    path == agent || (own_folder && path.starts_with(&format!("{folder}/")))
}

/// How many steps above the hook the agent is that also started the relay; `None` = another agent. Between it and both
/// processes there may be only launchers and its own helpers – two agents in one terminal share the terminal, not more.
fn distance(hook: &[Ancestor], relay: &[Ancestor]) -> Option<usize> {
    let (up, down) = hook
        .iter()
        .enumerate()
        .find_map(|(i, a)| relay.iter().position(|r| r == a).map(|j| (i, j)))?;
    let agent = hook.get(up)?;
    if SESSION.contains(&program(&agent.path)) {
        return None;
    }
    let between = hook.iter().take(up).chain(relay.iter().take(down));
    let mut between = between.map(|a| a.path.as_str());
    between
        .all(|p| {
            LAUNCHERS.contains(&program(p)) || p.to_lowercase().ends_with(".appimage") || same_program(p, &agent.path)
        })
        .then_some(up)
}

/// The sessions a report belongs to: those of the nearest agent above the hook. Editors run all chats over one process
/// – then every session of it is meant (asks once more at worst).
pub fn reported_by<'a>(hook: &[Ancestor], relays: impl Iterator<Item = (u64, &'a [Ancestor])>) -> Vec<u64> {
    let found: Vec<(u64, usize)> = relays
        .filter_map(|(session, relay)| distance(hook, relay).map(|d| (session, d)))
        .collect();
    let nearest = found.iter().map(|(_, d)| *d).min();
    let mut sessions: Vec<u64> = found
        .iter()
        .filter(|(_, d)| Some(*d) == nearest)
        .map(|(s, _)| *s)
        .collect();
    sessions.sort_unstable();
    sessions
}

/// Open sessions with the processes above their relay, and reports that came before their session: agents start MCP
/// servers in the background, the first message may be faster (`OpenCode`, tested 2026-12-23).
#[derive(Debug, Default)]
pub struct Relays {
    open: Vec<(u64, Vec<Ancestor>)>,
    early: Vec<Vec<Ancestor>>,
}

impl Relays {
    /// Whether this session's agent reported already.
    pub fn add(&mut self, session: u64, relay: Vec<Ancestor>) -> bool {
        let known = self.early.iter().any(|hook| distance(hook, &relay).is_some());
        self.open.push((session, relay));
        known
    }

    pub fn remove(&mut self, session: u64) {
        self.open.retain(|(s, _)| *s != session);
    }

    /// The sessions of the agent that ran this hook.
    pub fn report(&mut self, hook: Vec<Ancestor>) -> Vec<u64> {
        let sessions = reported_by(&hook, self.open.iter().map(|(s, r)| (*s, r.as_slice())));
        if sessions.is_empty() {
            if self.early.len() >= 16 {
                self.early.remove(0);
            }
            self.early.push(hook);
        }
        sessions
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn chain(list: &[(i32, &str)]) -> Vec<Ancestor> {
        list.iter()
            .map(|(pid, path)| Ancestor {
                pid: *pid,
                path: (*path).to_owned(),
            })
            .collect()
    }

    const TERMINAL: (i32, &str) = (
        10,
        "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal",
    );

    #[test]
    fn reports_find_their_session() {
        // two Gemini CLIs in two tabs of one terminal
        let relay_a = chain(&[(100, "/opt/homebrew/bin/node"), (90, "/bin/zsh"), TERMINAL]);
        let relay_b = chain(&[(200, "/opt/homebrew/bin/node"), (190, "/bin/zsh"), TERMINAL]);
        let hook_a = chain(&[
            (101, "/bin/bash"),
            (100, "/opt/homebrew/bin/node"),
            (90, "/bin/zsh"),
            TERMINAL,
        ]);
        let relays = [(1, relay_a.as_slice()), (2, relay_b.as_slice())];
        assert_eq!(reported_by(&hook_a, relays.into_iter()), [1]);
        assert_eq!(
            reported_by(&hook_a, relays.into_iter().skip(1)),
            [0_u64; 0],
            "the same terminal is not the same agent"
        );
        // an agent in the editor's terminal is not the editor's own chat
        let editor = "/Applications/Cursor.app/Contents/MacOS/Cursor";
        let helper = "/Applications/Cursor.app/Contents/Frameworks/Cursor Helper (Plugin).app/Contents/MacOS/x";
        let relay = chain(&[(31, helper), (30, editor)]);
        let in_terminal = chain(&[
            (41, "/bin/sh"),
            (40, "/x/bin/codex"),
            (39, "/bin/zsh"),
            (32, helper),
            (30, editor),
        ]);
        assert!(reported_by(&in_terminal, [(1, relay.as_slice())].into_iter()).is_empty());
        // the editor's hook: another helper process, both chats over one MCP process or two
        let hook = chain(&[(51, "/bin/zsh"), (33, helper), (30, editor)]);
        assert_eq!(
            reported_by(&hook, [(1, relay.as_slice()), (2, relay.as_slice())].into_iter()),
            [1, 2]
        );
        // Windows, Linux folder installs
        let code = "C:/Users/max/AppData/Local/Programs/Microsoft VS Code/Code.exe";
        let relay = chain(&[(61, code), (60, code)]);
        let hook = chain(&[(63, "C:/Windows/System32/cmd.exe"), (62, code), (60, code)]);
        assert_eq!(reported_by(&hook, [(7, relay.as_slice())].into_iter()), [7]);
        let server = "/usr/share/windsurf/resources/app/extensions/windsurf/bin/language_server_linux_x64";
        let relay = chain(&[
            (71, server),
            (70, "/usr/share/windsurf/windsurf"),
            (3, "/usr/lib/systemd/systemd"),
        ]);
        let hook = chain(&[
            (72, "/usr/share/windsurf/windsurf"),
            (70, "/usr/share/windsurf/windsurf"),
        ]);
        assert_eq!(reported_by(&hook, [(8, relay.as_slice())].into_iter()), [8]);
        // only the session manager in common
        let orphan = chain(&[(3, "/usr/lib/systemd/systemd")]);
        assert!(reported_by(&orphan, [(9, orphan.as_slice())].into_iter()).is_empty());
        // an agent started by another one: only the inner one is meant
        let outer = chain(&[(80, "/x/bin/codex")]);
        let inner = chain(&[(82, "/x/bin/codex"), (81, "/bin/sh"), (80, "/x/bin/codex")]);
        let relays = [(1, outer.as_slice()), (2, inner.as_slice())];
        assert_eq!(reported_by(&inner, relays.into_iter()), [2]);
    }

    #[test]
    fn a_report_before_the_session() {
        let agent = chain(&[(100, "/x/bin/opencode"), (90, "/bin/zsh")]);
        let mut relays = Relays::default();
        assert!(relays.report(agent.clone()).is_empty());
        assert!(relays.add(1, agent.clone()), "this agent reports");
        assert!(!relays.add(2, chain(&[(200, "/x/bin/opencode"), (90, "/bin/zsh")])));
        assert_eq!(relays.report(agent.clone()), [1]);
        relays.remove(1);
        assert!(relays.report(agent).is_empty());
    }

    #[test]
    fn only_the_users_task_counts() {
        assert!(counts(
            Agent::Codex,
            Event::Stop,
            &json!({"session_id": "x", "agent_id": null})
        ));
        assert!(!counts(Agent::Codex, Event::Prompt, &json!({"agent_id": "child"})));
        assert!(counts(Agent::GeminiCli, Event::Prompt, &Value::Null));
        assert!(counts(Agent::Antigravity, Event::Prompt, &json!({"invocationNum": 0})));
        assert!(!counts(Agent::Antigravity, Event::Prompt, &json!({"invocationNum": 3})));
        assert!(!counts(Agent::Antigravity, Event::Prompt, &Value::Null));
        assert!(!counts(Agent::Antigravity, Event::Stop, &json!({"fullyIdle": false})));
        assert!(counts(Agent::Antigravity, Event::Stop, &Value::Null));
    }

    #[test]
    fn hooks_keep_everything_else() {
        let dir = std::env::temp_dir().join(format!("molecp-hook-{}", std::process::id()));
        for agent in Agent::ALL {
            assert_eq!(Agent::from_id(agent.id()), Some(agent));
            let path = dir.join(agent.id()).join("hooks.json");
            let set = |on| set(agent, &path, "/it's/molecp-cli", on);
            let installed = |binary| installed_in(agent, &path, binary);
            assert_eq!(set(false), Ok(false), "nothing to remove, no file created");
            assert!(!path.exists() && !installed("/it's/molecp-cli"));
            assert_eq!(set(true), Ok(true));
            assert!(installed("/it's/molecp-cli") && has_entry(&path), "{agent:?}");
            assert_eq!(installed("/moved"), agent == Agent::ClaudeCode, "{agent:?}");
            assert_eq!(set(true), Ok(false), "a second time changes nothing");
            assert_eq!(set(false), Ok(true));
            assert!(!has_entry(&path));
            assert_eq!(path.exists(), !agent.own_file());

            if agent.own_file() {
                std::fs::write(&path, "mine").unwrap();
                assert!(set(true).is_err(), "a foreign file stays");
                assert_eq!(set(false), Ok(false));
                assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
                continue;
            }
            let [_, (stop, _)] = agent.events();
            let other = json!({"type": "command", "command": "say done"});
            let entry = if agent.shape() == Shape::Groups {
                json!({"hooks": [other]})
            } else {
                other
            };
            let mine = json!({"model": "x", "version": 1, "hooks": {stop: [entry], "Else": [{"matcher": "a", "hooks": []}]},
                "mine": {"Stop": []}});
            std::fs::write(&path, mine.to_string()).unwrap();
            assert_eq!(set(true), Ok(true));
            let json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(json["hooks"][stop][0], mine["hooks"][stop][0]);
            assert_eq!(json["mine"], mine["mine"]);
            // the app moved: replaced, not added
            assert!(super::set(agent, &path, "/new", true).is_ok());
            assert!(installed("/new"));
            assert_eq!(std::fs::read_to_string(&path).unwrap().matches(OPTION).count() % 2, 0);
            assert_eq!(set(false), Ok(true));
            let json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(json, mine, "{agent:?}");

            let mut broken = vec!["{ // mine\n}", "[]"];
            if agent.shape() != Shape::Named {
                broken.push(r#"{"hooks": 1}"#);
            }
            for text in broken {
                std::fs::write(&path, text).unwrap();
                assert!(set(true).is_err(), "{agent:?} {text}");
                assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
