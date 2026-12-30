//! Connections to the same server and merging two connections into one (ADR 0086), pure. The app shows the hint and the
//! dialog, writes the file and moves this computer's settings along [`Moves`].
//!
//! Merging must not open anything: a module that is in both connections gets the data rules of both and the stricter AI
//! access, and no module ends up in a team export it was not in before.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::connections::{Connection, ConnectionsFile, FileAi, Module, ModuleKind, Scope, SummaryPolicy};
use crate::models::{AiAccess, CloudProxy, DatabaseEngine, DatabaseTls};

/// Host (lower case), port and the way to it.
type Place = (String, i64, Option<String>, Option<CloudProxy>);

/// Where a connection leads. The jump host by its first name (it may be written with a further one); behind another jump
/// host the same address can be another machine. Names are never resolved: an IP address and a DNS name stay different.
fn place(c: &Connection, all: &[Connection]) -> Option<Place> {
    let via = c.via.as_ref().map(|via| {
        all.iter()
            .find(|j| j.names.contains(via))
            .map_or_else(|| via.clone(), |j| j.name().to_owned())
    });
    c.has_ssh()
        .then(|| (c.host.to_ascii_lowercase(), c.port.unwrap_or(22), via, c.cloud.clone()))
}

/// Same host, port and route? `all` = the connections their jump hosts are looked up in.
pub fn same_server(a: &Connection, b: &Connection, all: &[Connection]) -> bool {
    place(a, all).is_some_and(|p| place(b, all) == Some(p))
}

/// Same written login? (An identity assigned on this computer is the caller's part.)
pub fn same_login(a: &Connection, b: &Connection) -> bool {
    a.user == b.user && a.key == b.key && a.auth == b.auth
}

/// Every pair of connections to the same server, as indexes in list order.
pub fn duplicates(all: &[Connection]) -> Vec<(usize, usize)> {
    let mut seen: HashMap<Place, Vec<usize>> = HashMap::new();
    let mut pairs = Vec::new();
    for (i, c) in all.iter().enumerate() {
        let Some(p) = place(c, all) else { continue };
        let others = seen.entry(p).or_default();
        pairs.extend(others.iter().map(|&o| (o, i)));
        others.push(i);
    }
    pairs.sort_unstable();
    pairs
}

/// "Same server as your “x”" for a connection from outside (import, AI proposal) that is not one of `local`; the first
/// match with the same login is named, else the first one.
pub fn hint(c: &Connection, local: &[Connection], incoming: &[Connection]) -> Option<String> {
    let all: Vec<Connection> = local.iter().chain(incoming).cloned().collect();
    let same: Vec<&Connection> = local.iter().filter(|l| same_server(l, c, &all)).collect();
    let found = same.iter().find(|l| same_login(l, c)).or(same.first())?;
    let login = if same_login(found, c) {
        ""
    } else {
        ", with another login"
    };
    Some(format!("Same server as your “{}”{login}", found.name()))
}

/// Which of the two connections a value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    /// The connection that stays.
    #[default]
    Kept,
    /// The connection that is merged into it.
    Other,
}

/// The user's answers for values that differ.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    pub address: Side,
    /// `None` = not answered yet: a dropped login is never decided silently.
    pub login: Option<Side>,
    pub group: Side,
    pub host_key: Side,
    pub mount: Side,
    /// New names of modules, by their index in the other connection.
    pub names: BTreeMap<usize, String>,
}

/// What becomes of a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    /// Only in the connection that stays.
    Kept,
    /// In both – one module; the local port of the other one that no longer opens.
    Both { dropped_port: Option<i64> },
    /// From the other connection.
    Added,
    /// From the other connection, under a new name (`index` = its index there, for [`Choices::names`]).
    Renamed { index: usize, from: String },
    /// A second mount that loses: a connection has one.
    Dropped,
}

/// One line of the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub module: Module,
    /// Teams after inheritance in the merged connection.
    pub teams: Vec<String>,
    pub personal: bool,
    pub fate: Fate,
}

/// Keys of this computer's settings, former → new, for everything that belonged to the other connection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Moves {
    pub from: String,
    pub to: String,
    pub from_id: String,
    pub to_id: String,
    /// Module names (named modules only).
    pub modules: BTreeMap<String, String>,
    /// [`ModuleKind::device_key`].
    pub devices: BTreeMap<String, String>,
    /// Keys of files / mount modules in the settings (`files`, a name, `mount`).
    pub files: BTreeMap<String, String>,
    /// Database source ids (ADR 0031): the first database has the bare connection name, so its id changes its shape.
    pub sources: BTreeMap<String, String>,
    /// New source ids of databases both had.
    pub sources_both: BTreeSet<String>,
    /// Forward keys (`<name>`, `<name>#<n>`): they count in module order.
    pub forwards: BTreeMap<String, String>,
    /// Device keys of the merged connection's modules that both had – there the settings of the connection that stays win.
    pub both: BTreeSet<String>,
    /// File browser modules (`files` / a name) and log modules, for favorites with "all AI sources" of the connection.
    pub ai_logs: Vec<String>,
    pub ai_files: Vec<String>,
    /// Forwards and mount the bare connection name stood for in a favorite.
    pub tunnels: Vec<String>,
    /// The other connection's mount replaces the one of the connection that stays.
    pub mount_replaced: bool,
}

/// The result of merging two connections.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // independent questions of the dialog, no state
pub struct Merged {
    pub file: ConnectionsFile,
    /// Index of the merged connection in `file`.
    pub index: usize,
    pub rows: Vec<Row>,
    pub moves: Moves,
    /// Which values differ – each is a question.
    pub address_differs: bool,
    pub login_differs: bool,
    pub group_differs: bool,
    pub host_key_differs: bool,
    /// Both have a mount, of different folders.
    pub mount_differs: bool,
    /// A personal connection becomes part of a team connection: its names and login may reach team exports.
    pub becomes_team: bool,
    /// Settings of the other connection that are not taken over.
    pub not_taken: Vec<&'static str>,
}

fn stricter(a: AiAccess, b: AiAccess) -> AiAccess {
    let rank = |x| match x {
        AiAccess::Auto => 0,
        AiAccess::Named => 1,
        AiAccess::Off => 2,
    };
    if rank(a) >= rank(b) { a } else { b }
}

fn stricter_files(a: &FileAi, b: &FileAi) -> FileAi {
    let access = match (a.access, b.access) {
        (Some(x), Some(y)) => Some(stricter(x, y)),
        // no access = no file source
        _ => None,
    };
    let summaries = match (a.summaries, b.summaries) {
        (x, y) if x == y => x,
        (Some(SummaryPolicy::Never), _) | (_, Some(SummaryPolicy::Never)) => Some(SummaryPolicy::Never),
        _ => Some(SummaryPolicy::Session),
    };
    let lower = |x: Option<u32>, y: Option<u32>| x.into_iter().chain(y).min();
    FileAi {
        access,
        hidden: a.hidden && b.hidden,
        summaries,
        max_age_hours: lower(a.max_age_hours, b.max_age_hours),
        max_file_size_mb: lower(a.max_file_size_mb, b.max_file_size_mb),
    }
}

fn union(a: &[String], b: &[String]) -> Vec<String> {
    let mut list = a.to_vec();
    list.extend(b.iter().filter(|x| !a.contains(x)).cloned());
    list
}

/// The module without what may differ between two modules of the same thing: name, local port and rules.
fn essence(kind: &ModuleKind) -> ModuleKind {
    let mut kind = kind.clone();
    match &mut kind {
        ModuleKind::Terminal => {}
        ModuleKind::Files { name, ai, .. } => {
            *name = None;
            *ai = FileAi::default();
        }
        ModuleKind::Mount { mount, ai, .. } => {
            mount.clear();
            *ai = FileAi::default();
        }
        ModuleKind::Database(d) => {
            d.name.clear();
            d.local_port = None;
            d.ai = AiAccess::default();
            d.data_tab = true;
            d.rules = crate::data_rule::DataRules::default();
            d.sqlite = None;
            // Elasticsearch: `tls` chooses http or https, another service – elsewhere the stronger one is taken
            if d.engine != DatabaseEngine::Elasticsearch {
                d.tls = DatabaseTls::default();
            }
        }
        ModuleKind::Forward(f) => {
            f.name.clear();
            f.local_port = None;
            // the address to open holds the local port
            f.open = None;
        }
        ModuleKind::Mcp(m) => {
            m.name.clear();
            // through a tunnel or directly is a difference, the port is not
            m.local_port = m.local_port.map(|_| 0);
        }
        ModuleKind::Folder(f) => {
            f.name.clear();
            f.ai = FileAi::default();
        }
        ModuleKind::Api(a) => {
            a.name.clear();
            a.local_port = a.local_port.map(|_| 0);
            a.ai = AiAccess::default();
            a.exclude.clear();
            a.include.clear();
            a.exclude_fields.clear();
        }
        ModuleKind::Logs(l) => {
            l.name.clear();
            l.ai = AiAccess::default();
            l.mask_ips = false;
            (l.max_transfer_mb, l.max_seconds, l.max_rows) = (None, None, None);
        }
    }
    kind
}

/// `kept` with the protection of both: rules add up, the stricter AI access wins.
fn combine(kept: &mut ModuleKind, other: &ModuleKind) {
    match (kept, other) {
        (ModuleKind::Files { ai, .. }, ModuleKind::Files { ai: b, .. })
        | (ModuleKind::Mount { ai, .. }, ModuleKind::Mount { ai: b, .. }) => *ai = stricter_files(ai, b),
        (ModuleKind::Folder(a), ModuleKind::Folder(b)) => a.ai = stricter_files(&a.ai, &b.ai),
        (ModuleKind::Database(a), ModuleKind::Database(b)) => {
            a.ai = stricter(a.ai, b.ai);
            a.data_tab |= b.data_tab;
            a.rules.exclude = union(&a.rules.exclude, &b.rules.exclude);
            a.rules.review_new |= b.rules.review_new;
            a.tls = match (a.tls, b.tls) {
                (DatabaseTls::Verify, _) | (_, DatabaseTls::Verify) => DatabaseTls::Verify,
                (DatabaseTls::Require, _) | (_, DatabaseTls::Require) => DatabaseTls::Require,
                _ => DatabaseTls::Prefer,
            };
        }
        (ModuleKind::Api(a), ModuleKind::Api(b)) => {
            a.ai = stricter(a.ai, b.ai);
            a.exclude = union(&a.exclude, &b.exclude);
            // an allowlist: both hold, an empty one allows everything (`twin` refuses two lists without a common entry)
            if a.include.is_empty() {
                a.include.clone_from(&b.include);
            } else if !b.include.is_empty() {
                a.include.retain(|i| b.include.contains(i));
            }
            a.exclude_fields = union(&a.exclude_fields, &b.exclude_fields);
        }
        (ModuleKind::Logs(a), ModuleKind::Logs(b)) => {
            a.ai = stricter(a.ai, b.ai);
            a.mask_ips |= b.mask_ips;
        }
        _ => {}
    }
}

/// Are the two modules the same thing, so one is enough?
fn twin(a: &ModuleKind, b: &ModuleKind) -> bool {
    if let (ModuleKind::Api(x), ModuleKind::Api(y)) = (a, b)
        && !x.include.is_empty()
        && !y.include.is_empty()
        && !x.include.iter().any(|i| y.include.contains(i))
    {
        return false;
    }
    if let (ModuleKind::Forward(x), ModuleKind::Forward(y)) = (a, b)
        && x.open.is_some() != y.open.is_some()
    {
        return false;
    }
    essence(a) == essence(b)
}

fn set_name(kind: &mut ModuleKind, new: &str) {
    let new = new.to_owned();
    match kind {
        ModuleKind::Files { name, .. } => *name = Some(new),
        ModuleKind::Database(d) => d.name = new,
        ModuleKind::Forward(f) => f.name = new,
        ModuleKind::Mcp(m) => m.name = new,
        ModuleKind::Folder(f) => f.name = new,
        ModuleKind::Api(a) => a.name = new,
        ModuleKind::Logs(l) => l.name = new,
        ModuleKind::Terminal | ModuleKind::Mount { .. } => {}
    }
}

fn local_port(kind: &ModuleKind) -> Option<i64> {
    match kind {
        ModuleKind::Database(d) => d.local_port,
        ModuleKind::Forward(f) => f.local_port,
        ModuleKind::Mcp(m) => m.local_port,
        ModuleKind::Api(a) => a.local_port,
        _ => None,
    }
}

/// Scope and teams of a module written out for a connection with `scope` and `teams`, so it reaches exactly the team
/// exports it reached before: a module that inherited its teams would now inherit those of both connections.
fn sharing(owner: &Connection, module: &Module, scope: Scope, teams: &[String]) -> (Option<Scope>, Vec<String>, bool) {
    if owner.module_scope(module) == Scope::Personal {
        return ((scope == Scope::Team).then_some(Scope::Personal), Vec::new(), false);
    }
    let own = owner.module_teams(module);
    if own.is_empty() {
        return (None, Vec::new(), module.unassigned || !teams.is_empty());
    }
    let all = teams.iter().all(|t| own.contains(t));
    (None, if all { Vec::new() } else { own.to_vec() }, false)
}

/// The sharing of a module both connections had: the teams of both; personal only when both are.
fn sharing_of_both(
    (kept, module): (&Connection, &Module),
    (other, twin): (&Connection, &Module),
    scope: Scope,
    teams: &[String],
) -> (Option<Scope>, Vec<String>, bool) {
    let personal = |c: &Connection, m: &Module| c.module_scope(m) == Scope::Personal;
    match (personal(kept, module), personal(other, twin)) {
        (true, false) => sharing(other, twin, scope, teams),
        (_, true) => sharing(kept, module, scope, teams),
        (false, false) => {
            let both = union(kept.module_teams(module), other.module_teams(twin));
            if both.is_empty() {
                (None, both, module.unassigned || twin.unassigned || !teams.is_empty())
            } else if teams.iter().all(|t| both.contains(t)) {
                (None, Vec::new(), false)
            } else {
                (None, both, false)
            }
        }
    }
}

fn files_key(kind: &ModuleKind) -> Option<String> {
    match kind {
        ModuleKind::Files { name, .. } => Some(name.clone().unwrap_or_else(|| "files".to_owned())),
        ModuleKind::Mount { .. } => Some("mount".to_owned()),
        _ => None,
    }
}

/// Forward keys and database source ids of a connection by module name.
fn runtime_keys(c: &Connection) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let Some(server) = c.server().or_else(|| c.local_databases()) else {
        return Default::default();
    };
    let forwards = server.forwards.iter().enumerate();
    let forwards = forwards.map(|(i, f)| (f.label(), server.forward_key(i))).collect();
    let sources = server.database_sources().into_iter().map(|d| (d.label, d.id)).collect();
    (forwards, sources)
}

/// Settings of the other connection that the merged one does not get.
fn not_taken(kept: &Connection, other: &Connection) -> Vec<&'static str> {
    let mut list = Vec::new();
    if other.forward_agent.is_some() && other.forward_agent != kept.forward_agent {
        list.push("agent forwarding");
    }
    let control = |c: &Connection| {
        (
            c.control_master.clone(),
            c.control_path.clone(),
            c.control_persist.clone(),
        )
    };
    if control(other) != (None, None, None) && control(other) != control(kept) {
        list.push("shared login (control)");
    }
    if other.ssh != crate::models::SshOptions::default() && other.ssh != kept.ssh {
        list.push("ssh options");
    }
    list
}

struct Modules {
    list: Vec<Module>,
    fates: Vec<Fate>,
    dropped: Option<Module>,
    /// Index in the other connection → index in `list`.
    targets: BTreeMap<usize, usize>,
    mount_differs: bool,
}

/// The modules of both: those of `kept` first and in their order (forward keys count in it), then the added ones.
fn modules(kept: &Connection, other: &Connection, choices: &Choices, scope: Scope, teams: &[String]) -> Modules {
    let shared = |owner: &Connection, m: &Module| {
        let (scope, teams, unassigned) = sharing(owner, m, scope, teams);
        Module {
            scope,
            teams,
            unassigned,
            kind: m.kind.clone(),
        }
    };
    let mut r = Modules {
        list: kept.modules.iter().map(|m| shared(kept, m)).collect(),
        fates: vec![Fate::Kept; kept.modules.len()],
        dropped: None,
        targets: BTreeMap::new(),
        mount_differs: false,
    };
    let mut names: BTreeSet<String> = kept
        .modules
        .iter()
        .chain(&other.modules)
        .filter_map(|m| Some(m.kind.name()?.to_owned()))
        .collect();
    let taken = |list: &[Module], m: &ModuleKind| {
        list.iter().any(|x| match m.name() {
            Some(name) => x.kind.name() == Some(name),
            None => x.kind.name().is_none() && x.kind.type_name() == m.type_name(),
        })
    };
    // databases first: a log table names its database module, which may get another name
    let is_database = |m: &Module| matches!(m.kind, ModuleKind::Database(_));
    let (databases, rest): (Vec<_>, Vec<_>) = other.modules.iter().enumerate().partition(|(_, m)| is_database(m));
    let mut database_names: BTreeMap<String, String> = BTreeMap::new();
    let mut added: BTreeMap<usize, (Module, Fate)> = BTreeMap::new();
    for (index, m) in databases.into_iter().chain(rest) {
        let mut module = shared(other, m);
        if let ModuleKind::Logs(l) = &mut module.kind
            && let Some(new) = l.database.as_ref().and_then(|d| database_names.get(d))
        {
            l.database = Some(new.clone());
        }
        let former = m.kind.name().map(str::to_owned);
        // each module stands for one of the other connection only – two alike there stay two
        let free = |i: &usize| r.fates[*i] == Fate::Kept;
        let same = (0..kept.modules.len())
            .filter(free)
            .find(|&i| twin(&r.list[i].kind, &module.kind));
        if let Some(i) = same {
            let target = &mut r.list[i];
            combine(&mut target.kind, &module.kind);
            (target.scope, target.teams, target.unassigned) =
                sharing_of_both((kept, &kept.modules[i]), (other, m), scope, teams);
            let port = local_port(&module.kind).filter(|p| local_port(&target.kind) != Some(*p));
            r.fates[i] = Fate::Both { dropped_port: port };
            r.targets.insert(index, i);
            if let (true, Some(old), Some(new)) = (is_database(m), former, target.kind.name()) {
                database_names.insert(old, new.to_owned());
            }
            continue;
        }
        if matches!(module.kind, ModuleKind::Mount { .. })
            && let Some(i) = r.list.iter().position(|x| matches!(x.kind, ModuleKind::Mount { .. }))
        {
            r.mount_differs = true;
            if choices.mount == Side::Other {
                r.dropped = Some(std::mem::replace(&mut r.list[i], module));
                r.fates[i] = Fate::Added;
                r.targets.insert(index, i);
            } else {
                r.dropped = Some(module);
            }
            continue;
        }
        let mut fate = Fate::Added;
        if taken(&r.list, &module.kind)
            || added
                .values()
                .any(|(a, _)| taken(std::slice::from_ref(a), &module.kind))
        {
            let from = former.clone().unwrap_or_else(|| module.kind.type_name().to_owned());
            let new = choices.names.get(&index).cloned().unwrap_or_else(|| {
                (2..10_000)
                    .map(|n| format!("{from}-{n}"))
                    .find(|n| !names.contains(n))
                    .unwrap_or_default()
            });
            names.insert(new.clone());
            set_name(&mut module.kind, &new);
            if let (true, Some(old)) = (is_database(m), former) {
                database_names.insert(old, new);
            }
            fate = Fate::Renamed { index, from };
        }
        added.insert(index, (module, fate));
    }
    for (index, (module, fate)) in added {
        r.targets.insert(index, r.list.len());
        r.list.push(module);
        r.fates.push(fate);
    }
    r
}

/// Merges the connection `other` into `keep` (ids). `identities`: this computer's identity of each (ADR 0030) – part of
/// the login. The result may still be invalid ([`ConnectionsFile::problem`], e.g. a new module name that is taken) – the
/// caller checks it before writing.
///
/// # Errors
/// One of them is not in the file, or both are the same.
pub fn merge(
    file: &ConnectionsFile,
    (keep, other): (&str, &str),
    identities: (Option<&str>, Option<&str>),
    choices: &Choices,
) -> Result<Merged, String> {
    let find = |id: &str| {
        let at = file.connections.iter().position(|c| !id.is_empty() && c.id == id);
        at.ok_or_else(|| "The connection no longer exists – reload the connections.".to_owned())
    };
    let (at, other_at) = (find(keep)?, find(other)?);
    if at == other_at {
        return Err("Choose two different connections.".to_owned());
    }
    let (kept, other) = (&file.connections[at], &file.connections[other_at]);
    let same_place = place(kept, &file.connections) == place(other, &file.connections);
    let login_differs = !same_login(kept, other) || identities.0 != identities.1;
    let pick = |side: Side| if side == Side::Kept { kept } else { other };
    let address = pick(choices.address);
    let login = pick(choices.login.unwrap_or_default());

    let mut c = kept.clone();
    c.names = union(&kept.names, &other.names);
    c.teams = union(&kept.teams, &other.teams);
    if kept.scope != other.scope {
        c.scope = Scope::Team;
    }
    c.group.clone_from(&pick(choices.group).group);
    c.host.clone_from(&address.host);
    c.port = address.port;
    c.via.clone_from(&address.via);
    c.cloud.clone_from(&address.cloud);
    c.user.clone_from(&login.user);
    c.key.clone_from(&login.key);
    c.auth = login.auth;
    // other connections may use either of them as their jump host
    c.jump_host = kept.jump_host || other.jump_host;
    let keys = |c: &Connection| c.host_keys.iter().cloned().collect::<BTreeSet<_>>();
    let host_key_differs =
        same_place && !kept.host_keys.is_empty() && !other.host_keys.is_empty() && keys(kept) != keys(other);
    c.host_keys = if !same_place {
        address.host_keys.clone()
    } else if host_key_differs {
        pick(choices.host_key).host_keys.clone()
    } else if kept.host_keys.is_empty() {
        other.host_keys.clone()
    } else {
        kept.host_keys.clone()
    };
    let mut modules = modules(kept, other, choices, c.scope, &c.teams);
    c.modules = std::mem::take(&mut modules.list);

    let mut moves = Moves {
        from: other.name().to_owned(),
        to: kept.name().to_owned(),
        from_id: other.id.clone(),
        to_id: kept.id.clone(),
        mount_replaced: modules.mount_differs && choices.mount == Side::Other,
        ..Moves::default()
    };
    let (old, new) = (runtime_keys(other), runtime_keys(&c));
    for (&from, &to) in &modules.targets {
        let (a, b) = (&other.modules[from].kind, &c.modules[to].kind);
        moves.devices.insert(a.device_key(), b.device_key());
        if matches!(modules.fates[to], Fate::Both { .. }) {
            moves.both.insert(b.device_key());
        }
        if matches!(b, ModuleKind::Logs(_)) {
            moves.ai_logs.extend(b.name().map(str::to_owned));
        }
        if let (Some(a), Some(b)) = (files_key(a), files_key(b)) {
            moves.ai_files.push(b.clone());
            moves.files.insert(a, b);
        }
        let (Some(a), Some(b)) = (a.name(), b.name()) else {
            continue;
        };
        moves.modules.insert(a.to_owned(), b.to_owned());
        if let (Some(a), Some(b)) = (old.0.get(a), new.0.get(b)) {
            moves.forwards.insert(a.clone(), b.clone());
        }
        if old.0.contains_key(a) {
            moves.tunnels.push(b.to_owned());
        }
        if let (Some(a), Some(b)) = (old.1.get(a), new.1.get(b)) {
            moves.sources.insert(a.clone(), b.clone());
            if matches!(modules.fates[to], Fate::Both { .. }) {
                moves.sources_both.insert(b.clone());
            }
        }
    }
    let row = |module: &Module, fate: Fate| Row {
        module: module.clone(),
        teams: c.module_teams(module).to_vec(),
        personal: c.module_scope(module) == Scope::Personal,
        fate,
    };
    let mut rows: Vec<Row> = c.modules.iter().zip(modules.fates).map(|(m, f)| row(m, f)).collect();
    rows.extend(modules.dropped.iter().map(|m| row(m, Fate::Dropped)));

    let mut merged = file.clone();
    merged.connections[at] = c;
    merged.connections.remove(other_at);
    Ok(Merged {
        rows,
        moves,
        address_differs: !same_place,
        login_differs,
        group_differs: kept.group != other.group,
        host_key_differs,
        mount_differs: modules.mount_differs,
        becomes_team: kept.scope != other.scope,
        not_taken: not_taken(kept, other),
        index: if other_at < at { at - 1 } else { at },
        file: merged,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::many_single_char_names)]
mod tests {
    use super::*;
    use crate::connections;

    const HEAD: &str = "format: molecp-connections\nversion: 1\nconnections:\n\
        - id: J\n  name: Jump Jump2\n  host: jump.example.com\n  jump-host: yes\n";
    const A: &str = "- id: A\n  name: reports1\n  group: finance\n  teams:\n    - finance\n  host: reports1.example.com\n  via: Jump\n\
        \x20 hostkey: SHA256:abc\n  modules:\n    - type: terminal\n    - type: files\n      path: /a\n    - type: database\n      name: mysql\n\
        \x20     engine: mysql\n      local-port: 33238\n      target: /run/mysqld.sock\n      exclude:\n        - shop.customers\n\
        \x20   - type: logs\n      name: access\n      format: json\n      path: /var/log/a.log\n";
    const B: &str = "- id: B\n  name: finance-reports\n  group: reporting\n  teams:\n    - sales\n  host: Reports1.example.com\n  port: 22\n\
        \x20 via: Jump2\n  modules:\n    - type: terminal\n    - type: database\n      name: db\n      engine: mysql\n\
        \x20     local-port: 33240\n      target: /run/mysqld.sock\n      ai: named\n      exclude:\n        - '*.*.iban'\n\
        \x20   - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33241\n      target: 127.0.0.1:3307\n\
        \x20   - type: logs\n      name: access\n      format: table\n      database: mysql\n      table: shop.log\n\
        \x20   - type: files\n      path: /b\n    - type: forward\n      name: grafana\n      local-port: 48300\n      target: 127.0.0.1:3000\n";

    fn file(items: &[&str]) -> ConnectionsFile {
        connections::load(&format!("{HEAD}{}", items.concat())).unwrap()
    }
    fn both(f: &ConnectionsFile, choices: &Choices) -> Merged {
        merge(f, ("A", "B"), (None, None), choices).unwrap()
    }

    #[test]
    fn finds_duplicates() {
        // case, the default port and another alias of the jump host do not matter
        let f = file(&[A, B]);
        assert_eq!(duplicates(&f.connections), [(1, 2)]);
        let other_route = file(&[A, &B.replace("  via: Jump2\n", "")]);
        assert_eq!(duplicates(&other_route.connections), []);
        let other_port = file(&[A, &B.replace("port: 22\n", "port: 2222\n")]);
        assert_eq!(duplicates(&other_port.connections), []);
        let c = &f.connections;
        assert_eq!(
            hint(&c[2], &c[..2], &[]).as_deref(),
            Some("Same server as your “reports1”")
        );
        let deploy = file(&[A, &B.replace("  port: 22\n", "  user: deploy\n")]);
        let c = &deploy.connections;
        assert_eq!(
            hint(&c[2], &c[..2], &[]).as_deref(),
            Some("Same server as your “reports1”, with another login")
        );
        assert_eq!(hint(&c[1], &c[..1], &[]), None);
    }

    #[test]
    fn merges_modules_and_keys() {
        let f = file(&[A, B]);
        let m = both(&f, &Choices::default());
        assert_eq!(m.file.problem(), None);
        assert_eq!(m.file.connections.len(), 2);
        let c = &m.file.connections[m.index];
        assert_eq!(c.names, ["reports1", "finance-reports"]);
        assert_eq!(c.id, "A");
        assert_eq!(c.host_keys, ["SHA256:abc"]);
        assert!(!m.address_differs && !m.login_differs && m.group_differs && !m.host_key_differs);
        let names: Vec<_> = c.modules.iter().map(|m| m.kind.device_key()).collect();
        assert_eq!(
            names,
            [
                ":terminal",
                ":files",
                "mysql",
                "access",
                "mysql-2",
                "access-2",
                "files-2",
                "grafana"
            ]
        );
        // the same database under another name: one module with the protection of both
        let ModuleKind::Database(d) = &c.modules[2].kind else {
            panic!("database")
        };
        assert_eq!(d.rules.exclude, ["shop.customers", "*.*.iban"]);
        assert_eq!((d.ai, d.local_port), (AiAccess::Named, Some(33238)));
        assert_eq!(
            m.rows[2].fate,
            Fate::Both {
                dropped_port: Some(33240)
            }
        );
        // the log table follows its renamed database
        let ModuleKind::Logs(l) = &c.modules[5].kind else {
            panic!("logs")
        };
        assert_eq!(l.database.as_deref(), Some("mysql-2"));
        // former keys: the first database of B had the bare name, `db` is A's `mysql` now
        let moves = &m.moves;
        assert_eq!(moves.modules["db"], "mysql");
        assert_eq!(moves.modules["mysql"], "mysql-2");
        assert_eq!(moves.sources["finance-reports"], "reports1");
        assert_eq!(moves.sources["finance-reports/mysql"], "reports1/mysql-2");
        assert_eq!(moves.forwards["finance-reports"], "reports1");
        assert_eq!(moves.forwards["finance-reports#1"], "reports1#1");
        assert_eq!(moves.forwards["finance-reports#2"], "reports1#2");
        assert_eq!(moves.files["files"], "files-2");
    }

    #[test]
    fn nothing_reaches_another_team() {
        let f = file(&[A, B]);
        let m = both(&f, &Choices::default());
        let c = &m.file.connections[m.index];
        let teams = |i: usize| c.module_teams(&c.modules[i]).to_vec();
        assert_eq!(teams(0), ["finance", "sales"]);
        assert_eq!(teams(1), ["finance"]);
        assert_eq!(teams(7), ["sales"]);
        // a team module nobody shared with a team must not inherit the tags of the other connection
        let f = file(&[A, &B.replace("  teams:\n    - sales\n", "")]);
        let m = both(&f, &Choices::default());
        let c = &m.file.connections[m.index];
        assert!(c.modules[7].unassigned && c.module_teams(&c.modules[7]).is_empty());
        // personal modules stay personal in the team connection
        let f = file(&[A, &B.replace("  teams:\n    - sales\n", "  scope: personal\n")]);
        let m = both(&f, &Choices::default());
        assert_eq!(m.file.problem(), None);
        let c = &m.file.connections[m.index];
        assert!(m.becomes_team && c.scope == Scope::Team);
        assert_eq!(c.module_scope(&c.modules[7]), Scope::Personal);
        assert_eq!(c.module_scope(&c.modules[0]), Scope::Team);
    }

    #[test]
    fn differing_values() {
        let deploy = B.replace("  port: 22\n", "  user: deploy\n  hostkey: SHA256:def\n");
        let f = file(&[A, &deploy]);
        let m = both(&f, &Choices::default());
        assert!(m.login_differs && m.host_key_differs);
        let choices = Choices {
            login: Some(Side::Other),
            host_key: Side::Other,
            group: Side::Other,
            names: BTreeMap::from([(3, "shop-log".to_owned())]),
            ..Choices::default()
        };
        let m = both(&f, &choices);
        let c = &m.file.connections[m.index];
        assert_eq!(c.user.as_deref(), Some("deploy"));
        assert_eq!(c.host_keys, ["SHA256:def"]);
        assert_eq!(c.group, "reporting");
        assert_eq!(m.moves.modules["access"], "shop-log");
        // an identity chosen on this computer is a login too
        let f = file(&[A, B]);
        assert!(
            merge(&f, ("A", "B"), (Some("x"), None), &Choices::default())
                .unwrap()
                .login_differs
        );
        assert!(merge(&f, ("A", "A"), (None, None), &Choices::default()).is_err());
        // a name that is taken is refused by the file check
        let taken = Choices {
            names: BTreeMap::from([(3, "mysql".to_owned())]),
            ..Choices::default()
        };
        assert!(both(&f, &taken).file.problem().is_some());
    }

    #[test]
    fn one_mount_and_jump_hosts() {
        let mount = |path: &str| format!("    - type: mount\n      path: {path}\n      mount: x\n");
        let f = file(&[&format!("{A}{}", mount("/a")), &format!("{B}{}", mount("/b"))]);
        let paths = |m: &Merged| {
            let c = &m.file.connections[m.index];
            let mounts = c.modules.iter().filter_map(|m| match &m.kind {
                ModuleKind::Mount { path, .. } => Some(path.clone()),
                _ => None,
            });
            mounts.collect::<Vec<_>>()
        };
        let m = both(&f, &Choices::default());
        assert!(m.mount_differs && !m.moves.files.contains_key("mount"));
        assert_eq!(paths(&m), ["/a"]);
        assert_eq!(m.rows.last().unwrap().fate, Fate::Dropped);
        let m = both(
            &f,
            &Choices {
                mount: Side::Other,
                ..Choices::default()
            },
        );
        assert_eq!(paths(&m), ["/b"]);
        assert!(m.moves.mount_replaced && m.moves.files["mount"] == "mount");
        // connections that use the merged jump host keep working by its former name
        let jump = "- id: K\n  name: Kump\n  host: 192.0.2.7\n";
        let f = file(&[A, jump]);
        let m = merge(&f, ("K", "J"), (None, None), &Choices::default()).unwrap();
        assert!(m.address_differs);
        assert_eq!(m.file.problem(), None);
        assert_eq!(m.file.connections[m.index].host, "192.0.2.7");
    }

    #[test]
    fn allowlists_never_open() {
        let api = |id: &str, include: &str| {
            format!(
                "- id: {id}\n  name: n{id}\n  host: h\n  modules:\n    - type: api\n      name: billing\n      base-url: https://api.example.com\n\
                 \x20     spec: /openapi.json\n{include}"
            )
        };
        let list = |rule: &str| format!("      include:\n        - {rule}\n");
        let include = |a: &str, b: &str| {
            let f = file(&[&api("A", a), &api("B", b)]);
            let c = both(&f, &Choices::default()).file.connections[1].clone();
            let lists = c.modules.iter().map(|m| match &m.kind {
                ModuleKind::Api(a) => a.include.clone(),
                _ => Vec::new(),
            });
            lists.collect::<Vec<_>>()
        };
        assert_eq!(include("", &list("getInvoice")), [["getInvoice"]]);
        assert_eq!(include(&list("getInvoice"), ""), [["getInvoice"]]);
        // nothing in common: an empty list would allow everything – they stay two modules
        assert_eq!(
            include(&list("getInvoice"), &list("getUser")),
            [["getInvoice"], ["getUser"]]
        );
    }
}
