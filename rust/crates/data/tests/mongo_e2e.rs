//! End to end against `MongoDB` (ADR 0054): runs only when `MOLECP_TEST_MONGO_PORT` (a local port that reaches the
//! server, like the tunnel), `MOLECP_TEST_MONGO_PASSWORD` (user `dev`, defined in `admin`) and `MOLECP_TEST_MONGOSH`
//! (the `mongosh` binary) are set. Data: `testenv/mongo/init` – the user has readWrite on purpose, the request check
//! must stop every write.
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
- name: mongosrv
  group: shop
  host: mongo.example
  modules:
    - type: database
      name: mongodb
      engine: mongodb
      local-port: 48903
      target: db-mongo.example:27017
";

fn query(ctx: &DataContext, script: &str, database: Option<&str>) -> molecp_data::browser::QueryOutcome {
    ctx.run_query(&QueryRequest {
        server: "mongosrv".into(),
        script: script.into(),
        selection: Utf16Range::new(0, 0),
        cursor: 0,
        database: database.map(str::to_owned),
        limit: 100,
    })
}

#[test]
fn mongodb_end_to_end() {
    let (Ok(port), Ok(password), Ok(client)) = (
        std::env::var("MOLECP_TEST_MONGO_PORT"),
        std::env::var("MOLECP_TEST_MONGO_PASSWORD"),
        std::env::var("MOLECP_TEST_MONGOSH"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_MONGO_PORT / _PASSWORD / MOLECP_TEST_MONGOSH not set");
        return;
    };
    let dir = common::temp_dir("mongo-e2e");
    let app = FakeApp::new(SERVERS);
    {
        let mut settings = app.settings.lock().unwrap();
        settings.port_overrides.insert("mongosrv".into(), port.parse().unwrap());
        settings.mongosh_path = client;
    }
    app.set_state("mongosrv", TunnelStatus::Connected);
    let secrets = Arc::new(FakeSecrets::default());
    let login = logins::new_login("mongo", "dev", "admin");
    let logins = Logins {
        app: app.as_ref(),
        secrets: secrets.as_ref(),
    };
    logins.save(&login, Some(&Secret::new(password.clone())));
    logins.assign(Some(&login.id), "mongosrv");
    let app_dyn: Arc<dyn TunnelInfo> = app.clone();
    let secrets_dyn: Arc<dyn SecretAccess> = secrets.clone();
    let updater = CatalogUpdater::new(CatalogStore::new(dir.join("catalog")));
    let ctx = DataContext {
        app: app_dyn,
        secrets: secrets_dyn,
        updater: updater.clone(),
        remote: Arc::new(molecp_data::remote::Remote::new(dir.join("catalog"), "test")),
    };

    // the password only in the environment, the script fixed
    let server = app.catalog.server("mongosrv").unwrap().clone();
    let source = server.database_source("mongosrv").unwrap();
    let connection = db::database_connection(app.as_ref(), secrets.as_ref(), &server, &source, false).unwrap();
    let home = dir.join("mongosh-home");
    molecp_data::mongo_session::use_home(home.clone());
    let spec = connection.mongo_command("{}");
    assert!(spec.args.iter().all(|a| !a.contains(&password)));
    assert!(spec.env.iter().all(|(_, v)| !v.contains(&password)) && spec.secret_env.is_none());
    assert!(
        spec.stdin.as_deref().unwrap().starts_with("{\"user\":\"dev\""),
        "the login goes through stdin"
    );
    assert_eq!(spec.args.last().map(String::as_str), Some(molecp_sql::mongo::SCRIPT));
    assert_eq!(connection.keep_open.as_deref(), Some("mongosrv+mongodb"));

    // catalog: collections, the view, sampled fields – no values
    let schema = updater.run_update("mongosrv", &connection).unwrap();
    assert!(schema.access, "{:?}", schema.error);
    assert_eq!(schema.engine.as_deref(), Some("MongoDB"));
    let customers = schema
        .tables
        .iter()
        .find(|t| t.qualified_name() == "shop.customers")
        .expect("customers in the catalog");
    assert_eq!(customers.rows, Some(3));
    let names: Vec<&str> = customers.columns.iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"_id") && names.contains(&"address.zip"), "{names:?}");
    assert!(
        schema
            .tables
            .iter()
            .any(|t| t.name == "paid_orders" && t.view == Some(true))
    );
    let json = serde_json::to_string(&schema).unwrap();
    assert!(!json.contains("Mustermann"), "the catalog holds no values");

    // kept open while the tunnel is connected: the second request does not start a shell; no logs, no telemetry
    // the catalog run above already opened the shell – start from none
    molecp_data::mongo_session::prune(&|_| false, true);
    assert_eq!(molecp_data::mongo_session::open_count(), 0);
    let first = std::time::Instant::now();
    query(&ctx, "db.orders.countDocuments()", Some("shop")).result.unwrap();
    let cold = first.elapsed();
    assert_eq!(molecp_data::mongo_session::open_count(), 1);
    let again = std::time::Instant::now();
    query(&ctx, "db.orders.countDocuments()", Some("shop")).result.unwrap();
    let warm = again.elapsed();
    assert!(warm < cold && warm.as_millis() < 300, "cold {cold:?}, warm {warm:?}");
    let shell_files: Vec<String> = std::fs::read_dir(home.join(".mongodb/mongosh"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(shell_files.iter().all(|f| !f.ends_with("_log")), "{shell_files:?}");
    // one shell per request as before when the connection is not kept open (CLI)
    let mut single = connection.clone();
    single.keep_open = None;
    assert_eq!(
        single
            .run_table("db.orders.countDocuments()", Some("shop"), 5)
            .unwrap()
            .rows,
        [[Some("3".into())]]
    );
    // tunnel gone or saved passwords locked → the shell ends
    molecp_data::mongo_session::prune(&|_| true, false);
    assert_eq!(molecp_data::mongo_session::open_count(), 0);
    query(&ctx, "db.orders.countDocuments()", Some("shop")).result.unwrap();
    molecp_data::mongo_session::prune(&|tunnel| tunnel != "mongosrv+mongodb", true);
    assert_eq!(molecp_data::mongo_session::open_count(), 0);

    // Query tab: shell syntax, documents → rows (non-ASCII intact, nested values JSON, key order kept)
    let outcome = query(
        &ctx,
        "db.customers.find({}, {name: 1, city: 1}).sort({_id: 1})",
        Some("shop"),
    );
    let result = outcome.result.expect("find runs");
    assert_eq!(result.columns, ["_id", "name", "city"]);
    assert_eq!(
        result.rows[0],
        [Some("1".into()), Some("Max Mustermann".into()), Some("München".into())]
    );
    let grouped = query(
        &ctx,
        "db.getSiblingDB('shop').orders.aggregate([{$group: {_id: '$status', n: {$sum: 1}}}, {$sort: {n: -1, _id: 1}}])",
        None,
    )
    .result
    .unwrap();
    assert_eq!(grouped.rows[0], [Some("paid".into()), Some("2".into())]);
    let count = query(&ctx, "db.orders.countDocuments({status: 'paid'})", Some("shop"))
        .result
        .unwrap();
    assert_eq!(count.rows, [[Some("2".into())]]);
    let dbs = query(&ctx, "show dbs", None).result.unwrap();
    assert!(dbs.rows.iter().any(|r| r[0].as_deref() == Some("shop")));
    // the block under the cursor
    let two = "db.customers.findOne({_id: 2})\n\ndb.orders.find()";
    let outcome = ctx.run_query(&QueryRequest {
        server: "mongosrv".into(),
        script: two.into(),
        selection: Utf16Range::new(0, 0),
        cursor: 3,
        database: Some("shop".into()),
        limit: 100,
    });
    assert_eq!(outcome.result.unwrap().rows.len(), 1);

    // writes and server-side JavaScript: refused before anything is sent; the data stays
    for script in [
        "db.customers.deleteMany({})",
        "db.customers.find({$where: 'true'})",
        "db.orders.aggregate([{$out: 'copy'}])",
        "db.customers.find({}); db.customers.drop()",
    ] {
        let refused = query(&ctx, script, Some("shop"));
        assert!(
            refused.result.unwrap_err().to_string().starts_with("Query refused:"),
            "{script}"
        );
    }
    let direct = connection.run("db.customers.drop()", Some("shop"), 10, None);
    assert!(direct.failed && direct.text.starts_with("Refused:"), "{}", direct.text);
    let still = query(&ctx, "db.customers.countDocuments()", Some("shop"))
        .result
        .unwrap();
    assert_eq!(still.rows, [[Some("3".into())]]);

    // Data grid: filter document + sort, next page, count, structure with indexes
    let orders = schema
        .tables
        .iter()
        .find(|t| t.qualified_name() == "shop.orders")
        .unwrap();
    let request = PageRequest {
        server: "mongosrv".into(),
        table: orders.clone(),
        structure: None,
        filter: "{status: 'paid'}".into(),
        order: vec![SortKey::desc("customer")],
        limit: 1,
        offset: 0,
    };
    let page = ctx.load_page(&request);
    let rows = page.result.unwrap();
    assert!(page.has_next, "{}", page.sql);
    let customer = rows.columns.iter().position(|c| c == "customer").unwrap();
    assert_eq!(rows.rows[0][customer].as_deref(), Some("2"));
    assert_eq!(ctx.count_rows(&request).unwrap(), "2");
    let bad = ctx.load_page(&PageRequest {
        filter: "{$where: 'sleep(1000)'}".into(),
        ..request.clone()
    });
    assert!(bad.result.unwrap_err().to_string().starts_with("Filter refused:"));
    let structure = ctx.load_structure("mongosrv", orders).unwrap();
    assert!(
        structure
            .columns
            .iter()
            .any(|c| c.name == "total" && c.type_name == "decimal")
    );
    assert!(structure.keys.iter().any(|k| k.columns == ["customer", "created"]));

    // MCP (control socket): browse_table of a collection, query, a write refused
    app.settings.lock().unwrap().mcp_enabled = true;
    let handler = molecp_data::control::ControlHandler::new(
        app.clone(),
        secrets.clone(),
        common::FakeApprover::new(true),
        updater.clone(),
        Arc::new(molecp_data::remote::Remote::new(dir.join("remote"), "test")),
    );
    let answer = handler.handle(
        &serde_json::json!({"op": "browse", "server": "mongosrv", "table": "shop.customers", "limit": 5}),
        None,
    );
    let text = answer["text"].as_str().unwrap_or_default();
    assert!(answer["failed"] == false && text.contains("Mustermann"), "{answer}");
    let answer = handler.handle(&serde_json::json!({"op": "query", "server": "mongosrv", "sql": "db.getSiblingDB(\"shop\").customers.find({city: \"Köln\"})"}), None);
    assert!(
        answer["text"].as_str().unwrap_or_default().contains("Musterfrau"),
        "{answer}"
    );
    let answer = handler.handle(
        &serde_json::json!({"op": "query", "server": "mongosrv", "sql": "db.customers.drop()"}),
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
    let output = denied.run("show dbs", None, 1, None);
    assert!(
        output.failed && denied.is_access_denied(&output.text),
        "{}",
        output.text
    );
    std::fs::remove_dir_all(dir).unwrap();
}
