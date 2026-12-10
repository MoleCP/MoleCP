//! "Copy Diagnostics": one text a user pastes into a chat or ticket instead of screenshots –
//! versions, setup (FUSE variant, ssh agents, security key), settings, connection states and the recent logs of
//! everything that is not idle. Contains host and user names, never passwords, passphrases or PINs (they are in no
//! log; the secret store only as "saved" / entry count, read without a prompt).

use std::path::Path;
use std::time::Duration;

use molecp_engine::Snapshot;
use molecp_engine::mounts::MountStatus;
use molecp_engine::sessions::SessionStatus;
use molecp_engine::tunnels::TunnelStatus;
use molecp_platform::mounts::{ToolCommand, ToolOutcome, run_with_timeout};

use crate::core::AppCore;

const LOG_LINES: usize = 60;

fn on_off(v: bool) -> &'static str {
    if v { "on" } else { "off" }
}

fn describe_tunnel(s: &TunnelStatus) -> String {
    match s {
        TunnelStatus::Idle => "disconnected".into(),
        TunnelStatus::Queued => "queued".into(),
        TunnelStatus::WaitingForKey => "waiting for the security key".into(),
        TunnelStatus::Connecting { phase } => format!("connecting ({phase})"),
        TunnelStatus::Connected => "connected".into(),
        TunnelStatus::Failed { message, .. } => format!("failed ({message})"),
    }
}

fn describe_mount(s: &MountStatus) -> String {
    match s {
        MountStatus::Unmounted => "unmounted".into(),
        MountStatus::WaitingForKey => "waiting for the security key".into(),
        MountStatus::Mounting { phase } | MountStatus::Unmounting { phase } => format!("busy ({phase})"),
        MountStatus::Mounted => "mounted".into(),
        MountStatus::Failed { message, .. } => format!("failed ({message})"),
    }
}

fn describe_session(s: &SessionStatus) -> String {
    match s {
        SessionStatus::Idle => "idle".into(),
        SessionStatus::WaitingForKey => "waiting for the security key".into(),
        SessionStatus::Connecting { phase } => format!("connecting ({phase})"),
        SessionStatus::Ready => "ready".into(),
        SessionStatus::Failed { message, .. } => format!("failed ({message})"),
    }
}

/// Output (stdout + stderr) of a short tool, "" on timeout / start failure.
fn command(program: &str, args: &[&str]) -> String {
    let run = run_with_timeout(
        &ToolCommand {
            program: program.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        },
        Duration::from_secs(5),
    );
    match run.outcome {
        ToolOutcome::Exited(_) | ToolOutcome::Signaled => run.output.trim().to_owned(),
        ToolOutcome::TimedOut | ToolOutcome::NotStarted(_) => String::new(),
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("")
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// The last `LOG_LINES` lines of a log.
fn tail(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.split('\n').collect();
    lines[lines.len().saturating_sub(LOG_LINES)..].to_vec()
}

fn setup(core: &AppCore, lines: &mut Vec<String>) {
    let settings = core.settings();
    let catalog = core.catalog();
    let view = molecp_engine::servers::View::new(&catalog, &settings);
    let identity = view.identity_file().unwrap_or_else(|| "(none)".into());
    let is_sk = (core.engine.config().is_security_key)(&identity);
    let saved = core.auth.has_saved_secrets();
    let entries = if core.auth.is_loaded() {
        core.auth
            .saved_accounts(str::to_owned)
            .map(|a| format!(" ({} entries)", a.len()))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let connections_file = catalog
        .path
        .as_deref()
        .map_or_else(|| "–".into(), molecp_platform::paths::tilde);
    let load_error = catalog
        .load_error
        .as_ref()
        .map(|e| format!(", error: {e}"))
        .unwrap_or_default();
    let lock = if settings.secret_lock_enabled {
        format!("{} min", settings.secret_lock_minutes)
    } else {
        "off".into()
    };
    lines.extend([
        String::new(),
        "== Setup".into(),
        format!(
            "default user: {}",
            if view.user().is_empty() {
                "(none – local user name)".to_owned()
            } else {
                view.user()
            }
        ),
        format!(
            "default IdentityFile: {identity}{}",
            if is_sk { " (security key)" } else { "" }
        ),
        format!(
            "identities: {}, assigned to {} servers",
            settings.ssh_identities.len(),
            settings.identity_assignments.len()
        ),
        format!(
            "security key plugged in: {}",
            if core.engine.security_key_present() {
                "yes"
            } else {
                "no"
            }
        ),
        format!(
            "connections.yaml: {connections_file} – {} connections, {} with SSH{load_error}",
            catalog.file.connections.len(),
            catalog.servers.len()
        ),
        format!(
            "Include in ~/.ssh/config: {}",
            if core.engine.ssh_state().include_present {
                "yes"
            } else {
                "no"
            }
        ),
        format!(
            "settings: reconnect after network change {}, notify on drop {}, auto-reconnect {}, auto-remount {} \
             ({} attempts, {}s apart), key watch {} (disconnect {}, lock {}), auto-fill {}, lock after {lock}, \
             menu bar {}, MCP {}",
            on_off(settings.reconnect_on_network_change),
            on_off(settings.notify_tunnel_drop),
            on_off(settings.auto_reconnect_tunnels),
            on_off(settings.auto_remount),
            settings.remount_attempts,
            settings.remount_pause_seconds,
            on_off(settings.key_removal_watch),
            on_off(settings.key_removal_disconnect),
            on_off(settings.key_removal_lock),
            on_off(settings.askpass_auto_fill),
            on_off(settings.menu_bar_enabled),
            on_off(settings.mcp_enabled),
        ),
        // ADR 0059: the mode only (attributes of the store item, never a value or a prompt)
        format!(
            "unlock with: {}{}",
            match core.sealed.mode() {
                molecp_auth::UnlockMode::Keychain => "keychain only",
                molecp_auth::UnlockMode::KeychainOrPassword => "keychain or unlock password",
                molecp_auth::UnlockMode::Password => "unlock password only",
            },
            if core.auth.needs_password() {
                " (locked, password needed)"
            } else {
                ""
            }
        ),
        format!(
            "secret store: {}{entries}, unlocked now: {}{}{}",
            if saved { "entries saved" } else { "nothing saved" },
            if core.auth.is_unlocked() { "yes" } else { "no" },
            if core.auth.is_memory_only() {
                " (no secret store – memory only)"
            } else {
                ""
            },
            molecp_platform::secrets::store_provider().map_or(String::new(), |p| format!(", provider: {p}")),
        ),
        format!(
            "database logins: {}, servers with a login: {}",
            settings.database_logins.len(),
            settings.database_login_assignments.len()
        ),
    ]);
}

/// States of everything that is not idle, plus the logs to append.
fn connections(core: &AppCore, snapshot: &Snapshot, lines: &mut Vec<String>) -> Vec<(String, String)> {
    let catalog = core.catalog();
    let mut states = Vec::new();
    let mut logs = Vec::new();
    for server in catalog.selectable() {
        let Some(status) = snapshot.servers.iter().find(|s| s.id == server.id) else {
            continue;
        };
        let sftp_alias = server.sftp.as_ref().map(|_| server.sftp_alias());
        let sessions: Vec<_> = snapshot
            .sessions
            .iter()
            .filter(|s| s.alias == server.id || Some(&s.alias) == sftp_alias.as_ref())
            .collect();
        let mount = status.mount.as_ref().filter(|m| **m != MountStatus::Unmounted);
        let tunnel = (status.tunnel != TunnelStatus::Idle).then_some(&status.tunnel);
        let browser = status.browser.as_ref().or(status.sftp_browser.as_ref());
        if tunnel.is_none() && mount.is_none() && sessions.is_empty() && status.upload.is_none() && browser.is_none() {
            continue;
        }
        let mut parts = Vec::new();
        if let Some(t) = tunnel {
            parts.push(format!("tunnel {}", describe_tunnel(t)));
        }
        if let Some(m) = mount {
            parts.push(format!("mount {}", describe_mount(m)));
        }
        for s in &sessions {
            parts.push(format!("terminal {} {}", s.alias, describe_session(&s.status)));
        }
        if let Some(u) = &status.upload {
            parts.push(format!("upload {}", super::overview::upload_view(u).message));
        }
        if let Some(b) = browser {
            parts.push(format!("file browser {}", super::overview::browser_state_name(b)));
        }
        states.push(format!("{}: {}", server.id, parts.join(" · ")));
        if tunnel.is_some() || !sessions.is_empty() {
            logs.push((
                format!("tunnel/terminal {}", server.id),
                core.engine.log_text(&server.id, false),
            ));
        }
        if mount.is_some() || status.upload.is_some() {
            logs.push((format!("mount {}", server.id), core.engine.log_text(&server.id, true)));
        }
        if browser.is_some()
            && let Some(log) = core.engine.browse_log_text(&server.id)
        {
            logs.push((format!("file browser {}", server.id), log));
        }
    }
    lines.extend([String::new(), "== Connections".into()]);
    if states.is_empty() {
        lines.push("nothing connected".into());
    } else {
        lines.extend(states);
    }
    logs
}

fn system(core: &AppCore, lines: &mut Vec<String>) {
    let settings = core.settings();
    lines.extend([String::new(), "== System".into()]);
    let arch = command("/usr/bin/uname", &["-m"]);
    if cfg!(target_os = "macos") {
        lines.push(format!(
            "macOS {} · {arch}",
            command("/usr/bin/sw_vers", &["-productVersion"])
        ));
    } else {
        let os = std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|t| {
                t.lines()
                    .find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_owned()))
            })
            .unwrap_or_else(|| std::env::consts::OS.to_owned());
        lines.push(format!("{os} · {arch}"));
    }
    let ssh = core.engine.config().tools.ssh.to_string_lossy().into_owned();
    let sshfs = molecp_engine::config::Tools::sshfs(&settings.sshfs_path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tools = [
        ("ssh", ssh, "-V"),
        ("sshfs", sshfs, "--version"),
        ("mysql", settings.mysql_path.trim().to_owned(), "--version"),
        ("psql", settings.psql_path.trim().to_owned(), "--version"),
    ];
    for (name, path, arg) in tools {
        let path = molecp_platform::paths::expand_tilde(&path);
        if path.as_os_str().is_empty() || !is_executable(&path) {
            let shown = if path.as_os_str().is_empty() {
                "no path".into()
            } else {
                path.display().to_string()
            };
            lines.push(format!("{name}: not found ({shown})"));
            continue;
        }
        let out = command(&path.to_string_lossy(), &[arg]);
        lines.push(format!("{name}: {} – {}", path.display(), first_line(&out)));
    }
    if cfg!(target_os = "macos") {
        let fuse: Vec<&str> = [
            ("FUSE-T", "/Library/Application Support/fuse-t"),
            ("macFUSE", "/Library/Filesystems/macfuse.fs"),
        ]
        .into_iter()
        .filter(|(_, p)| Path::new(p).exists())
        .map(|(n, _)| n)
        .collect();
        lines.push(format!(
            "FUSE: {}",
            if fuse.is_empty() {
                "none".into()
            } else {
                fuse.join(" + ")
            }
        ));
    }
    let processes = molecp_platform::procs::list_processes().unwrap_or_default();
    let mut agents: Vec<&str> = processes
        .iter()
        .filter_map(molecp_platform::procs::ProcessEntry::program_name)
        .filter(|n| ["ssh-agent", "gpg-agent", "1Password", "Secretive", "SecretAgent"].contains(n))
        .collect();
    agents.sort_unstable();
    agents.dedup();
    lines.push(format!(
        "agents running: {}",
        if agents.is_empty() {
            "none".into()
        } else {
            agents.join(", ")
        }
    ));
    // only option names that change how ssh logs in, no hosts
    let config = std::fs::read_to_string(molecp_platform::paths::ssh_dir().join("config")).unwrap_or_default();
    let relevant: Vec<&str> = config
        .lines()
        .map(str::trim)
        .filter(|l| {
            let l = l.to_lowercase();
            ["identityagent", "include", "usekeychain", "addkeystoagent", "match"]
                .iter()
                .any(|p| l.starts_with(p))
        })
        .collect();
    lines.push(format!(
        "~/.ssh/config: {}",
        if relevant.is_empty() {
            "no IdentityAgent/Include/UseKeychain lines".into()
        } else {
            relevant.join(" | ")
        }
    ));
    let app_dir = core.engine.config().paths.dir.to_string_lossy().into_owned();
    let other_ssh = processes
        .iter()
        .filter(|p| p.program_name() == Some("ssh") && !p.argv.iter().any(|a| a.contains(&app_dir)))
        .count();
    lines.push(format!("ssh processes outside the app: {other_ssh}"));
}

/// The full text (runs short tools with timeouts – call off the main thread).
pub fn collect(core: &AppCore) -> String {
    let now = molecp_platform::time::local_timestamp(molecp_platform::time::unix_now());
    let mut lines = vec![
        format!("MoleCP – diagnostics {now}"),
        format!(
            "Version {}{} (Rust/Tauri, {})",
            crate::commands::display_version(),
            Some(env!("MOLECP_BUILD_TIME"))
                .filter(|t| !t.is_empty())
                .map(|t| format!(", build {t}"))
                .unwrap_or_default(),
            std::env::consts::OS
        ),
    ];
    setup(core, &mut lines);
    let snapshot = core.engine.snapshot();
    let logs = connections(core, &snapshot, &mut lines);
    system(core, &mut lines);
    for (title, log) in logs {
        let tail = tail(&log);
        lines.push(String::new());
        lines.push(format!("== Log {title} (last {} lines)", tail.len()));
        lines.extend(tail.into_iter().map(str::to_owned));
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_keeps_the_last_lines() {
        let log = (0..100).map(|i| format!("l{i}")).collect::<Vec<_>>().join("\n");
        let t = tail(&log);
        assert_eq!(t.len(), LOG_LINES);
        assert_eq!((t[0], t[LOG_LINES - 1]), ("l40", "l99"));
        assert_eq!(tail("a"), ["a"]);
    }
}
