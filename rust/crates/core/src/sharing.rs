//! Sharing connections (ADR 0033): which connections and modules go into a Team / Personal / Complete export, what an
//! import would change (review with risks), and the merge itself. Pure – the app shows the dialogs and writes files.
//!
//! Rules (decided with the user, 2026-11-24):
//! - Editing a team connection is a team change; personal = a whole connection or extra modules.
//! - An export always includes the parent connection of a personal module, and the jump hosts its connections use.
//! - An import never removes local personal modules; a personal module whose connection does not exist locally is
//!   skipped or taken over as a personal copy – the user decides per connection.
//! - Teams per module (ADR 0063): a team export for one team takes only the modules for that team; importing a file
//!   of team T (`team: T`) keeps the local modules that are not for T – the file of one team never deletes another
//!   team's modules.
//! - Unassigned modules (ADR 0078, nobody chose their teams yet) are in no single team's export; a file without team
//!   filter takes them, still marked. Importing one team's file keeps the local ones it does not contain.

use std::collections::HashSet;

use crate::connections::{Connection, ConnectionsFile, FileScope, Module, ModuleKind, Scope};

/// Builds the file for an export of the `selected` connections (by id). `team` is the file's `team:` header;
/// `for_team` narrows a team export to the modules for that team (ADR 0063) – `None` = every team module.
pub fn export<S: std::hash::BuildHasher>(
    all: &[Connection],
    selected: &HashSet<String, S>,
    scope: FileScope,
    team: Option<String>,
    for_team: Option<&str>,
) -> ConnectionsFile {
    let mut picked: Vec<Connection> = Vec::new();
    for c in all.iter().filter(|c| selected.contains(&c.id)) {
        if let Some(part) = part_of(c, scope, for_team) {
            picked.push(part);
        }
    }
    // jump hosts the exported connections use – without them the file does not load on its own
    let mut index = 0;
    while index < picked.len() {
        if let Some(via) = picked[index].via.clone()
            && !picked.iter().any(|p| p.names.contains(&via))
            && let Some(jump) = all.iter().find(|j| j.names.contains(&via))
        {
            let mut jump = part_of(jump, scope, for_team).unwrap_or_else(|| Connection {
                modules: Vec::new(),
                ..jump.clone()
            });
            if scope == FileScope::Personal && jump.scope == Scope::Team {
                jump.modules.clear();
            }
            picked.push(jump);
        }
        index += 1;
    }
    // keep the order of the store
    picked.sort_by_key(|p| all.iter().position(|c| c.id == p.id).unwrap_or(usize::MAX));
    ConnectionsFile {
        scope,
        team,
        connections: picked,
    }
}

/// The part of a connection that goes into a file of `scope` (`None` = nothing of it).
fn part_of(c: &Connection, scope: FileScope, for_team: Option<&str>) -> Option<Connection> {
    match scope {
        FileScope::Complete => Some(c.clone()),
        FileScope::Team => {
            if c.scope != Scope::Team {
                return None;
            }
            let team_modules: Vec<&Module> = c.modules.iter().filter(|m| c.module_scope(m) == Scope::Team).collect();
            let modules: Vec<Module> = team_modules
                .iter()
                .filter(|m| for_team.is_none_or(|t| c.module_for_team(m, t)))
                .map(|m| (*m).clone())
                .collect();
            // for one team: a connection whose team modules are all for other teams is not that team's (ADR 0063) –
            // one without team modules goes along when it carries the team's tag
            if let Some(team) = for_team
                && modules.is_empty()
                && (!team_modules.is_empty() || !c.teams.iter().any(|t| t == team))
            {
                return None;
            }
            Some(Connection { modules, ..c.clone() })
        }
        FileScope::Personal => {
            if c.scope == Scope::Personal {
                return Some(c.clone());
            }
            let modules: Vec<Module> = c
                .modules
                .iter()
                .filter(|m| c.module_scope(m) == Scope::Personal)
                .map(|m| Module {
                    scope: Some(Scope::Personal),
                    teams: Vec::new(),
                    unassigned: false,
                    kind: m.kind.clone(),
                })
                .collect();
            (!modules.is_empty()).then(|| Connection { modules, ..c.clone() })
        }
    }
}

/// What importing one connection of a file would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportAction {
    /// Not in the app yet.
    New,
    /// Replaces the app's connection (same id, or same name) – the changed fields.
    Update { local: String, changes: Vec<String> },
    /// Only personal modules for a connection that is not in the app: skip, or take over as a personal copy.
    MissingParent,
    /// Nothing would change.
    Unchanged,
    /// Its name is a further name of the app's connection `local`, so the two were merged here (ADR 0086): left out unless
    /// the user decides otherwise.
    Merged { local: String },
}

/// One connection of an import in the review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewItem {
    pub index: usize,
    pub name: String,
    pub action: ImportAction,
    /// Things to look at before importing a foreign file (URLs, jump hosts, missing pins, …).
    pub risks: Vec<String>,
    /// Problems that block importing this connection.
    pub problems: Vec<String>,
    /// Local team modules the file leaves alone because they are for other teams (ADR 0063), e.g.
    /// `forward “grafana” (sales)` – shown so nobody fears losing them.
    pub kept: Vec<String>,
    /// "Same server as your “x”" – a new connection to a server that already has one (ADR 0086). A hint, no risk.
    pub same_server: Option<String>,
    /// The file still holds both connections of a merge; importing this one takes the merged modules away again.
    pub undoes_merge: Option<String>,
}

/// Is the incoming connection only a carrier of personal modules (parent of a personal export)?
fn carries_personal_modules(c: &Connection, file: FileScope) -> bool {
    file == FileScope::Personal && c.scope == Scope::Team
}

fn local_match<'a>(local: &'a [Connection], c: &Connection) -> Option<&'a Connection> {
    local
        .iter()
        .find(|l| !c.id.is_empty() && l.id == c.id)
        .or_else(|| local.iter().find(|l| l.name() == c.name()))
}

/// The local connection a new one was merged into: it carries the name as a further one.
fn merged_into<'a>(local: &'a [Connection], c: &Connection) -> Option<&'a Connection> {
    if local_match(local, c).is_some() {
        return None;
    }
    local.iter().find(|l| l.names.iter().skip(1).any(|n| n == c.name()))
}

/// The review of an import: action, risks and problems per incoming connection.
pub fn review(local: &ConnectionsFile, incoming: &ConnectionsFile) -> Vec<ReviewItem> {
    incoming
        .connections
        .iter()
        .enumerate()
        .map(|(index, c)| {
            let existing = local_match(&local.connections, c);
            let kept = match existing {
                Some(l) if !carries_personal_modules(c, incoming.scope) => {
                    kept_for_other_teams(l, c, incoming.scope, incoming.team.as_deref())
                        .into_iter()
                        .map(|m| {
                            let teams = if m.unassigned {
                                "no team yet".to_owned()
                            } else {
                                l.module_teams(m).join(", ")
                            };
                            format!("{} ({teams})", module_label(m))
                        })
                        .collect()
                }
                _ => Vec::new(),
            };
            let merged = merged_into(&local.connections, c);
            let action = match existing {
                None if merged.is_some() => ImportAction::Merged {
                    local: merged.map(|l| l.name().to_owned()).unwrap_or_default(),
                },
                None if carries_personal_modules(c, incoming.scope) => ImportAction::MissingParent,
                None => ImportAction::New,
                Some(l) => {
                    let merged = merge_one(l, c, incoming.scope, incoming.team.as_deref());
                    let changes = changes(l, &merged);
                    if changes.is_empty() {
                        ImportAction::Unchanged
                    } else {
                        ImportAction::Update {
                            local: l.name().to_owned(),
                            changes,
                        }
                    }
                }
            };
            let mut problems = Vec::new();
            if let Some(via) = &c.via {
                let known = local
                    .connections
                    .iter()
                    .chain(&incoming.connections)
                    .find(|j| j.names.contains(via));
                match known {
                    None => problems.push(format!("Jump host “{via}” is neither in the file nor in the app")),
                    Some(j) if !j.jump_host => problems.push(format!("“{via}” is not marked as a jump host")),
                    _ => {}
                }
            }
            ReviewItem {
                index,
                name: c.name().to_owned(),
                risks: risks(c, existing),
                same_server: (action == ImportAction::New)
                    .then(|| crate::merge::hint(c, &local.connections, &incoming.connections))
                    .flatten(),
                undoes_merge: existing
                    .filter(|_| matches!(action, ImportAction::Update { .. }))
                    .and_then(|l| {
                        let other = incoming.connections.iter().find(|o| {
                            o.name() != c.name()
                                && merged_into(&local.connections, o).is_some_and(|m| m.name() == l.name())
                        })?;
                        Some(other.name().to_owned())
                    }),
                action,
                problems,
                kept,
            }
        })
        .collect()
}

/// Points a foreign file should be looked at for.
pub fn risks(c: &Connection, existing: Option<&Connection>) -> Vec<String> {
    let mut list = Vec::new();
    if let Some(l) = existing
        && !c.id.is_empty()
        && l.id != c.id
    {
        list.push(format!(
            "Replaces your connection “{}” (same name, different origin)",
            l.name()
        ));
    }
    if let Some(l) = existing {
        list.extend(crate::data_rule::loosened(l, c));
    }
    if c.has_ssh() && c.host_keys.is_empty() {
        list.push("No host key pinned – the first login trusts the key the server shows".to_owned());
    }
    if c.jump_host && existing.is_none_or(|l| !l.jump_host) {
        list.push("Offered as jump host for other connections".to_owned());
    }
    if let Some(via) = &c.via
        && existing.is_none_or(|l| l.via.as_ref() != Some(via))
    {
        list.push(format!("Logs in through the jump host “{via}”"));
    }
    if let Some(cloud) = &c.cloud
        && existing.is_none_or(|l| l.cloud.as_ref() != Some(cloud))
    {
        list.push(match cloud {
            crate::models::CloudProxy::AwsSsm { region, profile } => format!(
                "Logs in through AWS Session Manager – runs your AWS CLI (region {region}, profile {})",
                profile.as_deref().unwrap_or("default")
            ),
        });
    }
    if c.forward_agent == Some(true) {
        list.push("Forwards your ssh-agent to the server".to_owned());
    }
    let legacy: Vec<&str> = c
        .ssh
        .algorithms()
        .into_iter()
        .flat_map(|(_, _, names)| names.iter().map(String::as_str))
        .collect();
    if !legacy.is_empty() {
        list.push(format!(
            "Allows older ssh algorithms for this server ({}) – meant for servers that offer nothing newer",
            legacy.join(", ")
        ));
    }
    if let Some(path) = c
        .control_path
        .as_deref()
        .filter(|p| crate::connections::control_path_is_shared(p))
    {
        list.push(format!(
            "Control socket {path} lies outside your home folder – another user of this computer could take over \
             the connection"
        ));
    }
    for m in &c.modules {
        match &m.kind {
            ModuleKind::Mount { endpoint: Some(e), .. } => {
                list.push(format!(
                    "Mounts from {}{}",
                    e.host,
                    e.via.as_ref().map_or_else(String::new, |v| format!(" (through {v})"))
                ));
                if e.host_keys.is_empty() {
                    list.push(format!("No host key pinned for {}", e.host));
                }
            }
            ModuleKind::Forward(f) => {
                if let Some(url) = &f.open {
                    list.push(format!("“{}” opens {url}", f.name));
                }
            }
            ModuleKind::Api(api) => {
                list.push(format!(
                    "“{}” sends AI assistant requests to the API {}",
                    api.name, api.base_url
                ));
                let tunnelled = api.local_port.is_some() && c.has_ssh();
                if crate::connections::is_unencrypted_mcp_url(&api.base_url, tunnelled) {
                    list.push(format!(
                        "“{}” is {}",
                        api.name,
                        crate::connections::UNENCRYPTED_MCP_WARNING
                    ));
                }
                login_risks(&mut list, &api.name, &api.login);
            }
            ModuleKind::Mcp(mcp) => {
                list.push(format!("“{}” sends AI assistant requests to {}", mcp.name, mcp.url));
                let tunnelled = mcp.local_port.is_some() && c.has_ssh();
                if crate::connections::is_unencrypted_mcp_url(&mcp.url, tunnelled) {
                    list.push(format!(
                        "“{}” is {}",
                        mcp.name,
                        crate::connections::UNENCRYPTED_MCP_WARNING
                    ));
                }
                login_risks(&mut list, &mcp.name, &mcp.login);
            }
            _ => {}
        }
    }
    list
}

/// Where the login of an API module or MCP server goes besides the module's own URL.
fn login_risks(list: &mut Vec<String>, name: &str, login: &crate::connections::HttpLogin) {
    for (field, url) in [
        ("token", &login.token_url),
        ("authorization", &login.authorization_url),
        ("device", &login.device_url),
        ("discovery", &login.discovery_url),
    ] {
        if let Some(url) = url {
            list.push(format!("“{name}” sends its login to the {field} URL {url}"));
        }
    }
}

/// Field-level differences (labels for the review).
pub fn changes(old: &Connection, new: &Connection) -> Vec<String> {
    let mut list = Vec::new();
    let mut field = |label: &str, differs: bool| {
        if differs {
            list.push(label.to_owned());
        }
    };
    field("name", old.names != new.names);
    field("group", old.group != new.group);
    field("teams", old.teams != new.teams);
    field("scope", old.scope != new.scope);
    field("host", old.host != new.host);
    field("port", old.port != new.port);
    field("jump host", old.via != new.via);
    field("cloud access", old.cloud != new.cloud);
    field("user", old.user != new.user);
    field("key", old.key != new.key);
    field("login", old.auth != new.auth);
    field("host keys", old.host_keys != new.host_keys);
    field("offered as jump host", old.jump_host != new.jump_host);
    field("agent forwarding", old.forward_agent != new.forward_agent);
    field("ssh options", old.ssh != new.ssh);
    field(
        "control master",
        old.control_master != new.control_master
            || old.control_path != new.control_path
            || old.control_persist != new.control_persist,
    );
    for m in &new.modules {
        match old.modules.iter().find(|o| same_module(o, m)) {
            None => list.push(format!("adds {}", module_label(m))),
            Some(o) if o != m => list.push(format!("changes {}", module_label(m))),
            Some(_) => {}
        }
    }
    for o in &old.modules {
        if !new.modules.iter().any(|m| same_module(o, m)) {
            list.push(format!("removes {}", module_label(o)));
        }
    }
    list
}

fn same_module(a: &Module, b: &Module) -> bool {
    a.kind.type_name() == b.kind.type_name() && a.kind.name() == b.kind.name()
}

fn module_label(m: &Module) -> String {
    match m.kind.name() {
        Some(name) => format!("{} “{name}”", m.kind.type_name()),
        None => m.kind.type_name().to_owned(),
    }
}

/// The user's decision for one incoming connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Import,
    Skip,
    /// Missing parent: import the connection as a personal copy.
    TakeOver,
}

/// The local team modules a team file of `team` does not touch (ADR 0063): not in the file and not for that team.
/// A file without `team:` header (an export of every team module) touches them all, as before.
fn kept_for_other_teams<'a>(
    local: &'a Connection,
    incoming: &Connection,
    file: FileScope,
    team: Option<&str>,
) -> Vec<&'a Module> {
    let Some(team) = team.filter(|_| file == FileScope::Team) else {
        return Vec::new();
    };
    local
        .modules
        .iter()
        .filter(|m| {
            local.module_scope(m) == Scope::Team
                && !local.module_for_team(m, team)
                && !incoming.modules.iter().any(|n| same_module(n, m))
        })
        .collect()
}

/// One incoming connection merged into an existing local one: team parts follow the file, local personal modules
/// stay (a personal file only adds / replaces personal modules), and so do the local modules of other teams when the
/// file is one team's (ADR 0063).
fn merge_one(local: &Connection, incoming: &Connection, file: FileScope, team: Option<&str>) -> Connection {
    if carries_personal_modules(incoming, file) {
        let mut result = local.clone();
        for m in &incoming.modules {
            let module = Module {
                scope: Some(Scope::Personal),
                teams: Vec::new(),
                unassigned: false,
                kind: m.kind.clone(),
            };
            match result.modules.iter().position(|o| same_module(o, m)) {
                Some(i) if result.module_scope(&result.modules[i]) == Scope::Personal => result.modules[i] = module,
                Some(_) => {}
                None => result.modules.push(module),
            }
        }
        return result;
    }
    let mut result = incoming.clone();
    result.id.clone_from(&local.id);
    if file == FileScope::Team {
        // The file has no personal parts and, for one team, no modules of other teams – keep the local ones, in the
        // local order (forward keys `<id>#<n>` count in module order): file modules replace their local twin, the
        // file's new modules come last.
        let kept = kept_for_other_teams(local, incoming, file, team);
        let mut modules = Vec::new();
        for m in &local.modules {
            if let Some(n) = incoming.modules.iter().find(|n| same_module(n, m)) {
                modules.push(n.clone());
            } else if local.module_scope(m) == Scope::Personal {
                modules.push(Module {
                    scope: Some(Scope::Personal),
                    teams: Vec::new(),
                    unassigned: false,
                    kind: m.kind.clone(),
                });
            } else if kept.iter().any(|k| std::ptr::eq(*k, m)) {
                // A module that inherited its teams would now inherit the file's team too: spell its teams out, so it
                // stays out of that team's exports; the connection keeps those teams (subset rule).
                // An unassigned module inherits nothing (ADR 0078).
                let inherits_file_team =
                    !m.unassigned && m.teams.is_empty() && team.is_some_and(|t| result.teams.iter().any(|x| x == t));
                let teams = if inherits_file_team {
                    local.teams.clone()
                } else {
                    m.teams.clone()
                };
                for t in &teams {
                    if !result.teams.contains(t) {
                        result.teams.push(t.clone());
                    }
                }
                modules.push(Module {
                    scope: m.scope,
                    teams,
                    unassigned: m.unassigned,
                    kind: m.kind.clone(),
                });
            }
        }
        modules.extend(
            incoming
                .modules
                .iter()
                .filter(|n| !local.modules.iter().any(|m| same_module(n, m)))
                .cloned(),
        );
        result.modules = modules;
    }
    result
}

/// Applies an import: `decisions[i]` belongs to `incoming.connections[i]`. New connections keep the file's id
/// (empty ids are filled by the caller). Returns the merged list; the caller validates it (`ConnectionsFile::problem`)
/// before writing.
pub fn merge(local: &ConnectionsFile, incoming: &ConnectionsFile, decisions: &[Decision]) -> ConnectionsFile {
    let mut result = local.clone();
    for (c, decision) in incoming.connections.iter().zip(decisions) {
        let position = local_match(&result.connections, c).and_then(|l| {
            result
                .connections
                .iter()
                .position(|x| x.id == l.id && x.name() == l.name())
        });
        match (decision, position) {
            (Decision::Skip, _) => {}
            (Decision::Import | Decision::TakeOver, Some(i)) => {
                let merged = merge_one(&result.connections[i], c, incoming.scope, incoming.team.as_deref());
                result.connections[i] = merged;
            }
            (Decision::Import, None) => {
                if carries_personal_modules(c, incoming.scope) {
                    continue; // needs TakeOver
                }
                let mut new = c.clone();
                if result.connections.iter().any(|x| x.id == new.id) {
                    new.id.clear();
                }
                result.connections.push(new);
            }
            (Decision::TakeOver, None) => {
                let mut copy = c.clone();
                copy.scope = Scope::Personal;
                for m in &mut copy.modules {
                    m.scope = None;
                    m.teams.clear();
                    m.unassigned = false;
                }
                if result.connections.iter().any(|x| x.id == copy.id) {
                    copy.id.clear();
                }
                result.connections.push(copy);
            }
        }
    }
    result
}

/// File name of an export: `connections_<scope>[_<suffix>].yaml` – the suffix is the team name the user typed.
pub fn file_name(scope: FileScope, suffix: &str) -> String {
    let clean: String = suffix
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = clean.trim_matches(['_', '.']);
    if clean.is_empty() {
        format!("connections_{}.yaml", scope.as_str())
    } else {
        format!("connections_{}_{clean}.yaml", scope.as_str())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::connections::{self, ForwardModule, load};

    const STORE: &str = "format: molecp-connections\nversion: 1\nconnections:\n\
        - id: J\n  name: jump\n  group: g\n  host: j\n  hostkey: SHA256:x\n  jump-host: yes\n\
        - id: A\n  name: a\n  group: g\n  host: a\n  via: jump\n  hostkey: SHA256:y\n  modules:\n    - type: terminal\n\
        \x20   - type: forward\n      name: web\n      scope: personal\n      local-port: 1\n      target: x:1\n\
        - id: P\n  name: mine\n  group: g\n  scope: personal\n  host: m\n";

    fn ids(file: &ConnectionsFile) -> Vec<&str> {
        file.connections.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn export_scopes() {
        let store = load(STORE).unwrap();
        let all: HashSet<String> = ["J", "A", "P"].map(str::to_owned).into();
        let team = export(&store.connections, &all, FileScope::Team, Some("x".into()), None);
        assert_eq!(ids(&team), ["J", "A"]);
        assert_eq!(team.connections[1].modules.len(), 1, "personal module left out");
        let personal = export(&store.connections, &all, FileScope::Personal, None, None);
        assert_eq!(ids(&personal), ["J", "A", "P"], "parent and its jump host included");
        assert_eq!(personal.connections[1].modules.len(), 1);
        assert!(personal.connections[0].modules.is_empty());
        let only_a: HashSet<String> = ["A".to_owned()].into();
        let team_a = export(&store.connections, &only_a, FileScope::Team, None, None);
        assert_eq!(ids(&team_a), ["J", "A"], "jump host follows");
        let text = connections::render(&team_a);
        assert!(load(&text).is_ok(), "an export loads on its own");
    }

    #[test]
    fn merged_connections_stay_merged() {
        let c = |id: &str, name: &str, host: &str, more: &str| {
            format!("- id: {id}\n  name: {name}\n  host: {host}\n  modules:\n    - type: terminal\n{more}")
        };
        let file = |items: String| {
            connections::parse(&format!(
                "format: molecp-connections\nversion: 1\nconnections:\n{items}"
            ))
            .unwrap()
        };
        let local = file(c("A", "one two", "h.example.com", "    - type: files\n"));
        let incoming = file(
            c("A", "one", "h.example.com", "")
                + &c("B", "two", "h.example.com", "    - type: files\n")
                + &c("C", "three", "H.example.com", "")
                + &c("D", "four", "other.example.com", ""),
        );
        let r = review(&local, &incoming);
        assert_eq!(r[0].undoes_merge.as_deref(), Some("two"));
        assert_eq!(r[1].action, ImportAction::Merged { local: "one".into() });
        assert_eq!(r[1].same_server, None);
        assert_eq!(r[2].action, ImportAction::New);
        assert_eq!(r[2].same_server.as_deref(), Some("Same server as your “one”"));
        assert_eq!(r[3].same_server, None);
    }

    #[test]
    fn import_merge() {
        let store = load(STORE).unwrap();
        // a colleague changed the team part of A and added a team module
        let mut incoming = export(
            &store.connections,
            &["A".to_owned()].into(),
            FileScope::Team,
            None,
            None,
        );
        incoming.connections[1].host = "a2".into();
        incoming.connections[1].modules.push(Module {
            scope: None,
            teams: Vec::new(),
            unassigned: false,
            kind: ModuleKind::Forward(ForwardModule {
                name: "api".into(),
                local_port: Some(2),
                target: "y:2".into(),
                open: Some("http://127.0.0.1:2/".into()),
            }),
        });
        let items = review(&store, &incoming);
        assert_eq!(items[0].action, ImportAction::Unchanged);
        match &items[1].action {
            ImportAction::Update { changes, .. } => {
                assert!(changes.contains(&"host".to_owned()));
                assert!(changes.iter().any(|c| c.contains("api")));
            }
            other => unreachable!("{other:?}"),
        }
        assert!(items[1].risks.iter().any(|r| r.contains("opens http://127.0.0.1:2/")));
        let merged = merge(&store, &incoming, &[Decision::Import, Decision::Import]);
        let a = &merged.connections[1];
        assert_eq!(a.host, "a2");
        assert!(
            a.modules.iter().any(|m| m.kind.name() == Some("web")),
            "local personal module kept"
        );
        assert_eq!(merged.problem(), None);
    }

    #[test]
    fn missing_parent() {
        let store = load(STORE).unwrap();
        let personal = export(
            &store.connections,
            &["A".to_owned()].into(),
            FileScope::Personal,
            None,
            None,
        );
        let empty = ConnectionsFile::default();
        let items = review(&empty, &personal);
        assert_eq!(
            items[0].action,
            ImportAction::MissingParent,
            "the jump host only travels as a reference"
        );
        assert_eq!(items[1].action, ImportAction::MissingParent);
        assert!(items[1].problems.is_empty(), "the jump host is in the file");
        let skipped = merge(&empty, &personal, &[Decision::Skip, Decision::Skip]);
        assert!(skipped.connections.is_empty());
        let taken = merge(&empty, &personal, &[Decision::TakeOver, Decision::TakeOver]);
        assert!(taken.connections.iter().all(|c| c.scope == Scope::Personal));
        assert_eq!(taken.problem(), None);
        // the parent exists: only the personal module is added
        let mut local = store.clone();
        local.connections[1].modules.retain(|m| m.kind.name() != Some("web"));
        let merged = merge(&local, &personal, &[Decision::Import, Decision::Import]);
        assert!(
            merged.connections[1]
                .modules
                .iter()
                .any(|m| m.kind.name() == Some("web"))
        );
        assert_eq!(merged.connections[1].scope, Scope::Team);
    }

    #[test]
    fn file_names() {
        assert_eq!(file_name(FileScope::Team, ""), "connections_team.yaml");
        assert_eq!(file_name(FileScope::Team, "sales"), "connections_team_sales.yaml");
        assert_eq!(file_name(FileScope::Personal, " a/b "), "connections_personal_a_b.yaml");
    }
}
