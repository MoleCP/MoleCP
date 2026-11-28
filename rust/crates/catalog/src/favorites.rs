//! Favorite groups: user-defined groups of servers, stored per user in the settings (`favoriteGroups`).
//! Connecting/mounting a group is engine work; the state queries take the members' status.

use molecp_core::text::trim_blank;
use serde::{Deserialize, Serialize};

/// User-defined group of servers (not in connections.yaml). Stored JSON:
/// `{"id":"<UUID>","name":"…","serverIDs":["…"]}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FavoriteGroup {
    /// UUID string (stored ids may be upper case).
    pub id: String,
    pub name: String,
    #[serde(rename = "serverIDs")]
    pub server_ids: Vec<String>,
}

/// UUID text: 8-4-4-4-12 hex digits, any case.
pub fn is_uuid(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// What of a connection a favorite contains (ADR 0033: favorites point to connection + module). Stored in
/// `serverIDs` as `<server>` (whole connection), `<server>:tunnel` or `<server>:mount` – `:` never occurs in a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Whole,
    Tunnel,
    Mount,
}

impl Part {
    pub fn includes_tunnel(self) -> bool {
        self != Self::Mount
    }

    pub fn includes_mount(self) -> bool {
        self != Self::Tunnel
    }
}

/// Server id and part of a member entry. A module tunnel `<server>+<module>` (ADR 0033) is a tunnel part – see
/// [`module_tunnel`] for which one.
pub fn member(entry: &str) -> (&str, Part) {
    if let Some((server, _)) = molecp_core::models::split_tunnel_key(entry) {
        return (server, Part::Tunnel);
    }
    match entry.rsplit_once(':') {
        Some((server, "tunnel")) => (server, Part::Tunnel),
        Some((server, "mount")) => (server, Part::Mount),
        _ => (entry, Part::Whole),
    }
}

/// The module tunnel key of an entry (`<server>+<module>`), `None` for whole / `:tunnel` / `:mount` entries.
pub fn module_tunnel(entry: &str) -> Option<&str> {
    molecp_core::models::split_tunnel_key(entry).map(|_| entry)
}

/// The member entry of a server part.
pub fn entry(server: &str, part: Part) -> String {
    match part {
        Part::Whole => server.to_owned(),
        Part::Tunnel => format!("{server}:tunnel"),
        Part::Mount => format!("{server}:mount"),
    }
}

/// A member entry with the server renamed (selections follow renames).
pub fn renamed_entry(entry_text: &str, old: &str, new: &str) -> Option<String> {
    let (server, part) = member(entry_text);
    if server != old {
        return None;
    }
    Some(match molecp_core::models::split_tunnel_key(entry_text) {
        Some((_, module)) => format!("{new}{}{module}", molecp_core::models::TUNNEL_SEPARATOR),
        None => entry(new, part),
    })
}

/// Adds the member entry to the group or removes it. Entries of one server that overlap exclude each other: the
/// whole connection replaces every part; `:tunnel` (all module tunnels) replaces single module tunnels
/// (`<server>+<module>`) and the reverse; `:mount` and module tunnels coexist.
pub fn toggle(groups: &mut [FavoriteGroup], group_id: &str, entry_text: &str) {
    let Some(group) = groups.iter_mut().find(|g| g.id == group_id) else {
        return;
    };
    if let Some(pos) = group.server_ids.iter().position(|s| s == entry_text) {
        group.server_ids.remove(pos);
        return;
    }
    let (server, part) = member(entry_text);
    let is_module = module_tunnel(entry_text).is_some();
    let overlaps = |other: &str| -> bool {
        let (s, p) = member(other);
        if s != server {
            return false;
        }
        let other_module = module_tunnel(other).is_some();
        match (part, p) {
            (Part::Whole, _) | (_, Part::Whole) | (Part::Mount, Part::Mount) => true,
            (Part::Tunnel, Part::Tunnel) => is_module != other_module, // `:tunnel` vs a single module
            _ => false,
        }
    };
    let at = group.server_ids.iter().position(|s| overlaps(s));
    group.server_ids.retain(|s| !overlaps(s));
    let at = at
        .or_else(|| {
            group
                .server_ids
                .iter()
                .rposition(|s| member(s).0 == server)
                .map(|i| i + 1)
        })
        .unwrap_or(group.server_ids.len())
        .min(group.server_ids.len());
    group.server_ids.insert(at, entry_text.to_owned());
}

pub fn delete_group(groups: &mut Vec<FavoriteGroup>, group_id: &str) {
    groups.retain(|g| g.id != group_id);
}

/// What the name prompt does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupNameMode {
    /// New group, optionally adding a server right away; `new_id` = a fresh UUID string from the caller.
    Create {
        server_id: Option<String>,
        new_id: String,
    },
    Rename {
        group_id: String,
    },
}

/// "OK" of the name prompt: an empty (trimmed) name does nothing.
pub fn confirm_group_name(groups: &mut Vec<FavoriteGroup>, mode: GroupNameMode, text: &str) {
    let name = trim_blank(text);
    if name.is_empty() {
        return;
    }
    match mode {
        GroupNameMode::Create { server_id, new_id } => {
            groups.push(FavoriteGroup {
                id: new_id,
                name: name.to_owned(),
                server_ids: server_id.into_iter().collect(),
            });
        }
        GroupNameMode::Rename { group_id } => {
            if let Some(group) = groups.iter_mut().find(|g| g.id == group_id) {
                name.clone_into(&mut group.name);
            }
        }
    }
}

impl MemberStatus {
    /// Only what the favorite contains of the server counts (tunnel only / mount only).
    #[must_use]
    pub fn limited_to(self, part: Part) -> Self {
        let mut s = self;
        if !part.includes_tunnel() {
            s.has_tunnel = false;
            s.tunnel_active = false;
            s.tunnel_connected = false;
            s.tunnel_connecting = false;
        }
        if !part.includes_mount() {
            s.has_sftp = false;
            s.mounted = false;
            s.mount_busy = false;
        }
        s
    }
}

/// State of one member for the group summary (from `ConnectionManager` / `MountManager`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct MemberStatus {
    /// The server has a tunnel to start (forward with a local port).
    pub has_tunnel: bool,
    /// The server has an SFTP endpoint.
    pub has_sftp: bool,
    /// Tunnel started (connecting or connected).
    pub tunnel_active: bool,
    pub tunnel_connected: bool,
    pub tunnel_connecting: bool,
    pub mounted: bool,
    pub mount_busy: bool,
}

/// "n/m" of a group: of the servers that have something to connect, how many are fully up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub connected: usize,
    pub total: usize,
}

impl Progress {
    /// "2/3" (menu bar panel, Connect tab).
    pub fn text(self) -> String {
        format!("{}/{}", self.connected, self.total)
    }
}

/// SFTP mounts only count if mounting is possible on this Mac (sshfs installed etc.; `mount_blocked` = the app's
/// `mountBlocker` is set) – or the endpoint is mounted anyway.
pub fn counts_mount(member: &MemberStatus, mount_blocked: bool) -> bool {
    member.has_sftp && (!mount_blocked || member.mounted)
}

/// Of the servers that have something to connect (tunnel and/or mountable SFTP): how many are fully up
/// (tunnel connected, endpoint mounted).
pub fn connection_progress(members: &[MemberStatus], mount_blocked: bool) -> Progress {
    let relevant: Vec<&MemberStatus> = members
        .iter()
        .filter(|m| m.has_tunnel || counts_mount(m, mount_blocked))
        .collect();
    let connected = relevant
        .iter()
        .filter(|m| {
            let tunnel_up = !m.has_tunnel || m.tunnel_connected;
            let mount_up = !counts_mount(m, mount_blocked) || m.mounted;
            tunnel_up && mount_up
        })
        .count();
    Progress {
        connected,
        total: relevant.len(),
    }
}

/// Anything of the group running (tunnel started or endpoint mounted) – "Disconnect all" is offered then.
pub fn is_partly_active(members: &[MemberStatus]) -> bool {
    members.iter().any(|m| m.tunnel_active || m.mounted)
}

/// Something of the group is still connecting / mounting.
pub fn is_busy(members: &[MemberStatus]) -> bool {
    members.iter().any(|m| m.tunnel_connecting || m.mount_busy)
}

/// Everything in the group is up: tunnels running and SFTP endpoints mounted.
pub fn is_active(members: &[MemberStatus], mount_blocked: bool) -> bool {
    let tunnels: Vec<&MemberStatus> = members.iter().filter(|m| m.has_tunnel).collect();
    let mounts: Vec<&MemberStatus> = members.iter().filter(|m| counts_mount(m, mount_blocked)).collect();
    if tunnels.is_empty() && mounts.is_empty() {
        return false;
    }
    tunnels.iter().all(|m| m.tunnel_active) && mounts.iter().all(|m| m.mounted)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {

    #[test]
    fn parts_of_a_connection() {
        assert_eq!(member("a"), ("a", Part::Whole));
        assert_eq!(member("a:tunnel"), ("a", Part::Tunnel));
        assert_eq!(member("a:mount"), ("a", Part::Mount));
        assert_eq!(member("a:x"), ("a:x", Part::Whole));
        let mut groups = vec![FavoriteGroup {
            id: "G".into(),
            name: "g".into(),
            server_ids: vec!["a".into(), "b".into()],
        }];
        toggle(&mut groups, "G", "a:mount");
        assert_eq!(
            groups[0].server_ids,
            ["a:mount", "b"],
            "a part replaces the whole connection in place"
        );
        toggle(&mut groups, "G", "a");
        assert_eq!(groups[0].server_ids, ["a", "b"]);
        toggle(&mut groups, "G", "b");
        assert_eq!(groups[0].server_ids, ["a"]);
        assert_eq!(renamed_entry("a:tunnel", "a", "z").as_deref(), Some("z:tunnel"));
        assert_eq!(renamed_entry("a+pg", "a", "z").as_deref(), Some("z+pg"));
        // module tunnels of one server coexist, `:tunnel` replaces them
        let mut g = vec![FavoriteGroup {
            id: "H".into(),
            name: "h".into(),
            server_ids: vec![],
        }];
        toggle(&mut g, "H", "t+mysql");
        toggle(&mut g, "H", "t+pg");
        toggle(&mut g, "H", "t:mount");
        assert_eq!(g[0].server_ids, ["t+mysql", "t+pg", "t:mount"]);
        toggle(&mut g, "H", "t:tunnel");
        assert_eq!(g[0].server_ids, ["t:tunnel", "t:mount"]);
        toggle(&mut g, "H", "t");
        assert_eq!(g[0].server_ids, ["t"]);
        assert_eq!(member("t+pg"), ("t", Part::Tunnel));
        let full = MemberStatus {
            has_tunnel: true,
            has_sftp: true,
            tunnel_connected: true,
            tunnel_active: true,
            ..MemberStatus::default()
        };
        let mount_only = full.limited_to(Part::Mount);
        assert!(!mount_only.has_tunnel && mount_only.has_sftp);
        assert_eq!(connection_progress(&[mount_only], false).text(), "0/1");
        assert_eq!(
            connection_progress(&[full.limited_to(Part::Tunnel)], false).text(),
            "1/1"
        );
    }

    use super::*;

    const ID: &str = "E621E1F8-C36C-495A-93FC-0D357A3E6E5F";

    #[test]
    fn editing() {
        let mut groups = Vec::new();
        confirm_group_name(
            &mut groups,
            GroupNameMode::Create {
                server_id: Some("a".into()),
                new_id: ID.into(),
            },
            " G ",
        );
        confirm_group_name(
            &mut groups,
            GroupNameMode::Create {
                server_id: None,
                new_id: "x".into(),
            },
            "  ",
        );
        assert_eq!(groups.len(), 1);
        toggle(&mut groups, ID, "b");
        toggle(&mut groups, ID, "a");
        assert_eq!(groups[0].server_ids, vec!["b"]);
        confirm_group_name(&mut groups, GroupNameMode::Rename { group_id: ID.into() }, "H");
        assert_eq!(groups[0].name, "H");
        delete_group(&mut groups, ID);
        assert!(groups.is_empty());
    }

    #[test]
    fn progress() {
        let tunnel_up = MemberStatus {
            has_tunnel: true,
            tunnel_active: true,
            tunnel_connected: true,
            ..Default::default()
        };
        let sftp_only = MemberStatus {
            has_sftp: true,
            ..Default::default()
        };
        let nothing = MemberStatus::default();
        assert_eq!(
            connection_progress(&[tunnel_up, sftp_only, nothing], false).text(),
            "1/2"
        );
        assert_eq!(
            connection_progress(&[tunnel_up, sftp_only, nothing], true).text(),
            "1/1"
        );
        assert!(is_active(&[tunnel_up, sftp_only], true) && !is_active(&[tunnel_up, sftp_only], false));
        assert!(!is_active(&[nothing], false));
        assert!(is_partly_active(&[tunnel_up]) && !is_busy(&[tunnel_up]));
    }
}
