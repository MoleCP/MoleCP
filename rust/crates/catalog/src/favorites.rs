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
/// AI access to log / file sources (ADR 0066) is a part of its own: `<server>:ai:logs`, `<server>:ai:files` (all of
/// that kind) or `<server>:ai:logs/<module>`, `<server>:ai:files/<key>` (one) – never in the whole connection, which
/// stays tunnels + mount (an AI login may need a security key touch nobody asked for).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Whole,
    Tunnel,
    Mount,
    Ai,
}

impl Part {
    pub fn includes_tunnel(self) -> bool {
        matches!(self, Self::Whole | Self::Tunnel)
    }

    pub fn includes_mount(self) -> bool {
        matches!(self, Self::Whole | Self::Mount)
    }
}

/// The two kinds of AI sources in Connect (ADR 0066): log modules and file sources (files / mount modules).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiKind {
    Logs,
    Files,
}

impl AiKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Logs => "logs",
            Self::Files => "files",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "logs" => Some(Self::Logs),
            "files" => Some(Self::Files),
            _ => None,
        }
    }
}

/// An AI member: every source of a kind (`module: None`) or one module (log module name / file module key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiMember<'a> {
    pub kind: AiKind,
    pub module: Option<&'a str>,
}

impl AiMember<'_> {
    /// The member covers a source of this kind and module.
    pub fn covers(&self, kind: AiKind, module: &str) -> bool {
        self.kind == kind && self.module.is_none_or(|m| m == module)
    }
}

const AI_MARK: &str = ":ai:";

/// Server and AI member of an entry (`None`: not an AI entry, or a malformed one).
pub fn ai_member(entry: &str) -> Option<(&str, AiMember<'_>)> {
    let (server, rest) = entry.split_once(AI_MARK)?;
    let (kind, module) = match rest.split_once('/') {
        Some((kind, module)) if !module.is_empty() && !module.contains(['/', ':', '+']) => (kind, Some(module)),
        Some(_) => return None,
        None => (rest, None),
    };
    if server.is_empty() || server.contains([':', '+']) {
        return None;
    }
    Some((
        server,
        AiMember {
            kind: AiKind::parse(kind)?,
            module,
        },
    ))
}

/// The member entry of AI access (all of a kind, or one module).
pub fn ai_entry(server: &str, kind: AiKind, module: Option<&str>) -> String {
    match module {
        Some(m) => format!("{server}{AI_MARK}{}/{m}", kind.as_str()),
        None => format!("{server}{AI_MARK}{}", kind.as_str()),
    }
}

/// Server id and part of a member entry. A module tunnel `<server>+<module>` (ADR 0033) is a tunnel part – see
/// [`module_tunnel`] for which one.
pub fn member(entry: &str) -> (&str, Part) {
    if let Some((server, _)) = ai_member(entry) {
        return (server, Part::Ai);
    }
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
    if ai_member(entry).is_some() {
        return None;
    }
    molecp_core::models::split_tunnel_key(entry).map(|_| entry)
}

/// The member entry of a server part.
pub fn entry(server: &str, part: Part) -> String {
    match part {
        Part::Whole => server.to_owned(),
        Part::Tunnel => format!("{server}:tunnel"),
        Part::Mount => format!("{server}:mount"),
        // AI entries name their kind / module – built with [`ai_entry`]
        Part::Ai => format!("{server}{AI_MARK}{}", AiKind::Logs.as_str()),
    }
}

/// A member entry with the server renamed (selections follow renames).
pub fn renamed_entry(entry_text: &str, old: &str, new: &str) -> Option<String> {
    let (server, part) = member(entry_text);
    if server != old {
        return None;
    }
    if let Some((_, ai)) = ai_member(entry_text) {
        return Some(ai_entry(new, ai.kind, ai.module));
    }
    Some(match molecp_core::models::split_tunnel_key(entry_text) {
        Some((_, module)) => format!("{new}{}{module}", molecp_core::models::TUNNEL_SEPARATOR),
        None => entry(new, part),
    })
}

/// Adds the member entry to the group or removes it. Entries of one server that overlap exclude each other: the
/// whole connection replaces every part; `:tunnel` (all module tunnels) replaces single module tunnels
/// (`<server>+<module>`) and the reverse; `:mount` and module tunnels coexist. AI entries only overlap AI entries of
/// the same kind: all of a kind replaces single modules and the reverse.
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
            (Part::Ai, Part::Ai) => match (ai_member(entry_text), ai_member(other)) {
                (Some((_, a)), Some((_, b))) => a.kind == b.kind && a.module.is_none() != b.module.is_none(),
                _ => false,
            },
            (Part::Ai, _) | (_, Part::Ai) => false,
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
    /// Only what the favorite contains of the server counts (tunnel only / mount only; AI access only in AI entries).
    #[must_use]
    pub fn limited_to(self, part: Part) -> Self {
        let mut s = self;
        if part != Part::Ai {
            s.has_ai = false;
            s.ai_open = false;
            s.ai_busy = false;
        }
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
    /// An AI entry (ADR 0066): its sources exist (`ai` not off), all of them are open, one is logging in.
    pub has_ai: bool,
    pub ai_open: bool,
    pub ai_busy: bool,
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

/// Of the servers that have something to connect (tunnel, mountable SFTP and/or AI access): how many are fully up
/// (tunnel connected, endpoint mounted, AI sources open).
pub fn connection_progress(members: &[MemberStatus], mount_blocked: bool) -> Progress {
    let relevant: Vec<&MemberStatus> = members
        .iter()
        .filter(|m| m.has_tunnel || counts_mount(m, mount_blocked) || m.has_ai)
        .collect();
    let connected = relevant
        .iter()
        .filter(|m| {
            let tunnel_up = !m.has_tunnel || m.tunnel_connected;
            let mount_up = !counts_mount(m, mount_blocked) || m.mounted;
            let ai_up = !m.has_ai || m.ai_open;
            tunnel_up && mount_up && ai_up
        })
        .count();
    Progress {
        connected,
        total: relevant.len(),
    }
}

/// Anything of the group running (tunnel started, endpoint mounted or AI access open) – "Disconnect all" is offered
/// then.
pub fn is_partly_active(members: &[MemberStatus]) -> bool {
    members.iter().any(|m| m.tunnel_active || m.mounted || m.ai_open)
}

/// Something of the group is still connecting / mounting / logging in for AI access.
pub fn is_busy(members: &[MemberStatus]) -> bool {
    members.iter().any(|m| m.tunnel_connecting || m.mount_busy || m.ai_busy)
}

/// Everything in the group is up: tunnels running, SFTP endpoints mounted and AI sources open.
pub fn is_active(members: &[MemberStatus], mount_blocked: bool) -> bool {
    let tunnels: Vec<&MemberStatus> = members.iter().filter(|m| m.has_tunnel).collect();
    let mounts: Vec<&MemberStatus> = members.iter().filter(|m| counts_mount(m, mount_blocked)).collect();
    let ai: Vec<&MemberStatus> = members.iter().filter(|m| m.has_ai).collect();
    if tunnels.is_empty() && mounts.is_empty() && ai.is_empty() {
        return false;
    }
    tunnels.iter().all(|m| m.tunnel_active) && mounts.iter().all(|m| m.mounted) && ai.iter().all(|m| m.ai_open)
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
        let ai_closed = MemberStatus {
            has_ai: true,
            ..Default::default()
        };
        let ai_open = MemberStatus {
            ai_open: true,
            ..ai_closed
        };
        assert_eq!(connection_progress(&[tunnel_up, ai_closed], false).text(), "1/2");
        assert_eq!(connection_progress(&[tunnel_up, ai_open], false).text(), "2/2");
        assert!(is_active(&[tunnel_up, ai_open], false) && !is_active(&[tunnel_up, ai_closed], false));
        assert!(is_partly_active(&[ai_open]) && !is_partly_active(&[ai_closed]));
        // AI access only counts in AI entries – a whole connection stays tunnels + mount
        assert!(!ai_open.limited_to(Part::Whole).has_ai && ai_open.limited_to(Part::Ai).ai_open);
    }

    #[test]
    fn ai_members() {
        assert_eq!(member("s:ai:logs"), ("s", Part::Ai));
        assert_eq!(member("s:ai:files/mount"), ("s", Part::Ai));
        assert_eq!(
            ai_member("s:ai:logs/access"),
            Some((
                "s",
                AiMember {
                    kind: AiKind::Logs,
                    module: Some("access")
                }
            ))
        );
        assert_eq!(ai_member("s:ai:files").map(|(_, m)| m.module), Some(None));
        for bad in [
            "s:ai:",
            "s:ai:db",
            "s:ai:logs/",
            "s:ai:logs/a/b",
            ":ai:logs",
            "s+x:ai:logs",
            "s",
        ] {
            assert_eq!(ai_member(bad), None, "{bad}");
        }
        assert!(module_tunnel("s:ai:logs/a").is_none());
        assert_eq!(ai_entry("s", AiKind::Files, Some("docs")), "s:ai:files/docs");
        assert_eq!(
            renamed_entry("s:ai:logs/access", "s", "t").as_deref(),
            Some("t:ai:logs/access")
        );
        assert!(
            ai_member("s:ai:logs").is_some_and(|(_, m)| m.covers(AiKind::Logs, "x") && !m.covers(AiKind::Files, "x"))
        );
        let mut g = vec![FavoriteGroup {
            id: "G".into(),
            name: "g".into(),
            server_ids: vec!["s".into()],
        }];
        // AI entries coexist with the whole connection and its parts
        toggle(&mut g, "G", "s:ai:logs/access");
        toggle(&mut g, "G", "s:ai:logs/error");
        toggle(&mut g, "G", "s:ai:files");
        assert_eq!(
            g[0].server_ids,
            ["s", "s:ai:logs/access", "s:ai:logs/error", "s:ai:files"]
        );
        // all logs replaces the single logs (and the reverse), files stay
        toggle(&mut g, "G", "s:ai:logs");
        assert_eq!(g[0].server_ids, ["s", "s:ai:logs", "s:ai:files"]);
        toggle(&mut g, "G", "s:ai:logs/access");
        assert_eq!(g[0].server_ids, ["s", "s:ai:logs/access", "s:ai:files"]);
        toggle(&mut g, "G", "s:mount");
        assert_eq!(g[0].server_ids, ["s:mount", "s:ai:logs/access", "s:ai:files"]);
    }
}
