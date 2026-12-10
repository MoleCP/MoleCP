//! Connection map (plan `2026-12-connection-map.md`): which way every login takes – this computer → cloud entry /
//! jump hosts → server → module targets – as a tree, plus the jump host chain check `ConnectionsFile::problem` uses.
//!
//! Pure: built from the loaded `ConnectionsFile`. Every node has exactly one parent (a login has exactly one route),
//! so the map is a tree rooted at [`THIS`]. Columns are the hop depth; every non-jump server sits in one column so
//! chains of different length line up, targets in the column after it. The frontend only turns columns and the node
//! order into pixels – the graph itself exists once, here (also `molecp-cli --print-topology`).

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::connections::{self, Connection, ConnectionsFile, ModuleKind};
use crate::models::{CloudProxy, ForwardKind};

/// Key of the root node. Connection names never start with `@` (`Connection::problem`), so `@…` keys never collide.
pub const THIS: &str = "@this";

/// What a node stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeKind {
    /// This computer – the root.
    This,
    /// A cloud session service the login goes through (ADR 0047) – one node per region/profile.
    Cloud,
    /// A connection with `jump-host: yes`.
    JumpHost,
    /// Any other connection with an SSH host.
    Server,
    /// The own host of a mount module (`endpoint`) – logs in on its own (`<id>-sftp`).
    Endpoint,
    /// A database module behind a tunnel (or a `SQLite` file on the server).
    Database,
    /// A forward module.
    Forward,
    /// A remote MCP server – through a tunnel or directly by URL.
    Mcp,
    /// A mount module (sshfs).
    Mount,
    /// A local folder for AI assistants.
    Folder,
    /// A REST API (ADR 0060) – through a tunnel or directly by URL.
    Api,
}

impl NodeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::This => "this",
            Self::Cloud => "cloud",
            Self::JumpHost => "jump",
            Self::Server => "server",
            Self::Endpoint => "endpoint",
            Self::Database => "database",
            Self::Forward => "forward",
            Self::Mcp => "mcp",
            Self::Mount => "mount",
            Self::Folder => "folder",
            Self::Api => "api",
        }
    }

    /// A login hop other logins go through (cloud entry, jump host).
    pub fn is_hop(self) -> bool {
        matches!(self, Self::Cloud | Self::JumpHost)
    }
}

/// How a node is reached from its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    /// ssh – directly or as `ProxyJump` through the parent.
    Ssh,
    /// Through a cloud session service (`ProxyCommand`).
    Cloud,
    /// Own SFTP login of a mount (sshfs) – on the server or its endpoint.
    Sftp,
    /// Local port forward of the parent's login.
    Forward,
    /// Directly by URL from this computer (remote MCP without tunnel).
    Url,
    /// On this computer (local folder, local `SQLite` file).
    Local,
}

impl EdgeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ssh => "ssh",
            Self::Cloud => "cloud",
            Self::Sftp => "sftp",
            Self::Forward => "forward",
            Self::Url => "url",
            Self::Local => "local",
        }
    }
}

/// One node of the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Unique key: a connection's name, a tunnel key `<server>+<module>`, `<server>:mount`, `<server>-sftp` (mount
    /// endpoint), `<connection>+<module>` (direct / local targets), `@cloud:<provider>:<region>[:<profile>]`, [`THIS`].
    pub key: String,
    pub kind: NodeKind,
    pub label: String,
    /// Second line: host, `→ target`, URL or path.
    pub detail: String,
    /// `None` only for [`THIS`].
    pub parent: Option<String>,
    pub edge: EdgeKind,
    /// Hop depth: 0 = this computer, hops at their depth, servers/endpoints in [`Topology::servers_column`],
    /// targets in the column after it.
    pub column: usize,
    /// Display group of the connection ("" for nodes that belong to none – this computer, cloud entries, direct
    /// and local targets).
    pub group: String,
    /// Connection id (`ServerEntry::id`) the node belongs to – status lookup in the overview.
    pub server: Option<String>,
    /// Local port of a forward / tunnelled target.
    pub port: Option<i64>,
}

/// The whole map: nodes in display order (groups as in Connect, each connection followed by its targets).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Topology {
    pub nodes: Vec<Node>,
    /// Column of every non-jump server and mount endpoint; targets are in the column after it.
    pub servers_column: usize,
}

impl Topology {
    pub fn node(&self, key: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.key == key)
    }

    /// Keys from the root to `key` (both included) – empty when the key is unknown.
    pub fn chain(&self, key: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut next = self.node(key);
        while let Some(node) = next {
            if out.contains(&node.key) {
                break; // cannot happen (built as a tree) – never loop on a broken map
            }
            out.push(node.key.clone());
            next = node.parent.as_deref().and_then(|p| self.node(p));
        }
        out.reverse();
        out
    }

    /// Every node that goes through `key` (children, their children, …) in display order.
    pub fn dependants(&self, key: &str) -> Vec<&Node> {
        self.nodes
            .iter()
            .filter(|n| n.key != key && self.chain(&n.key).iter().any(|k| k == key))
            .collect()
    }

    /// Text form for `molecp-cli --print-topology` and the golden file: one line per node,
    /// `<column> <kind> <key> <- <edge> <parent> | <detail>`.
    pub fn render(&self) -> String {
        let mut out = format!("servers column {}\n", self.servers_column);
        for n in &self.nodes {
            let _ = write!(out, "{} {} {}", n.column, n.kind.as_str(), n.key);
            if let Some(parent) = &n.parent {
                let _ = write!(out, " <- {} {}", n.edge.as_str(), parent);
            }
            if let Some(port) = n.port {
                let _ = write!(out, " :{port}");
            }
            if !n.detail.is_empty() {
                let _ = write!(out, " | {}", n.detail);
            }
            if !n.group.is_empty() {
                let _ = write!(out, " [{}]", n.group);
            }
            out.push('\n');
        }
        out
    }
}

/// Why the jump host chains of a file cannot be used (`None` = fine): a chain that comes back to a connection it
/// already went through (`a via b`, `b via a`) would make ssh's `ProxyJump` loop. Mount endpoints only name jump hosts,
/// so checking every connection's chain covers them too. `via` names that do not resolve are reported elsewhere
/// (`ConnectionsFile::problem`) – here they simply end the chain.
pub fn chain_problem(file: &ConnectionsFile) -> Option<String> {
    for c in &file.connections {
        let mut path: Vec<&str> = vec![c.name()];
        let mut via = c.via.as_deref();
        while let Some(name) = via {
            let Some(next) = find(file, name) else { break };
            if let Some(start) = path.iter().position(|p| *p == next.name()) {
                let mut cycle: Vec<&str> = path[start..].to_vec();
                cycle.push(next.name());
                return Some(format!("Jump host chain loops: {}", cycle.join(" → ")));
            }
            path.push(next.name());
            via = next.via.as_deref();
        }
    }
    None
}

fn find<'a>(file: &'a ConnectionsFile, name: &str) -> Option<&'a Connection> {
    file.connections.iter().find(|c| c.names.iter().any(|n| n == name))
}

fn cloud_key(cloud: &CloudProxy) -> String {
    match cloud {
        CloudProxy::AwsSsm { region, profile } => match profile {
            Some(p) => format!("@cloud:aws-ssm:{region}:{p}"),
            None => format!("@cloud:aws-ssm:{region}"),
        },
    }
}

fn cloud_label(cloud: &CloudProxy) -> (String, String) {
    match cloud {
        CloudProxy::AwsSsm { region, profile } => (
            "AWS SSM".to_owned(),
            match profile {
                Some(p) => format!("{region} · profile {p}"),
                None => region.clone(),
            },
        ),
    }
}

fn host_text(host: &str, port: Option<i64>) -> String {
    match port {
        Some(p) => format!("{host}:{p}"),
        None => host.to_owned(),
    }
}

/// Builds the map. A file that fails [`chain_problem`] is never loaded; should one reach this anyway, the looping
/// connections hang off this computer instead of looping here.
pub fn build(file: &ConnectionsFile) -> Topology {
    // depth of every connection with SSH: 1 + depth of its parent (this computer = 0, a cloud entry = 1)
    let mut depth: HashMap<&str, usize> = HashMap::new();
    for c in file.connections.iter().filter(|c| c.has_ssh()) {
        depth.insert(c.name(), route_depth(file, c));
    }
    let hop_depth = file
        .connections
        .iter()
        .filter(|c| c.has_ssh())
        .filter_map(|c| {
            if c.jump_host {
                depth.get(c.name()).copied()
            } else if c.cloud.is_some() {
                Some(1)
            } else {
                None
            }
        })
        .max()
        .unwrap_or(0);
    let servers_column = hop_depth + 1;
    let targets_column = servers_column + 1;

    let mut nodes = vec![Node {
        key: THIS.to_owned(),
        kind: NodeKind::This,
        label: "This computer".to_owned(),
        detail: String::new(),
        parent: None,
        edge: EdgeKind::Ssh,
        column: 0,
        group: String::new(),
        server: None,
        port: None,
    }];
    // cloud entries first (column 1), in file order
    for c in &file.connections {
        if let Some(cloud) = c.cloud.as_ref().filter(|_| c.has_ssh()) {
            let key = cloud_key(cloud);
            if nodes.iter().all(|n| n.key != key) {
                let (label, detail) = cloud_label(cloud);
                nodes.push(Node {
                    key,
                    kind: NodeKind::Cloud,
                    label,
                    detail,
                    parent: Some(THIS.to_owned()),
                    edge: EdgeKind::Cloud,
                    column: 1,
                    group: String::new(),
                    server: None,
                    port: None,
                });
            }
        }
    }
    let mut direct = Vec::new();
    for c in connections::grouped(&file.connections) {
        if !c.has_ssh() {
            direct.extend(local_targets(c, targets_column));
            continue;
        }
        let (parent, edge) = route(file, c);
        let column = if c.jump_host {
            depth.get(c.name()).copied().unwrap_or(1)
        } else {
            servers_column
        };
        nodes.push(Node {
            key: c.name().to_owned(),
            kind: if c.jump_host {
                NodeKind::JumpHost
            } else {
                NodeKind::Server
            },
            label: c.name().to_owned(),
            detail: host_text(&c.host, c.port),
            parent: Some(parent),
            edge,
            column,
            group: c.group.clone(),
            server: Some(c.name().to_owned()),
            port: None,
        });
        module_targets(file, c, servers_column, &mut nodes, &mut direct);
    }
    nodes.extend(direct);
    Topology { nodes, servers_column }
}

/// Parent key and edge of a connection's own login.
fn route(file: &ConnectionsFile, c: &Connection) -> (String, EdgeKind) {
    if let Some(cloud) = &c.cloud {
        return (cloud_key(cloud), EdgeKind::Cloud);
    }
    match c.via.as_deref().and_then(|v| find(file, v)) {
        Some(j) if j.has_ssh() && chain_ok(file, c) => (j.name().to_owned(), EdgeKind::Ssh),
        _ => (THIS.to_owned(), EdgeKind::Ssh),
    }
}

/// The connection's chain ends at this computer (no loop through it).
fn chain_ok(file: &ConnectionsFile, c: &Connection) -> bool {
    let mut seen = vec![c.name()];
    let mut via = c.via.as_deref();
    while let Some(name) = via {
        let Some(next) = find(file, name) else { return true };
        if seen.contains(&next.name()) {
            return false;
        }
        seen.push(next.name());
        via = next.via.as_deref();
    }
    true
}

/// Hop depth of a connection: 1 = reached from this computer, a cloud entry adds one, every jump host one more.
fn route_depth(file: &ConnectionsFile, c: &Connection) -> usize {
    if !chain_ok(file, c) {
        return 1;
    }
    let mut depth = 1;
    let mut current = c;
    loop {
        if current.cloud.is_some() {
            return depth + 1;
        }
        match current.via.as_deref().and_then(|v| find(file, v)) {
            Some(next) if next.has_ssh() => {
                depth += 1;
                current = next;
            }
            _ => return depth,
        }
    }
}

/// Targets of a connection with SSH: its forwards (database, forward, tunnelled MCP – in module order, keyed like
/// `ServerEntry::tunnel_key`), its mount (on the server or on an own endpoint), MCP servers reached directly by URL.
fn module_targets(
    file: &ConnectionsFile,
    c: &Connection,
    servers_column: usize,
    nodes: &mut Vec<Node>,
    direct: &mut Vec<Node>,
) {
    let targets_column = servers_column + 1;
    let Some(server) = c.server() else { return };
    for (index, forward) in server.forwards.iter().enumerate() {
        let Some(key) = server.tunnel_key(index) else { continue };
        let kind = match forward.kind {
            ForwardKind::Database(_) => NodeKind::Database,
            ForwardKind::Plain => NodeKind::Forward,
            ForwardKind::Mcp => NodeKind::Mcp,
            ForwardKind::Api => NodeKind::Api,
        };
        let mut detail = format!("→ {}", forward.target);
        if let ForwardKind::Database(engine) = forward.kind {
            let _ = write!(detail, " · {}", engine.as_str());
        }
        nodes.push(Node {
            key,
            kind,
            label: forward.label(),
            detail,
            parent: Some(server.id.clone()),
            edge: EdgeKind::Forward,
            column: targets_column,
            group: c.group.clone(),
            server: Some(server.id.clone()),
            port: forward.port,
        });
    }
    for module in &c.modules {
        match &module.kind {
            ModuleKind::Mount {
                path, mount, endpoint, ..
            } => {
                let mut parent = server.id.clone();
                if let Some(e) = endpoint {
                    let key = server.sftp_alias();
                    let (endpoint_parent, edge) = match e.via.as_deref().and_then(|v| find(file, v)) {
                        Some(j) if j.has_ssh() => (j.name().to_owned(), EdgeKind::Sftp),
                        _ => (THIS.to_owned(), EdgeKind::Sftp),
                    };
                    nodes.push(Node {
                        key: key.clone(),
                        kind: NodeKind::Endpoint,
                        label: key.clone(),
                        detail: format!("mount endpoint of {} · {}", server.id, host_text(&e.host, e.port)),
                        parent: Some(endpoint_parent),
                        edge,
                        column: servers_column,
                        group: c.group.clone(),
                        server: Some(server.id.clone()),
                        port: None,
                    });
                    parent = key;
                }
                nodes.push(Node {
                    key: format!("{}:mount", server.id),
                    kind: NodeKind::Mount,
                    label: "mount".to_owned(),
                    detail: format!("{path} → {mount}"),
                    parent: Some(parent),
                    edge: EdgeKind::Sftp,
                    column: targets_column,
                    group: c.group.clone(),
                    server: Some(server.id.clone()),
                    port: None,
                });
            }
            ModuleKind::Mcp(m) if m.local_port.is_none() => direct.push(Node {
                key: format!("{}+{}", c.name(), m.name),
                kind: NodeKind::Mcp,
                label: m.name.clone(),
                detail: m.url.clone(),
                parent: Some(THIS.to_owned()),
                edge: EdgeKind::Url,
                column: targets_column,
                group: String::new(),
                server: Some(c.name().to_owned()),
                port: None,
            }),
            ModuleKind::Api(a) if a.local_port.is_none() => direct.push(Node {
                key: format!("{}+{}", c.name(), a.name),
                kind: NodeKind::Api,
                label: a.name.clone(),
                detail: a.base_url.clone(),
                parent: Some(THIS.to_owned()),
                edge: EdgeKind::Url,
                column: targets_column,
                group: String::new(),
                server: Some(c.name().to_owned()),
                port: None,
            }),
            _ => {}
        }
    }
}

/// Targets of a connection without SSH host: direct MCP URLs, local folders, local `SQLite` files.
fn local_targets(c: &Connection, column: usize) -> Vec<Node> {
    let mut out = Vec::new();
    for module in &c.modules {
        let (kind, edge, label, detail) = match &module.kind {
            ModuleKind::Mcp(m) => (NodeKind::Mcp, EdgeKind::Url, &m.name, m.url.clone()),
            ModuleKind::Api(a) => (NodeKind::Api, EdgeKind::Url, &a.name, a.base_url.clone()),
            ModuleKind::Folder(f) => (NodeKind::Folder, EdgeKind::Local, &f.name, f.path.clone()),
            ModuleKind::Database(d) => (NodeKind::Database, EdgeKind::Local, &d.name, d.target.clone()),
            _ => continue,
        };
        out.push(Node {
            key: format!("{}+{label}", c.name()),
            kind,
            label: label.clone(),
            detail,
            parent: Some(THIS.to_owned()),
            edge,
            column,
            group: String::new(),
            server: Some(c.name().to_owned()),
            port: None,
        });
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn file(items: &str) -> ConnectionsFile {
        let mut text = format!(
            "format: {}\nversion: {}\nconnections:\n",
            connections::FORMAT,
            connections::VERSION
        );
        for line in items.lines() {
            text.push_str("  ");
            text.push_str(line);
            text.push('\n');
        }
        connections::parse(&text).unwrap()
    }

    #[test]
    fn chains_and_columns() {
        let t = build(&file(
            "- name: J1\n  group: Jump hosts\n  host: j1.example.com\n  jump-host: yes\n\
             - name: J2\n  group: Jump hosts\n  host: j2.example.com\n  jump-host: yes\n  via: J1\n\
             - name: app\n  group: shop\n  host: app.example.com\n  via: J2\n  modules:\n    - type: terminal\n\
             \x20   - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33238\n      target: /var/run/mysqld/mysqld.sock\n\
             - name: web\n  group: shop\n  host: web.example.com\n",
        ));
        assert_eq!(t.servers_column, 3);
        assert_eq!(t.node("J1").unwrap().column, 1);
        assert_eq!(t.node("J2").unwrap().column, 2);
        assert_eq!(t.node("app").unwrap().column, 3);
        assert_eq!(
            t.node("web").unwrap().column,
            3,
            "direct servers line up with the others"
        );
        assert_eq!(t.node("web").unwrap().parent.as_deref(), Some(THIS));
        let db = t.node("app+mysql").unwrap();
        assert_eq!((db.column, db.port, db.kind), (4, Some(33238), NodeKind::Database));
        assert_eq!(t.chain("app+mysql"), [THIS, "J1", "J2", "app", "app+mysql"]);
        let behind: Vec<&str> = t.dependants("J1").iter().map(|n| n.key.as_str()).collect();
        assert_eq!(behind, ["J2", "app", "app+mysql"]);
    }

    #[test]
    fn cycles_are_found() {
        let f = file(
            "- name: A\n  host: a.example.com\n  jump-host: yes\n  via: B\n\
             - name: B\n  host: b.example.com\n  jump-host: yes\n  via: C\n\
             - name: C\n  host: c.example.com\n  jump-host: yes\n  via: A\n",
        );
        assert_eq!(
            chain_problem(&f).as_deref(),
            Some("Jump host chain loops: A → B → C → A")
        );
        // never loops while building – the looping connections hang off this computer
        let t = build(&f);
        assert_eq!(t.node("A").unwrap().parent.as_deref(), Some(THIS));
        let ok =
            file("- name: A\n  host: a.example.com\n  jump-host: yes\n- name: B\n  host: b.example.com\n  via: A\n");
        assert_eq!(chain_problem(&ok), None);
    }

    #[test]
    fn cloud_endpoint_and_direct_targets() {
        let t = build(&file(
            "- name: J\n  host: j.example.com\n  jump-host: yes\n\
             - name: batch\n  host: i-0123456789abcdef0\n  cloud:\n    type: aws-ssm\n    region: eu-central-1\n\
             - name: rep\n  group: finance\n  host: rep.example.com\n  modules:\n    - type: mount\n      path: /data\n      mount: rep\n\
             \x20     endpoint:\n        host: files.example.com\n        via: J\n\
             - name: tools\n  modules:\n    - type: mcp\n      name: docs\n      url: https://mcp.example.test/mcp\n\
             \x20   - type: folder\n      name: notes\n      path: ~/Notes\n",
        ));
        assert_eq!(t.servers_column, 2);
        let cloud = t.node("@cloud:aws-ssm:eu-central-1").unwrap();
        assert_eq!((cloud.column, cloud.kind), (1, NodeKind::Cloud));
        assert_eq!(
            t.node("batch").unwrap().parent.as_deref(),
            Some("@cloud:aws-ssm:eu-central-1")
        );
        let endpoint = t.node("rep-sftp").unwrap();
        assert_eq!((endpoint.parent.as_deref(), endpoint.edge), (Some("J"), EdgeKind::Sftp));
        assert_eq!(t.chain("rep:mount"), [THIS, "J", "rep-sftp", "rep:mount"]);
        assert_eq!(t.node("tools+docs").unwrap().edge, EdgeKind::Url);
        assert_eq!(t.node("tools+notes").unwrap().kind, NodeKind::Folder);
        // direct and local targets come last
        assert_eq!(t.nodes.last().unwrap().key, "tools+notes");
    }
}
