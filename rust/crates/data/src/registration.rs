//! Setting up the MCP mode in the AI clients (ADR 0015 + addenda):
//! - Claude Code: the command `claude mcp add --scope user MoleCP -- '<binary>' --mcp` that the user copies and
//!   runs (the app does not run it); status from `~/.claude.json` (user-scope MCP servers live at its top level).
//! - Cursor: its install link (Cursor asks to confirm and writes `~/.cursor/mcp.json` itself); status from that file.
//! - Claude Desktop: no CLI and no install link – the app edits its config file itself, only on the user's click and
//!   only while Claude Desktop is not running (it rewrites the file from memory while it runs, Addendum 3). Every
//!   other key is kept, an unparsable file is never overwritten, the previous content is kept as a backup.
//!
//! "Registered" means the entry's `command` is the current binary; another path is "outdated" (app moved) – setting
//! up replaces it.

use std::path::{Path, PathBuf};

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

/// What a client's config file holds for this app.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entries {
    /// `command` of the entry named [`NAME`] (empty when the entry has none).
    pub current: Option<String>,
}

impl Entries {
    /// Reads a config file with `mcpServers` at the top level (a missing or unreadable file has no entries).
    pub fn read(path: &Path) -> Self {
        let servers = std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .and_then(|json| json.get("mcpServers").cloned());
        let entry = servers.as_ref().and_then(|s| s.get(NAME)).filter(|e| e.is_object());
        Self {
            current: entry.map(|e| e.get("command").and_then(Value::as_str).unwrap_or_default().to_owned()),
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

/// Global Cursor MCP servers.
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

pub fn cursor_installed() -> bool {
    app_installed(
        "Cursor",
        &["/usr/bin/cursor", "/opt/Cursor/cursor", "/usr/share/cursor/cursor"],
    )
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

fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Cursor's install link: `config` = base64 of `{"command": binary, "args": ["--mcp"]}`. `+` is percent-encoded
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
    let Some(Value::Object(servers)) = json.get_mut("mcpServers") else {
        return false;
    };
    let ours = servers
        .get(NAME)
        .and_then(|e| e.get("command"))
        .and_then(Value::as_str)
        .is_some_and(|command| is_our_command(command, binary));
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
pub fn remove_from_config(path: &Path, binary: &str) -> Result<bool, String> {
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
    if !remove_entry(&mut json, binary) {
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
    let file_name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut json = Map::new();
    match std::fs::read(path) {
        Ok(data) if !data.is_empty() => {
            let Ok(Value::Object(parsed)) = serde_json::from_slice::<Value>(&data) else {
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
    let mut servers = match json.remove("mcpServers") {
        Some(Value::Object(servers)) => servers,
        _ => Map::new(),
    };
    servers.insert(NAME.to_owned(), json!({"command": binary, "args": ["--mcp"]}));
    json.insert("mcpServers".to_owned(), Value::Object(servers));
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
