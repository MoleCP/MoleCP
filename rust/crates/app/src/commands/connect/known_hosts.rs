//! `known_hosts` entries that bypass a pinned host key (ADR 0023): reading
//! the conflicts (read-only, overview) and "Remove from `known_hosts`" (`ssh-keygen -R` semantics on the
//! symlink-resolved file, the old content kept as `<file>.old`). The functions take file paths so tests run on
//! temp files – only the command passes the user's real `~/.ssh` files.

use std::path::{Path, PathBuf};

use molecp_core::models::ServerEntry;
use molecp_ssh::host_keys::{self, Conflict};

/// `~/.ssh/known_hosts` and `~/.ssh/known_hosts2` (the files ssh reads by default).
pub fn user_files() -> Vec<PathBuf> {
    let dir = molecp_platform::paths::ssh_dir();
    host_keys::KNOWN_HOSTS_FILES.iter().map(|f| dir.join(f)).collect()
}

/// Pinned hosts whose `known_hosts` keys match none of their pins. The files are read only when a server pins a key.
pub fn conflicts(servers: &[ServerEntry], files: &[PathBuf]) -> Vec<Conflict> {
    let mut texts: Option<Vec<String>> = None;
    host_keys::conflicts(servers, |name| {
        let texts = texts.get_or_insert_with(|| files.iter().filter_map(|f| std::fs::read_to_string(f).ok()).collect());
        texts
            .iter()
            .flat_map(|t| host_keys::known_fingerprints(t, name))
            .collect()
    })
}

/// The `known_hosts` name of a server's endpoint (`sftp` = its own SFTP host) – the only names the UI may remove.
pub fn endpoint_name(server: &ServerEntry, sftp: bool) -> Option<String> {
    if sftp {
        server
            .sftp
            .as_ref()
            .filter(|s| s.host.is_some())
            .map(|_| host_keys::known_hosts_name(&server.sftp_host_name(), server.sftp_port()))
    } else {
        Some(host_keys::known_hosts_name(&server.host, server.port))
    }
}

/// Removes `name` from every file that has it; returns how many files changed. Each changed file keeps its old
/// content in `<resolved file>.old` (like `ssh-keygen -R`); a symlinked file is written through, never replaced.
pub fn remove(files: &[PathBuf], name: &str) -> Result<usize, String> {
    let mut changed = 0;
    for file in files {
        let target = molecp_platform::fs::resolve(file);
        let Ok(text) = std::fs::read_to_string(&target) else {
            continue;
        };
        let Some(new_text) = host_keys::remove(&text, name) else {
            continue;
        };
        let backup = backup_path(&target);
        molecp_platform::fs::write_private(&backup, text.as_bytes()).map_err(|e| {
            format!(
                "Could not write the backup {}: {e}",
                molecp_platform::paths::tilde(&backup)
            )
        })?;
        molecp_platform::fs::write_private(&target, new_text.as_bytes())
            .map_err(|e| format!("Could not update {}: {e}", molecp_platform::paths::tilde(&target)))?;
        changed += 1;
    }
    Ok(changed)
}

fn backup_path(file: &Path) -> PathBuf {
    let mut name = file.file_name().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
    name.push(".old");
    file.with_file_name(name)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const KEY: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIOZ1k0I3wNARgwB78SWkXbRPdkSquncHxQUAXZ4ojpih";

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("molecp-kh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn remove_keeps_backup_and_other_entries() {
        let dir = temp_dir("remove");
        let file = dir.join("known_hosts");
        let text = format!("[a.example]:2222 ssh-ed25519 {KEY}\nb.example ssh-ed25519 {KEY}\n");
        std::fs::write(&file, &text).unwrap();
        assert_eq!(
            remove(&[file.clone(), dir.join("missing")], "[a.example]:2222").unwrap(),
            1
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("b.example ssh-ed25519 {KEY}\n")
        );
        assert_eq!(std::fs::read_to_string(dir.join("known_hosts.old")).unwrap(), text);
        assert_eq!(
            remove(&[file], "[a.example]:2222").unwrap(),
            0,
            "nothing left – file untouched"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn remove_writes_through_symlinks() {
        let dir = temp_dir("link");
        let real = dir.join("real_known_hosts");
        std::fs::write(&real, format!("c.example ssh-ed25519 {KEY}\n")).unwrap();
        let link = dir.join("known_hosts");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(remove(std::slice::from_ref(&link), "c.example").unwrap(), 1);
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "");
        assert!(dir.join("real_known_hosts.old").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn endpoint_names() {
        let servers = molecp_core::connections::servers_of(
            "- name: s\n  group: d\n  host: S.example\n  port: 2222\n  modules:\n    - type: terminal\n\
             \x20   - type: mount\n      path: /x\n      mount: x\n      endpoint:\n        host: f.example\n\
             - name: t\n  group: d\n  host: t.example\n  modules:\n    - type: terminal\n    - type: files\n",
        )
        .unwrap();
        assert_eq!(endpoint_name(&servers[0], false).as_deref(), Some("[s.example]:2222"));
        assert_eq!(endpoint_name(&servers[0], true).as_deref(), Some("f.example"));
        assert_eq!(endpoint_name(&servers[1], true), None, "no own SFTP host");
    }
}
