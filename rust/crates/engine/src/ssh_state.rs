//! SSH setup state (`Include` present, foreign `Host` patterns – read only), the key list of `~/.ssh` (on request,
//! ADR 0055) and the
//! combined log texts of the log window.

use std::path::{Path, PathBuf};

use molecp_core::ssh_config::{ConfigFiles, SshConfig, path_glob_match};
use serde::Serialize;

use crate::engine::Engine;
use crate::servers::glob_match;

/// A `Host` pattern defined outside the generated file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostPattern {
    pub pattern: String,
    pub file: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshState {
    /// `~/.ssh/config` includes the generated file (global `Include` before the first `Host`/`Match`)
    pub include_present: bool,
    pub foreign_patterns: Vec<HostPattern>,
}

/// Private keys in `dir`: files with a matching `.pub` next to them, sorted. Only names – called only on the user's
/// click (ADR 0055), never while a window or payload loads.
pub fn private_keys(dir: &Path) -> Vec<String> {
    let names: Vec<String> = std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .filter_map(|e| e.file_name().to_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let mut keys: Vec<String> = names
        .iter()
        .filter(|n| Path::new(n).extension().is_none_or(|e| e != "pub") && names.contains(&format!("{n}.pub")))
        .cloned()
        .collect();
    keys.sort();
    keys.into_iter().map(|k| format!("~/.ssh/{k}")).collect()
}

/// True when a global `Include` (before the first `Host`/`Match` line) matches `file`. Relative include paths are
/// relative to `ssh_dir`, like ssh does.
pub fn include_covers(file: &Path, config_text: &str, home: &Path, ssh_dir: &Path) -> bool {
    let target = molecp_platform::paths::slashes(&file.to_string_lossy());
    // ssh's own word rules (quotes, `=`) – a quoted Windows path with a space ("C:/Users/Max Mustermann/…") is one
    // argument
    for raw in config_text.lines() {
        let Some(Ok((keyword, args))) = molecp_core::ssh_config::tokenize(raw) else {
            continue;
        };
        if keyword == "host" || keyword == "match" {
            return false;
        }
        if keyword != "include" {
            continue;
        }
        for arg in &args {
            let arg = arg.as_str();
            let pattern = if let Some(rest) = arg.strip_prefix("~/") {
                home.join(rest).to_string_lossy().into_owned()
            } else if Path::new(arg).is_absolute() || arg.starts_with('/') {
                arg.to_owned()
            } else {
                ssh_dir.join(arg).to_string_lossy().into_owned()
            };
            if glob_match(&molecp_platform::paths::slashes(&pattern), &target) {
                return true;
            }
        }
    }
    false
}

/// `Host` patterns (no negations, not `*`) of every file the user's config reads – except `skip` (our own export
/// file, which the `Include` usually covers too).
pub fn foreign_patterns(config: &SshConfig, skip: &str, tilde: impl Fn(&str) -> String) -> Vec<HostPattern> {
    config
        .hosts
        .iter()
        .filter(|h| h.file != skip)
        .flat_map(|h| {
            h.patterns
                .iter()
                .filter(|p| !p.starts_with('!') && p.as_str() != "*")
                .map(|p| HostPattern {
                    pattern: p.clone(),
                    file: tilde(&h.file),
                })
        })
        .collect()
}

/// The user's files for [`molecp_core::ssh_config::read`]: links followed, globs expanded segment by segment like
/// `glob(3)` (`*` does not match a leading dot).
#[derive(Debug)]
pub struct UserConfigFiles;

impl ConfigFiles for UserConfigFiles {
    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(molecp_platform::fs::resolve(Path::new(path))).ok()
    }

    fn glob(&self, pattern: &str) -> Vec<String> {
        let mut current = vec![PathBuf::from("/")];
        for segment in pattern.split('/').filter(|s| !s.is_empty()) {
            let mut next = Vec::new();
            for dir in &current {
                if !segment.contains(['*', '?']) {
                    next.push(dir.join(segment));
                    continue;
                }
                let Ok(entries) = std::fs::read_dir(dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                        continue;
                    };
                    if (!name.starts_with('.') || segment.starts_with('.')) && path_glob_match(segment, &name) {
                        next.push(dir.join(name));
                    }
                }
            }
            current = next;
        }
        current
            .into_iter()
            .filter(|p| p.is_file())
            .filter_map(|p| p.to_str().map(str::to_owned))
            .collect()
    }
}

impl Engine {
    /// Reads the user's ssh setup (read only) for the SSH export: Include of the generated file, foreign Host patterns
    /// of the config and every file it includes (`molecp_core::ssh_config`).
    pub fn ssh_state(&self) -> SshState {
        let home = molecp_platform::paths::home();
        let ssh_dir = molecp_platform::paths::ssh_dir();
        let output = molecp_platform::paths::generated_config();
        let config = ssh_dir.join("config");
        let config_text = std::fs::read_to_string(molecp_platform::fs::resolve(&config)).unwrap_or_default();
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let read = molecp_core::ssh_config::read(&text(&config), &text(&home), &text(&ssh_dir), &UserConfigFiles);
        let foreign_patterns = foreign_patterns(&read, &text(&output), |f| molecp_platform::paths::tilde(Path::new(f)));
        SshState {
            include_present: include_covers(&output, &config_text, &home, &ssh_dir),
            foreign_patterns,
        }
    }

    /// Log window text: tunnel (`connection`) or mount (`mount`) log plus the master's log (and uploads for mounts).
    pub fn log_text(&self, id: &str, mount: bool) -> String {
        let (main, master) = if mount {
            (self.mount_log(id), self.lock().mounts.master_of(id))
        } else {
            (self.tunnel_log(id), None)
        };
        let session = if mount {
            master.as_deref().and_then(|m| self.session_log(m))
        } else {
            self.session_log(id)
        };
        let upload = if mount { self.upload_log(id) } else { None };
        let mut parts = Vec::new();
        if let Some(main) = main {
            parts.push(format!("=== {} ===\n{main}", if mount { "Mount" } else { "Tunnel" }));
        }
        if let Some(session) = session.filter(|s| !s.is_empty()) {
            let title = if mount {
                format!("=== Login (shared connection {}) ===", master.unwrap_or_default())
            } else {
                "=== Terminal connection ===".to_owned()
            };
            parts.push(format!("{title}\n{session}"));
        }
        if let Some(upload) = upload {
            parts.push(format!("=== Upload ===\n{upload}"));
        }
        if parts.is_empty() {
            "No log yet.".to_owned()
        } else {
            parts.join("\n\n")
        }
    }

    /// The file browser's ssh log of a server.
    pub fn browse_log_text(&self, id: &str) -> Option<String> {
        let text = crate::process::read_text(&self.cfg.paths.browse_log(id));
        (!text.is_empty()).then_some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows (ADR 0064): the OS gives `\\`, the config line `/` – both mean the same folder.
    #[cfg(windows)]
    #[test]
    fn include_covers_windows_paths() {
        let home = Path::new(r"C:\Users\Max Mustermann");
        let ssh = home.join(".ssh");
        let file = ssh.join("conf.d").join("generated-servers.conf");
        assert!(include_covers(&file, "Include ~/.ssh/conf.d/*.conf", home, &ssh));
        assert!(include_covers(&file, "Include conf.d/*.conf", home, &ssh));
        assert!(include_covers(
            &file,
            r#"Include "C:/Users/Max Mustermann/.ssh/conf.d/*.conf""#,
            home,
            &ssh
        ));
        assert!(!include_covers(&file, "Include ~/.ssh/other/*.conf", home, &ssh));
    }

    #[test]
    fn include_and_patterns() {
        let home = Path::new("/h");
        let ssh = Path::new("/h/.ssh");
        let file = Path::new("/h/.ssh/conf.d/generated-servers.conf");
        assert!(include_covers(
            file,
            "Include ~/.ssh/conf.d/*.conf\nHost x\n",
            home,
            ssh
        ));
        assert!(include_covers(file, "include \"conf.d/*.conf\"", home, ssh));
        assert!(!include_covers(file, "Host a\nInclude ~/.ssh/conf.d/*.conf", home, ssh));
        let files = molecp_core::ssh_config::MemoryFiles(vec![
            (
                "/h/.ssh/config".into(),
                "Include conf.d/*.conf\nHost a b* !c *\n  HostName x\nhost d".into(),
            ),
            ("/h/.ssh/conf.d/generated-servers.conf".into(), "Host ours\n".into()),
            ("/h/.ssh/conf.d/other.conf".into(), "Host e\n".into()),
        ]);
        let read = molecp_core::ssh_config::read("/h/.ssh/config", "/h", "/h/.ssh", &files);
        let found = foreign_patterns(&read, "/h/.ssh/conf.d/generated-servers.conf", str::to_owned);
        let pairs: Vec<(&str, &str)> = found.iter().map(|p| (p.pattern.as_str(), p.file.as_str())).collect();
        assert_eq!(
            pairs,
            [
                ("e", "/h/.ssh/conf.d/other.conf"),
                ("a", "/h/.ssh/config"),
                ("b*", "/h/.ssh/config"),
                ("d", "/h/.ssh/config")
            ]
        );
    }
}
