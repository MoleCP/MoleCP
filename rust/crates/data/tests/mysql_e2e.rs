//! End to end against a throwaway MySQL server (see `.ai/rules/10-workflow.md` → MySQL tests): runs only when
//! `MOLECP_TEST_MYSQL_PORT` and `MOLECP_TEST_MYSQL_PASSWORD` are set (user `molecp`, database `shop` with the table
//! `orders` (id, city, note, token BINARY(16)), the view `cities` and `order_items` (`id`, `order_id` → `orders.id`, `sku`;
//! unique key `uq_order_sku`) for the MCP keys; the user has INSERT/UPDATE/DELETE grants on purpose – the read-only
//! transaction must stop writes that pass the statement check). With `MOLECP_TEST_MYSQL_ENGINE=mariadb` the database
//! module is `engine: mariadb` – run it against a MariaDB server (ADR 0051).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use molecp_data::browser::{DataContext, ExportSource, PageRequest, QueryRequest};
use molecp_data::catalog_store::CatalogStore;
use molecp_data::control::{ControlHandler, ControlServer};
use molecp_data::db;
use molecp_data::logins::{self, Logins};
use molecp_data::mcp_stdio::{self, McpEnv};
use molecp_data::updater::CatalogUpdater;
use molecp_data::{SecretAccess, TunnelInfo, TunnelStatus};
use molecp_sql::lexer::Utf16Range;
use molecp_sql::table::SortKey;
use molecp_ssh::secrets::Secret;
use serde_json::json;

use common::{FakeApp, FakeApprover, FakeSecrets, SERVERS};

#[test]
fn mysql_end_to_end() {
    let (Ok(port), Ok(password)) = (
        std::env::var("MOLECP_TEST_MYSQL_PORT"),
        std::env::var("MOLECP_TEST_MYSQL_PASSWORD"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_MYSQL_PORT / MOLECP_TEST_MYSQL_PASSWORD not set");
        return;
    };
    let dir = common::temp_dir("e2e");
    let servers = if std::env::var("MOLECP_TEST_MYSQL_ENGINE").as_deref() == Ok("mariadb") {
        SERVERS.replacen("engine: mysql", "engine: mariadb", 1)
    } else {
        SERVERS.to_owned()
    };
    let app = FakeApp::new(&servers);
    app.settings
        .lock()
        .unwrap()
        .port_overrides
        .insert("dbsrv".into(), port.parse().unwrap());
    app.set_state("dbsrv", TunnelStatus::Connected);
    let secrets = Arc::new(FakeSecrets::default());
    let login = logins::new_login("e2e", "molecp", "");
    Logins {
        app: app.as_ref(),
        secrets: secrets.as_ref(),
    }
    .save(&login, Some(&Secret::new(password)));
    Logins {
        app: app.as_ref(),
        secrets: secrets.as_ref(),
    }
    .assign(Some(&login.id), "dbsrv");
    let app_dyn: Arc<dyn TunnelInfo> = app.clone();
    let secrets_dyn: Arc<dyn SecretAccess> = secrets.clone();
    let updater = CatalogUpdater::new(CatalogStore::new(dir.join("catalog")));
    let ctx = DataContext {
        app: app_dyn.clone(),
        secrets: secrets_dyn.clone(),
        updater: updater.clone(),
        remote: Arc::new(molecp_data::remote::Remote::new(dir.join("catalog"), "test")),
    };

    // connection: password from the secret layer, only in the environment
    let server = app.catalog.server("dbsrv").unwrap().clone();
    let source = server.database_source("dbsrv").unwrap();
    let connection = db::database_connection(app.as_ref(), secrets.as_ref(), &server, &source, false).unwrap();
    assert_eq!(connection.user, "molecp");
    let spec = connection.mysql_command("SELECT 1", None, 1);
    assert!(spec.args.iter().all(|a| !a.contains("Pw-")));

    // catalog collect for that server
    let schema = updater.run_update("dbsrv", &connection).unwrap();
    assert!(schema.access);
    let orders = schema
        .tables
        .iter()
        .find(|t| t.qualified_name() == "shop.orders")
        .expect("orders in the catalog");
    assert_eq!(orders.comment.as_deref(), Some("Orders"));
    assert_eq!(
        orders.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["id", "city", "note", "token"]
    );
    assert!(schema.tables.iter().any(|t| t.name == "cities" && t.view == Some(true)));
    assert_eq!(updater.store.load("dbsrv").unwrap().tables.len(), schema.tables.len());

    // Query tab: SET @var → check_select → read-only wrapper → tabular parse (non-ASCII intact)
    let script = "SET @c = 'München';\nSELECT id, city, note FROM shop.orders WHERE city = @c";
    let outcome = ctx.run_query(&QueryRequest {
        server: "dbsrv".into(),
        script: script.into(),
        selection: Utf16Range::new(0, 0),
        cursor: script.encode_utf16().count(),
        database: Some("shop".into()),
        limit: 100,
    });
    let result = outcome.result.expect("query runs");
    assert_eq!(
        outcome.sql,
        "SELECT id, city, note FROM shop.orders WHERE city = 'München'"
    );
    assert_eq!(outcome.variables, ["@c = 'München'"]);
    assert_eq!(result.columns, ["id", "city", "note"]);
    assert_eq!(
        result.rows,
        [[Some("1".into()), Some("München".into()), Some("line1\nline2".into())]]
    );
    // limit + "more rows"
    let limited = ctx.run_query(&QueryRequest {
        server: "dbsrv".into(),
        script: "SELECT id FROM shop.orders ORDER BY id".into(),
        selection: Utf16Range::new(0, 0),
        cursor: 0,
        database: None,
        limit: 2,
    });
    assert!(limited.more);
    assert_eq!(limited.result.unwrap().rows.len(), 2);

    // a write is rejected by the check …
    let refused = ctx.run_query(&QueryRequest {
        server: "dbsrv".into(),
        script: "DELETE FROM shop.orders".into(),
        selection: Utf16Range::new(0, 0),
        cursor: 0,
        database: None,
        limit: 10,
    });
    assert!(refused.result.unwrap_err().to_string().starts_with("Query refused:"));
    // … and by the read-only transaction when it gets past the check (sent directly to the client here)
    let write = connection.run("INSERT INTO shop.orders (id, city) VALUES (99, 'X')", None, 10, None);
    assert!(write.failed);
    assert!(write.text.contains("READ ONLY"), "{}", write.text);
    let update = connection.run("UPDATE shop.orders SET city = 'X'", None, 10, None);
    assert!(update.failed, "{}", update.text);
    let count = connection
        .run_table("SELECT COUNT(*) FROM shop.orders WHERE city = 'X' OR id = 99", None, 10)
        .unwrap();
    assert_eq!(count.rows, [[Some("0".into())]]);

    // Data grid: filter, order, binary column as UUID, filter history
    let page = ctx.load_page(&PageRequest {
        server: "dbsrv".into(),
        table: orders.clone(),
        structure: None,
        filter: "id IN (1, 2)".into(),
        order: vec![SortKey::desc("id")],
        limit: 1,
        offset: 0,
    });
    assert_eq!(
        page.sql,
        "SELECT `id`, `city`, `note`, HEX(`token`) AS `token` FROM `shop`.`orders` WHERE id IN (1, 2) ORDER BY `id` DESC LIMIT 1"
    );
    let rows = page.result.unwrap();
    assert!(page.has_next);
    assert_eq!(rows.rows[0][1].as_deref(), Some("Köln"));
    let first = ctx.load_page(&PageRequest {
        server: "dbsrv".into(),
        table: orders.clone(),
        structure: None,
        filter: "id = 1".into(),
        order: Vec::new(),
        limit: 10,
        offset: 0,
    });
    assert_eq!(
        first.result.unwrap().rows[0][3].as_deref(),
        Some("00112233-4455-6677-8899-aabbccddeeff")
    );
    let history = molecp_data::store::filters(&app.settings().ui, "dbsrv|shop.orders");
    assert_eq!(history, ["id = 1", "id IN (1, 2)"]);
    let bad = ctx.load_page(&PageRequest {
        server: "dbsrv".into(),
        table: orders.clone(),
        structure: None,
        filter: "1=1; DROP TABLE x".into(),
        order: Vec::new(),
        limit: 10,
        offset: 0,
    });
    assert!(bad.result.unwrap_err().to_string().starts_with("Filter refused:"));
    let count = ctx.count_rows(&PageRequest {
        server: "dbsrv".into(),
        table: orders.clone(),
        structure: None,
        filter: String::new(),
        order: Vec::new(),
        limit: 10,
        offset: 0,
    });
    assert_eq!(count.unwrap(), "3");

    // structure
    let structure = ctx.load_structure("dbsrv", orders).unwrap();
    assert_eq!(structure.columns.len(), 4);
    assert!(structure.keys.iter().any(|k| k.kind == "PRIMARY"));
    assert!(structure.keys.iter().any(|k| k.name == "city_idx"));

    // export all rows
    let (all, capped) = ctx
        .fetch_all(
            "dbsrv",
            &ExportSource::Table {
                table: orders.clone(),
                structure: None,
                filter: String::new(),
                order: Vec::new(),
            },
        )
        .unwrap();
    assert_eq!((all.rows.len(), capped), (3, false));

    // MCP: query through the control socket (temp path) and the stdio loop
    let path = common::socket_path("e");
    let handler = Arc::new(ControlHandler::new(
        app_dyn,
        secrets_dyn,
        FakeApprover::new(true),
        updater.clone(),
        Arc::new(molecp_data::remote::Remote::new(
            std::env::temp_dir().join("molecp-remote-test"),
            "test",
        )),
    ));
    let _server = ControlServer::start(&path, handler).unwrap();
    let env = McpEnv {
        control_socket: path,
        catalog: updater.store.clone(),
        default_glossaries: vec![dir.join("glossary.yaml")],
        version: "test".into(),
        poll_interval: Duration::from_millis(20),
        connect_timeout: Duration::from_secs(1),
        tool_watch: None,
        heartbeat: None,
    };
    let answer = mcp_stdio::call(
        "query",
        &json!({"server": "dbsrv", "sql": "SELECT city FROM shop.orders ORDER BY id", "max_rows": 2}),
        &env,
    );
    assert!(!answer.is_error, "{}", answer.text);
    assert_eq!(
        answer.text,
        "city\nMünchen\nKöln\n\n(row limit 2 reached – add LIMIT/WHERE or raise max_rows)"
    );
    let show = mcp_stdio::call(
        "query",
        &json!({"server": "dbsrv", "sql": "SHOW TABLES FROM shop"}),
        &env,
    );
    assert!(show.text.contains("orders"), "{}", show.text);
    let gone = mcp_stdio::call(
        "query",
        &json!({"server": "dbsrv", "sql": "SELECT * FROM shop.missing"}),
        &env,
    );
    assert!(
        gone.is_error && gone.text.contains("ERROR 1146") && gone.text.contains("being updated"),
        "{}",
        gone.text
    );
    let find = mcp_stdio::call("find_data", &json!({"keywords": "orders city"}), &env);
    assert!(find.text.contains("shop.orders"), "{}", find.text);
    // MCP query with SET @var: values put in, one statement sent
    let set = mcp_stdio::call(
        "query",
        &json!({"server": "dbsrv", "sql": "SET @c = 'Köln';\nSELECT id FROM shop.orders WHERE city = @c;"}),
        &env,
    );
    assert_eq!((set.is_error, set.text.as_str()), (false, "id\n2\n"));
    // browse_table: TableQuery of the Data tab (filter, order, limit), read-only check
    let browse = mcp_stdio::call(
        "browse_table",
        &json!({"server": "dbsrv", "table": "shop.orders", "filter": "id IN (1, 2)", "order": "id DESC", "limit": 1}),
        &env,
    );
    assert!(
        !browse.is_error
            && browse.text.starts_with("id\tcity\tnote\ttoken\n2\tKöln")
            && !browse.text.contains("München"),
        "{}",
        browse.text
    );
    let paged = mcp_stdio::call(
        "browse_table",
        &json!({"server": "dbsrv", "table": "shop.orders", "order": "id", "limit": 1, "offset": 2}),
        &env,
    );
    assert!(paged.text.contains("\n3\tBerlin"), "{}", paged.text);
    let write = mcp_stdio::call(
        "browse_table",
        &json!({"server": "dbsrv", "table": "shop.orders", "filter": "1=1; DELETE FROM shop.orders"}),
        &env,
    );
    assert!(write.is_error && write.text.contains("Rejected:"), "{}", write.text);
    // describe_table: catalog columns + live keys and foreign keys
    let described = mcp_stdio::call("describe_table", &json!({"table": "shop.order_items"}), &env);
    assert!(
        described.text.contains("order_id")
            && described
                .text
                .contains("Live from dbsrv:\nKeys:\nPRIMARY KEY (id)\nUNIQUE uq_order_sku (order_id, sku)")
            && described.text.contains("fk_items_order (order_id) → shop.orders (id)"),
        "{}",
        described.text
    );
    // wrong password → access denied text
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
    std::thread::sleep(Duration::from_millis(500)); // let the background catalog refresh finish
    std::fs::remove_dir_all(dir).unwrap();
}
