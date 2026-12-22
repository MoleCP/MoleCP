//! Personal values of the Connect tab (ADR 0021: never in connections.yaml): local ports, SFTP user, mount point, the
//! Connect selection and favorite groups. Input from the web view is validated here before it reaches the settings
//! (the SFTP user ends up in `connections.conf`, the mount point in sshfs' argv) – rejected, never "fixed up".

use molecp_catalog::favorites as fav;
use molecp_core::models::ServerEntry;
use molecp_core::text::{has_control_characters, trim_blank};
use molecp_engine::settings::Settings;

/// What a port field edit does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortChange {
    /// Empty field: forward off (stored as 0).
    Off,
    /// The port from connections.yaml: no override.
    Default,
    Port(i64),
}

/// Parses the port field of forward `index`.
pub fn parse_port(server: &ServerEntry, index: usize, text: &str) -> Result<PortChange, String> {
    let forward = server
        .forwards
        .get(index)
        .ok_or_else(|| format!("{} has no forward {}", server.id, index + 1))?;
    let text = trim_blank(text);
    if text.is_empty() {
        return Ok(PortChange::Off);
    }
    let port = text
        .parse::<u16>()
        .ok()
        .filter(|p| *p >= 1)
        .ok_or_else(|| format!("“{text}” is not a port – enter a number from 1 to 65535 (empty = forward off)"))?;
    let port = i64::from(port);
    Ok(if forward.port == Some(port) {
        PortChange::Default
    } else {
        PortChange::Port(port)
    })
}

pub fn apply_port(settings: &mut Settings, key: &str, change: PortChange) {
    match change {
        PortChange::Off => {
            settings.port_overrides.insert(key.to_owned(), 0);
        }
        PortChange::Default => {
            settings.port_overrides.remove(key);
        }
        PortChange::Port(p) => {
            settings.port_overrides.insert(key.to_owned(), p);
        }
    }
}

/// SFTP user override: `None` = default. Goes into `User …` of the app's ssh config and ssh's argv.
pub fn parse_sftp_user(text: &str) -> Result<Option<String>, String> {
    let text = trim_blank(text);
    if text.is_empty() {
        return Ok(None);
    }
    if text.starts_with('-')
        || has_control_characters(text)
        || text
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | '#' | '%'))
    {
        return Err(format!(
            "“{text}” is not a valid user name – no spaces, quotes, “#”, “%” or a leading “-”"
        ));
    }
    Ok(Some(text.to_owned()))
}

/// Mount point override: `None` = default (name below the mount folder or an absolute / `~` path).
pub fn parse_mount_text(text: &str) -> Result<Option<String>, String> {
    let text = trim_blank(text);
    if text.is_empty() {
        return Ok(None);
    }
    if text.starts_with('-') || has_control_characters(text) {
        return Err("Invalid mount point – no line breaks or a leading “-”".to_owned());
    }
    Ok(Some(text.to_owned()))
}

/// Your path of a files / mount module (ADR 0048): one line, no leading “-” (the mount passes it to sshfs as
/// `<alias>:<path>`, SCP sources quote it with `remote_cmd::quote`). Empty = the module's path.
pub fn parse_module_path(text: &str) -> Result<Option<String>, String> {
    let text = trim_blank(text);
    if text.is_empty() {
        return Ok(None);
    }
    if text.starts_with('-') || has_control_characters(text) || text.len() > 1024 {
        return Err("Invalid path – one line, no leading “-”".to_owned());
    }
    Ok(Some(text.to_owned()))
}

/// Your AI access of a files / mount module: `auto`, `named` or `off`; empty = the module's.
pub fn parse_module_ai(text: &str) -> Result<Option<String>, String> {
    let text = trim_blank(text);
    if text.is_empty() {
        return Ok(None);
    }
    molecp_core::models::AiAccess::parse(text)
        .map(|a| Some(a.as_str().to_owned()))
        .ok_or_else(|| format!("Unknown AI access “{text}” – auto, named or off"))
}

/// A favorite group name: trimmed, not empty, one line.
pub fn parse_group_name(text: &str) -> Result<String, String> {
    let name = trim_blank(text);
    if name.is_empty() {
        return Err("Enter a name for the group".to_owned());
    }
    if has_control_characters(name) || name.chars().count() > 100 {
        return Err("The group name must be one line of at most 100 characters".to_owned());
    }
    Ok(name.to_owned())
}

/// Runs a `molecp_catalog::favorites` operation on the settings' groups.
pub fn edit_groups(settings: &mut Settings, f: impl FnOnce(&mut Vec<fav::FavoriteGroup>)) {
    f(&mut settings.favorite_groups);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn server() -> ServerEntry {
        molecp_core::connections::servers_of(
            "- name: s\n  group: d\n  host: h\n  modules:\n    - type: terminal\n\
             \x20   - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33001\n      target: /x.sock\n",
        )
        .unwrap()
        .remove(0)
    }

    #[test]
    fn ports() {
        let s = server();
        assert_eq!(parse_port(&s, 0, " ").unwrap(), PortChange::Off);
        assert_eq!(parse_port(&s, 0, "33001").unwrap(), PortChange::Default);
        assert_eq!(parse_port(&s, 0, "33002").unwrap(), PortChange::Port(33002));
        assert!(parse_port(&s, 0, "0").is_err());
        assert!(parse_port(&s, 0, "65536").is_err());
        assert!(parse_port(&s, 0, "12a").is_err());
        assert!(parse_port(&s, 1, "1").is_err(), "unknown forward");
        let mut settings = Settings::default();
        apply_port(&mut settings, "s", PortChange::Off);
        assert_eq!(settings.port_overrides.get("s"), Some(&0));
        apply_port(&mut settings, "s", PortChange::Default);
        assert!(settings.port_overrides.is_empty());
    }

    #[test]
    fn users_and_mounts() {
        assert_eq!(parse_sftp_user(" ").unwrap(), None);
        assert_eq!(parse_sftp_user("docs_reader").unwrap().as_deref(), Some("docs_reader"));
        for bad in ["-oProxyCommand=x", "a b", "a\nb", "a\"b", "a%h"] {
            assert!(parse_sftp_user(bad).is_err(), "{bad}");
        }
        assert_eq!(parse_mount_text("~/mnt/x").unwrap().as_deref(), Some("~/mnt/x"));
        assert!(parse_mount_text("-o allow_other").is_err());
        assert!(parse_mount_text("a\nb").is_err());
    }

    #[test]
    fn groups() {
        let id = molecp_platform::ids::new_uuid();
        assert!(fav::is_uuid(&id), "{id}");
        assert_ne!(id, molecp_platform::ids::new_uuid());
        assert_eq!(parse_group_name("  Daily ").unwrap(), "Daily");
        assert!(parse_group_name(" ").is_err());
        let mut settings = Settings::default();
        edit_groups(&mut settings, |g| {
            fav::confirm_group_name(
                g,
                fav::GroupNameMode::Create {
                    server_id: Some("s".into()),
                    new_id: id.clone(),
                },
                "G",
            );
        });
        assert_eq!(settings.favorite_groups[0].server_ids, ["s"]);
        edit_groups(&mut settings, |g| fav::remove(&mut g[0], "s", &[]));
        assert!(settings.favorite_groups[0].server_ids.is_empty());
    }
}
