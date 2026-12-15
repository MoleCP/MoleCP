//! End-to-end check of the remote MCP gateway (ADR 0034) against the test environment's "common" MCP server
//! (`testenv/mcp/server.py`): OAuth discovery, dynamic client registration, PKCE, the browser part (done here with
//! curl – the login form), token exchange, refresh, `tools/list`, the tool review and the gateway list.
//! Runs only with `MOLECP_TEST_MCP_URL` (e.g. `http://127.0.0.1:48990/mcp`) and `MOLECP_TEST_MCP_PASSWORD`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Write as _;
use std::process::{Command, Stdio};

use molecp_catalog::remote::{Access, percent_decode};
use molecp_data::TunnelInfo as _;
use molecp_data::remote::{self, Remote};

use common::{FakeApp, FakeSecrets};

/// The user's part in the browser: post the login form with the authorize parameters, then follow the redirect to
/// the app's loopback listener. The password goes to curl on stdin (like the app does with tokens).
fn browser(url: &str, password: &str) -> Result<(), String> {
    let (endpoint, query) = url.split_once('?').unwrap();
    let mut form: Vec<String> = query.split('&').map(str::to_owned).collect();
    form.push("username=dev".into());
    form.push(format!("password={}", molecp_catalog::remote::percent_encode(password)));
    let config = format!(
        "url = \"{endpoint}\"\ndata = \"{}\"\nwrite-out = \"%{{redirect_url}}\"\noutput = \"/dev/null\"\n",
        form.join("&")
    );
    let mut child = Command::new("curl")
        .args(["-q", "-sS", "-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child.stdin.take().unwrap().write_all(config.as_bytes()).unwrap();
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let location = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        location.starts_with("http://127.0.0.1:"),
        "no redirect to the loopback listener: {location}"
    );
    assert!(percent_decode(&location).contains("code="));
    let status = Command::new("curl")
        .args(["-q", "-sS", "-o", "/dev/null", &location])
        .status()
        .unwrap();
    assert!(status.success());
    Ok(())
}

#[test]
fn oauth_login_tools_and_review() {
    let (Ok(url), Ok(password)) = (
        std::env::var("MOLECP_TEST_MCP_URL"),
        std::env::var("MOLECP_TEST_MCP_PASSWORD"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_MCP_URL / MOLECP_TEST_MCP_PASSWORD not set");
        return;
    };
    let app = FakeApp::with_connections(&format!(
        "format: molecp-connections\nversion: 1\nconnections:\n  - id: C1\n    name: common-mcp\n    group: t\n    modules:\n\
         \x20     - type: mcp\n        name: common\n        url: {url}\n        auth: oauth\n"
    ));
    let secrets = FakeSecrets::default();
    let dir = common::temp_dir("remote");
    let gateway = Remote::new(dir.clone(), "test");
    let catalog = app.servers();
    let ep = remote::endpoint(&catalog, "C1/common").unwrap();

    // without login: the server asks for it
    assert_eq!(
        gateway.refresh_tools(app.as_ref(), &secrets, &ep).unwrap_err(),
        remote::RemoteError::NeedsLogin
    );
    // the login (browser part done by `browser`, in a thread – the listener waits for it)
    let pw = password.clone();
    gateway
        .login(
            app.as_ref(),
            &secrets,
            &ep,
            &move |u: &str| {
                let u = u.to_owned();
                let pw = pw.clone();
                std::thread::spawn(move || browser(&u, &pw).unwrap());
                Ok(())
            },
            &|_: &str, _: &str| {},
        )
        .unwrap();
    assert!(gateway.logged_in(&secrets, &ep));

    // tools/list through curl with the token
    let cache = gateway.refresh_tools(app.as_ref(), &secrets, &ep).unwrap();
    let names: Vec<&str> = cache.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"query"), "{names:?}");

    // nothing is offered before the review; a confirmed read tool is
    let mut settings = app.settings();
    assert!(gateway.offered(&catalog, &settings).is_empty());
    let query = cache.tools.iter().find(|t| t.name == "query").unwrap();
    remote::set_review(&mut settings, &ep.key, query, Access::Read);
    let offered = gateway.offered(&catalog, &settings);
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].gateway_name, "common-mcp__common__query");

    // a tools/call reaches the server (it has no database here – an error result is fine, the transport works)
    let result = gateway
        .call_tool(app.as_ref(), &secrets, &ep, "list_tables", &serde_json::json!({}))
        .unwrap();
    assert!(result.get("content").is_some(), "{result}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Data tab over a remote MCP server (ADR 0036) against `testenv/mcp/server.py` with `MCP_AUTH=none` and the
/// testenv MySQL data: tool recognition after the review, table list, data page, structure, Query tab, COUNT, the
/// tool browser – and what must be refused (unreviewed tools, write statements).
/// Runs only with `MOLECP_TEST_MCP_DATA_URL` (e.g. `http://127.0.0.1:48991/mcp`).
#[test]
fn data_tab_through_mcp() {
    use molecp_catalog::catalog::CatalogTable;
    use molecp_data::browser::{DataContext, DataError, PageRequest, QueryRequest};
    use molecp_data::catalog_store::CatalogStore;
    use molecp_data::mcp_data;
    use molecp_data::updater::CatalogUpdater;
    use molecp_data::{SecretAccess, TunnelInfo};
    use std::sync::Arc;

    let Ok(url) = std::env::var("MOLECP_TEST_MCP_DATA_URL") else {
        eprintln!("skipped: MOLECP_TEST_MCP_DATA_URL not set");
        return;
    };
    let app = FakeApp::with_connections(&format!(
        "format: molecp-connections\nversion: 1\nconnections:\n  - id: C2\n    name: shop-mcp\n    group: t\n    modules:\n\
         \x20     - type: mcp\n        name: common\n        url: {url}\n        auth: none\n"
    ));
    let dir = common::temp_dir("mcp-data");
    let remote = Arc::new(Remote::new(dir.join("catalog"), "test"));
    let app_dyn: Arc<dyn TunnelInfo> = app.clone();
    let secrets: Arc<dyn SecretAccess> = Arc::new(FakeSecrets::default());
    let ctx = DataContext {
        app: app_dyn,
        secrets: secrets.clone(),
        updater: CatalogUpdater::new(CatalogStore::new(dir.join("catalog"))),
        remote: remote.clone(),
    };
    let id = "mcp:shop-mcp/common";
    let ep = remote::endpoint(&app.servers(), "C2/common").unwrap();
    let cache = remote.refresh_tools(app.as_ref(), secrets.as_ref(), &ep).unwrap();

    // before the review nothing is callable and no data tool is recognized
    let source = ctx.mcp_source(id).unwrap();
    assert!(source.data.query.is_none() && source.pending() == cache.tools.len());
    let refused = ctx.mcp_run_tool(id, "list_tables", &serde_json::json!({}));
    assert!(
        matches!(refused.answer, Err(DataError::Refused(_))),
        "{:?}",
        refused.answer
    );

    // the user confirms every tool for reading (the server marks them readOnlyHint)
    app.update_settings(&mut |s| {
        for tool in &cache.tools {
            remote::set_review(s, &ep.key, tool, Access::Read);
        }
    });
    let source = ctx.mcp_source(id).unwrap();
    assert_eq!(source.data.list_tables.as_ref().unwrap().tool, "list_tables");
    assert_eq!(source.data.describe.as_ref().unwrap().tool, "describe_table");
    assert_eq!(source.data.query.as_ref().unwrap().tool, "query");
    assert!(!source.engine_guessed, "the query tool names MySQL");
    assert!(mcp_data::sources(app.as_ref(), &remote).iter().any(|s| s.id == id));

    // table list (background run like "Reload"), with the columns of the described tables
    ctx.collect_catalog(id);
    for _ in 0..200 {
        if !ctx.updater.is_running(id) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let (catalog, error) = ctx.catalog(id);
    let catalog = catalog.unwrap_or_else(|| panic!("no catalog: {error:?}"));
    let customers: CatalogTable = catalog
        .tables
        .iter()
        .find(|t| t.qualified_name() == "shop_dev.customers")
        .cloned()
        .unwrap();
    assert!(customers.columns.iter().any(|c| c.name == "email"), "{customers:?}");
    // MCP table lists are not part of the data catalog summary (find_data)
    assert!(
        ctx.updater
            .store
            .load_all()
            .iter()
            .all(|s| !mcp_data::is_mcp(&s.server))
    );

    // data page with filter, order and paging through the query tool
    let page = ctx.load_page(&PageRequest {
        server: id.into(),
        table: customers.clone(),
        structure: None,
        filter: "segment = 'vip' AND is_test = 0".into(),
        order: vec![molecp_sql::table::SortKey::desc("id")],
        limit: 5,
        offset: 5,
    });
    let rows = page.result.unwrap_or_else(|e| panic!("{e} – {}", page.sql));
    assert_eq!(rows.rows.len(), 5);
    assert!(page.has_next);
    assert!(page.sql.contains("ORDER BY `id` DESC LIMIT 5 OFFSET 5"), "{}", page.sql);
    let segment = rows.columns.iter().position(|c| c == "segment").unwrap();
    assert!(rows.rows.iter().all(|r| r[segment].as_deref() == Some("vip")));

    // a filter that writes never reaches the server
    let refused = ctx.load_page(&PageRequest {
        filter: "1=1; DELETE FROM shop_dev.customers".into(),
        ..PageRequest {
            server: id.into(),
            table: customers.clone(),
            structure: None,
            filter: String::new(),
            order: Vec::new(),
            limit: 5,
            offset: 0,
        }
    });
    assert!(matches!(refused.result, Err(DataError::Refused(_))));

    // COUNT and structure
    let count: i64 = ctx
        .count_rows(&PageRequest {
            server: id.into(),
            table: customers.clone(),
            structure: None,
            filter: String::new(),
            order: Vec::new(),
            limit: 5,
            offset: 0,
        })
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(count > 100, "{count}");
    let structure = ctx.load_structure(id, &customers).unwrap();
    assert!(
        structure
            .keys
            .iter()
            .any(|k| k.kind == "PRIMARY" && k.columns == vec!["id"])
    );
    assert!(structure.columns.iter().any(|c| c.name == "email" && !c.nullable));

    // Query tab: SET @var is put in, SELECT only
    let script = "SET @CITY = 'Berlin';\nSELECT COUNT(*) AS n FROM shop_dev.customers WHERE city = @CITY";
    let query_in = |script: &str, database: Option<&str>| {
        let length = script.encode_utf16().count();
        ctx.run_query(&QueryRequest {
            server: id.into(),
            script: script.into(),
            selection: molecp_sql::Utf16Range::new(length, 0),
            cursor: length,
            database: database.map(str::to_owned),
            limit: 100,
        })
    };
    let query = |script: &str| query_in(script, None);
    let outcome = query(script);
    assert!(outcome.result.is_ok(), "{:?} – {}", outcome.result, outcome.sql);
    assert!(outcome.sql.contains("'Berlin'"), "{}", outcome.sql);
    let outcome = query("UPDATE shop_dev.customers SET city = 'x'");
    assert!(matches!(outcome.result, Err(DataError::Refused(_))));
    // the chosen database with a query tool that takes only SQL: "No database selected" before 2026-11-26 – the
    // table names get the database prefix (shown in the sent statement)
    let outcome = query_in(
        "SELECT * FROM contracts c JOIN customers cu ON cu.id = c.customer_id LIMIT 1",
        Some("shop_dev"),
    );
    assert!(outcome.result.is_ok(), "{:?} – {}", outcome.result, outcome.sql);
    assert!(
        outcome
            .sql
            .contains("FROM `shop_dev`.contracts c JOIN `shop_dev`.customers cu"),
        "{}",
        outcome.sql
    );

    // tool browser: JSON and structured answers become tables
    let run = ctx.mcp_run_tool(
        id,
        "customer_lookup",
        &serde_json::json!({"segment": "vip", "limit": 3}),
    );
    let answer = run.answer.unwrap();
    assert_eq!(answer.table.unwrap().rows.len(), 3);
    let info = ctx
        .mcp_run_tool(id, "server_info", &serde_json::json!({}))
        .answer
        .unwrap();
    assert!(info.json.unwrap().contains("version"));
    // a server error comes back as such
    let error = ctx.mcp_run_tool(id, "describe_table", &serde_json::json!({"table": "nope"}));
    assert!(matches!(error.answer, Err(DataError::Query(_))));
    // connected = an open session (ADR 0036 addendum 2026-11-27); after Disconnect the Data tab calls nothing
    let source = ctx.mcp_source(id).unwrap();
    assert_eq!(
        mcp_data::connection_state(app.as_ref(), &remote, &source),
        molecp_data::TunnelStatus::Connected
    );
    remote.disconnect(&ep);
    assert_eq!(
        mcp_data::connection_state(app.as_ref(), &remote, &source),
        molecp_data::TunnelStatus::Disconnected
    );
    let refused = ctx.mcp_run_tool(id, "server_info", &serde_json::json!({}));
    assert!(
        matches!(
            refused.answer,
            Err(DataError::McpDisconnected { connecting: false, .. })
        ),
        "{:?}",
        refused.answer
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// What the app's dialogs do for an AI assistant's call without login: answer the login question, then the browser.
struct LoginApprover {
    answer: bool,
    password: String,
    asked: std::sync::Mutex<Vec<(String, Option<String>)>>,
}

impl molecp_data::Approver for LoginApprover {
    fn ask_tunnel_approval(
        &self,
        _server: &molecp_core::models::ServerEntry,
        _client: Option<&str>,
        _note: Option<&str>,
    ) -> bool {
        false
    }
    fn ask_remote_login(&self, server: &str, client: Option<&str>) -> bool {
        self.asked
            .lock()
            .unwrap()
            .push((server.to_owned(), client.map(str::to_owned)));
        self.answer
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        let (url, password) = (url.to_owned(), self.password.clone());
        std::thread::spawn(move || browser(&url, &password).unwrap());
        Ok(())
    }
}

/// An AI assistant's remote call without login (2026-11-26: it failed with "not logged in" – now the app asks like
/// for a tunnel, logs in through the browser and runs the call). Same environment as `oauth_login_tools_and_review`.
#[test]
fn ai_call_without_login_asks_and_logs_in() {
    let (Ok(url), Ok(password)) = (
        std::env::var("MOLECP_TEST_MCP_URL"),
        std::env::var("MOLECP_TEST_MCP_PASSWORD"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_MCP_URL / MOLECP_TEST_MCP_PASSWORD not set");
        return;
    };
    let app = FakeApp::with_connections(&format!(
        "format: molecp-connections\nversion: 1\nconnections:\n  - id: C3\n    name: common-mcp\n    group: t\n    modules:\n\
         \x20     - type: mcp\n        name: common\n        url: {url}\n        auth: oauth\n"
    ));
    app.settings.lock().unwrap().mcp_enabled = true;
    let secrets = std::sync::Arc::new(FakeSecrets::default());
    let dir = common::temp_dir("remote-login");
    let gateway = std::sync::Arc::new(Remote::new(dir.clone(), "test"));
    let ep = remote::endpoint(&app.servers(), "C3/common").unwrap();
    // tools fetched and reviewed earlier, then logged out (the user's test)
    gateway
        .login(
            app.as_ref(),
            secrets.as_ref(),
            &ep,
            &|u: &str| {
                let (u, pw) = (u.to_owned(), password.clone());
                std::thread::spawn(move || browser(&u, &pw).unwrap());
                Ok(())
            },
            &|_: &str, _: &str| {},
        )
        .unwrap();
    let cache = gateway.refresh_tools(app.as_ref(), secrets.as_ref(), &ep).unwrap();
    let tool = cache.tools.iter().find(|t| t.name == "server_info").unwrap().clone();
    remote::set_review(&mut app.settings.lock().unwrap(), &ep.key, &tool, Access::Read);
    gateway.logout(secrets.as_ref(), &ep);
    assert!(!gateway.logged_in(secrets.as_ref(), &ep));

    let call = serde_json::json!({"op": "remoteCall", "name": "common-mcp__common__server_info", "arguments": {}});
    let handler = |answer: bool| {
        let approver = std::sync::Arc::new(LoginApprover {
            answer,
            password: password.clone(),
            asked: std::sync::Mutex::new(Vec::new()),
        });
        let handler = molecp_data::control::ControlHandler::new(
            app.clone(),
            secrets.clone(),
            approver.clone(),
            molecp_data::updater::CatalogUpdater::new(molecp_data::catalog_store::CatalogStore::new(dir.join("c"))),
            gateway.clone(),
        );
        (handler, approver)
    };

    // "Not Now": the call fails with a hint, nothing is logged in
    let (deny, asked) = handler(false);
    let answer = deny.handle(&call, Some("Claude Code"));
    assert_eq!(answer["isError"], true, "{answer}");
    assert!(answer["text"].as_str().unwrap().contains("did not log in"), "{answer}");
    assert_eq!(
        asked.asked.lock().unwrap().as_slice(),
        &[("common-mcp · common".to_owned(), Some("Claude Code".to_owned()))]
    );
    assert!(!gateway.logged_in(secrets.as_ref(), &ep));

    // "Log in…": browser login, then the call runs
    let (allow, _) = handler(true);
    let answer = allow.handle(&call, Some("Claude Code"));
    assert!(answer.get("result").is_some(), "{answer}");
    assert!(gateway.logged_in(secrets.as_ref(), &ep));
    let _ = std::fs::remove_dir_all(dir);
}
