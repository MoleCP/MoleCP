//! SSH setup state (keys in `~/.ssh`, `Include` present, foreign `Host` patterns – read only) and the
//! combined log texts of the log window.

use std::path::{Path, PathBuf};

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
    /// private keys in `~/.ssh` (a `.pub` next to them), as `~/.ssh/<name>`
    pub available_keys: Vec<String>,
    /// `~/.ssh/config` includes the generated file (global `Include` before the first `Host`/`Match`)
    pub include_present: bool,
    pub foreign_patterns: Vec<HostPattern>,
}

/// Private keys in `dir`: files with a matching `.pub` next to them, sorted.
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
    let target = file.to_string_lossy();
    for raw in config_text.lines() {
        let words: Vec<&str> = raw.split_whitespace().collect();
        let Some(keyword) = words.first().map(|w| w.to_lowercase()) else {
            continue;
        };
        if keyword == "host" || keyword == "match" {
            return false;
        }
        if keyword != "include" {
            continue;
        }
        for arg in &words[1..] {
            let arg = arg.trim_matches('"');
            let pattern = if let Some(rest) = arg.strip_prefix("~/") {
                home.join(rest).to_string_lossy().into_owned()
            } else if arg.starts_with('/') {
                arg.to_owned()
            } else {
                ssh_dir.join(arg).to_string_lossy().into_owned()
            };
            if glob_match(&pattern, &target) {
                return true;
            }
        }
    }
    false
}

/// `Host` patterns (no negations, not `*`) of the given config texts.
pub fn host_patterns(text: &str, file: &str) -> Vec<HostPattern> {
    let mut list = Vec::new();
    for raw in text.lines() {
        let words: Vec<&str> = raw.split_whitespace().collect();
        if words.first().map(|w| w.to_lowercase()).as_deref() != Some("host") {
            continue;
        }
        for pattern in &words[1..] {
            if !pattern.starts_with('!') && *pattern != "*" {
                list.push(HostPattern {
                    pattern: (*pattern).to_owned(),
                    file: file.to_owned(),
                });
            }
        }
    }
    list
}

impl Engine {
    /// Reads the user's ssh setup (read only): keys, Include of the generated file, foreign Host patterns.
    pub fn ssh_state(&self) -> SshState {
        let home = molecp_platform::paths::home();
        let ssh_dir = molecp_platform::paths::ssh_dir();
        let output = molecp_platform::paths::generated_config();
        let config = ssh_dir.join("config");
        let config_text = std::fs::read_to_string(molecp_platform::fs::resolve(&config)).unwrap_or_default();
        let mut files: Vec<PathBuf> = vec![config];
        if let Ok(read) = std::fs::read_dir(ssh_dir.join("conf.d")) {
            let mut extra: Vec<PathBuf> = read
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "conf") && p.file_name() != output.file_name())
                .collect();
            extra.sort();
            files.extend(extra);
        }
        let foreign_patterns = files
            .iter()
            .filter_map(|f| {
                std::fs::read_to_string(f)
                    .ok()
                    .map(|t| host_patterns(&t, &molecp_platform::paths::tilde(f)))
            })
            .flatten()
            .collect();
        SshState {
            available_keys: private_keys(&ssh_dir),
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
        assert_eq!(
            host_patterns("Host a b* !c *\n  HostName x\nhost d", "f"),
            vec![
                HostPattern {
                    pattern: "a".into(),
                    file: "f".into()
                },
                HostPattern {
                    pattern: "b*".into(),
                    file: "f".into()
                },
                HostPattern {
                    pattern: "d".into(),
                    file: "f".into()
                },
            ]
        );
    }
}
