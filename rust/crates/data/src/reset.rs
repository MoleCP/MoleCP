//! Reset (ADR 0039): "Clear Cache" removes what the app rebuilds by itself; "Clear Cache & Config" removes everything
//! the app wrote – data, settings, secrets and its entries in other programs' files – so the app can be uninstalled
//! without leftovers. [`plan`] lists what exists (with sizes) for the confirmation dialog and the CLI's `--dry-run`;
//! [`run`] removes exactly those steps. Every entry in a file the app does not own is checked first (marker, our
//! binary, our Include block) – anything else stays. Never touched: `~/.ssh/known_hosts`, mount points and the mount
//! folder, `~/.ssh/config` apart from our Include, a glossary chosen elsewhere, exported files, the app itself.
//! The pure rules are in `molecp_core::reset`.

use std::path::{Path, PathBuf};

use crate::registration::{Client, ConfigFormat, Setup};
use crate::task_hooks::Agent;
use molecp_core::reset::{self as pure, Level};

/// Every path the reset looks at – from the platform for the real run, below a temp home in tests.
#[derive(Debug, Clone)]
pub struct Paths {
    pub data_dir: PathBuf,
    pub config_dir: PathBuf,
    pub ssh_dir: PathBuf,
    /// `connections.conf`, control sockets, terminal scripts (`paths::app_runtime_dir`, ADR 0041).
    pub runtime_dir: PathBuf,
    pub log_dir: PathBuf,
    /// The folder "Clear Cache & Config" removes for the logs (Linux `~/.local/state/molecp`, macOS the log folder).
    pub log_root: PathBuf,
    /// `~/.ssh/molecp` of builds before 2026-11-29.
    pub former_dir: PathBuf,
    pub temp_dir: PathBuf,
    pub webview_dirs: Vec<PathBuf>,
    /// Login item (`LaunchAgent` / XDG autostart); `None` where the OS has none.
    pub autostart: Option<PathBuf>,
    /// Windows: the login item is a registry value (`autostart::registry_entry_exists`), not a file.
    pub autostart_registry: bool,
    /// AppImage desktop entry and its icon (Linux).
    pub desktop_entry: PathBuf,
    pub desktop_icon: PathBuf,
    /// AI clients and the file that holds our entry (`registration::Client` – the one list of clients).
    pub clients: Vec<(Client, PathBuf)>,
    /// The files of the coding agents that may hold our hooks (ADR 0076).
    pub hooks: Vec<(Agent, PathBuf)>,
}

impl Paths {
    pub fn system() -> Self {
        use molecp_platform::paths;
        let linux = cfg!(target_os = "linux");
        Self {
            data_dir: paths::data_dir(),
            config_dir: paths::config_dir(),
            ssh_dir: paths::ssh_dir(),
            runtime_dir: paths::app_runtime_dir(),
            log_dir: paths::log_dir(),
            log_root: {
                let log = paths::log_dir();
                match log.parent() {
                    Some(parent) if log.ends_with("molecp/log") => parent.to_owned(),
                    _ => log,
                }
            },
            former_dir: paths::former_app_ssh_dir(),
            temp_dir: paths::temp_work_dir(),
            webview_dirs: paths::webview_dirs(),
            autostart: molecp_platform::autostart::entry_path().ok(),
            autostart_registry: molecp_platform::autostart::registry_entry_exists(),
            desktop_entry: molecp_platform::desktop::entry_path(),
            desktop_icon: molecp_platform::desktop::icon_path(256),
            clients: Client::ALL.into_iter().map(|c| (c, c.config())).collect(),
            hooks: Agent::ALL.into_iter().map(|a| (a, a.path())).collect(),
        }
        .only_linux_desktop(linux)
    }

    /// The desktop entry exists only for the Linux AppImage – on macOS the path is never looked at.
    fn only_linux_desktop(mut self, linux: bool) -> Self {
        if !linux {
            self.desktop_entry = PathBuf::new();
            self.desktop_icon = PathBuf::new();
        }
        self
    }
}

/// What the plan needs besides the paths.
#[derive(Debug, Clone)]
pub struct Context {
    pub paths: Paths,
    /// This app's `molecp-cli` (an MCP entry is ours when it starts it or a former copy).
    pub cli_binary: String,
    pub own_pid: u32,
    /// The secret store holds the app's item (attributes only – never a prompt).
    pub secrets_exist: bool,
    /// Claude Desktop runs – it rewrites its config from memory, so the entry cannot be removed now.
    pub claude_desktop_running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    /// Clear Cache: rebuilt catalog files of the folder.
    Catalogs(PathBuf),
    /// Clear Cache: `*.log` emptied (running ssh processes keep appending), MCP log day files removed.
    Logs(PathBuf),
    Remove(Vec<PathBuf>),
    Secrets,
    Autostart(PathBuf),
    AutostartRegistry,
    DesktopEntry {
        entry: PathBuf,
        icon: PathBuf,
    },
    SshExport {
        output: PathBuf,
        config: PathBuf,
        conf_d: PathBuf,
    },
    TaskHook(Agent, PathBuf),
    McpEntry(Client, PathBuf, ConfigFormat),
}

/// One line of the confirmation dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub title: String,
    /// Path (`~/…`) or what exactly happens.
    pub detail: String,
    pub bytes: u64,
    action: Action,
}

/// Something the user does themselves (the app never runs it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manual {
    pub title: String,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub level: Level,
    pub steps: Vec<Step>,
    pub manual: Vec<Manual>,
}

/// Result of one step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub title: String,
    pub error: Option<String>,
}

/// What the caller does itself (the app keeps its state consistent; the CLI has no state).
pub struct Hooks<'a> {
    /// Removes the secret store item.
    pub delete_secrets: &'a dyn Fn() -> Result<(), String>,
    /// Clear Cache: the app deletes catalogs through its updater (open views refresh); `None` = remove the files.
    pub clear_catalogs: Option<&'a dyn Fn()>,
    /// Clear Cache: the app clears the MCP log in memory too; `None` = remove the day files.
    pub clear_mcp_log: Option<&'a dyn Fn()>,
}

impl std::fmt::Debug for Hooks<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hooks").finish_non_exhaustive()
    }
}

fn tilde(path: &Path) -> String {
    molecp_platform::paths::tilde(path)
}

/// Size of a file or folder without following symbolic links (a link to a mount point is never entered).
pub fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    std::fs::read_dir(path)
        .map(|entries| entries.filter_map(Result::ok).map(|e| size_of(&e.path())).sum())
        .unwrap_or(0)
}

fn exists(path: &Path) -> bool {
    !path.as_os_str().is_empty() && std::fs::symlink_metadata(path).is_ok()
}

fn names(dir: &Path) -> Vec<(String, PathBuf)> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
                .collect()
        })
        .unwrap_or_default()
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(molecp_platform::fs::resolve(path)).ok()
}

/// What the level removes on this computer now – only things that exist.
pub fn plan(level: Level, ctx: &Context) -> Plan {
    let p = &ctx.paths;
    let mut steps = Vec::new();
    let mut manual = Vec::new();
    match level {
        Level::Cache => cache_steps(ctx, &mut steps),
        Level::All => {
            entry_steps(ctx, &mut steps, &mut manual);
            if ctx.secrets_exist {
                steps.push(Step {
                    title: "Saved passwords, passphrases and PINs".into(),
                    detail: if cfg!(target_os = "macos") {
                        "Keychain items “MoleCP” (master key of secrets.bin, former item)".into()
                    } else {
                        "Secret Service items of MoleCP (master key of secrets.bin, former item)".into()
                    },
                    bytes: 0,
                    action: Action::Secrets,
                });
            }
            let mut folder = |title: &str, paths: Vec<PathBuf>| {
                let paths: Vec<PathBuf> = paths.into_iter().filter(|p| exists(p)).collect();
                if paths.is_empty() {
                    return;
                }
                steps.push(Step {
                    title: title.into(),
                    detail: paths.iter().map(|p| tilde(p)).collect::<Vec<_>>().join(", "),
                    bytes: paths.iter().map(|p| size_of(p)).sum(),
                    action: Action::Remove(paths),
                });
            };
            folder(
                "Connections (with earlier versions), monitor checks, glossary, query history and data catalog",
                vec![p.data_dir.clone()],
            );
            if p.config_dir != p.data_dir {
                folder("Settings", vec![p.config_dir.clone()]);
            }
            folder("Web view data", p.webview_dirs.clone());
            let temp: Vec<PathBuf> = names(&p.temp_dir)
                .into_iter()
                .filter(|(name, _)| name == "molecp-drag" || pure::is_ended_files_folder(name, 0, &|_| false))
                .map(|(_, path)| path)
                .collect();
            folder("Temporary files", temp);
            folder("Logs", vec![p.log_root.clone()]);
            folder("Folder of earlier builds", vec![p.former_dir.clone()]);
            // last: the control sockets of ended masters live here
            folder(
                "SSH config of the app, control sockets and terminal scripts",
                vec![p.runtime_dir.clone()],
            );
        }
    }
    Plan { level, steps, manual }
}

fn cache_steps(ctx: &Context, steps: &mut Vec<Step>) {
    let p = &ctx.paths;
    let catalog_dir = p.data_dir.join("catalog");
    let catalogs: u64 = names(&catalog_dir)
        .iter()
        .filter(|(name, _)| pure::is_rebuilt_catalog(name))
        .map(|(_, path)| size_of(path))
        .sum();
    if catalogs > 0 {
        steps.push(Step {
            title: "Data catalogs and file catalogs (incl. AI summaries)".into(),
            detail: format!("{} – collected again on the next connect / access", tilde(&catalog_dir)),
            bytes: catalogs,
            action: Action::Catalogs(catalog_dir),
        });
    }
    let logs: u64 = names(&p.log_dir)
        .iter()
        .filter(|(name, _)| is_log(name))
        .map(|(_, path)| size_of(path))
        .sum();
    if logs > 0 {
        steps.push(Step {
            title: "Logs (connections, mounts, MCP activity)".into(),
            detail: tilde(&p.log_dir),
            bytes: logs,
            action: Action::Logs(p.log_dir.clone()),
        });
    }
    let leftovers: Vec<PathBuf> = names(&p.data_dir)
        .into_iter()
        .filter(|(name, _)| pure::is_early_leftover(name))
        .map(|(_, path)| path)
        .collect();
    if !leftovers.is_empty() {
        steps.push(Step {
            title: "Leftovers of early builds".into(),
            detail: leftovers.iter().map(|p| tilde(p)).collect::<Vec<_>>().join(", "),
            bytes: leftovers.iter().map(|p| size_of(p)).sum(),
            action: Action::Remove(leftovers),
        });
    }
    let alive = |pid: u32| i32::try_from(pid).is_ok_and(molecp_platform::procs::alive);
    let ended: Vec<PathBuf> = names(&p.temp_dir)
        .into_iter()
        .filter(|(name, _)| pure::is_ended_files_folder(name, ctx.own_pid, &alive))
        .map(|(_, path)| path)
        .collect();
    if !ended.is_empty() {
        steps.push(Step {
            title: "Temporary files of ended runs".into(),
            detail: ended.iter().map(|p| tilde(p)).collect::<Vec<_>>().join(", "),
            bytes: ended.iter().map(|p| size_of(p)).sum(),
            action: Action::Remove(ended),
        });
    }
}

fn is_log(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|e| e == "log") || molecp_catalog::mcp_log::day_of_file(name).is_some()
}

fn entry_steps(ctx: &Context, steps: &mut Vec<Step>, manual: &mut Vec<Manual>) {
    let p = &ctx.paths;
    for (client, path) in &p.clients {
        let entries = client.entries_at(path);
        let Some(command) = entries.current.as_deref() else {
            continue;
        };
        match (client.setup(), client.format()) {
            (Setup::Command, _) | (_, None) => {
                if let Some(remove) = client.remove_command() {
                    manual.push(Manual {
                        title: format!("{} keeps its own list – remove MoleCP there", client.name()),
                        command: remove,
                    });
                }
            }
            (_, Some(format)) => {
                if !crate::registration::is_our_command(command, &ctx.cli_binary) {
                    continue;
                }
                let busy = ctx.claude_desktop_running && *client == Client::ClaudeDesktop;
                steps.push(Step {
                    title: format!("MCP entry in {}", client.name()),
                    detail: if busy {
                        format!("{} – quit Claude Desktop first, it rewrites the file", tilde(path))
                    } else {
                        tilde(path)
                    },
                    bytes: 0,
                    action: Action::McpEntry(*client, path.clone(), format),
                });
            }
        }
    }
    for (agent, path) in p.hooks.iter().filter(|(_, path)| crate::task_hooks::has_entry(path)) {
        steps.push(Step {
            title: format!("Hooks in {}", agent.name()),
            detail: tilde(path),
            bytes: 0,
            action: Action::TaskHook(*agent, path.clone()),
        });
    }
    if let Some(autostart) = p.autostart.as_ref().filter(|a| exists(a)) {
        steps.push(Step {
            title: "Open at login".into(),
            detail: tilde(autostart),
            bytes: 0,
            action: Action::Autostart(autostart.clone()),
        });
    }
    if p.autostart_registry {
        steps.push(Step {
            title: "Open at login".into(),
            detail: format!(
                r"HKCU\{}\{}",
                molecp_platform::autostart::WINDOWS_RUN_KEY,
                molecp_platform::autostart::WINDOWS_RUN_VALUE
            ),
            bytes: 0,
            action: Action::AutostartRegistry,
        });
    }
    if read(&p.desktop_entry).is_some_and(|t| t.contains(molecp_platform::desktop::MARKER)) {
        steps.push(Step {
            title: "Desktop entry and icon of the AppImage".into(),
            detail: format!("{}, {}", tilde(&p.desktop_entry), tilde(&p.desktop_icon)),
            bytes: size_of(&p.desktop_entry) + size_of(&p.desktop_icon),
            action: Action::DesktopEntry {
                entry: p.desktop_entry.clone(),
                icon: p.desktop_icon.clone(),
            },
        });
    }
    let conf_d = p.ssh_dir.join("conf.d");
    let output = conf_d.join("generated-servers.conf");
    let config = p.ssh_dir.join("config");
    let generated = read(&output).is_some_and(|t| pure::is_generated_config(&t));
    let include = read(&config).and_then(|t| pure::remove_added_include(&t)).is_some();
    if generated || include {
        let mut parts = Vec::new();
        if generated {
            parts.push(tilde(&output));
        }
        if include {
            parts.push(format!(
                "the Include in {} (if nothing else is left in conf.d)",
                tilde(&config)
            ));
        }
        steps.push(Step {
            title: "SSH export".into(),
            detail: parts.join(", "),
            bytes: if generated { size_of(&output) } else { 0 },
            action: Action::SshExport { output, config, conf_d },
        });
    }
}

/// Removes the plan's steps in order; a failed step is reported and the rest goes on (nothing is retried on a guess).
pub fn run(plan: &Plan, ctx: &Context, hooks: &Hooks<'_>) -> Vec<Outcome> {
    plan.steps
        .iter()
        .map(|step| Outcome {
            title: step.title.clone(),
            error: execute(&step.action, ctx, hooks).err(),
        })
        .collect()
}

fn remove_path(path: &Path) -> Result<(), String> {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Ok(());
    };
    // remove_dir_all never follows symbolic links – a link inside a folder is removed, not its target
    let result = if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    result.map_err(|e| format!("{}: {e}", tilde(path)))
}

fn execute(action: &Action, ctx: &Context, hooks: &Hooks<'_>) -> Result<(), String> {
    match action {
        Action::Catalogs(dir) => {
            if let Some(clear) = hooks.clear_catalogs {
                clear();
                return Ok(());
            }
            for (name, path) in names(dir) {
                if pure::is_rebuilt_catalog(&name) {
                    remove_path(&path)?;
                }
            }
            Ok(())
        }
        Action::Logs(dir) => {
            let mut mcp_cleared = false;
            for (name, path) in names(dir) {
                if molecp_catalog::mcp_log::day_of_file(&name).is_some() {
                    match hooks.clear_mcp_log {
                        Some(clear) if !mcp_cleared => {
                            clear();
                            mcp_cleared = true;
                        }
                        Some(_) => {}
                        None => remove_path(&path)?,
                    }
                } else if Path::new(&name).extension().is_some_and(|e| e == "log") {
                    // emptied, not removed: a running ssh keeps appending to its file (O_APPEND)
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open(&path)
                        .and_then(|f| f.set_len(0))
                        .map_err(|e| format!("{}: {e}", tilde(&path)))?;
                }
            }
            Ok(())
        }
        Action::Remove(paths) => paths.iter().try_for_each(|p| remove_path(p)),
        Action::Secrets => (hooks.delete_secrets)(),
        Action::Autostart(path) => molecp_platform::autostart::disable_at(path).map_err(|e| e.to_string()),
        Action::AutostartRegistry => molecp_platform::autostart::remove_registry_entry().map_err(|e| e.to_string()),
        Action::DesktopEntry { entry, icon } => {
            if read(entry).is_some_and(|t| t.contains(molecp_platform::desktop::MARKER)) {
                remove_path(entry)?;
                remove_path(icon)?;
            }
            Ok(())
        }
        Action::SshExport { output, config, conf_d } => ssh_export(output, config, conf_d, &ctx.paths.ssh_dir),
        Action::TaskHook(agent, path) => crate::task_hooks::set(*agent, path, "", false).map(|_| ()),
        Action::McpEntry(client, path, format) => {
            if ctx.claude_desktop_running && *client == Client::ClaudeDesktop {
                return Err("Claude Desktop is running – quit it and remove the MoleCP entry in its settings".into());
            }
            crate::registration::remove_from_config(path, &ctx.cli_binary, *format).map(|_| ())
        }
    }
}

/// The SSH export's file (only with its marker) and – once nothing else is left in `conf.d` – the Include block the
/// export added to `~/.ssh/config` (written through a symlink; the previous content is kept as a backup).
fn ssh_export(output: &Path, config: &Path, conf_d: &Path, ssh_dir: &Path) -> Result<(), String> {
    if read(output).is_some_and(|t| pure::is_generated_config(&t)) {
        remove_path(output)?;
    }
    let others = names(conf_d).iter().any(|(name, _)| !name.starts_with('.'));
    if others {
        return Ok(()); // other files still rely on the Include
    }
    let Some(text) = read(config) else { return Ok(()) };
    let Some(without) = pure::remove_added_include(&text) else {
        return Ok(());
    };
    let backup = ssh_dir.join("config.bak-molecp");
    let _ = std::fs::remove_file(&backup);
    molecp_platform::fs::write_private(&backup, text.as_bytes()).map_err(|e| format!("{}: {e}", tilde(&backup)))?;
    molecp_platform::fs::write_private(config, without.as_bytes()).map_err(|e| format!("{}: {e}", tilde(config)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("molecp-reset-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn context(h: &Path) -> Context {
        Context {
            paths: Paths {
                data_dir: h.join("data/molecp"),
                config_dir: h.join("config/molecp"),
                ssh_dir: h.join(".ssh"),
                runtime_dir: h.join("run/molecp"),
                log_dir: h.join("state/molecp/log"),
                log_root: h.join("state/molecp"),
                former_dir: h.join(".ssh/molecp"),
                temp_dir: h.join("tmp"),
                webview_dirs: vec![h.join("data/local.molecp"), h.join("cache/local.molecp")],
                autostart: Some(h.join("config/autostart/molecp.desktop")),
                autostart_registry: false,
                desktop_entry: h.join("data/applications/molecp.desktop"),
                desktop_icon: h.join("data/icons/molecp.png"),
                clients: vec![
                    (
                        Client::ClaudeDesktop,
                        h.join("config/Claude/claude_desktop_config.json"),
                    ),
                    (Client::Cursor, h.join(".cursor/mcp.json")),
                    (Client::OpenCode, h.join("config/opencode/opencode.json")),
                    (Client::ClaudeCode, h.join(".claude.json")),
                    (Client::Codex, h.join(".codex/config.toml")),
                ],
                hooks: vec![
                    (Agent::ClaudeCode, h.join(".claude/settings.json")),
                    (Agent::Codex, h.join(".codex/hooks.json")),
                    (Agent::OpenCode, h.join("config/opencode/plugins/molecp.js")),
                ],
            },
            cli_binary: "/opt/MoleCP/molecp-cli".into(),
            own_pid: 1,
            secrets_exist: true,
            claude_desktop_running: false,
        }
    }

    /// Every file the app writes, plus foreign files next to them that must stay.
    fn populate(h: &Path) {
        write(&h.join("data/molecp/connections.yaml"), "format: molecp-connections\n");
        write(
            &h.join("data/molecp/connection-versions/1766577600123-import.yaml"),
            "format: molecp-connections\n",
        );
        write(&h.join("data/molecp/catalog/db1.json"), "{}");
        write(&h.join("data/molecp/catalog/filecat-files@a.json"), "{}");
        write(&h.join("data/molecp/catalog/mcp-1@common.json"), "{}");
        write(&h.join("data/molecp/servers.yaml"), "old");
        write(&h.join("data/molecp/backup-20261128/settings.json"), "{}");
        write(&h.join("config/molecp/settings.json"), "{}");
        write(&h.join("run/molecp/connections.conf"), "Host a\n");
        write(&h.join(".ssh/molecp/connections.conf"), "Host old\n");
        write(&h.join("state/molecp/log/tunnel-a.log"), "connect\n");
        write(&h.join("state/molecp/log/mcp-2026-11-28.jsonl"), "{}\n");
        write(&h.join("tmp/molecp-files-999999/x"), "x");
        write(&h.join("tmp/other-app/keep"), "x");
        write(&h.join("data/local.molecp/storage/x"), "x");
        write(&h.join("config/autostart/molecp.desktop"), "[Desktop Entry]\n");
        write(
            &h.join("data/applications/molecp.desktop"),
            "[Desktop Entry]\nX-MoleCP-AppImage=true\n",
        );
        write(&h.join("data/icons/molecp.png"), "png");
        write(
            &h.join(".ssh/conf.d/generated-servers.conf"),
            "# ~/.ssh/conf.d/generated-servers.conf\n# Generated by MoleCP on 2026-11-28 – do not edit manually\n",
        );
        write(
            &h.join(".ssh/config"),
            "# Added by MoleCP\nInclude ~/.ssh/conf.d/*.conf\n\nHost mine\n",
        );
        write(&h.join(".ssh/known_hosts"), "host key\n");
        write(
            &h.join("config/Claude/claude_desktop_config.json"),
            r#"{"mcpServers":{"MoleCP":{"command":"/opt/MoleCP/molecp-cli"},"other":{"command":"x"}}}"#,
        );
        write(
            &h.join(".cursor/mcp.json"),
            r#"{"mcpServers":{"MoleCP":{"command":"/usr/bin/python3"}}}"#,
        );
        write(
            &h.join("config/opencode/opencode.json"),
            r#"{"model":"a/b","mcp":{"MoleCP":{"type":"local","command":["/opt/MoleCP/molecp-cli","--mcp"]}}}"#,
        );
        write(
            &h.join(".claude.json"),
            r#"{"mcpServers":{"MoleCP":{"command":"/opt/MoleCP/molecp-cli"}}}"#,
        );
    }

    #[allow(clippy::unnecessary_wraps)] // the hook's signature
    fn no_secrets() -> Result<(), String> {
        Ok(())
    }

    #[test]
    fn clear_cache_keeps_connections_settings_and_tool_caches() {
        let h = home("cache");
        populate(&h);
        let ctx = context(&h);
        let cache = plan(Level::Cache, &ctx);
        let titles: Vec<&str> = cache.steps.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles.len(), 4, "{titles:?}");
        let hooks = Hooks {
            delete_secrets: &no_secrets,
            clear_catalogs: None,
            clear_mcp_log: None,
        };
        assert!(run(&cache, &ctx, &hooks).iter().all(|o| o.error.is_none()));
        assert!(
            !h.join("data/molecp/catalog/db1.json").exists()
                && !h.join("data/molecp/catalog/filecat-files@a.json").exists()
        );
        assert!(
            h.join("data/molecp/catalog/mcp-1@common.json").exists(),
            "tool caches stay"
        );
        assert!(h.join("data/molecp/connections.yaml").exists() && h.join("config/molecp/settings.json").exists());
        assert!(
            h.join("data/molecp/connection-versions/1766577600123-import.yaml")
                .exists(),
            "versions cannot be rebuilt (ADR 0078)"
        );
        assert_eq!(
            std::fs::metadata(h.join("state/molecp/log/tunnel-a.log"))
                .unwrap()
                .len(),
            0,
            "emptied, not removed"
        );
        assert!(!h.join("state/molecp/log/mcp-2026-11-28.jsonl").exists());
        assert!(!h.join("data/molecp/servers.yaml").exists() && !h.join("data/molecp/backup-20261128").exists());
        assert!(!h.join("tmp/molecp-files-999999").exists() && h.join("tmp/other-app/keep").exists());
        assert!(
            h.join(".ssh/conf.d/generated-servers.conf").exists(),
            "entries stay at Clear Cache"
        );
        let _ = std::fs::remove_dir_all(&h);
    }

    #[test]
    fn clear_all_removes_only_what_is_the_apps() {
        let h = home("all");
        populate(&h);
        let ctx = context(&h);
        let all = plan(Level::All, &ctx);
        assert_eq!(all.manual.len(), 1, "Claude Code: the user removes it");
        assert!(
            all.steps.iter().all(|s| s.title != "MCP entry in Grok Build (Cursor)"),
            "Cursor's MoleCP entry starts python"
        );
        let deleted = std::cell::Cell::new(false);
        let secrets = || {
            deleted.set(true);
            Ok(())
        };
        let hooks = Hooks {
            delete_secrets: &secrets,
            clear_catalogs: None,
            clear_mcp_log: None,
        };
        let outcomes = run(&all, &ctx, &hooks);
        assert!(outcomes.iter().all(|o| o.error.is_none()), "{outcomes:?}");
        assert!(deleted.get());
        for gone in [
            "data/molecp",
            "config/molecp",
            ".ssh/molecp",
            "run/molecp",
            "state/molecp",
            "data/local.molecp",
            "tmp/molecp-files-999999",
            "config/autostart/molecp.desktop",
            "data/applications/molecp.desktop",
            "data/icons/molecp.png",
            ".ssh/conf.d/generated-servers.conf",
        ] {
            assert!(!h.join(gone).exists(), "{gone} left");
        }
        assert_eq!(std::fs::read_to_string(h.join(".ssh/config")).unwrap(), "Host mine\n");
        assert!(
            std::fs::read_to_string(h.join(".ssh/config.bak-molecp"))
                .unwrap()
                .contains("Include")
        );
        assert!(h.join(".ssh/known_hosts").exists() && h.join("tmp/other-app/keep").exists());
        let claude = std::fs::read_to_string(h.join("config/Claude/claude_desktop_config.json")).unwrap();
        assert!(!claude.contains("MoleCP") && claude.contains("other"));
        let opencode = std::fs::read_to_string(h.join("config/opencode/opencode.json")).unwrap();
        assert!(!opencode.contains("MoleCP") && opencode.contains("a/b"), "{opencode}");
        assert!(
            std::fs::read_to_string(h.join(".cursor/mcp.json"))
                .unwrap()
                .contains("MoleCP"),
            "foreign entry stays"
        );
        let again = plan(Level::All, &ctx);
        assert!(
            again.steps.iter().all(|s| s.title.starts_with("Saved")),
            "only the secret item is listed again: {again:?}"
        );
        let _ = std::fs::remove_dir_all(&h);
    }

    #[test]
    fn foreign_files_with_our_names_stay() {
        let h = home("foreign");
        write(&h.join(".ssh/conf.d/generated-servers.conf"), "Host mine\n");
        write(&h.join(".ssh/conf.d/work.conf"), "Host work\n");
        write(
            &h.join(".ssh/config"),
            "# Added by MoleCP\nInclude ~/.ssh/conf.d/*.conf\n\nHost a\n",
        );
        write(
            &h.join("data/applications/molecp.desktop"),
            "[Desktop Entry]\nName=Mine\n",
        );
        let mut ctx = context(&h);
        ctx.secrets_exist = false;
        let all = plan(Level::All, &ctx);
        let hooks = Hooks {
            delete_secrets: &no_secrets,
            clear_catalogs: None,
            clear_mcp_log: None,
        };
        run(&all, &ctx, &hooks);
        assert!(
            h.join(".ssh/conf.d/generated-servers.conf").exists(),
            "no marker – the user's file"
        );
        assert!(
            std::fs::read_to_string(h.join(".ssh/config"))
                .unwrap()
                .contains("Include"),
            "conf.d still has other files"
        );
        assert!(
            h.join("data/applications/molecp.desktop").exists(),
            "no marker – not the app's entry"
        );
        let _ = std::fs::remove_dir_all(&h);
    }
}
