//! End to end against `Redis` (ADR 0054): runs only when `MOLECP_TEST_REDIS_PORT` (a local port that reaches the
//! server, like the tunnel) and `MOLECP_TEST_REDIS_PASSWORD` (ACL user `dev`) are set. The module has no TLS, so every
//! request goes through the own RESP client (addendum 2026-12-14); `MOLECP_TEST_REDIS_CLI` (optional) also checks the
//! `redis-cli` arguments that TLS modules use. Data: `testenv/redis/start.sh` – the user may run every command on purpose, the allowlist must
//! stop writes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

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
- name: redissrv
  group: shop
  host: redis.example
  modules:
    - type: database
      name: redis
      engine: redis
      local-port: 48904
      target: db-redis.example:6379
";

fn query(ctx: &DataContext, script: &str) -> molecp_data::browser::QueryOutcome {
    ctx.run_query(&QueryRequest {
        server: "redissrv".into(),
        script: script.into(),
        selection: Utf16Range::new(0, 0),
        cursor: 0,
        database: None,
        limit: 100,
    })
}

#[test]
fn redis_end_to_end() {
    let (Ok(port), Ok(password)) = (
        std::env::var("MOLECP_TEST_REDIS_PORT"),
        std::env::var("MOLECP_TEST_REDIS_PASSWORD"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_REDIS_PORT / _PASSWORD not set");
        return;
    };
    let client = std::env::var("MOLECP_TEST_REDIS_CLI").ok();
    let dir = common::temp_dir("redis-e2e");
    let app = FakeApp::new(SERVERS);
    {
        let mut settings = app.settings.lock().unwrap();
        settings.port_overrides.insert("redissrv".into(), port.parse().unwrap());
        // a configured redis-cli is not used without TLS
        settings.redis_cli_path = client.clone().unwrap_or_default();
    }
    app.set_state("redissrv", TunnelStatus::Connected);
    let secrets = Arc::new(FakeSecrets::default());
    let login = logins::new_login("redis", "dev", "");
    let logins = Logins {
        app: app.as_ref(),
        secrets: secrets.as_ref(),
    };
    logins.save(&login, Some(&Secret::new(password.clone())));
    logins.assign(Some(&login.id), "redissrv");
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
    let server = app.catalog.server("redissrv").unwrap().clone();
    let source = server.database_source("redissrv").unwrap();
    let connection = db::database_connection(app.as_ref(), secrets.as_ref(), &server, &source, false).unwrap();
    assert_eq!(connection.wire, db::Wire::Resp);
    if client.is_some() {
        let spec = connection.redis_command(None, "PING\n", false);
        assert!(spec.args.iter().all(|a| !a.contains(&password)));
        assert_eq!(spec.secret_env.as_ref().map(|(n, _)| *n), Some("REDISCLI_AUTH"));
    }

    // catalog: key groups of both databases, hash fields as columns – no values
    let schema = updater.run_update("redissrv", &connection).unwrap();
    assert!(schema.access, "{:?}", schema.error);
    assert_eq!(schema.engine.as_deref(), Some("Redis"));
    let customers = schema
        .tables
        .iter()
        .find(|t| t.qualified_name() == "db0.customer:*")
        .expect("customer:* in the catalog");
    assert_eq!(customers.rows, Some(3));
    assert_eq!(customers.comment.as_deref(), Some("hash"));
    assert!(customers.columns.iter().any(|c| c.name == "city"));
    assert!(schema.tables.iter().any(|t| t.qualified_name() == "db1.cache:*"));
    let json = serde_json::to_string(&schema).unwrap();
    assert!(!json.contains("Mustermann"), "the catalog holds no values");

    // Query tab: one read command, readable replies (non-ASCII intact)
    let hash = query(&ctx, "HGETALL customer:1").result.unwrap();
    assert_eq!(hash.columns, ["field", "value"]);
    assert!(hash.rows.contains(&vec![Some("city".into()), Some("München".into())]));
    let zset = query(&ctx, "ZRANGE leaderboard:orders 0 -1 WITHSCORES").result.unwrap();
    assert_eq!(zset.columns, ["member", "score"]);
    assert_eq!(zset.rows[2], [Some("customer:3".into()), Some("5".into())]);
    let greeting = query(&ctx, "GET greeting").result.unwrap();
    assert_eq!(greeting.rows, [[Some("Grüß Gott".into())]]);
    let info = query(&ctx, "INFO server").result.unwrap();
    assert!(info.rows.iter().any(|r| r[1].as_deref() == Some("redis_version")));

    // writes, KEYS and scripts: refused before anything is sent; the data stays
    for script in [
        "SET greeting x",
        "FLUSHALL",
        "KEYS *",
        "EVAL \"return 1\" 0",
        "DEL greeting",
    ] {
        let refused = query(&ctx, script);
        assert!(
            refused.result.unwrap_err().to_string().starts_with("Query refused:"),
            "{script}"
        );
    }
    let direct = connection.run("FLUSHDB", None, 10, None);
    assert!(direct.failed && direct.text.starts_with("Refused:"), "{}", direct.text);
    // the Query tab runs the line under the cursor – a script (MCP) with two commands is refused as a whole
    let two = connection.run("GET greeting\nDEL greeting", None, 10, None);
    assert!(two.failed && two.text.contains("one command"), "{}", two.text);
    assert_eq!(query(&ctx, "DBSIZE").result.unwrap().rows, [[Some("12".into())]]);

    // key browser: a group, sorted, paged, with type / TTL / size / value preview; count; a pattern filter
    let request = PageRequest {
        server: "redissrv".into(),
        table: customers.clone(),
        structure: None,
        filter: String::new(),
        order: vec![SortKey::desc("key")],
        limit: 2,
        offset: 0,
    };
    let page = ctx.load_page(&request);
    let rows = page.result.unwrap();
    assert!(page.has_next, "{}", page.sql);
    assert_eq!(rows.columns, ["key", "type", "ttl", "size", "memory", "value"]);
    assert_eq!(rows.rows[0][0].as_deref(), Some("customer:3"));
    assert_eq!(rows.rows[0][1].as_deref(), Some("hash"));
    assert_eq!(rows.rows[0][3].as_deref(), Some("3"));
    assert!(rows.rows[0][5].as_deref().unwrap().contains("\"city\":\"Hamburg\""));
    let last = ctx.load_page(&PageRequest {
        offset: 2,
        ..request.clone()
    });
    assert!(!last.has_next);
    assert_eq!(last.result.unwrap().rows.len(), 1);
    assert_eq!(ctx.count_rows(&request).unwrap(), "3");
    let sessions = ctx.load_page(&PageRequest {
        filter: "session:*".into(),
        limit: 10,
        ..request.clone()
    });
    let sessions = sessions.result.unwrap();
    assert_eq!(sessions.rows.len(), 2);
    assert!(sessions.rows[0][2].as_deref().unwrap().ends_with(" s"), "TTL shown");
    let stream = schema.tables.iter().find(|t| t.name == "events:*").unwrap();
    let events = ctx.load_page(&PageRequest {
        table: stream.clone(),
        ..request.clone()
    });
    assert!(
        events.result.unwrap().rows[0][5]
            .as_deref()
            .unwrap()
            .contains("\"status\":\"paid\"")
    );

    // MCP (control socket): browse_table of a key group, query, a write refused
    app.settings.lock().unwrap().mcp_enabled = true;
    let handler = molecp_data::control::ControlHandler::new(
        app.clone(),
        secrets.clone(),
        common::FakeApprover::new(true),
        updater.clone(),
        Arc::new(molecp_data::remote::Remote::new(dir.join("remote"), "test")),
    );
    let answer = handler.handle(
        &serde_json::json!({"op": "browse", "server": "redissrv", "table": "db0.customer:*", "limit": 5}),
        None,
    );
    let text = answer["text"].as_str().unwrap_or_default();
    assert!(answer["failed"] == false && text.contains("customer:1"), "{answer}");
    let answer = handler.handle(
        &serde_json::json!({"op": "query", "server": "redissrv", "sql": "HGETALL customer:2"}),
        None,
    );
    assert!(answer["text"].as_str().unwrap_or_default().contains("Köln"), "{answer}");
    let answer = handler.handle(
        &serde_json::json!({"op": "query", "server": "redissrv", "sql": "FLUSHALL"}),
        None,
    );
    assert!(
        answer["error"].as_str().unwrap_or_default().starts_with("Rejected:"),
        "{answer}"
    );

    // wrong password → access denied
    secrets
        .values
        .lock()
        .unwrap()
        .insert(login.secret_account(), "wrong".into());
    let denied = db::database_connection(app.as_ref(), secrets.as_ref(), &server, &source, false).unwrap();
    let output = denied.run("PING", None, 1, None);
    assert!(
        output.failed && denied.is_access_denied(&output.text),
        "{}",
        output.text
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// ADR 0077: no login → "missing" (never naming the SSH user), a wrong password → "rejected", "Test Login" without saving,
/// and after the login is saved the same query works. A password without a user name is the user `default`.
#[test]
fn denied_login_is_set_up() {
    use molecp_data::browser::DataError;
    use molecp_data::db::{LoginIssue, LoginTest};
    let (Ok(port), Ok(password)) = (
        std::env::var("MOLECP_TEST_REDIS_PORT"),
        std::env::var("MOLECP_TEST_REDIS_PASSWORD"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_REDIS_PORT / _PASSWORD not set");
        return;
    };
    let dir = common::temp_dir("redis-login");
    let app = FakeApp::new(SERVERS);
    app.settings
        .lock()
        .unwrap()
        .port_overrides
        .insert("redissrv".into(), port.parse().unwrap());
    app.set_state("redissrv", TunnelStatus::Connected);
    let secrets = Arc::new(FakeSecrets::default());
    let updater = CatalogUpdater::new(CatalogStore::new(dir.join("catalog")));
    let ctx = DataContext {
        app: app.clone(),
        secrets: secrets.clone(),
        updater: updater.clone(),
        remote: Arc::new(molecp_data::remote::Remote::new(dir.join("catalog"), "test")),
    };
    let problem = |error: DataError| match error {
        DataError::LoginDenied(p) => *p,
        other => panic!("not a denied login: {other:?}"),
    };
    let server = app.catalog.server("redissrv").unwrap().clone();
    let source = server.database_source("redissrv").unwrap();
    let connect = || db::database_connection(app.as_ref(), secrets.as_ref(), &server, &source, false).unwrap();

    let missing = problem(query(&ctx, "GET greeting").result.unwrap_err());
    assert_eq!(missing.issue, LoginIssue::Missing);
    assert_eq!(missing.title, "Redis needs a login");
    assert!(missing.text.contains("connected without a login"), "{}", missing.text);
    assert!(missing.detail.contains("NOAUTH"), "{}", missing.detail);

    assert!(!updater.run_update("redissrv", &connect()).unwrap().access);
    assert_eq!(updater.denied().get("redissrv"), Some(&Some(false)));
    assert_eq!(problem(ctx.catalog("redissrv").1.unwrap()).issue, LoginIssue::Missing);

    let test = |user: &str, password: &str| {
        db::test_login(
            app.as_ref(),
            &server,
            &source,
            user,
            Some(Secret::new(password.into())),
            "",
        )
    };
    assert!(matches!(test("dev", "wrong"), LoginTest::Rejected(e) if e.contains("WRONGPASS")));
    assert_eq!(test("dev", &password), LoginTest::Works);
    assert!(
        app.settings.lock().unwrap().database_logins.is_empty(),
        "a test saves nothing"
    );

    let logins = Logins {
        app: app.as_ref(),
        secrets: secrets.as_ref(),
    };
    let login = logins::new_login("", "dev", "");
    logins.save(&login, Some(&Secret::new("wrong".into())));
    logins.assign(Some(&login.id), "redissrv");
    let rejected = problem(query(&ctx, "GET greeting").result.unwrap_err());
    assert_eq!(rejected.issue, LoginIssue::Rejected);

    logins.save(&login, Some(&Secret::new(password)));
    // "Test" of the module in Connections
    assert!(connect().run_table(db::probe_statement(source.engine), None, 1).is_ok());
    updater.login_changed("redissrv");
    assert!(updater.denied().is_empty());
    assert!(ctx.catalog("redissrv").0.is_none(), "the stored \"no access\" is gone");
    assert!(query(&ctx, "GET greeting").result.is_ok());
    assert!(updater.run_update("redissrv", &connect()).unwrap().access);
    app.set_state("redissrv", TunnelStatus::Disconnected);
    assert!(matches!(
        db::test_login(app.as_ref(), &server, &source, "dev", None, ""),
        LoginTest::Failed(e) if e.contains("not connected")
    ));
    std::fs::remove_dir_all(dir).unwrap();
}
