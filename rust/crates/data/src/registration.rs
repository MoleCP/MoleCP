//! Setting up the MCP mode in the AI clients (ADR 0015 + addenda):
//! - Claude Code: the command `claude mcp add --scope user MoleCP -- '<binary>' --mcp` that the user copies and
//!   runs (the app does not run it); status from `~/.claude.json` (user-scope MCP servers live at its top level).
//! - Cursor: its install link (Cursor asks to confirm and writes `~/.cursor/mcp.json` itself); status from that file.
//! - Claude Desktop: no CLI and no install link – the app edits its config file itself, only on the user's click and
//!   only while Claude Desktop is not running (it rewrites the file from memory while it runs, Addendum 3). Every
//!   other key is kept, an unparsable file is never overwritten, the previous content is kept as a backup.
//! - OpenCode: its `opencode mcp add` is interactive – the app edits the global config file the same way (own
//!   format: `mcp` → `{"type": "local", "command": [binary, "--mcp"]}`). OpenCode accepts comments and trailing
//!   commas (JSONC): such a file is read for the status but never rewritten (the comments would be lost).
//!
//! - Codex, Gemini CLI … : [`Client`] is the one table of every client (name, config file, format, how it is set up,
//!   detection) – AI Assistants → Access, the setup wizard, Requirements and Reset read it (user 2026-12-03). Codex keeps
//!   TOML: its CLI (`codex mcp add`) is copied like Claude Code's, the status is read line by line. VS Code's user
//!   `mcp.json` lists servers under `servers`; a JSONC file (comments) is read for the status but never rewritten.
//!
//! "Registered" means the entry's `command` is the current binary; another path is "outdated" (app moved) – setting
//! up replaces it.

use std::path::{Path, PathBuf};

use molecp_catalog::ai_access::TASK_TOOL;
use molecp_core::text::base64;
use serde_json::{Map, Value, json};

/// The name the clients list the server under (the product name; user, 2026-11-27).
pub const NAME: &str = "MoleCP";
pub const BACKUP_EXTENSION: &str = "bak-molecp";
pub const CLAUDE_DESKTOP_BUNDLE_ID: &str = "com.anthropic.claudefordesktop";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Missing,
    Registered,
    Outdated,
}

/// `'…'` for the shell the user pastes the copied command into: a POSIX shell (a `'` inside becomes `'\''`), on
/// Windows `PowerShell` (`''` – ADR 0064).
fn shell_quote(text: &str) -> String {
    if std::env::consts::OS == "windows" {
        format!("'{}'", text.replace('\'', "''"))
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// How a client's config file lists MCP servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFormat {
    /// `{"mcpServers": {"MoleCP": {"command": "<binary>", "args": ["--mcp"]}}}` – Claude Code, Claude Desktop, Cursor.
    McpServers,
    /// `{"mcp": {"MoleCP": {"type": "local", "command": ["<binary>", "--mcp"], "enabled": true}}}` – OpenCode.
    OpenCode,
    /// `{"servers": {"MoleCP": {"type": "stdio", "command": "<binary>", "args": ["--mcp"]}}}` – VS Code's user
    /// `mcp.json` (GitHub Copilot in VS Code).
    VsCode,
    /// `mcpServers` with `"type": "local"` and `"tools": ["*"]` – GitHub Copilot CLI.
    Copilot,
}

impl ConfigFormat {
    fn key(self) -> &'static str {
        match self {
            Self::McpServers | Self::Copilot => "mcpServers",
            Self::OpenCode => "mcp",
            Self::VsCode => "servers",
        }
    }

    fn entry(self, binary: &str) -> Value {
        match self {
            Self::McpServers => json!({"command": binary, "args": ["--mcp"]}),
            Self::OpenCode => json!({"type": "local", "command": [binary, "--mcp"], "enabled": true}),
            Self::VsCode => json!({"type": "stdio", "command": binary, "args": ["--mcp"]}),
            Self::Copilot => json!({"type": "local", "command": binary, "args": ["--mcp"], "tools": ["*"]}),
        }
    }

    /// The program an entry starts (empty when the entry has none).
    fn program(self, entry: &Value) -> String {
        let command = entry.get("command");
        match self {
            Self::McpServers | Self::VsCode | Self::Copilot => command.and_then(Value::as_str),
            Self::OpenCode => command.and_then(|c| c.get(0)).and_then(Value::as_str),
        }
        .unwrap_or_default()
        .to_owned()
    }
}

/// What a client's config file holds for this app.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entries {
    /// `command` of the entry named [`NAME`] (empty when the entry has none).
    pub current: Option<String>,
}

impl Entries {
    /// Reads a config file with `mcpServers` at the top level (a missing or unreadable file has no entries).
    pub fn read(path: &Path) -> Self {
        Self::read_as(path, ConfigFormat::McpServers)
    }

    /// Reads a config file of the given format. JSONC (comments, trailing commas – OpenCode, VS Code, Gemini) is read
    /// leniently – only for the status, never to write it back.
    pub fn read_as(path: &Path, format: ConfigFormat) -> Self {
        let json = std::fs::read(path).ok().and_then(|data| {
            serde_json::from_slice::<Value>(&data)
                .ok()
                .or_else(|| serde_json::from_str::<Value>(&jsonc_to_json(&String::from_utf8_lossy(&data))).ok())
        });
        let entry = json
            .as_ref()
            .and_then(|j| j.get(format.key()))
            .and_then(|s| s.get(NAME))
            .filter(|e| e.is_object());
        Self {
            current: entry.map(|e| format.program(e)),
        }
    }

    pub fn status(&self, binary: &str) -> Status {
        match &self.current {
            Some(command) if command == binary => Status::Registered,
            Some(_) => Status::Outdated,
            None => Status::Missing,
        }
    }
}

/// Command for Claude Code: removes the entry first when the app moved (`claude mcp add` refuses an existing name),
/// then adds it – and the hooks that report the end of a task (ADR 0076).
pub fn command(binary: &str, entries: &Entries) -> String {
    let add = format!("claude mcp add --scope user {NAME} -- {} --mcp", shell_quote(binary));
    // `PowerShell` runs a quoted path only with the call operator
    let call = if std::env::consts::OS == "windows" { "& " } else { "" };
    let hook = format!("{call}{} {HOOK_OPTION} add", shell_quote(binary));
    match entries.current.as_deref() {
        Some(command) if command == binary => hook,
        Some(_) => format!("claude mcp remove --scope user {NAME}; {add}; {hook}"),
        None => format!("{add}; {hook}"),
    }
}

/// `molecp-cli --claude-hook add|remove`: part of the copied setup command.
pub const HOOK_OPTION: &str = "--claude-hook";

/// The events that end a task: Claude finished its answer, or the user sent the next message (also after an
/// interruption, which fires no `Stop`).
const HOOK_EVENTS: [(&str, &str); 2] = [("UserPromptSubmit", "prompt"), ("Stop", "stop")];

/// Claude Code's user settings.
pub fn claude_settings() -> PathBuf {
    molecp_platform::paths::home().join(".claude/settings.json")
}

/// The hook calls our MCP server over the connection the session already has – no program is started, and only the
/// event is passed on, never a message of the user.
fn hook_entry(event: &str) -> Value {
    json!({"type": "mcp_tool", "server": NAME, "tool": TASK_TOOL, "input": {"event": event}})
}

fn is_our_hook(hook: &Value) -> bool {
    hook.get("server").and_then(Value::as_str) == Some(NAME)
        && hook.get("tool").and_then(Value::as_str) == Some(TASK_TOOL)
}

/// Both events call our tool.
pub fn hook_installed_in(path: &Path) -> bool {
    let json = std::fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok());
    HOOK_EVENTS.iter().all(|(event, _)| {
        json.as_ref()
            .and_then(|j| j.get("hooks")?.get(event)?.as_array())
            .into_iter()
            .flatten()
            .filter_map(|group| group.get("hooks")?.as_array())
            .flatten()
            .any(is_our_hook)
    })
}

pub fn hook_installed() -> bool {
    hook_installed_in(&claude_settings())
}

/// Some part of our hooks is there (Reset).
pub fn has_hook_entry(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| text.contains(TASK_TOOL))
}

/// Adds or removes our hooks in Claude Code's settings; every other key and hook stays, the previous content is kept
/// as a backup, an unparsable file is never written. Returns whether the file changed.
pub fn set_hook(path: &Path, on: bool) -> Result<bool, String> {
    let shown = path.display();
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("{shown}: {e}")),
    };
    let before: Value = if data.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        serde_json::from_slice(&data)
            .map_err(|_| format!("{shown} is not valid JSON – left unchanged, fix it and run the command again"))?
    };
    let mut json = before.clone();
    let root = json
        .as_object_mut()
        .ok_or_else(|| format!("{shown} is no JSON object – left unchanged"))?;
    if on && !root.contains_key("hooks") {
        root.insert("hooks".into(), json!({}));
    }
    let Some(hooks) = root.get_mut("hooks") else {
        return Ok(false);
    };
    let hooks = hooks
        .as_object_mut()
        .ok_or_else(|| format!("{shown}: “hooks” has an unknown form – left unchanged"))?;
    for (event, input) in HOOK_EVENTS {
        if let Some(groups) = hooks.get_mut(event) {
            let groups = groups
                .as_array_mut()
                .ok_or_else(|| format!("{shown}: the hooks of {event} have an unknown form – left unchanged"))?;
            groups.retain_mut(|group| {
                let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                    return true;
                };
                let count = list.len();
                list.retain(|h| !is_our_hook(h));
                list.len() == count || !list.is_empty()
            });
            if on {
                groups.push(json!({"hooks": [hook_entry(input)]}));
            } else if groups.is_empty() {
                hooks.remove(event);
            }
        } else if on {
            hooks.insert(event.to_owned(), json!([{"hooks": [hook_entry(input)]}]));
        }
    }
    if hooks.is_empty() {
        root.remove("hooks");
    }
    if json == before {
        return Ok(false);
    }
    if !data.is_empty() {
        let backup = PathBuf::from(format!("{shown}.{BACKUP_EXTENSION}"));
        molecp_platform::fs::write_private(&backup, &data).map_err(|e| format!("{}: {e}", backup.display()))?;
    }
    let text = serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?;
    molecp_platform::fs::write_private(path, format!("{text}\n").as_bytes()).map_err(|e| format!("{shown}: {e}"))?;
    Ok(true)
}

pub fn claude_code_config() -> PathBuf {
    molecp_platform::paths::home().join(".claude.json")
}

/// Global MCP servers of Grok Build (Cursor). The rename (2026-11-30) kept Cursor's folder `~/.cursor`.
pub fn cursor_config() -> PathBuf {
    molecp_platform::paths::home().join(".cursor/mcp.json")
}

/// Claude Desktop's config file (macOS `~/Library/Application Support/Claude`, Linux `$XDG_CONFIG_HOME/Claude`,
/// Windows `%APPDATA%\Claude`).
pub fn claude_desktop_config() -> PathBuf {
    molecp_platform::paths::app_settings_root()
        .join("Claude")
        .join("claude_desktop_config.json")
}

/// Installed as a macOS bundle, one of the Linux binaries or (Windows) one of the files below `%LOCALAPPDATA%`.
fn app_installed(name: &str, linux_binaries: &[&str]) -> bool {
    app_installed_with(name, linux_binaries, &[])
}

fn app_installed_with(name: &str, linux_binaries: &[&str], windows_local: &[&str]) -> bool {
    let home = molecp_platform::paths::home();
    let mut candidates = vec![
        PathBuf::from(format!("/Applications/{name}.app")),
        home.join(format!("Applications/{name}.app")),
    ];
    candidates.extend(linux_binaries.iter().map(PathBuf::from));
    if let Some(local) = molecp_platform::paths::local_app_data() {
        candidates.extend(windows_local.iter().map(|rel| local.join(rel)));
    }
    candidates.iter().any(|p| p.exists())
}

/// Cursor was renamed Grok Build on 2026-11-30; installs may still carry the former bundle name, so both count.
pub fn cursor_installed() -> bool {
    app_installed_with(
        "Cursor",
        &["/usr/bin/cursor", "/opt/Cursor/cursor", "/usr/share/cursor/cursor"],
        &["Programs/cursor/Cursor.exe"],
    ) || app_installed("Grok Build", &[])
}

/// Windows: the per-user installer puts Claude Desktop below `%LOCALAPPDATA%\AnthropicClaude`.
pub fn claude_desktop_installed() -> bool {
    app_installed_with(
        "Claude",
        &["/usr/bin/claude-desktop", "/opt/Claude/claude-desktop"],
        &["AnthropicClaude/claude.exe"],
    )
}

/// Claude Desktop runs (its main executable `…/Claude.app/Contents/MacOS/Claude`, Linux `claude-desktop`, Windows
/// `claude.exe` below `AnthropicClaude` or the Store package `Claude_…` – the Claude Code CLI is `claude.exe` too,
/// so the folder decides).
pub fn claude_desktop_running() -> bool {
    molecp_platform::procs::list_processes().is_ok_and(|list| {
        list.iter().any(|p| {
            p.argv.first().is_some_and(|a| is_claude_desktop_program(a)) || p.program_name() == Some("claude-desktop")
        })
    })
}

fn is_claude_desktop_program(argv0: &str) -> bool {
    let lower = argv0.to_ascii_lowercase().replace('\\', "/");
    argv0.ends_with("/Claude.app/Contents/MacOS/Claude")
        || (lower.ends_with("/claude.exe")
            && (lower.contains("/anthropicclaude/") || lower.contains("/windowsapps/claude_")))
}

/// Status of our entry in a config file with `mcpServers` at the top level.
pub fn status_in(path: &Path, binary: &str) -> Status {
    Entries::read(path).status(binary)
}

/// OpenCode's global config folder: `$XDG_CONFIG_HOME/opencode`, else `~/.config/opencode` – on macOS too (OpenCode
/// uses XDG paths everywhere). `OPENCODE_CONFIG` of the user's shell is not visible to the app and not followed.
pub fn opencode_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map_or_else(|| molecp_platform::paths::home().join(".config"), PathBuf::from)
        .join("opencode")
}

/// OpenCode's global config file: the first that exists of the names OpenCode reads (`opencode.jsonc`,
/// `opencode.json`, the former `config.json`), else a new `opencode.json`.
pub fn opencode_config() -> PathBuf {
    let dir = opencode_dir();
    ["opencode.jsonc", "opencode.json", "config.json"]
        .iter()
        .map(|name| dir.join(name))
        .find(|p| p.exists())
        .unwrap_or_else(|| dir.join("opencode.json"))
}

/// OpenCode is installed (install script `~/.opencode/bin`, Homebrew, npm/bun, distro packages) or was used (its
/// config folder exists).
pub fn opencode_installed() -> bool {
    let home = molecp_platform::paths::home();
    let binaries = [
        home.join(".opencode/bin/opencode"),
        home.join(".local/bin/opencode"),
        home.join(".bun/bin/opencode"),
        PathBuf::from("/opt/homebrew/bin/opencode"),
        PathBuf::from("/usr/local/bin/opencode"),
        PathBuf::from("/usr/bin/opencode"),
    ];
    binaries.iter().any(|p| p.exists()) || opencode_dir().is_dir() || app_installed("OpenCode", &[])
}

/// Our entry as OpenCode's docs show it – for users who add it by hand (a JSONC file the app does not rewrite).
/// Our entry in the `mcpServers` format most assistants read (GitHub Copilot, LM Studio, Codex …) – shown in
/// AI Assistants → Access to add MoleCP by hand where it has no one-click setup.
pub fn manual_entry_text(binary: &str) -> String {
    let entry = json!({"mcpServers": {NAME: ConfigFormat::McpServers.entry(binary)}});
    serde_json::to_string_pretty(&entry).unwrap_or_default()
}

/// The Claude Code CLI is installed (Homebrew, the native installer or the former npm-local install).
pub fn claude_code_installed() -> bool {
    let home = molecp_platform::paths::home();
    [
        PathBuf::from("/opt/homebrew/bin/claude"),
        PathBuf::from("/usr/local/bin/claude"),
        PathBuf::from("/usr/bin/claude"),
        home.join(".local/bin/claude"),
        home.join(".claude/local/claude"),
        home.join(".local").join("bin").join("claude.exe"),
    ]
    .iter()
    .any(|p| p.exists())
}

pub fn opencode_entry_text(binary: &str) -> String {
    let entry = json!({"mcp": {NAME: ConfigFormat::OpenCode.entry(binary)}});
    serde_json::to_string_pretty(&entry).unwrap_or_default()
}

/// JSONC → JSON: drops `//` and `/* */` comments outside strings and commas right before `}` / `]`. Only used to read
/// a status; the result is never written anywhere.
pub fn jsonc_to_json(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.get(i + 1) {
                    out.push(*next);
                    i += 1;
                }
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match (c, chars.get(i + 1)) {
            ('"', _) => {
                in_string = true;
                out.push(c);
                i += 1;
            }
            ('/', Some('/')) => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            ('/', Some('*')) => {
                i += 2;
                while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i += 2;
            }
            (',', _) => {
                let rest = chars[i + 1..].iter().collect::<String>();
                let next = jsonc_to_json(&rest);
                if !next.trim_start().starts_with(['}', ']']) {
                    out.push(',');
                }
                out.push_str(&next);
                return out;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Grok Build's (former Cursor's) install link – the rename kept the `cursor://` scheme: `config` = base64 of `{"command": binary, "args": ["--mcp"]}`. `+` is percent-encoded
/// (`URLComponents` leaves it, but it would be read as a space); `/` and `=` are allowed in a query.
pub fn cursor_install_url(binary: &str) -> String {
    let config = json!({"command": binary, "args": ["--mcp"]}).to_string();
    let encoded = base64(config.as_bytes()).replace('+', "%2B");
    format!("cursor://anysphere.cursor-deeplink/mcp/install?name={NAME}&config={encoded}")
}

/// Removes our entry from a `mcpServers` map (pure): only the entry named [`NAME`] whose `command` is this app's
/// `molecp-cli` – the current binary or one of a former location (app moved). A `MoleCP` entry that starts something
/// else is the user's. Returns whether something was removed.
pub fn remove_entry(json: &mut Map<String, Value>, binary: &str) -> bool {
    remove_entry_as(json, binary, ConfigFormat::McpServers)
}

/// [`remove_entry`] for a config file of the given format.
pub fn remove_entry_as(json: &mut Map<String, Value>, binary: &str, format: ConfigFormat) -> bool {
    let Some(Value::Object(servers)) = json.get_mut(format.key()) else {
        return false;
    };
    let ours = servers
        .get(NAME)
        .map(|e| format.program(e))
        .is_some_and(|command| is_our_command(&command, binary));
    ours && servers.remove(NAME).is_some()
}

/// An MCP entry's command starts this app: the current binary, a `molecp-cli` of a former location, or a MoleCP
/// AppImage (`molecp*.AppImage` – registered with `--mcp` since 2026-11-29).
pub fn is_our_command(command: &str, binary: &str) -> bool {
    let name = Path::new(command)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    command == binary
        || name == "molecp-cli"
        || name == "molecp-cli.exe"
        || (name.starts_with("molecp") && name.ends_with(".appimage"))
}

/// Reset (ADR 0039): removes our entry from a client's config file (Claude Desktop, Cursor), keeping every other key;
/// the previous content is kept as a backup. `Ok(false)` = no entry of ours (or no file). An unparsable file is never
/// written.
pub fn remove_from_config(path: &Path, binary: &str, format: ConfigFormat) -> Result<bool, String> {
    let file_name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("{file_name}: {e}")),
    };
    let Ok(Value::Object(mut json)) = serde_json::from_slice::<Value>(&data) else {
        return Err(format!("{file_name} is not valid JSON – left unchanged"));
    };
    if !remove_entry_as(&mut json, binary, format) {
        return Ok(false);
    }
    let backup = PathBuf::from(format!("{}.{BACKUP_EXTENSION}", path.display()));
    molecp_platform::fs::write_private(&backup, &data).map_err(|e| format!("{}: {e}", backup.display()))?;
    let text = serde_json::to_string_pretty(&Value::Object(json)).map_err(|e| e.to_string())?;
    molecp_platform::fs::write_private(path, text.as_bytes()).map_err(|e| format!("{file_name}: {e}"))?;
    Ok(true)
}

/// Adds (or replaces) our entry in Claude Desktop's config, keeping everything else. The caller makes sure Claude Desktop is not running (and remembers the click until it quits
/// otherwise).
pub fn add_to_claude_desktop(path: &Path, binary: &str) -> Result<(), String> {
    add_to_config(path, binary, ConfigFormat::McpServers)
}

/// Adds (or replaces) our entry, keeping every other key; the previous content is kept as a backup. An unparsable
/// file is never written.
pub fn add_to_config(path: &Path, binary: &str, format: ConfigFormat) -> Result<(), String> {
    let file_name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut json = Map::new();
    match std::fs::read(path) {
        Ok(data) if !data.is_empty() => {
            let Ok(Value::Object(parsed)) = serde_json::from_slice::<Value>(&data) else {
                if serde_json::from_str::<Value>(&jsonc_to_json(&String::from_utf8_lossy(&data))).is_ok() {
                    return Err(format!(
                        "{file_name} has comments – add the entry by hand (shown below), MoleCP does not rewrite it"
                    ));
                }
                return Err(format!("{file_name} is not valid JSON – fix or remove it first"));
            };
            json = parsed;
            let backup = PathBuf::from(format!("{}.{BACKUP_EXTENSION}", path.display()));
            molecp_platform::fs::write_private(&backup, &data).map_err(|e| format!("{}: {e}", backup.display()))?;
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{file_name}: {e}")),
    }
    if format == ConfigFormat::OpenCode && json.is_empty() {
        json.insert("$schema".to_owned(), json!("https://opencode.ai/config.json"));
    }
    let mut servers = match json.remove(format.key()) {
        Some(Value::Object(servers)) => servers,
        _ => Map::new(),
    };
    servers.insert(NAME.to_owned(), format.entry(binary));
    json.insert(format.key().to_owned(), Value::Object(servers));
    let text = serde_json::to_string_pretty(&Value::Object(json)).map_err(|e| e.to_string())?;
    molecp_platform::fs::write_private(path, text.as_bytes()).map_err(|e| format!("{file_name}: {e}"))
}

/// How MoleCP gets into a client (ADR 0015 addenda): never by running a program of the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setup {
    /// The client has a CLI that writes its config – the app copies the command, the user runs it.
    Command,
    /// The client opens an install link and asks the user to confirm.
    Link,
    /// The app adds the entry to the client's JSON file, only on the user's click (backup kept; JSONC never rewritten).
    EditFile,
}

/// Every AI client MoleCP can be set up in – the one list AI Assistants → Access, the setup wizard, Requirements and Reset
/// read (user 2026-12-03: "maintain the coding agents in one place"). Add a client here and nowhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Client {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
    VsCode,
    CopilotCli,
    Cursor,
    Antigravity,
    GeminiCli,
    Windsurf,
    OpenCode,
}

impl Client {
    pub const ALL: [Self; 10] = [
        Self::ClaudeCode,
        Self::ClaudeDesktop,
        Self::Codex,
        Self::VsCode,
        Self::CopilotCli,
        Self::Cursor,
        Self::Antigravity,
        Self::GeminiCli,
        Self::Windsurf,
        Self::OpenCode,
    ];

    /// Stable id of the UI and the commands (`mcp_setup`, requirement ids).
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claudeCode",
            Self::ClaudeDesktop => "claudeDesktop",
            Self::Codex => "codex",
            Self::VsCode => "vscode",
            Self::CopilotCli => "copilotCli",
            Self::Cursor => "cursor",
            Self::Antigravity => "antigravity",
            Self::GeminiCli => "geminiCli",
            Self::Windsurf => "windsurf",
            Self::OpenCode => "opencode",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::ClaudeDesktop => "Claude Desktop",
            Self::Codex => "Codex",
            Self::VsCode => "VS Code (GitHub Copilot)",
            Self::CopilotCli => "GitHub Copilot CLI",
            Self::Cursor => "Grok Build (Cursor)",
            Self::Antigravity => "Antigravity",
            Self::GeminiCli => "Gemini CLI",
            Self::Windsurf => "Windsurf",
            Self::OpenCode => "OpenCode",
        }
    }

    pub fn setup(self) -> Setup {
        match self {
            Self::ClaudeCode | Self::Codex => Setup::Command,
            Self::Cursor => Setup::Link,
            _ => Setup::EditFile,
        }
    }

    /// `None` = not JSON (Codex keeps TOML – status by [`toml_mcp_command`], setup by its CLI).
    pub fn format(self) -> Option<ConfigFormat> {
        match self {
            Self::Codex => None,
            Self::OpenCode => Some(ConfigFormat::OpenCode),
            Self::VsCode => Some(ConfigFormat::VsCode),
            Self::CopilotCli => Some(ConfigFormat::Copilot),
            _ => Some(ConfigFormat::McpServers),
        }
    }

    /// The file that holds our entry (status, setup, reset).
    pub fn config(self) -> PathBuf {
        let home = molecp_platform::paths::home();
        match self {
            Self::ClaudeCode => claude_code_config(),
            Self::ClaudeDesktop => claude_desktop_config(),
            Self::Codex => env_dir("CODEX_HOME")
                .unwrap_or_else(|| home.join(".codex"))
                .join("config.toml"),
            Self::VsCode => molecp_platform::paths::app_settings_root()
                .join("Code")
                .join("User")
                .join("mcp.json"),
            Self::CopilotCli => env_dir("COPILOT_HOME")
                .unwrap_or_else(|| home.join(".copilot"))
                .join("mcp-config.json"),
            Self::Cursor => cursor_config(),
            // current builds read `~/.gemini/config`, earlier ones `~/.gemini/antigravity`
            Self::Antigravity => {
                let current = home.join(".gemini/config/mcp_config.json");
                let former = home.join(".gemini/antigravity/mcp_config.json");
                if !current.exists() && former.exists() {
                    former
                } else {
                    current
                }
            }
            Self::GeminiCli => home.join(".gemini/settings.json"),
            Self::Windsurf => home.join(".codeium/windsurf/mcp_config.json"),
            Self::OpenCode => opencode_config(),
        }
    }

    /// Installed on this computer (or used before: its config folder exists).
    pub fn installed(self) -> bool {
        let home = molecp_platform::paths::home();
        match self {
            Self::ClaudeCode => claude_code_installed(),
            Self::ClaudeDesktop => claude_desktop_installed(),
            Self::Codex => bin_exists("codex") || app_installed("Codex", &[]) || home.join(".codex").is_dir(),
            Self::VsCode => {
                app_installed_with(
                    "Visual Studio Code",
                    &["/usr/bin/code", "/usr/share/code/code", "/snap/bin/code"],
                    &["Programs/Microsoft VS Code/Code.exe"],
                ) || bin_exists("code")
            }
            Self::CopilotCli => bin_exists("copilot") || home.join(".copilot").is_dir(),
            Self::Cursor => cursor_installed(),
            Self::Antigravity => {
                app_installed("Antigravity", &["/usr/bin/antigravity", "/opt/Antigravity/antigravity"])
                    || home.join(".gemini/antigravity").is_dir()
            }
            Self::GeminiCli => bin_exists("gemini"),
            Self::Windsurf => {
                app_installed("Windsurf", &["/usr/bin/windsurf", "/opt/Windsurf/windsurf"])
                    || home.join(".codeium/windsurf").is_dir()
            }
            Self::OpenCode => opencode_installed(),
        }
    }

    /// What the client's config holds for us.
    pub fn entries(self) -> Entries {
        self.entries_at(&self.config())
    }

    /// [`Self::entries`] of a given file (Reset reads the paths it was handed).
    pub fn entries_at(self, path: &Path) -> Entries {
        match self.format() {
            Some(format) => Entries::read_as(path, format),
            None => Entries {
                current: std::fs::read_to_string(path).ok().and_then(|t| toml_mcp_command(&t)),
            },
        }
    }

    /// Claude Code without the hooks counts as outdated: the setup command has to run once more (ADR 0076).
    pub fn status(self, binary: &str) -> Status {
        match self.entries().status(binary) {
            Status::Registered if self == Self::ClaudeCode && !hook_installed() => Status::Outdated,
            status => status,
        }
    }

    /// The command the user runs ([`Setup::Command`] clients): removes an outdated entry first (both CLIs refuse an
    /// existing name).
    pub fn command(self, binary: &str) -> Option<String> {
        let (add, remove) = match self {
            Self::ClaudeCode => return Some(command(binary, &self.entries())),
            Self::Codex => (
                format!("codex mcp add {NAME} -- {} --mcp", shell_quote(binary)),
                format!("codex mcp remove {NAME}"),
            ),
            _ => return None,
        };
        Some(match self.entries().current.as_deref() {
            Some(current) if current != binary => format!("{remove}; {add}"),
            _ => add,
        })
    }

    /// Reset: the command that removes our entry where the app does not edit the file itself.
    pub fn remove_command(self) -> Option<String> {
        match self {
            Self::ClaudeCode => Some(format!("claude mcp remove --scope user {NAME}")),
            Self::Codex => Some(format!("codex mcp remove {NAME}")),
            _ => None,
        }
    }

    /// Our entry as text for adding it by hand (a JSONC file is never rewritten).
    pub fn entry_text(self, binary: &str) -> String {
        let format = self.format().unwrap_or(ConfigFormat::McpServers);
        let entry = json!({format.key(): {NAME: format.entry(binary)}});
        serde_json::to_string_pretty(&entry).unwrap_or_default()
    }

    /// The app may edit this client's file now. Claude Desktop rewrites its file from memory while it runs.
    pub fn busy(self) -> bool {
        self == Self::ClaudeDesktop && claude_desktop_running()
    }
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|d| !d.is_empty()).map(PathBuf::from)
}

/// A CLI in the usual install folders (Homebrew, distro, `~/.local/bin`, npm/bun/volta globals).
fn bin_exists(name: &str) -> bool {
    let home = molecp_platform::paths::home();
    let dirs = [
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
        home.join(".local/bin"),
        home.join(".npm-global/bin"),
        home.join(".bun/bin"),
        home.join(".volta/bin"),
    ];
    // Windows: npm's global wrappers (`%APPDATA%\npm\<name>.cmd`) and the native installers' `~/.local/bin`
    let windows = [
        molecp_platform::paths::app_settings_root()
            .join("npm")
            .join(format!("{name}.cmd")),
        home.join(".local").join("bin").join(format!("{name}.exe")),
    ];
    dirs.iter().any(|d| d.join(name).exists())
        || (molecp_platform::paths::local_app_data().is_some() && windows.iter().any(|p| p.exists()))
}

/// `command` of `[mcp_servers.MoleCP]` in a Codex `config.toml` – a line reader for the status only (no TOML
/// library, ADR 0001; the file is never written, Codex's CLI does that).
pub fn toml_mcp_command(text: &str) -> Option<String> {
    let header = |l: &str| {
        let inner = l.strip_prefix('[')?.strip_suffix(']')?.trim();
        let name = inner.strip_prefix("mcp_servers.")?.trim();
        Some(name.trim_matches('"') == NAME)
    };
    let mut inside = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            inside = header(line) == Some(true);
            continue;
        }
        if !inside {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() == "command" {
            let value = value.trim();
            let text = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .map(|v| v.replace("\\\\", "\\").replace("\\\"", "\""))
                .or_else(|| {
                    value
                        .strip_prefix('\'')
                        .and_then(|v| v.strip_suffix('\''))
                        .map(str::to_owned)
                })?;
            return Some(text);
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn client_table() {
        for c in Client::ALL {
            assert_eq!(Client::from_id(c.id()), Some(c));
        }
        let toml = "[model]\nx = 1\n[mcp_servers.MoleCP]\ncommand = \"/a/molecp-cli\"\nargs = [\"--mcp\"]\n[mcp_servers.other]\ncommand = \"/b\"\n";
        assert_eq!(toml_mcp_command(toml).as_deref(), Some("/a/molecp-cli"));
        assert_eq!(toml_mcp_command("[mcp_servers.other]\ncommand = \"/b\"\n"), None);
        assert_eq!(
            toml_mcp_command("[mcp_servers.\"MoleCP\"]\ncommand = '/c'\n").as_deref(),
            Some("/c")
        );
        let vs = Client::VsCode.entry_text("/x");
        assert!(vs.contains("\"servers\"") && vs.contains("\"stdio\""));
    }

    #[test]
    fn commands_and_link() {
        let none = Entries::default();
        let call = if cfg!(windows) { "& " } else { "" };
        assert_eq!(
            command("/Applications/MoleCP.app/Contents/MacOS/x", &none),
            format!(
                "claude mcp add --scope user MoleCP -- '/Applications/MoleCP.app/Contents/MacOS/x' --mcp; \
                 {call}'/Applications/MoleCP.app/Contents/MacOS/x' --claude-hook add"
            )
        );
        // the shell the copied command is pasted into: POSIX, on Windows `PowerShell` (ADR 0064)
        let quoted = if cfg!(windows) { "'/it''s'" } else { r"'/it'\''s'" };
        assert_eq!(
            command("/it's", &none),
            format!("claude mcp add --scope user MoleCP -- {quoted} --mcp; {call}{quoted} --claude-hook add")
        );
        // app moved: `claude mcp add` refuses an existing name
        let moved = Entries {
            current: Some("/old".into()),
        };
        assert_eq!(
            command("/a", &moved),
            format!(
                "claude mcp remove --scope user MoleCP; claude mcp add --scope user MoleCP -- '/a' --mcp; \
                 {call}'/a' --claude-hook add"
            )
        );
        let fine = Entries {
            current: Some("/a".into()),
        };
        assert_eq!(fine.status("/a"), Status::Registered);
        assert_eq!(
            command("/a", &fine),
            format!("{call}'/a' --claude-hook add"),
            "only the hooks are missing"
        );
        assert_eq!(moved.status("/a"), Status::Outdated);
        assert_eq!(none.status("/a"), Status::Missing);
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        let url = cursor_install_url("/x/y");
        assert!(url.starts_with("cursor://anysphere.cursor-deeplink/mcp/install?name=MoleCP&config="));
        assert!(!url.contains('+'));
    }

    #[test]
    fn claude_desktop_file_edits() {
        let dir = std::env::temp_dir().join(format!("molecp-reg-{}", std::process::id()));
        let path = dir.join("Claude/claude_desktop_config.json");
        assert_eq!(status_in(&path, "/bin/x"), Status::Missing);
        // new file
        add_to_claude_desktop(&path, "/bin/x").unwrap();
        assert_eq!(status_in(&path, "/bin/x"), Status::Registered);
        assert_eq!(status_in(&path, "/bin/other"), Status::Outdated);
        // keeps other keys and servers, writes a backup
        std::fs::write(&path, r#"{"theme":"dark","mcpServers":{"other":{"command":"o"}}}"#).unwrap();
        add_to_claude_desktop(&path, "/bin/y").unwrap();
        let json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(json["theme"], "dark");
        assert_eq!(json["mcpServers"]["other"]["command"], "o");
        assert_eq!(
            json["mcpServers"]["MoleCP"],
            json!({"command": "/bin/y", "args": ["--mcp"]})
        );
        let backup = std::fs::read_to_string(dir.join("Claude/claude_desktop_config.json.bak-molecp")).unwrap();
        assert!(backup.contains("\"theme\":\"dark\""));
        // an unparsable file is never overwritten
        std::fs::write(&path, "{ broken").unwrap();
        assert!(
            add_to_claude_desktop(&path, "/bin/y")
                .unwrap_err()
                .contains("is not valid JSON")
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn claude_hooks_keep_everything_else() {
        let dir = std::env::temp_dir().join(format!("molecp-hook-{}", std::process::id()));
        let path = dir.join(".claude/settings.json");
        assert!(!hook_installed_in(&path));
        assert_eq!(set_hook(&path, false), Ok(false), "nothing to remove, no file created");
        assert!(!path.exists());
        assert_eq!(set_hook(&path, true), Ok(true));
        assert!(hook_installed_in(&path));
        assert_eq!(
            set_hook(&path, true),
            Ok(false),
            "running the command twice changes nothing"
        );
        assert_eq!(set_hook(&path, false), Ok(true));
        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), "{}");

        let mine = json!({"model": "x", "hooks": {
            "Stop": [{"hooks": [{"type": "command", "command": "say done"}]}],
            "PreToolUse": [{"matcher": "Bash", "hooks": []}]}});
        std::fs::write(&path, mine.to_string()).unwrap();
        assert_eq!(set_hook(&path, true), Ok(true));
        let json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(json["hooks"]["Stop"][0], mine["hooks"]["Stop"][0]);
        assert_eq!(json["hooks"]["Stop"][1]["hooks"][0]["tool"], TASK_TOOL);
        assert_eq!(set_hook(&path, false), Ok(true));
        let json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(json, mine);

        for broken in ["{ // mine\n}", "[]", r#"{"hooks": 1}"#, r#"{"hooks": {"Stop": {}}}"#] {
            std::fs::write(&path, broken).unwrap();
            assert!(set_hook(&path, true).is_err(), "{broken}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn opencode_file_edits() {
        let dir = std::env::temp_dir().join(format!("molecp-reg-oc-{}", std::process::id()));
        let path = dir.join("opencode/opencode.json");
        assert_eq!(
            Entries::read_as(&path, ConfigFormat::OpenCode).status("/bin/x"),
            Status::Missing
        );
        add_to_config(&path, "/bin/x", ConfigFormat::OpenCode).unwrap();
        let json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(json["$schema"], "https://opencode.ai/config.json");
        assert_eq!(
            json["mcp"]["MoleCP"],
            json!({"type": "local", "command": ["/bin/x", "--mcp"], "enabled": true})
        );
        assert_eq!(
            Entries::read_as(&path, ConfigFormat::OpenCode).status("/bin/x"),
            Status::Registered
        );
        assert_eq!(
            Entries::read_as(&path, ConfigFormat::OpenCode).status("/bin/y"),
            Status::Outdated
        );
        // keeps other keys and servers
        std::fs::write(
            &path,
            r#"{"model":"a/b","mcp":{"other":{"type":"remote","url":"https://x"}}}"#,
        )
        .unwrap();
        add_to_config(&path, "/bin/y", ConfigFormat::OpenCode).unwrap();
        let json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(json["model"], "a/b");
        assert_eq!(json["mcp"]["other"]["type"], "remote");
        assert!(json.get("$schema").is_none(), "an existing file gets no $schema");
        // removal (Reset) only touches our entry
        assert!(remove_from_config(&path, "/bin/y", ConfigFormat::OpenCode).unwrap());
        let json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(json["mcp"].get("MoleCP").is_none() && json["mcp"].get("other").is_some());
        // JSONC: status readable, never rewritten
        let jsonc = "{\n  // mine\n  \"mcp\": {\"MoleCP\": {\"type\": \"local\", \"command\": [\"/bin/z\", \"--mcp\"],},},\n}\n";
        std::fs::write(&path, jsonc).unwrap();
        assert_eq!(
            Entries::read_as(&path, ConfigFormat::OpenCode).status("/bin/z"),
            Status::Registered
        );
        assert!(
            add_to_config(&path, "/bin/w", ConfigFormat::OpenCode)
                .unwrap_err()
                .contains("by hand")
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), jsonc);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn jsonc() {
        assert_eq!(
            jsonc_to_json(r#"{"a": "//not", /* c */ "b": [1, 2,], } // end"#),
            r#"{"a": "//not",  "b": [1, 2] } "#
        );
        assert_eq!(
            jsonc_to_json(r#"{"q": "x\"//y", "c": 1}"#),
            r#"{"q": "x\"//y", "c": 1}"#
        );
        let text = opencode_entry_text("/a/molecp-cli");
        let json: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["mcp"]["MoleCP"]["command"][1], "--mcp");
    }

    #[test]
    fn reset_removes_only_our_entry() {
        let mut json = serde_json::from_value::<Map<String, Value>>(json!({
            "theme": "dark",
            "mcpServers": {"MoleCP": {"command": "/old/place/molecp-cli", "args": ["--mcp"]}, "other": {"command": "x"}}
        }))
        .unwrap();
        assert!(
            remove_entry(&mut json, "/Applications/MoleCP.app/Contents/MacOS/molecp-cli"),
            "a former location is ours"
        );
        assert_eq!(json["mcpServers"], json!({"other": {"command": "x"}}));
        assert_eq!(json["theme"], "dark");
        let mut foreign = serde_json::from_value::<Map<String, Value>>(
            json!({"mcpServers": {"MoleCP": {"command": "/usr/bin/python3"}}}),
        )
        .unwrap();
        assert!(
            !remove_entry(&mut foreign, "/a/molecp-cli"),
            "a MoleCP entry starting something else is the user's"
        );
        assert!(!remove_entry(&mut Map::new(), "/a/molecp-cli"));
        assert!(is_our_command(
            "/home/u/Applications/MoleCP_0.9.0_amd64.AppImage",
            "/x/molecp-cli"
        ));
        assert!(!is_our_command("/usr/bin/other.AppImage", "/x/molecp-cli"));
    }
}
