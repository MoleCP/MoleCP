//! `db::find_source_by_name`: the name an AI assistant used (MCP activity log → "Open in Query") → source id.
#![allow(clippy::unwrap_used)]

mod common;

use common::{FakeApp, SERVERS};
use molecp_data::db;

const TWO_DATABASES: &str = "\
- name: multi multialias
  host: multi.example
  modules:
    - type: database
      name: mysql
      engine: mysql
      local-port: 3401
      target: 127.0.0.1:3306
    - type: database
      name: reports
      engine: postgresql
      local-port: 3402
      target: 127.0.0.1:5432
";

fn id_of(app: &FakeApp, name: &str) -> Option<String> {
    db::find_source_by_name(app, name).map(|(_, source)| source.id)
}

#[test]
fn source_ids_and_aliases_resolve_to_the_source_id() {
    let app = FakeApp::new(SERVERS);
    assert_eq!(id_of(&app, "dbsrv").as_deref(), Some("dbsrv"));
    // the second name of the server, any case, padded – as `mcp::find_server` accepts it
    assert_eq!(id_of(&app, "dbalias").as_deref(), Some("dbsrv"));
    assert_eq!(id_of(&app, " DBAlias ").as_deref(), Some("dbsrv"));
    assert_eq!(id_of(&app, "PGSRV").as_deref(), Some("pgsrv"));
    assert_eq!(id_of(&app, "unknown"), None);
    assert_eq!(id_of(&app, "plain"), None, "no database");
}

#[test]
fn further_databases_keep_their_forward() {
    let app = FakeApp::new(TWO_DATABASES);
    assert_eq!(id_of(&app, "multi").as_deref(), Some("multi"));
    assert_eq!(id_of(&app, "multialias").as_deref(), Some("multi"));
    assert_eq!(id_of(&app, "multi/reports").as_deref(), Some("multi/reports"));
    assert_eq!(id_of(&app, "MultiAlias/Reports").as_deref(), Some("multi/reports"));
    assert_eq!(id_of(&app, "multialias/nope"), None);
}
