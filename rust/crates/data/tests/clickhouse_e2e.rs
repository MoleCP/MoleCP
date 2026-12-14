//! End to end against `ClickHouse` (ADR 0052): runs only when `MOLECP_TEST_CLICKHOUSE_PORT` (a local port that reaches
//! the server's native protocol, like the tunnel), `MOLECP_TEST_CLICKHOUSE_PASSWORD` (user `dev`) and
//! `MOLECP_TEST_CLICKHOUSE_CLIENT` (`clickhouse` or `clickhouse-client`) are set. Data: `testenv/clickhouse/init` – the
//! user has write grants on purpose, `readonly` must stop writes that pass the statement check.
//! `MOLECP_TEST_CLICKHOUSE_HTTP_PORT` (a local port to the HTTP interface, 8123) runs the same checks with
//! `protocol: http` through curl (ADR 0052 addendum 2026-12-14).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use molecp_data::browser::{DataContext, PageRequest, QueryRequest};
use molecp_data::catalog_store::CatalogStore;
use molecp_data::db;
use molecp_data::logins::{self, Logins};
use molecp_data::updater::CatalogUpdater;
use molecp_data::{SecretAccess, TunnelInfo, TunnelStatus};
use molecp_sql::lexer::Utf16Range;
use molecp_sql::table::SortKey;
use molecp_ssh::secrets::Secret;

use common::{FakeApp, FakeSecrets};

const SERVERS: &str = "\
- name: chsrv
  group: analytics
  host: ch.example
  modules:
    - type: database
      name: clickhouse
      engine: clickhouse
      local-port: 48902
      target: db-clickhouse.example:9000
";

#[test]
fn clickhouse_end_to_end() {
    let (Ok(port), Ok(password), Ok(client)) = (
        std::env::var("MOLECP_TEST_CLICKHOUSE_PORT"),
        std::env::var("MOLECP_TEST_CLICKHOUSE_PASSWORD"),
        std::env::var("MOLECP_TEST_CLICKHOUSE_CLIENT"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_CLICKHOUSE_PORT / _PASSWORD / _CLIENT not set");
        return;
    };
    exercise(SERVERS, &port, password, Some(&client));
}

#[test]
fn clickhouse_over_http_end_to_end() {
    let (Ok(port), Ok(password)) = (
        std::env::var("MOLECP_TEST_CLICKHOUSE_HTTP_PORT"),
        std::env::var("MOLECP_TEST_CLICKHOUSE_PASSWORD"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_CLICKHOUSE_HTTP_PORT / _PASSWORD not set");
        return;
    };
    let servers = SERVERS.replace(":9000\n", ":8123\n      protocol: http\n");
    exercise(&servers, &port, password, None);
}

/// The same checks for both ways: `client` set = `clickhouse-client` (native), `None` = HTTP through curl.
fn exercise(servers: &str, port: &str, password: String, client: Option<&str>) {
    let dir = common::temp_dir(if client.is_some() { "ch-e2e" } else { "ch-http-e2e" });
    let app = FakeApp::new(servers);
    {
        let mut settings = app.settings.lock().unwrap();
        settings.port_overrides.insert("chsrv".into(), port.parse().unwrap());
        client.unwrap_or_default().clone_into(&mut settings.clickhouse_path);
    }
    app.set_state("chsrv", TunnelStatus::Connected);
    let secrets = Arc::new(FakeSecrets::default());
    let login = logins::new_login("ch", "dev", "");
    let logins = Logins {
        app: app.as_ref(),
        secrets: secrets.as_ref(),
    };
    logins.save(&login, Some(&Secret::new(password)));
    logins.assign(Some(&login.id), "chsrv");
    let app_dyn: Arc<dyn TunnelInfo> = app.clone();
    let secrets_dyn: Arc<dyn SecretAccess> = secrets.clone();
    let updater = CatalogUpdater::new(CatalogStore::new(dir.join("catalog")));
    let ctx = DataContext {
        app: app_dyn,
        secrets: secrets_dyn,
        updater: updater.clone(),
        remote: Arc::new(molecp_data::remote::Remote::new(dir.join("catalog"), "test")),
    };

    // the password only in the environment
    let server = app.catalog.server("chsrv").unwrap().clone();
    let source = server.database_source("chsrv").unwrap();
    let connection = db::database_connection(app.as_ref(), secrets.as_ref(), &server, &source, false).unwrap();
    if client.is_some() {
        assert_eq!(connection.wire, db::Wire::Client);
        let spec = connection.clickhouse_command("SELECT 1", None, 1);
        assert!(spec.args.iter().all(|a| !a.contains("Pw-")));
        assert!(spec.args.contains(&"--readonly=2".to_owned()));
    } else {
        assert_eq!(connection.wire, db::Wire::Http);
        let spec = connection.clickhouse_http_command("SELECT 1", None, 1);
        assert!(spec.args.iter().all(|a| !a.contains("Pw-")));
        assert!(spec.stdin.as_deref().unwrap_or_default().contains("readonly=2"));
    }

    // catalog: system.columns / system.tables
    let schema = updater.run_update("chsrv", &connection).unwrap();
    assert!(schema.access, "{:?}", schema.error);
    assert_eq!(schema.engine.as_deref(), Some("ClickHouse"));
    let views = schema
        .tables
        .iter()
        .find(|t| t.qualified_name() == "analytics.page_views")
        .expect("page_views in the catalog");
    assert_eq!(views.comment.as_deref(), Some("Page views of the shop"));
    assert_eq!(
        views.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["ts", "customer_id", "plan", "path", "city"]
    );
    assert!(
        schema
            .tables
            .iter()
            .any(|t| t.name == "views_per_plan" && t.view == Some(true))
    );

    // Query tab (non-ASCII intact, NULL distinct)
    let outcome = ctx.run_query(&QueryRequest {
        server: "chsrv".into(),
        script: "SELECT customer_id, city FROM analytics.page_views ORDER BY customer_id".into(),
        selection: Utf16Range::new(0, 0),
        cursor: 0,
        database: None,
        limit: 100,
    });
    let result = outcome.result.expect("query runs");
    assert_eq!(result.columns, ["customer_id", "city"]);
    assert_eq!(
        result.rows,
        [
            [Some("1".into()), Some("München".into())],
            [Some("2".into()), Some("Köln".into())],
            [Some("3".into()), None]
        ]
    );
    let limited = ctx.run_query(&QueryRequest {
        server: "chsrv".into(),
        script: "SELECT customer_id FROM analytics.page_views".into(),
        selection: Utf16Range::new(0, 0),
        cursor: 0,
        database: None,
        limit: 2,
    });
    assert!(limited.more);
    assert_eq!(limited.result.unwrap().rows.len(), 2);

    // writes: refused by the check, and by the server's readonly when sent directly
    let refused = ctx.run_query(&QueryRequest {
        server: "chsrv".into(),
        script: "INSERT INTO analytics.page_views (customer_id) VALUES (9)".into(),
        selection: Utf16Range::new(0, 0),
        cursor: 0,
        database: None,
        limit: 10,
    });
    assert!(refused.result.unwrap_err().to_string().starts_with("Query refused:"));
    let write = connection.run(
        "INSERT INTO analytics.page_views (customer_id) VALUES (9)",
        None,
        10,
        None,
    );
    assert!(write.failed && write.text.contains("readonly"), "{}", write.text);
    let drop = connection.run("DROP TABLE analytics.page_views", None, 10, None);
    assert!(drop.failed, "{}", drop.text);
    let count = connection
        .run_table("SELECT count() FROM analytics.page_views", None, 10)
        .unwrap();
    assert_eq!(count.rows, [[Some("3".into())]]);

    // Data grid: filter + order, structure with the sorting key
    let page = ctx.load_page(&PageRequest {
        server: "chsrv".into(),
        table: views.clone(),
        structure: None,
        filter: "plan <> 'pro'".into(),
        order: vec![SortKey::desc("customer_id")],
        limit: 1,
        offset: 0,
    });
    let rows = page.result.unwrap();
    assert!(page.has_next, "{}", page.sql);
    assert_eq!(rows.rows[0][1].as_deref(), Some("2"));
    let structure = ctx.load_structure("chsrv", views).unwrap();
    assert_eq!(structure.columns.len(), 5);
    assert!(
        structure
            .keys
            .iter()
            .any(|k| k.kind == "PRIMARY" && k.columns == ["ts", "customer_id"])
    );
    assert!(structure.foreign_keys.is_empty());

    // wrong password → access denied
    secrets
        .values
        .lock()
        .unwrap()
        .insert(login.secret_account(), "wrong".into());
    let denied = db::database_connection(app.as_ref(), secrets.as_ref(), &server, &source, false).unwrap();
    let output = denied.run("SELECT 1", None, 1, None);
    assert!(
        output.failed && denied.is_access_denied(&output.text),
        "{}",
        output.text
    );
    std::fs::remove_dir_all(dir).unwrap();
}
