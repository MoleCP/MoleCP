//! Connections to the same server and merging two into one (ADR 0086): the hint in the editor, the preview of the merge
//! dialog, the merge itself. The rules are in `molecp_core::merge`; here this computer's settings follow.

use std::collections::BTreeMap;

use molecp_core::connections::{Connection, ConnectionsFile, HttpAuth, ModuleKind};
use molecp_core::data_rule;
use molecp_core::merge::{self, Choices, Fate, Merged, Moves, Row, Side};
use molecp_core::models::{AiAccess, LoginAuth};
use molecp_core::versions::Reason;
use molecp_data::store::Ui;
use molecp_engine::OpenParts;
use molecp_engine::settings::{FileModuleSettings, Settings, ToolReview};
use molecp_ssh::secrets::{Secret, StoredSecret};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use super::drafts::{self, ConnectionDraft};
use super::editor::{DraftsPayload, payload};
use super::{CmdResult, blocking};
use crate::core::AppCore;

/// Two drafts that lead to the same server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateView {
    /// Draft ids.
    pub a: String,
    pub b: String,
    pub same_login: bool,
    /// "It's Intended" on this computer.
    pub intended: bool,
}

/// Settings key of a pair: both ids, sorted.
fn pair_key(a: &str, b: &str) -> Option<String> {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    (!a.is_empty() && a != b).then(|| format!("{a} {b}"))
}

fn duplicates(drafts: &[ConnectionDraft], settings: &Settings) -> Vec<DuplicateView> {
    let connections = drafts::to_file(drafts).connections;
    let identity = |i: usize| {
        let name = drafts[i].original_name.as_ref()?;
        settings.identity_assignments.get(name)
    };
    merge::duplicates(&connections)
        .into_iter()
        .map(|(a, b)| DuplicateView {
            a: drafts[a].id.clone(),
            b: drafts[b].id.clone(),
            same_login: merge::same_login(&connections[a], &connections[b]) && identity(a) == identity(b),
            intended: pair_key(&connections[a].id, &connections[b].id)
                .is_some_and(|k| settings.intended_duplicates.contains(&k)),
        })
        .collect()
}

#[tauri::command]
pub async fn connections_duplicates(app: AppHandle, drafts: Vec<ConnectionDraft>) -> CmdResult<Vec<DuplicateView>> {
    blocking(app, move |core, _| Ok(duplicates(&drafts, &core.settings()))).await
}

/// "It's Intended" / "Show Hint Again" for two saved connections (their ids).
#[tauri::command]
pub async fn connections_duplicate_intended(app: AppHandle, a: String, b: String, on: bool) -> CmdResult<()> {
    blocking(app, move |core, _| {
        let file = core.catalog().file;
        let known = |id: &String| file.connections.iter().any(|c| &c.id == id);
        let key = pair_key(&a, &b)
            .filter(|_| known(&a) && known(&b))
            .ok_or("Save the connections first.")?;
        core.update_settings(|s| {
            if on {
                s.intended_duplicates.insert(key.clone());
            } else {
                s.intended_duplicates.remove(&key);
            }
        });
        Ok(())
    })
    .await
}

/// `kept` or `other` (= the value of the connection that is merged into it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SideView {
    #[default]
    Kept,
    Other,
}

impl From<SideView> for Side {
    fn from(side: SideView) -> Self {
        match side {
            SideView::Kept => Self::Kept,
            SideView::Other => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChoicesView {
    pub address: SideView,
    pub login: Option<SideView>,
    pub group: SideView,
    pub host_key: SideView,
    pub mount: SideView,
    /// Index of the module in the other connection → its new name.
    pub names: BTreeMap<usize, String>,
}

impl From<ChoicesView> for Choices {
    fn from(c: ChoicesView) -> Self {
        Self {
            address: c.address.into(),
            login: c.login.map(Into::into),
            group: c.group.into(),
            host_key: c.host_key.into(),
            mount: c.mount.into(),
            names: c.names,
        }
    }
}

/// One of the two connections, with the values the dialog offers where they differ.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SideInfo {
    pub name: String,
    pub address: String,
    pub login: String,
    pub group: String,
    pub host_keys: Vec<String>,
    pub mount: Option<String>,
    pub modules: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeRow {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub name: String,
    pub detail: String,
    pub local_port: Option<i64>,
    pub teams: Vec<String>,
    pub personal: bool,
    /// `kept`, `both`, `added`, `renamed`, `dropped`.
    pub fate: &'static str,
    pub dropped_port: Option<i64>,
    /// Index and former name of a renamed module.
    pub index: Option<usize>,
    pub from: Option<String>,
}

/// What moves to the connection that stays besides its modules.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovesView {
    pub favorites: Vec<String>,
    pub database_logins: usize,
    pub queries: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // independent questions of the dialog
pub struct MergeView {
    pub kept: SideInfo,
    pub other: SideInfo,
    pub address_differs: bool,
    pub login_differs: bool,
    pub group_differs: bool,
    pub host_key_differs: bool,
    pub mount_differs: bool,
    pub becomes_team: bool,
    pub not_taken: Vec<&'static str>,
    pub rows: Vec<MergeRow>,
    pub moves: MovesView,
    /// Open connections of the other one – they are closed.
    pub open: OpenParts,
    /// Glossary terms limited to the other connection by its name: they are not changed.
    pub glossary_terms: usize,
    /// Why it cannot be merged like this.
    pub problem: Option<String>,
}

fn login_text(c: &Connection, settings: &Settings) -> String {
    if let Some(id) = settings.identity_assignments.get(c.name())
        && let Some(identity) = settings.ssh_identities.iter().find(|i| &i.id == id)
    {
        return format!("your identity {}", identity.title());
    }
    let mut text = c.user.clone().unwrap_or_else(|| "your default identity".to_owned());
    if c.auth == Some(LoginAuth::Password) {
        text.push_str(" · password");
    } else if let Some(key) = &c.key {
        text = format!("{text} · key {key}");
    }
    text
}

fn side_info(c: &Connection, settings: &Settings) -> SideInfo {
    let port = c
        .port
        .filter(|p| *p != 22)
        .map_or_else(String::new, |p| format!(":{p}"));
    let via = c.via.as_ref().map_or_else(String::new, |v| format!(" via {v}"));
    SideInfo {
        name: c.name().to_owned(),
        address: if c.has_ssh() {
            format!("{}{port}{via}", c.host)
        } else {
            "no host".to_owned()
        },
        login: login_text(c, settings),
        group: c.group.clone(),
        host_keys: c.host_keys.clone(),
        mount: c.modules.iter().find_map(|m| match &m.kind {
            ModuleKind::Mount { path, .. } => Some(path.clone()),
            _ => None,
        }),
        modules: c.modules.len(),
    }
}

fn row(r: &Row) -> MergeRow {
    let kind = &r.module.kind;
    let (detail, local_port) = match kind {
        ModuleKind::Terminal => (String::new(), None),
        ModuleKind::Files { path, .. } => (path.clone().unwrap_or_default(), None),
        ModuleKind::Mount { path, .. } => (path.clone(), None),
        ModuleKind::Database(d) => (format!("{} · {}", d.engine.title(), d.target), d.local_port),
        ModuleKind::Forward(f) => (f.target.clone(), f.local_port),
        ModuleKind::Mcp(m) => (m.url.clone(), m.local_port),
        ModuleKind::Folder(f) => (f.path.clone(), None),
        ModuleKind::Api(a) => (a.base_url.clone(), a.local_port),
        ModuleKind::Logs(l) => (l.path.clone().or_else(|| l.table.clone()).unwrap_or_default(), None),
    };
    let (fate, dropped_port, index, from) = match &r.fate {
        Fate::Kept => ("kept", None, None, None),
        Fate::Both { dropped_port } => ("both", *dropped_port, None, None),
        Fate::Added => ("added", None, None, None),
        Fate::Renamed { index, from } => ("renamed", None, Some(*index), Some(from.clone())),
        Fate::Dropped => ("dropped", None, None, None),
    };
    MergeRow {
        kind: kind.type_name(),
        name: kind.name().unwrap_or_default().to_owned(),
        detail,
        local_port,
        teams: r.teams.clone(),
        personal: r.personal,
        fate,
        dropped_port,
        index,
        from,
    }
}

/// The merged file as text – checked like the editor's Save.
fn checked_text(file: &ConnectionsFile) -> Result<String, String> {
    let drafts: Vec<ConnectionDraft> = file.connections.iter().map(ConnectionDraft::from_connection).collect();
    drafts::render_checked(&drafts, molecp_platform::ids::new_uuid)
}

fn merged(core: &AppCore, keep: &str, other: &str, choices: &Choices) -> CmdResult<(ConnectionsFile, Merged)> {
    let file = core.catalog().file;
    let settings = core.settings();
    let identity = |id: &str| {
        let name = file.connections.iter().find(|c| c.id == id)?.name();
        settings.identity_assignments.get(name).map(String::as_str)
    };
    let result = merge::merge(&file, (keep, other), (identity(keep), identity(other)), choices)?;
    Ok((file, result))
}

/// Terms of the glossary files that name the connection as their scope.
fn glossary_terms(core: &AppCore, connection: &str) -> usize {
    let settings = core.settings();
    let paths =
        molecp_data::glossary_store::all_paths(settings.glossary_path.as_deref(), &settings.glossary_extra_paths);
    let names = |scope: &str| {
        let server = scope.split_once('/').map_or(scope, |(server, _)| server);
        server.trim().eq_ignore_ascii_case(connection)
    };
    molecp_data::glossary_store::load_for_mcp(&paths)
        .entries
        .iter()
        .filter(|e| {
            e.scopes.iter().any(|s| names(s))
                || e.bound_tables()
                    .iter()
                    .any(|(_, s)| s.as_ref().is_some_and(|s| names(&s.text())))
        })
        .count()
}

#[tauri::command]
pub async fn connections_merge_preview(
    app: AppHandle,
    keep: String,
    other: String,
    choices: ChoicesView,
) -> CmdResult<MergeView> {
    blocking(app, move |core, _| {
        let (file, m) = merged(core, &keep, &other, &choices.into())?;
        let settings = core.settings();
        let info = |id: &str| {
            let c = file.connections.iter().find(|c| c.id == id);
            c.map(|c| side_info(c, &settings))
                .ok_or("The connection no longer exists.")
        };
        let from = m.moves.from.as_str();
        let in_favorite = |g: &&molecp_engine::settings::FavoriteGroup| {
            g.server_ids
                .iter()
                .any(|e| molecp_catalog::favorites::member(e).0 == from)
        };
        let queries = molecp_data::store::query_map(&settings.ui);
        let saved = |source: &String| {
            let tabs = queries.get(source)?;
            Some(tabs.iter().filter(|t| !t.sql.trim().is_empty()).count())
        };
        Ok(MergeView {
            kept: info(&keep)?,
            other: info(&other)?,
            address_differs: m.address_differs,
            login_differs: m.login_differs,
            group_differs: m.group_differs,
            host_key_differs: m.host_key_differs,
            mount_differs: m.mount_differs,
            becomes_team: m.becomes_team,
            not_taken: m.not_taken.clone(),
            rows: m.rows.iter().map(row).collect(),
            moves: MovesView {
                favorites: settings
                    .favorite_groups
                    .iter()
                    .filter(in_favorite)
                    .map(|g| g.name.clone())
                    .collect(),
                database_logins: moved_logins(&settings, &m.moves).len(),
                queries: m.moves.sources.keys().filter_map(saved).sum(),
            },
            open: core.engine.open_parts(from),
            glossary_terms: glossary_terms(core, from),
            problem: checked_text(&m.file).err(),
        })
    })
    .await
}

/// Database logins that go to a database without one (new source id → login).
fn moved_logins(settings: &Settings, moves: &Moves) -> BTreeMap<String, String> {
    let assigned = &settings.database_login_assignments;
    moves
        .sources
        .iter()
        .filter(|(_, new)| !assigned.contains_key(*new))
        .filter_map(|(old, new)| Some((new.clone(), assigned.get(old)?.clone())))
        .collect()
}

/// AI access of a files / mount module both had: an own setting of this computer may only close, compared with what the
/// merged module says (`written`).
fn stricter_ai(kept: Option<&str>, other: Option<&str>, written: AiAccess) -> Option<String> {
    let rank = |a: &str| ["auto", "named", "off"].iter().position(|x| *x == a).unwrap_or(2);
    let (kept_effective, other) = (kept.unwrap_or(written.as_str()), other?.to_owned());
    if rank(&other) > rank(kept_effective) {
        Some(other)
    } else {
        kept.map(str::to_owned)
    }
}

/// Reviewed tools / operations of a module both had: excluded in one = excluded, else the one that asks (write).
fn stricter_reviews(kept: &mut BTreeMap<String, ToolReview>, other: BTreeMap<String, ToolReview>) {
    let rank = |r: &ToolReview| match r.access.as_str() {
        "read" => 0,
        "write" => 1,
        _ => 2,
    };
    for (tool, review) in other {
        match kept.get(&tool) {
            Some(k) if rank(k) >= rank(&review) => {}
            _ => {
                kept.insert(tool, review);
            }
        }
    }
}

/// This computer's settings after a merge. What only one of the two has follows; where both have something, the connection
/// that stays wins – except protection (rules, AI block), which adds up. Entries keyed by the id of the former
/// connection stay: restoring the version before the merge (ADR 0082) finds its reviews and logins again.
fn apply_merge(s: &mut Settings, moves: &Moves, merged: &Connection, login: Side) {
    let (from, to) = (moves.from.as_str(), moves.to.as_str());
    let key = |server: &str, module: &str| format!("{server}/{module}");

    // Connect: shown when one of them was; modules of the one that was not stay switched off
    let (from_on, to_on) = (s.connect_servers.remove(from), s.connect_servers.contains(to));
    let prefix = key(from, "");
    let off: Vec<String> = s
        .disabled_modules
        .iter()
        .filter(|k| k.starts_with(&prefix))
        .cloned()
        .collect();
    for k in &off {
        s.disabled_modules.remove(k);
    }
    for (old, new) in &moves.devices {
        if moves.both.contains(new) {
            // on when it was on in one of them
            if from_on && !off.contains(&key(from, old)) {
                s.disabled_modules.remove(&key(to, new));
            }
        } else if off.contains(&key(from, old)) || (to_on && !from_on) {
            s.disabled_modules.insert(key(to, new));
        }
    }
    if from_on {
        s.connect_servers.insert(to.to_owned());
    }
    if s.selected_servers.remove(from) {
        s.selected_servers.insert(to.to_owned());
    }

    for group in &mut s.favorite_groups {
        molecp_catalog::favorites::merge_server(group, moves);
    }
    let mut recent = Vec::new();
    for mut used in std::mem::take(&mut s.recent_connections) {
        if molecp_catalog::favorites::member(&used.entry).0 == from {
            let Some(entry) = molecp_catalog::favorites::merged_entries(&used.entry, moves)
                .into_iter()
                .next()
            else {
                continue;
            };
            used.entry = entry;
        }
        if !recent
            .iter()
            .any(|r: &molecp_engine::settings::RecentUse| r.entry == used.entry)
        {
            recent.push(used);
        }
    }
    s.recent_connections = recent;

    // the login the user chose, as an identity of this computer
    let former = s.identity_assignments.remove(from);
    if login == Side::Other {
        match former {
            Some(identity) => s.identity_assignments.insert(to.to_owned(), identity),
            None => s.identity_assignments.remove(to),
        };
    }

    let taken: Vec<(&String, i64)> = moves
        .forwards
        .iter()
        .filter_map(|(old, new)| Some((new, s.port_overrides.remove(old)?)))
        .collect();
    for (new, port) in taken {
        s.port_overrides.entry(new.clone()).or_insert(port);
    }

    let mount_moved = moves.files.contains_key(FileModuleSettings::MOUNT);
    for overrides in [&mut s.mount_overrides, &mut s.sftp_user_overrides] {
        let value = overrides.remove(from);
        if moves.mount_replaced {
            overrides.remove(to);
        }
        if let Some(value) = value.filter(|_| mount_moved) {
            overrides.entry(to.to_owned()).or_insert(value);
        }
    }
    if moves.mount_replaced {
        s.file_module_settings.remove(&key(to, FileModuleSettings::MOUNT));
    }
    for (old, new) in &moves.files {
        if let Some(value) = s.file_module_settings.remove(&key(from, old)) {
            let module = merged.modules.iter().find(|m| match &m.kind {
                ModuleKind::Files { name, .. } => name.as_deref().unwrap_or("files") == new,
                ModuleKind::Mount { .. } => new == FileModuleSettings::MOUNT,
                _ => false,
            });
            let written = module.and_then(|m| m.kind.file_ai()?.access).unwrap_or(AiAccess::Off);
            let both = module.is_some_and(|m| moves.both.contains(&m.kind.device_key()));
            let kept = s.file_module_settings.entry(key(to, new));
            if both {
                let kept = kept.or_default();
                kept.ai = stricter_ai(kept.ai.as_deref(), value.ai.as_deref(), written);
            } else {
                kept.or_insert(value);
            }
        }
    }

    let logins = moved_logins(s, moves);
    s.database_login_assignments.extend(logins);
    for (old, new) in &moves.sources {
        s.database_login_assignments.remove(old);
        // a copy that was encrypted for one of them stays encrypted
        if s.sqlite_cache_plain.remove(old) && !moves.sources_both.contains(new) {
            s.sqlite_cache_plain.insert(new.clone());
        }
    }
    for (old, new) in &moves.modules {
        if let Some(rules) = s.data_rules.remove(&data_rule::key(from, old)) {
            let list = s.data_rules.entry(data_rule::key(to, new)).or_default();
            for rule in rules {
                if !list.contains(&rule) {
                    list.push(rule);
                }
            }
        }
        let (old, new) = (key(&moves.from_id, old), key(&moves.to_id, new));
        if let Some(value) = s.mcp_remote.get(&old).cloned() {
            if let Some(kept) = s.mcp_remote.get_mut(&new) {
                kept.write_access &= value.write_access;
                stricter_reviews(&mut kept.tools, value.tools);
            } else {
                s.mcp_remote.insert(new.clone(), value);
            }
        }
        if let Some(value) = s.api_modules.get(&old).cloned() {
            if let Some(kept) = s.api_modules.get_mut(&new) {
                kept.write_access &= value.write_access;
                stricter_reviews(&mut kept.operations, value.operations);
            } else {
                s.api_modules.insert(new, value);
            }
        }
    }
    if let Some(since) = s.ai_blocked.get(&moves.from_id).copied() {
        s.ai_blocked.entry(moves.to_id.clone()).or_insert(since);
    }
    let ui: &mut Ui = &mut s.ui;
    molecp_data::store::move_sources(ui, &moves.sources);
}

/// Login values of MCP / API modules (stored by the connection's id) for the merged connection, read before anything
/// changes: values that are locked now would otherwise be missing without a word.
fn module_logins(core: &AppCore, other: &Connection, moves: &Moves) -> CmdResult<Vec<(String, Secret)>> {
    let mut list = Vec::new();
    for m in &other.modules {
        let (kind, login) = match &m.kind {
            ModuleKind::Mcp(x) => ("mcp", &x.login),
            ModuleKind::Api(x) => ("api", &x.login),
            _ => continue,
        };
        let Some((old, new)) = m.kind.name().and_then(|n| Some((n, moves.modules.get(n)?))) else {
            continue;
        };
        if login.auth == HttpAuth::None {
            continue;
        }
        let read = |id: &str, module: &str| core.secrets.stored_secret(&format!("{kind} {id}/{module}"), true);
        match read(&moves.from_id, old) {
            StoredSecret::NotSaved => {}
            StoredSecret::Found(value) => {
                if matches!(read(&moves.to_id, new), StoredSecret::NotSaved) {
                    list.push((format!("{kind} {}/{new}", moves.to_id), value));
                }
            }
            StoredSecret::Locked | StoredSecret::Unreadable => {
                return Err(format!(
                    "The saved login of “{old}” cannot be read while the saved values are locked. Unlock them (Settings → Logins \
                     & Keychain), then merge again – nothing was changed."
                ));
            }
        }
    }
    Ok(list)
}

/// Merges `other` into `keep` (connection ids) and saves. Open connections of `other` are closed first.
#[tauri::command]
pub async fn connections_merge(
    app: AppHandle,
    keep: String,
    other: String,
    choices: ChoicesView,
) -> CmdResult<DraftsPayload> {
    blocking(app, move |core, _| {
        let choices: Choices = choices.into();
        let (file, m) = merged(core, &keep, &other, &choices)?;
        if m.login_differs && choices.login.is_none() {
            return Err("The logins differ – choose the one that stays.".into());
        }
        let text = checked_text(&m.file)?;
        let moves = &m.moves;
        let former = file.connections.iter().find(|c| c.id == other);
        let logins = former.map_or_else(|| Ok(Vec::new()), |c| module_logins(core, c, moves))?;
        if !core
            .engine
            .end_connection(&moves.from, "Merged into another connection")
        {
            return Err(format!(
                "“{}” could not be disconnected – close what uses its mount or tunnels, then merge again.",
                moves.from
            ));
        }
        core.access.store(&text, Reason::Merged, &mut || {
            core.update_settings(|s| {
                apply_merge(
                    s,
                    moves,
                    &m.file.connections[m.index],
                    choices.login.unwrap_or_default(),
                );
            });
            // confirmed tables and columns (ADR 0083): the state of the connection that stays wins
            let states: Vec<(String, String)> = moves
                .modules
                .iter()
                .map(|(old, new)| (data_rule::key(&moves.from, old), data_rule::key(&moves.to, new)))
                .filter(|(_, new)| core.updater.rules.stamp(new).is_empty())
                .collect();
            core.updater.rules.rename(&states);
            let mut sources = moves.sources.clone();
            for (old, new) in &moves.modules {
                sources.insert(format!("mcp:{}/{old}", moves.from), format!("mcp:{}/{new}", moves.to));
            }
            core.query_history.move_sources(&sources);
            for (old, new) in &moves.modules {
                core.apis
                    .copy_spec(&format!("{}/{old}", moves.from_id), &format!("{}/{new}", moves.to_id));
            }
        })?;
        for (account, value) in &logins {
            core.secrets.save(account, value);
        }
        core.access.connections_changed(Reason::Merged);
        Ok(payload(core))
    })
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use molecp_core::connections;
    use molecp_engine::settings::{FavoriteGroup, RecentUse};

    use super::*;

    const FILE: &str = "format: molecp-connections\nversion: 1\nconnections:\n\
        - id: A\n  name: a\n  host: h.example.com\n  modules:\n    - type: terminal\n    - type: database\n      name: mysql\n\
        \x20     engine: mysql\n      local-port: 33238\n      target: /run/mysqld.sock\n\
        - id: B\n  name: b\n  host: h.example.com\n  modules:\n    - type: terminal\n    - type: database\n      name: mysql\n\
        \x20     engine: mysql\n      local-port: 33240\n      target: /run/mysqld.sock\n    - type: database\n      name: pg\n\
        \x20     engine: postgresql\n      local-port: 33241\n      target: 127.0.0.1:5432\n    - type: files\n    - type: mount\n\
        \x20     path: /x\n      mount: x\n";

    fn follow(s: &mut Settings, file: &str, login: Side) {
        let file = connections::load(file).unwrap();
        let m = merge::merge(&file, ("A", "B"), (None, None), &Choices::default()).unwrap();
        checked_text(&m.file).unwrap();
        apply_merge(s, &m.moves, &m.file.connections[m.index], login);
    }

    #[test]
    fn hints() {
        let drafts: Vec<_> = connections::load(FILE)
            .unwrap()
            .connections
            .iter()
            .map(ConnectionDraft::from_connection)
            .collect();
        let mut s = Settings::default();
        let found = duplicates(&drafts, &s);
        assert_eq!(found.len(), 1);
        assert!(found[0].same_login && !found[0].intended);
        s.intended_duplicates.insert(pair_key("B", "A").unwrap());
        s.identity_assignments.insert("a".into(), "i".into());
        let found = duplicates(&drafts, &s);
        assert!(!found[0].same_login && found[0].intended);
        assert_eq!(pair_key("", "A"), None);
    }

    #[test]
    fn settings_follow() {
        let mut s = Settings {
            connect_servers: ["a".to_owned(), "b".to_owned()].into(),
            selected_servers: ["b".to_owned()].into(),
            disabled_modules: ["b/pg".to_owned(), "a/mysql".to_owned()].into(),
            port_overrides: BTreeMap::from([("a".into(), 1), ("b".into(), 2), ("b#1".into(), 3)]),
            mount_overrides: BTreeMap::from([("b".into(), "y".into())]),
            identity_assignments: BTreeMap::from([("b".into(), "i".into())]),
            database_login_assignments: BTreeMap::from([
                ("a".into(), "l1".into()),
                ("b".into(), "l2".into()),
                ("b/pg".into(), "l3".into()),
            ]),
            data_rules: BTreeMap::from([
                ("a/mysql".into(), vec!["x.y".into()]),
                ("b/mysql".into(), vec!["x.y".into(), "x.z".into()]),
            ]),
            ai_blocked: BTreeMap::from([("B".into(), 7)]),
            favorite_groups: vec![FavoriteGroup {
                server_ids: vec!["b".into()],
                ..FavoriteGroup::default()
            }],
            recent_connections: vec![RecentUse {
                entry: "b+pg".into(),
                at: 1,
            }],
            ..Settings::default()
        };
        follow(&mut s, FILE, Side::Kept);
        assert_eq!(s.connect_servers, ["a".to_owned()].into());
        assert_eq!(s.selected_servers, ["a".to_owned()].into());
        // mysql was on in b: it stays reachable; pg was switched off there
        assert_eq!(s.disabled_modules, ["a/pg".to_owned()].into());
        assert_eq!(s.port_overrides, BTreeMap::from([("a".into(), 1), ("a#1".into(), 3)]));
        assert_eq!(s.mount_overrides["a"], "y");
        assert!(s.identity_assignments.is_empty());
        assert_eq!(
            s.database_login_assignments,
            BTreeMap::from([("a".into(), "l1".into()), ("a/pg".into(), "l3".into())])
        );
        assert_eq!(s.data_rules["a/mysql"], ["x.y", "x.z"]);
        assert_eq!(s.ai_blocked["A"], 7);
        assert_eq!(s.favorite_groups[0].server_ids, ["a+mysql", "a+pg", "a:mount"]);
        assert_eq!(s.recent_connections[0].entry, "a+pg");
    }

    #[test]
    fn modules_outside_connect_stay_out() {
        let mut s = Settings {
            connect_servers: ["a".to_owned()].into(),
            identity_assignments: BTreeMap::from([("b".into(), "i".into())]),
            ..Settings::default()
        };
        follow(&mut s, FILE, Side::Other);
        let off: Vec<_> = s.disabled_modules.iter().map(String::as_str).collect();
        assert_eq!(off, ["a/:files", "a/:mount", "a/pg"]);
        assert_eq!(s.identity_assignments["a"], "i");
    }
    #[test]
    fn assistants_never_get_more() {
        let api = "    - type: files\n      ai: auto\n    - type: api\n      name: billing\n      base-url: https://api.example.com\n      spec: /o.json\n";
        let file = format!(
            "format: molecp-connections\nversion: 1\nconnections:\n- id: A\n  name: a\n  host: h\n  modules:\n{api}- id: B\n  name: b\n  host: h\n  modules:\n{api}"
        );
        let review = |access: &str| ToolReview {
            fingerprint: "f".into(),
            access: access.into(),
        };
        let mut s = Settings::default();
        for (id, write, get, delete) in [("A", true, "read", "write"), ("B", false, "excluded", "read")] {
            let module = s.api_modules.entry(format!("{id}/billing")).or_default();
            module.write_access = write;
            module.operations = BTreeMap::from([("get".into(), review(get)), ("delete".into(), review(delete))]);
        }
        let own = |ai: &str| FileModuleSettings {
            ai: Some(ai.into()),
            ..FileModuleSettings::default()
        };
        s.file_module_settings.insert("b/files".into(), own("named"));
        follow(&mut s, &file, Side::Kept);
        let module = &s.api_modules["A/billing"];
        assert!(!module.write_access);
        assert_eq!(module.operations["get"].access, "excluded");
        assert_eq!(module.operations["delete"].access, "write");
        assert_eq!(s.file_module_settings["a/files"].ai.as_deref(), Some("named"));
        // an own setting of the former connection never opens a module
        assert_eq!(stricter_ai(None, Some("auto"), AiAccess::Off), None);
        assert_eq!(
            stricter_ai(Some("named"), Some("off"), AiAccess::Auto).as_deref(),
            Some("off")
        );
    }
}
