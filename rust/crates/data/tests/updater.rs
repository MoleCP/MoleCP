//! Catalog updates after a tunnel connect: only the databases behind that tunnel, and only when their catalog is
//! missing or stale (automatic reconnects reloaded the table list again and again before 2026-12-01).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::{Duration, Instant};

use molecp_catalog::catalog::ServerSchema;
use molecp_data::catalog_store::{self, CatalogStore};
use molecp_data::updater::CatalogUpdater;
use molecp_data::{SecretAccess, TunnelStatus};

use common::{FakeApp, FakeSecrets};

/// Two databases with their own tunnels on one server; nothing listens on the ports, so every run fails fast.
const MULTI: &str = "\
- name: multi
  group: sales
  host: multi.example
  modules:
    - type: database
      name: main
      engine: mysql
      local-port: 39951
      target: 127.0.0.1:3306
    - type: database
      name: reports
      engine: mysql
      local-port: 39952
      target: 127.0.0.1:3307
";

/// (source id, tunnel key) of each database of `multi`, in module order.
fn sources(app: &FakeApp) -> Vec<(String, String)> {
    app.catalog
        .server("multi")
        .unwrap()
        .database_sources()
        .into_iter()
        .map(|s| (s.id, s.tunnel))
        .collect()
}

/// Waits until no run is going on; returns the source ids that tried to collect (a failure is recorded – nothing
/// listens on the ports).
fn attempted(updater: &CatalogUpdater, ids: &[String]) -> Vec<String> {
    let started = Instant::now();
    while !updater.running().is_empty() && started.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(updater.running().is_empty(), "catalog run did not end");
    ids.iter().filter(|id| updater.failure(id).is_some()).cloned().collect()
}

fn setup(
    tag: &str,
) -> (
    std::sync::Arc<FakeApp>,
    std::sync::Arc<CatalogUpdater>,
    Vec<(String, String)>,
) {
    let app = FakeApp::new(MULTI);
    let sources = sources(&app);
    assert_eq!(sources.len(), 2);
    for (_, tunnel) in &sources {
        app.set_state(tunnel, TunnelStatus::Connected);
    }
    let dir = common::temp_dir(tag);
    let _ = std::fs::remove_dir_all(dir.join("catalog"));
    (
        app,
        CatalogUpdater::new(CatalogStore::new(dir.join("catalog"))),
        sources,
    )
}

#[test]
fn module_tunnel_connect_updates_only_its_databases() {
    let (app, updater, sources) = setup("upd-module");
    let secrets = FakeSecrets::default();
    let ids: Vec<String> = sources.iter().map(|(id, _)| id.clone()).collect();
    // the second module's tunnel connected – the first database (connected long before) is left alone
    updater.update_tunnel(app.as_ref(), &secrets as &dyn SecretAccess, &sources[1].1, false, false);
    assert_eq!(attempted(&updater, &ids), vec![ids[1].clone()]);
}

#[test]
fn server_id_connect_updates_all_databases() {
    let (app, updater, sources) = setup("upd-server");
    let secrets = FakeSecrets::default();
    let ids: Vec<String> = sources.iter().map(|(id, _)| id.clone()).collect();
    updater.update_tunnel(app.as_ref(), &secrets as &dyn SecretAccess, "multi", false, false);
    assert_eq!(attempted(&updater, &ids), ids);
}

#[test]
fn reconnect_keeps_a_fresh_catalog_but_force_reloads_it() {
    let (app, updater, sources) = setup("upd-fresh");
    let secrets = FakeSecrets::default();
    let (id, tunnel) = sources[0].clone();
    updater
        .store
        .save(&ServerSchema {
            server: id.clone(),
            updated: catalog_store::now(),
            access: true,
            error: None,
            tables: Vec::new(),
            engine: None,
        })
        .unwrap();
    updater.update_tunnel(app.as_ref(), &secrets as &dyn SecretAccess, &tunnel, false, false);
    assert!(
        attempted(&updater, std::slice::from_ref(&id)).is_empty(),
        "fresh catalog collected again on connect"
    );
    // the Reload button / refresh_catalog: forced, also for a fresh catalog
    updater.update_source(app.as_ref(), &secrets as &dyn SecretAccess, &id, true, true);
    assert_eq!(attempted(&updater, std::slice::from_ref(&id)), vec![id]);
}
