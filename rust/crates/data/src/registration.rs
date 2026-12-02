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
//! "Registered" means the entry's `command` is the current binary; another path is "outdated" (app moved) – setting
//! up replaces it.

use std::path::{Path, PathBuf};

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

/// `'…'` for a POSIX shell (a `'` inside becomes `'\''`).
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// How a client's config file lists MCP servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFormat {
    /// `{"mcpServers": {"MoleCP": {"command": "<binary>", "args": ["--mcp"]}}}` – Claude Code, Claude Desktop, Cursor.
    McpServers,
    /// `{"mcp": {"MoleCP": {"type": "local", "command": ["<binary>", "--mcp"], "enabled": true}}}` – OpenCode.
    OpenCode,
}

impl ConfigFormat {
    fn key(self) -> &'static str {
        match self {
            Self::McpServers => "mcpServers",
            Self::OpenCode => "mcp",
        }
    }

    fn entry(self, binary: &str) -> Value {
        match self {
            Self::McpServers => json!({"command": binary, "args": ["--mcp"]}),
            Self::OpenCode => json!({"type": "local", "command": [binary, "--mcp"], "enabled": true}),
        }
    }

    /// The program an entry starts (empty when the entry has none).
    fn program(self, entry: &Value) -> String {
        let command = entry.get("command");
        match self {
            Self::McpServers => command.and_then(Value::as_str),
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

    /// Reads a config file of the given format. OpenCode's JSONC (comments, trailing commas) is read leniently – only
    /// for the status, never to write it back.
    pub fn read_as(path: &Path, format: ConfigFormat) -> Self {
        let json = std::fs::read(path).ok().and_then(|data| match format {
            ConfigFormat::McpServers => serde_json::from_slice::<Value>(&data).ok(),
            ConfigFormat::OpenCode => {
                serde_json::from_str::<Value>(&jsonc_to_json(&String::from_utf8_lossy(&data))).ok()
            }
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
/// then adds it.
pub fn command(binary: &str, entries: &Entries) -> String {
    let add = format!("claude mcp add --scope user {NAME} -- {} --mcp", shell_quote(binary));
    match entries.current.as_deref() {
        Some(command) if command != binary => format!("claude mcp remove --scope user {NAME}; {add}"),
        _ => add,
    }
}

pub fn claude_code_config() -> PathBuf {
    molecp_platform::paths::home().join(".claude.json")
}

/// Global MCP servers of Grok Build (Cursor). The rename (2026-11-30) kept Cursor's folder `~/.cursor`.
pub fn cursor_config() -> PathBuf {
    molecp_platform::paths::home().join(".cursor/mcp.json")
}

/// Claude Desktop's config file (macOS `~/Library/Application Support/Claude`, Linux `$XDG_CONFIG_HOME/Claude`).
pub fn claude_desktop_config() -> PathBuf {
    let home = molecp_platform::paths::home();
    if std::env::consts::OS == "macos" {
        home.join("Library/Application Support/Claude/claude_desktop_config.json")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|d| !d.is_empty())
            .map_or_else(|| home.join(".config"), PathBuf::from)
            .join("Claude/claude_desktop_config.json")
    }
}

fn app_installed(name: &str, linux_binaries: &[&str]) -> bool {
    let home = molecp_platform::paths::home();
    let mut candidates = vec![
        PathBuf::from(format!("/Applications/{name}.app")),
        home.join(format!("Applications/{name}.app")),
    ];
    candidates.extend(linux_binaries.iter().map(PathBuf::from));
    candidates.iter().any(|p| p.exists())
}

/// Cursor was renamed Grok Build on 2026-11-30; installs may still carry the former bundle name, so both count.
pub fn cursor_installed() -> bool {
    app_installed(
        "Cursor",
        &["/usr/bin/cursor", "/opt/Cursor/cursor", "/usr/share/cursor/cursor"],
    ) || app_installed("Grok Build", &[])
}

pub fn claude_desktop_installed() -> bool {
    app_installed("Claude", &["/usr/bin/claude-desktop", "/opt/Claude/claude-desktop"])
}

/// Claude Desktop runs (its main executable `…/Claude.app/Contents/MacOS/Claude`, Linux `claude-desktop`).
pub fn claude_desktop_running() -> bool {
    molecp_platform::procs::list_processes().is_ok_and(|list| {
        list.iter().any(|p| {
            p.argv
                .first()
                .is_some_and(|a| a.ends_with("/Claude.app/Contents/MacOS/Claude"))
                || p.program_name() == Some("claude-desktop")
        })
    })
}

/// Status of our entry in a config file with `mcpServers` at the top level.
pub fn status_in(path: &Path, binary: &str) -> Status {
    Entries::read(path).status(binary)
}

/// Status of our entry in OpenCode's global config.
pub fn opencode_status(binary: &str) -> Status {
    Entries::read_as(&opencode_config(), ConfigFormat::OpenCode).status(binary)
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
/// Settings → MCP to add MoleCP by hand where it has no one-click setup.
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
    command == binary || name == "molecp-cli" || (name.starts_with("molecp") && name.ends_with(".appimage"))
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

/// Adds (or replaces) our entry in OpenCode's global config, keeping everything else. A file with comments or
/// trailing commas is refused (rewriting it would drop the comments) – the user adds [`opencode_entry_text`] by hand.
pub fn add_to_opencode(binary: &str) -> Result<(), String> {
    add_to_config(&opencode_config(), binary, ConfigFormat::OpenCode)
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
                if format == ConfigFormat::OpenCode {
                    return Err(format!(
                        "{file_name} has comments or is not plain JSON – add the entry by hand (shown below)"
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn commands_and_link() {
        let none = Entries::default();
        assert_eq!(
            command("/Applications/MoleCP.app/Contents/MacOS/x", &none),
            "claude mcp add --scope user MoleCP -- '/Applications/MoleCP.app/Contents/MacOS/x' --mcp"
        );
        assert_eq!(
            command("/it's", &none),
            r"claude mcp add --scope user MoleCP -- '/it'\''s' --mcp"
        );
        // app moved: `claude mcp add` refuses an existing name
        let moved = Entries {
            current: Some("/old".into()),
        };
        assert_eq!(
            command("/a", &moved),
            "claude mcp remove --scope user MoleCP; claude mcp add --scope user MoleCP -- '/a' --mcp"
        );
        let fine = Entries {
            current: Some("/a".into()),
        };
        assert_eq!(fine.status("/a"), Status::Registered);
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
