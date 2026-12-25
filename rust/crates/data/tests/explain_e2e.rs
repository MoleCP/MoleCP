//! "Explain" (ADR 0080) and the query history (ADR 0079) end to end. `SQLite` runs wherever `sqlite3` is installed; the
//! servers only with `MOLECP_TEST_EXPLAIN_MARIADB_PORT` / `_POSTGRES_PORT` / `_CLICKHOUSE_PORT` (HTTP) and
//! `MOLECP_TEST_EXPLAIN_PASSWORD` – user `molecp`, database `shop` with the table `plain` (id primary key, city without
//! an index, `n` with one, 3000 rows); `PostgreSQL` also needs a function `noisy()` that raises an error when it runs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use common::{FakeApp, FakeSecrets};
use molecp_core::models::DatabaseEngine;
use molecp_data::browser::{DataContext, QueryRequest};
use molecp_data::catalog_store::CatalogStore;
use molecp_data::logins::{self, Logins};
use molecp_data::query_history::QueryHistory;
use molecp_data::updater::CatalogUpdater;
use molecp_data::{TunnelStatus, db};
use molecp_sql::explain;
use molecp_sql::lexer::Utf16Range;
use molecp_ssh::secrets::Secret;

fn context(app: Arc<FakeApp>, secrets: Arc<FakeSecrets>, dir: &Path) -> DataContext {
    DataContext {
        app,
        secrets,
        updater: CatalogUpdater::new(CatalogStore::new(dir.join("catalog"))),
        remote: Arc::new(molecp_data::remote::Remote::new(dir.join("catalog"), "test")),
    }
}

fn request(server: &str, script: &str, database: Option<&str>) -> QueryRequest {
    QueryRequest {
        server: server.into(),
        script: script.into(),
        selection: Utf16Range::new(0, 0),
        cursor: script.encode_utf16().count(),
        database: database.map(str::to_owned),
        limit: 1000,
    }
}

fn facts(ctx: &DataContext, server: &str, script: &str, engine: DatabaseEngine) -> Vec<String> {
    let database = (engine != DatabaseEngine::Sqlite).then_some("shop");
    let outcome = ctx.explain_query(&request(server, script, database));
    let result = outcome.result.expect(&outcome.sql);
    let plan = explain::plan(&result, engine);
    eprintln!("{}\n{:?}\n{}\n", outcome.sql, plan.facts, plan.lines.join("\n"));
    plan.facts.into_iter().map(|f| f.text).collect()
}

/// A server on a local port, as if its tunnel were up.
fn server(engine: &str, extra: &str, port: &str) -> (DataContext, std::path::PathBuf) {
    let app = FakeApp::new(&format!(
        "- name: srv\n  host: db.example\n  modules:\n    - type: database\n      name: main\n      engine: {engine}\n\
         \x20     local-port: {port}\n      target: 127.0.0.1:1\n{extra}"
    ));
    app.set_state("srv", TunnelStatus::Connected);
    let secrets = Arc::new(FakeSecrets::default());
    let login = logins::new_login("e2e", "molecp", "");
    let store = Logins {
        app: app.as_ref(),
        secrets: secrets.as_ref(),
    };
    let password = std::env::var("MOLECP_TEST_EXPLAIN_PASSWORD").unwrap();
    store.save(&login, Some(&Secret::new(password)));
    store.assign(Some(&login.id), "srv");
    let dir = common::temp_dir(&format!("explain-{engine}"));
    (context(app, secrets, &dir), dir)
}

#[test]
fn sqlite_plan_and_history() {
    let Some(client) = db::detect_client(DatabaseEngine::Sqlite) else {
        eprintln!("skipped: no sqlite3");
        return;
    };
    let dir = common::temp_dir("explain-sqlite");
    let file = dir.join("notes.db");
    let sql = "CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT); INSERT INTO notes (text) VALUES ('a'), ('b')";
    assert!(Command::new(client).arg(&file).arg(sql).status().unwrap().success());
    let app = FakeApp::with_connections(&format!(
        "format: molecp-connections\nversion: 1\nconnections:\n- name: mine\n  group: local\n  modules:\n\
         \x20   - type: database\n      name: notes\n      engine: sqlite\n      target: {}\n",
        file.display()
    ));
    let ctx = context(app, Arc::new(FakeSecrets::default()), &dir);
    let engine = DatabaseEngine::Sqlite;
    assert_eq!(
        facts(&ctx, "mine", "SELECT * FROM notes WHERE text = 'a'", engine),
        ["Full table scan: notes"]
    );
    assert!(facts(&ctx, "mine", "SELECT * FROM notes WHERE id = 1", engine).is_empty());
    let refused = ctx.explain_query(&request("mine", "ANALYZE SELECT 1", None));
    assert!(refused.result.unwrap_err().to_string().starts_with("Query refused:"));

    // a run is remembered with its outcome, a failed one too, a refused one not
    let history = QueryHistory::new(&dir);
    for (script, kept) in [
        ("SELECT id\nFROM notes -- mine", true),
        ("SELECT nope FROM notes", true),
        ("DROP TABLE notes", false),
    ] {
        let q = request("mine", script, None);
        assert_eq!(history.record(&q, &ctx.run_query(&q), 30), kept, "{script}");
    }
    let entries = history.list("mine", 30).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].rows, None);
    assert_eq!(
        (entries[1].rows, entries[1].sql.starts_with("SELECT id\nFROM notes")),
        (Some(2), true)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mariadb_plan() {
    let Ok(port) = std::env::var("MOLECP_TEST_EXPLAIN_MARIADB_PORT") else {
        eprintln!("skipped: MOLECP_TEST_EXPLAIN_MARIADB_PORT not set");
        return;
    };
    let engine = DatabaseEngine::Mariadb;
    let (ctx, dir) = server("mariadb", "", &port);
    let full = facts(
        &ctx,
        "srv",
        "SET @c = 'c1'; SELECT * FROM plain WHERE city = @c",
        engine,
    );
    assert!(full[0].starts_with("Full table scan: plain – about "), "{full:?}");
    assert!(facts(&ctx, "srv", "SELECT * FROM plain WHERE id = 7", engine).is_empty());
    assert_eq!(facts(&ctx, "srv", "SELECT n FROM plain", engine).len(), 1);
    // it does not run: 3000 rows × 1 s
    let outcome = ctx.explain_query(&request("srv", "SELECT SLEEP(1) FROM plain", Some("shop")));
    assert!(outcome.result.is_ok() && outcome.elapsed < Duration::from_secs(5));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn postgres_plan() {
    let Ok(port) = std::env::var("MOLECP_TEST_EXPLAIN_POSTGRES_PORT") else {
        eprintln!("skipped: MOLECP_TEST_EXPLAIN_POSTGRES_PORT not set");
        return;
    };
    let engine = DatabaseEngine::Postgresql;
    let (ctx, dir) = server("postgresql", "", &port);
    let full = facts(&ctx, "srv", "SELECT * FROM plain WHERE city = 'c1'", engine);
    assert!(
        full[0].starts_with("Full table scan: plain – about ") && full[0].ends_with("expected after the filter"),
        "{full:?}"
    );
    assert!(facts(&ctx, "srv", "SELECT * FROM plain WHERE id = 7", engine).is_empty());
    // running it raises an error, planning it does not
    assert!(
        ctx.run_query(&request("srv", "SELECT noisy()", Some("shop")))
            .result
            .is_err()
    );
    assert!(
        ctx.explain_query(&request("srv", "SELECT noisy()", Some("shop")))
            .result
            .is_ok()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn clickhouse_plan() {
    let Ok(port) = std::env::var("MOLECP_TEST_EXPLAIN_CLICKHOUSE_PORT") else {
        eprintln!("skipped: MOLECP_TEST_EXPLAIN_CLICKHOUSE_PORT not set");
        return;
    };
    let engine = DatabaseEngine::Clickhouse;
    let (ctx, dir) = server("clickhouse", "      protocol: http\n", &port);
    let full = facts(&ctx, "srv", "SELECT * FROM plain WHERE city = 'c1'", engine);
    assert!(full[0].starts_with("Full table scan: shop.plain – all "), "{full:?}");
    std::fs::remove_dir_all(dir).unwrap();
}
