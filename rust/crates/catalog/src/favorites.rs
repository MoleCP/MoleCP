//! Favorite groups: user-defined groups of servers, stored per user in the settings (`favoriteGroups`).
//! Connecting/mounting a group is engine work; the state queries take the members' status.

use molecp_core::text::trim_blank;
use serde::{Deserialize, Serialize};

/// User-defined group of servers (not in connections.yaml). Stored JSON:
/// `{"id":"<UUID>","name":"…","serverIDs":["…"],"open":["…"],"openWindows":"together"}` – the last two are missing in
/// groups saved before ADR 0074.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FavoriteGroup {
    /// UUID string (stored ids may be upper case).
    pub id: String,
    pub name: String,
    /// Member entries in the order they start.
    #[serde(rename = "serverIDs")]
    pub server_ids: Vec<String>,
    /// Entries (module tunnels, mounts) whose window opens after connecting: Data tab, web page or file manager. A
    /// terminal / file browser entry always opens its window and is not listed here (ADR 0074).
    #[serde(default)]
    pub open: Vec<String>,
    /// When those windows open.
    #[serde(default, rename = "openWindows")]
    pub open_windows: OpenWindows,
}

impl FavoriteGroup {
    /// The entry opens a window once it is up.
    pub fn opens(&self, entry: &str) -> bool {
        matches!(member(entry).1, Part::Terminal | Part::Files) || self.open.iter().any(|e| e == entry)
    }
}

/// When a favorite opens its windows (ADR 0074).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpenWindows {
    /// All of them at the end – no window takes the keyboard while another login still asks for a PIN.
    #[default]
    Together,
    /// Each as soon as its connection is up.
    Each,
    /// Only by a click on the tile or in its list.
    Manual,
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
/// stays tunnels + mount (an AI login may need a security key touch nobody asked for). The same holds for a terminal
/// (`<server>:terminal`) and the file browser (ADR 0074): `<server>:files` (the unnamed files module), `<server>:files/<name>`
/// (a named one), `<server>:files/mount` (the mount's SFTP endpoint – `mount` is reserved as a module name).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Whole,
    Tunnel,
    Mount,
    Ai,
    Terminal,
    Files,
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

const FILES_MARK: &str = ":files";

/// Which file browser an entry opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilesMember<'a> {
    /// Over the server's own login (the unnamed files module).
    Own,
    /// A named files module (ADR 0048).
    Module(&'a str),
    /// The SFTP endpoint of the mount.
    Endpoint,
}

/// Server and browser of a file browser entry (`None`: another entry, or a malformed one).
pub fn files_member(entry: &str) -> Option<(&str, FilesMember<'_>)> {
    let (server, rest) = entry.split_once(FILES_MARK)?;
    if server.is_empty() || server.contains([':', '+']) {
        return None;
    }
    let target = match rest.strip_prefix('/') {
        None if rest.is_empty() => FilesMember::Own,
        Some("mount") => FilesMember::Endpoint,
        Some(name) if !name.is_empty() && !name.contains(['/', ':', '+']) => FilesMember::Module(name),
        _ => return None,
    };
    Some((server, target))
}

pub fn files_entry(server: &str, target: FilesMember<'_>) -> String {
    match target {
        FilesMember::Own => format!("{server}{FILES_MARK}"),
        FilesMember::Module(name) => format!("{server}{FILES_MARK}/{name}"),
        FilesMember::Endpoint => format!("{server}{FILES_MARK}/mount"),
    }
}

/// Server id and part of a member entry. A module tunnel `<server>+<module>` (ADR 0033) is a tunnel part – see
/// [`module_tunnel`] for which one.
pub fn member(entry: &str) -> (&str, Part) {
    if let Some((server, _)) = ai_member(entry) {
        return (server, Part::Ai);
    }
    if let Some((server, _)) = files_member(entry) {
        return (server, Part::Files);
    }
    if let Some((server, _)) = molecp_core::models::split_tunnel_key(entry) {
        return (server, Part::Tunnel);
    }
    match entry.rsplit_once(':') {
        Some((server, "tunnel")) => (server, Part::Tunnel),
        Some((server, "mount")) => (server, Part::Mount),
        Some((server, "terminal")) => (server, Part::Terminal),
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
        Part::Terminal => format!("{server}:terminal"),
        // the unnamed files module – the others are built with [`files_entry`]
        Part::Files => files_entry(server, FilesMember::Own),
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
    if let Some((_, files)) = files_member(entry_text) {
        return Some(files_entry(new, files));
    }
    Some(match molecp_core::models::split_tunnel_key(entry_text) {
        Some((_, module)) => format!("{new}{}{module}", molecp_core::models::TUNNEL_SEPARATOR),
        None => entry(new, part),
    })
}

/// `broad` stands for `entry` too: the whole connection for its tunnels and mount, `:tunnel` for single module tunnels,
/// all AI sources of a kind for one of them. Terminal and file browser are never part of another entry.
pub fn covers(broad: &str, entry: &str) -> bool {
    let ((server, part), (other, other_part)) = (member(broad), member(entry));
    if server != other || broad == entry {
        return false;
    }
    match (part, other_part) {
        (Part::Whole, Part::Tunnel | Part::Mount) => true,
        (Part::Tunnel, Part::Tunnel) => module_tunnel(broad).is_none(),
        (Part::Ai, Part::Ai) => matches!(
            (ai_member(broad), ai_member(entry)),
            (Some((_, a)), Some((_, b))) if a.kind == b.kind && a.module.is_none() && b.module.is_some()
        ),
        _ => false,
    }
}

/// Replaces the broader entry that covers `entry` (if any) by the parts it stands for – `parts` = the single entries of
/// the connection right now, in module order.
/// Returns where that was and how many parts there are now.
fn split_for(group: &mut FavoriteGroup, entry: &str, parts: &[String]) -> Option<(usize, usize)> {
    let at = group.server_ids.iter().position(|e| covers(e, entry))?;
    let broad = group.server_ids.remove(at);
    let own: Vec<String> = parts.iter().filter(|p| covers(&broad, p)).cloned().collect();
    let count = own.len();
    group.server_ids.splice(at..at, own);
    Some((at, count))
}

/// Adds an entry to the group, or changes one that is there. Entries of one server that overlap exclude each other: a
/// broader entry replaces the parts it covers in place; a part of a broader entry stays in it – unless it gets a place
/// or a window of its own, then the broader one is split into `parts`. `index`: the gap (0 = before the first) in the
/// current list; without it a new entry goes next to the others of its connection. `open`: whether its window opens.
pub fn put(group: &mut FavoriteGroup, entry: &str, parts: &[String], open: Option<bool>, index: Option<usize>) {
    let mut index = index;
    if group.server_ids.iter().any(|e| covers(e, entry)) {
        if index.is_none() && open != Some(true) {
            return;
        }
        // the gap was counted in the list before the split
        if let (Some((at, count)), Some(i)) = (split_for(group, entry, parts), index.as_mut())
            && at < *i
        {
            *i = (*i + count).saturating_sub(1);
        }
    }
    let replaced = group.server_ids.iter().position(|e| covers(entry, e));
    let present = group.server_ids.iter().position(|e| e == entry);
    let gap = match index {
        Some(i) => {
            let i = i.min(group.server_ids.len());
            let gone = |e: &String| e == entry || covers(entry, e);
            let before = group.server_ids.iter().take(i).filter(|e| gone(e)).count();
            Some(i - before)
        }
        None if present.is_some() => None,
        None => {
            let server = member(entry).0;
            Some(replaced.unwrap_or_else(|| {
                group
                    .server_ids
                    .iter()
                    .rposition(|e| member(e).0 == server)
                    .map_or(group.server_ids.len(), |i| i + 1)
            }))
        }
    };
    if let Some(gap) = gap {
        group.server_ids.retain(|e| e != entry && !covers(entry, e));
        group
            .server_ids
            .insert(gap.min(group.server_ids.len()), entry.to_owned());
    }
    if let Some(open) = open {
        group.open.retain(|e| e != entry);
        if open && has_window(entry) {
            group.open.push(entry.to_owned());
        }
    }
    forget_windows(group);
}

/// Takes an entry out of the group; one that is only part of a broader entry leaves the others (`parts`, like [`put`]).
pub fn remove(group: &mut FavoriteGroup, entry: &str, parts: &[String]) {
    split_for(group, entry, parts);
    group.server_ids.retain(|e| e != entry);
    forget_windows(group);
}

/// Entries whose window is a choice: one module tunnel or the mount.
fn has_window(entry: &str) -> bool {
    module_tunnel(entry).is_some() || member(entry).1 == Part::Mount
}

fn forget_windows(group: &mut FavoriteGroup) {
    let FavoriteGroup { server_ids, open, .. } = group;
    open.retain(|e| server_ids.contains(e));
}

/// A copy of the group right behind it ("<name> copy").
pub fn duplicate(groups: &mut Vec<FavoriteGroup>, group_id: &str, new_id: &str) {
    let Some(at) = groups.iter().position(|g| g.id == group_id) else {
        return;
    };
    let mut copy = groups[at].clone();
    new_id.clone_into(&mut copy.id);
    copy.name = format!("{} copy", copy.name);
    groups.insert(at + 1, copy);
}

/// Connection renames: every entry follows, also the ones that open a window.
pub fn rename_server(group: &mut FavoriteGroup, renames: &std::collections::BTreeMap<String, String>) {
    for entry in group.server_ids.iter_mut().chain(&mut group.open) {
        let (server, _) = member(entry);
        if let Some(new) = renames.get(server).and_then(|new| renamed_entry(entry, server, new)) {
            *entry = new;
        }
    }
}

/// The entries of a connection that was merged into another one (ADR 0086), as entries of the merged one: exactly the modules
/// they meant. "The whole connection" becomes its modules – the merged connection has more, and a favorite must not start
/// logins (or open AI access) nobody put into it.
pub fn merged_entries(entry_text: &str, moves: &molecp_core::merge::Moves) -> Vec<String> {
    let to = moves.to.as_str();
    if let Some((_, ai)) = ai_member(entry_text) {
        let all = match ai.kind {
            AiKind::Logs => &moves.ai_logs,
            AiKind::Files => &moves.ai_files,
        };
        let module = |m: &str| ai_entry(to, ai.kind, Some(m));
        return match (ai.module, ai.kind) {
            (None, _) => all.iter().map(|m| module(m)).collect(),
            (Some(m), AiKind::Logs) => moves.modules.get(m).map(|m| module(m)).into_iter().collect(),
            (Some(m), AiKind::Files) => moves.files.get(m).map(|m| module(m)).into_iter().collect(),
        };
    }
    if let Some((_, files)) = files_member(entry_text) {
        let key = match files {
            FilesMember::Own => "files",
            FilesMember::Module(name) => name,
            FilesMember::Endpoint => "mount",
        };
        let entry = moves.files.get(key).map(|new| match new.as_str() {
            "files" => files_entry(to, FilesMember::Own),
            "mount" => files_entry(to, FilesMember::Endpoint),
            name => files_entry(to, FilesMember::Module(name)),
        });
        return entry.into_iter().collect();
    }
    let tunnel = |m: &str| format!("{to}{}{m}", molecp_core::models::TUNNEL_SEPARATOR);
    if let Some((_, module)) = molecp_core::models::split_tunnel_key(entry_text) {
        return moves.modules.get(module).map(|m| tunnel(m)).into_iter().collect();
    }
    let part = member(entry_text).1;
    let mut list = Vec::new();
    if part.includes_tunnel() {
        list.extend(moves.tunnels.iter().map(|m| tunnel(m)));
    }
    if part.includes_mount() && moves.files.contains_key("mount") {
        list.push(entry(to, Part::Mount));
    }
    if part == Part::Terminal {
        list.push(entry(to, Part::Terminal));
    }
    list
}

/// Two connections became one: entries of the former follow in place, each once.
pub fn merge_server(group: &mut FavoriteGroup, moves: &molecp_core::merge::Moves) {
    for list in [&mut group.server_ids, &mut group.open] {
        let mut new: Vec<String> = Vec::new();
        for entry in list.drain(..) {
            let entries = if member(&entry).0 == moves.from {
                merged_entries(&entry, moves)
            } else {
                vec![entry]
            };
            for e in entries {
                if !new.contains(&e) {
                    new.push(e);
                }
            }
        }
        // part of a broader entry of the connection that stays
        let all = new.clone();
        new.retain(|e| !all.iter().any(|broad| covers(broad, e)));
        *list = new;
    }
    forget_windows(group);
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
                ..FavoriteGroup::default()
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
        if !matches!(part, Part::Terminal | Part::Files) {
            s.has_login = false;
            s.login_up = false;
            s.login_busy = false;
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
    /// A terminal or file browser entry (ADR 0074): the module is there, logged in, logging in.
    pub has_login: bool,
    pub login_up: bool,
    pub login_busy: bool,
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
        .filter(|m| m.has_tunnel || counts_mount(m, mount_blocked) || m.has_ai || m.has_login)
        .collect();
    let connected = relevant
        .iter()
        .filter(|m| {
            let tunnel_up = !m.has_tunnel || m.tunnel_connected;
            let mount_up = !counts_mount(m, mount_blocked) || m.mounted;
            let ai_up = !m.has_ai || m.ai_open;
            tunnel_up && mount_up && ai_up && (!m.has_login || m.login_up)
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
    members
        .iter()
        .any(|m| m.tunnel_active || m.mounted || m.ai_open || m.login_up)
}

/// Something of the group is still connecting / mounting / logging in for AI access.
pub fn is_busy(members: &[MemberStatus]) -> bool {
    members
        .iter()
        .any(|m| m.tunnel_connecting || m.mount_busy || m.ai_busy || m.login_busy)
}

/// Everything in the group is up: tunnels running, SFTP endpoints mounted and AI sources open.
pub fn is_active(members: &[MemberStatus], mount_blocked: bool) -> bool {
    let tunnels: Vec<&MemberStatus> = members.iter().filter(|m| m.has_tunnel).collect();
    let mounts: Vec<&MemberStatus> = members.iter().filter(|m| counts_mount(m, mount_blocked)).collect();
    let ai: Vec<&MemberStatus> = members.iter().filter(|m| m.has_ai).collect();
    let logins: Vec<&MemberStatus> = members.iter().filter(|m| m.has_login).collect();
    if tunnels.is_empty() && mounts.is_empty() && ai.is_empty() && logins.is_empty() {
        return false;
    }
    tunnels.iter().all(|m| m.tunnel_active)
        && mounts.iter().all(|m| m.mounted)
        && ai.iter().all(|m| m.ai_open)
        && logins.iter().all(|m| m.login_up)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    /// The checkbox of the ☆: in when it is out, out when it is in.
    fn toggle(groups: &mut [FavoriteGroup], id: &str, entry: &str) {
        let g = groups.iter_mut().find(|g| g.id == id).unwrap();
        if g.server_ids.iter().any(|e| e == entry) {
            remove(g, entry, &[]);
        } else {
            // without parts a covering entry is replaced by the part alone
            put(g, entry, &[], None, Some(place(g, entry)));
        }
    }

    fn place(g: &FavoriteGroup, entry: &str) -> usize {
        let related = |e: &String| covers(e, entry) || covers(entry, e);
        g.server_ids.iter().position(related).unwrap_or_else(|| {
            g.server_ids
                .iter()
                .rposition(|e| member(e).0 == member(entry).0)
                .map_or(g.server_ids.len(), |i| i + 1)
        })
    }

    #[test]
    fn entries_with_windows() {
        for (text, part) in [
            ("a:terminal", Part::Terminal),
            ("a:files", Part::Files),
            ("a:files/docs", Part::Files),
            ("a:files/mount", Part::Files),
        ] {
            assert_eq!(member(text), ("a", part));
            assert_eq!(renamed_entry(text, "a", "z"), Some(text.replacen('a', "z", 1)));
        }
        assert_eq!(files_member("a:files/mount"), Some(("a", FilesMember::Endpoint)));
        for bad in [
            "a:files/",
            "a:files/x/y",
            "a:filesx",
            "a+b:files",
            ":files",
            "a:ai:files",
        ] {
            assert_eq!(files_member(bad), None, "{bad}");
        }
        let parts: Vec<String> = ["a+db", "a+web", "a:mount", "a:terminal"].map(str::to_owned).into();
        let mut g = FavoriteGroup {
            server_ids: vec!["a".into(), "b".into()],
            ..FavoriteGroup::default()
        };
        put(&mut g, "a+db", &parts, None, None);
        assert_eq!(g.server_ids, ["a", "b"], "already part of the whole connection");
        put(&mut g, "a:terminal", &parts, Some(true), None);
        assert_eq!(g.server_ids, ["a", "a:terminal", "b"], "a terminal is never part of it");
        assert!(g.opens("a:terminal") && g.open.is_empty());
        put(&mut g, "a+db", &parts, Some(true), None);
        assert_eq!(g.server_ids, ["a+db", "a+web", "a:mount", "a:terminal", "b"]);
        assert!(g.opens("a+db") && !g.opens("a+web"));
        // moving: the gap counts in the list as it is
        put(&mut g, "a+db", &parts, None, Some(3));
        assert_eq!(g.server_ids, ["a+web", "a:mount", "a+db", "a:terminal", "b"]);
        put(&mut g, "a+db", &parts, None, Some(0));
        assert_eq!(g.server_ids[0], "a+db");
        assert!(g.opens("a+db"), "moving keeps the window");
        put(&mut g, "a+db", &parts, Some(false), None);
        assert_eq!((g.server_ids[0].as_str(), g.open.len()), ("a+db", 0));
        put(&mut g, "a:mount", &parts, Some(true), None);
        rename_server(&mut g, &[("a".to_owned(), "z".to_owned())].into());
        assert_eq!(g.server_ids, ["z+db", "z+web", "z:mount", "z:terminal", "b"]);
        assert_eq!(g.open, ["z:mount"]);
        let mut split = FavoriteGroup {
            server_ids: vec!["z".into(), "b".into(), "c".into()],
            ..FavoriteGroup::default()
        };
        let all: Vec<String> = ["z+db", "z+web", "z:mount"].map(str::to_owned).into();
        put(&mut split, "z+web", &all, None, Some(2));
        assert_eq!(
            split.server_ids,
            ["z+db", "z:mount", "b", "z+web", "c"],
            "dropped behind b"
        );
        put(&mut g, "z", &parts, None, None);
        assert_eq!(
            g.server_ids,
            ["z", "z:terminal", "b"],
            "the whole connection takes the place"
        );
        assert!(g.open.is_empty(), "windows of replaced entries are gone");
        let parts: Vec<String> = ["z+db", "z+web", "z:mount"].map(str::to_owned).into();
        remove(&mut g, "z+web", &parts);
        assert_eq!(g.server_ids, ["z+db", "z:mount", "z:terminal", "b"], "the others stay");
        let mut groups = vec![g, FavoriteGroup::default()];
        groups[0].id = "1".into();
        groups[0].name = "Day".into();
        duplicate(&mut groups, "1", "2");
        assert_eq!(
            (groups.len(), groups[1].name.as_str(), groups[1].id.as_str()),
            (3, "Day copy", "2")
        );
        assert_eq!(groups[0].server_ids, groups[1].server_ids);
    }

    #[test]
    fn stored_groups_of_older_builds() {
        let old: FavoriteGroup = serde_json::from_str(r#"{"id":"1","name":"Day","serverIDs":["a"]}"#).unwrap();
        assert_eq!((old.open.len(), old.open_windows), (0, OpenWindows::Together));
        let text = serde_json::to_string(&FavoriteGroup {
            open_windows: OpenWindows::Each,
            ..old
        })
        .unwrap();
        assert!(text.contains(r#""openWindows":"each""#), "{text}");
    }

    #[test]
    fn merged_connection() {
        let map = |list: &[(&str, &str)]| list.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect();
        let moves = molecp_core::merge::Moves {
            from: "b".into(),
            to: "a".into(),
            modules: map(&[("mysql", "mysql-2"), ("web", "web"), ("access", "access-2")]),
            files: map(&[("files", "files-2"), ("mount", "mount")]),
            tunnels: vec!["mysql-2".into(), "web".into()],
            ai_logs: vec!["access-2".into()],
            ..Default::default()
        };
        let merged = |entry: &str| merged_entries(entry, &moves);
        assert_eq!(merged("b"), ["a+mysql-2", "a+web", "a:mount"]);
        assert_eq!(merged("b:tunnel"), ["a+mysql-2", "a+web"]);
        assert_eq!(merged("b+mysql"), ["a+mysql-2"]);
        assert_eq!(merged("b:files"), ["a:files/files-2"]);
        assert_eq!(merged("b:files/mount"), ["a:files/mount"]);
        assert_eq!(merged("b:ai:logs"), ["a:ai:logs/access-2"]);
        assert_eq!(merged("b:ai:logs/access"), ["a:ai:logs/access-2"]);
        assert_eq!(merged("b:terminal"), ["a:terminal"]);
        assert!(merged("b+gone").is_empty());
        let mut group = FavoriteGroup {
            server_ids: vec!["c".into(), "b".into(), "a+web".into()],
            open: vec!["b+web".into()],
            ..FavoriteGroup::default()
        };
        merge_server(&mut group, &moves);
        assert_eq!(group.server_ids, ["c", "a+mysql-2", "a+web", "a:mount"]);
        assert_eq!(group.open, ["a+web"]);
    }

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
            ..FavoriteGroup::default()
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
            ..FavoriteGroup::default()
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
            ..FavoriteGroup::default()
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
