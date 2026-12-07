//! Connection map of the Connect tab (plan `2026-12-connection-map.md`): the tree of `molecp_core::topology` as
//! the UI draws it. Status is not part of it – the map joins the overview it already has (node `server` = server
//! id, tunnel keys = `ForwardView::key`), so no second polling or event stream exists.

use molecp_core::topology::{self, Topology};
use serde::Serialize;

use crate::core::AppCore;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TopologyView {
    pub nodes: Vec<NodeView>,
    pub servers_column: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NodeView {
    pub key: String,
    pub kind: &'static str,
    pub label: String,
    pub detail: String,
    pub parent: Option<String>,
    pub edge: &'static str,
    pub column: usize,
    pub group: String,
    pub server: Option<String>,
    pub port: Option<i64>,
}

pub fn view(map: &Topology) -> TopologyView {
    TopologyView {
        nodes: map
            .nodes
            .iter()
            .map(|n| NodeView {
                key: n.key.clone(),
                kind: n.kind.as_str(),
                label: n.label.clone(),
                detail: n.detail.clone(),
                parent: n.parent.clone(),
                edge: n.edge.as_str(),
                column: n.column,
                group: n.group.clone(),
                server: n.server.clone(),
                port: n.port,
            })
            .collect(),
        servers_column: map.servers_column,
    }
}

/// The map of the loaded connections file (every connection – the UI filters by the Connect selection).
pub fn collect(core: &AppCore) -> TopologyView {
    view(&topology::build(&core.engine.catalog().file))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn view_keeps_order_and_names() {
        let file = molecp_core::connections::load(
            "format: molecp-connections\nversion: 1\nconnections:\n  - name: J\n    host: j.example.com\n    \
             jump-host: yes\n  - name: s\n    host: s.example.com\n    via: J\n",
        )
        .unwrap();
        let v = view(&topology::build(&file));
        let keys: Vec<(&str, &str, &str)> = v.nodes.iter().map(|n| (n.key.as_str(), n.kind, n.edge)).collect();
        assert_eq!(
            keys,
            [("@this", "this", "ssh"), ("J", "jump", "ssh"), ("s", "server", "ssh")]
        );
        assert_eq!(v.servers_column, 2);
    }
}
