//! Control socket protocol round trip (temp socket in /tmp, never the app's) and the `--mcp` stdio loop against it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::format_collect)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use molecp_catalog::catalog::{CatalogColumn, CatalogTable, ServerSchema, Timestamp};
use molecp_catalog::mcp_log::Status;
use molecp_data::catalog_store::CatalogStore;
use molecp_data::control::{self, ControlHandler, ControlServer};
use molecp_data::mcp_stdio::{self, McpEnv};
use molecp_data::updater::CatalogUpdater;
use molecp_data::{SecretAccess, TunnelStatus};
use serde_json::{Value, json};

use common::{FakeApp, FakeApprover, FakeSecrets, SERVERS};

fn handler(app: &Arc<FakeApp>, approver: &Arc<FakeApprover>, store: CatalogStore) -> Arc<ControlHandler> {
    let secrets: Arc<dyn SecretAccess> = Arc::new(FakeSecrets::default());
    Arc::new(ControlHandler::new(
        app.clone(),
        secrets,
        approver.clone(),
        CatalogUpdater::new(store),
        Arc::new(molecp_data::remote::Remote::new(
            std::env::temp_dir().join("molecp-remote-test"),
            "test",
        )),
    ))
}

#[test]
fn control_protocol_round_trip() {
    let dir = common::temp_dir("ctl");
    let app = FakeApp::new(SERVERS);
    app.set_state("pgsrv", TunnelStatus::Failed("Permission denied".into()));
    let approver = FakeApprover::new(true);
    let path = common::socket_path("c");
    let server = ControlServer::start(&path, handler(&app, &approver, CatalogStore::new(dir.join("catalog")))).unwrap();
    // a second listener never takes over a served socket
    assert!(ControlServer::start(&path, handler(&app, &approver, CatalogStore::new(dir.join("c2")))).is_err());

    // heartbeat of an MCP process (ADR 0040 addendum 2026-11-30)
    assert_eq!(
        control::send(&path, &json!({"op": "hello"})).unwrap(),
        json!({"ok": true})
    );

    // servers: Connect selection only, "all" with connect flags (ADR 0025)
    let list = control::send(&path, &json!({"op": "servers"})).unwrap();
    assert_eq!(list["ok"], true);
    assert_eq!(list["enabled"], true);
    assert_eq!(list["user"], "tester");
    assert_eq!(list["servers"].as_array().unwrap().len(), 1);
    let all = control::send(&path, &json!({"op": "servers", "all": true})).unwrap();
    let servers = all["servers"].as_array().unwrap();
    assert_eq!(servers.len(), 2, "plain has no database forward");
    assert_eq!(
        servers[0],
        json!({"id": "dbsrv", "group": "sales", "aliases": ["dbsrv", "dbalias"], "explicit": false,
               "engine": "MySQL", "connect": true, "module": "mysql", "port": 3399, "status": "disconnected"})
    );
    assert_eq!(servers[1]["database"], "postgres");
    assert_eq!(servers[1]["explicit"], true);
    assert_eq!(servers[1]["connect"], false);
    assert_eq!(
        (servers[1]["status"].as_str(), servers[1]["detail"].as_str()),
        (Some("failed"), Some("Permission denied"))
    );

    // connect: dialog → approved → tunnel started; then "active"
    let answer = control::send(&path, &json!({"op": "connect", "server": "DBALIAS "})).unwrap();
    assert_eq!(answer, json!({"ok": true, "result": "approved"}));
    assert_eq!(
        *app.connects.lock().unwrap(),
        vec!["dbsrv+mysql"],
        "only the database's own tunnel (ADR 0033)"
    );
    assert_eq!(approver.asked.lock().unwrap()[0].2, None);
    assert_eq!(
        control::send(&path, &json!({"op": "connect", "server": "dbsrv"})).unwrap()["result"],
        "active"
    );
    // query: the app checks again – writes are rejected before any client runs
    let rejected = control::send(
        &path,
        &json!({"op": "query", "server": "dbsrv", "sql": "DELETE FROM t"}),
    )
    .unwrap();
    assert_eq!(rejected["ok"], false);
    assert!(rejected["error"].as_str().unwrap().starts_with("Rejected: only SELECT"));
    // a write is refused before the tunnel state is looked at – no "connect first" for a statement that cannot run
    let write = control::send(&path, &json!({"op": "query", "server": "pgsrv", "sql": "DROP TABLE t"})).unwrap();
    assert!(write["error"].as_str().unwrap().starts_with("Rejected:"), "{write}");
    let missing = control::send(&path, &json!({"op": "query", "server": "pgsrv", "sql": "SELECT 1"})).unwrap();
    assert_eq!(
        missing["error"],
        "pgsrv is not connected – call connect_server first (the user has to approve it)."
    );
    // SET @var scripts: values put in, the check runs on the result – a write stays refused
    let set_write = control::send(
        &path,
        &json!({"op": "query", "server": "dbsrv", "sql": "SET @id = 1;\nDELETE FROM t WHERE id = @id"}),
    )
    .unwrap();
    assert!(
        set_write["error"].as_str().unwrap().starts_with("Rejected:"),
        "{set_write}"
    );
    let unset = control::send(
        &path,
        &json!({"op": "query", "server": "dbsrv", "sql": "SET @a = 1; SELECT @b"}),
    )
    .unwrap();
    assert!(unset["error"].as_str().unwrap().contains("@b is not set"), "{unset}");
    // browse_table: TableQuery + check before the tunnel state; names and order validated
    let browse = |extra: Value| {
        let mut request = json!({"op": "browse", "server": "pgsrv", "table": "shop.orders"});
        request
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        control::send(&path, &request).unwrap()
    };
    let filter_write = browse(json!({"filter": "1=1; DELETE FROM shop.orders"}));
    assert!(
        filter_write["error"].as_str().unwrap().starts_with("Rejected:"),
        "{filter_write}"
    );
    let expression = browse(json!({"order": "RAND()"}));
    assert!(
        expression["error"].as_str().unwrap().starts_with("Rejected: order:"),
        "{expression}"
    );
    let bare = browse(json!({"table": "orders"}));
    assert!(bare["error"].as_str().unwrap().contains("schema.table"), "{bare}");
    assert_eq!(
        browse(json!({"order": "id DESC", "limit": 5}))["error"],
        "pgsrv is not connected – call connect_server first (the user has to approve it)."
    );
    let structure = control::send(
        &path,
        &json!({"op": "structure", "server": "pgsrv", "table": "shop.orders"}),
    )
    .unwrap();
    assert_eq!(structure["error"], "pgsrv is not connected");
    let unknown = control::send(&path, &json!({"op": "query", "server": "nope", "sql": "SELECT 1"})).unwrap();
    assert_eq!(
        unknown["error"],
        "Unknown server: nope – call list_servers for the available ids."
    );
    assert_eq!(
        control::send(&path, &json!({"op": "x"})).unwrap(),
        json!({"ok": false, "error": "Unknown request"})
    );
    assert_eq!(
        control::send(&path, &json!({"op": "refreshCatalog", "server": "dbsrv"})).unwrap(),
        json!({"ok": true})
    );
    drop(server);
    assert!(!path.exists(), "own socket removed on stop");
    assert!(control::send(&path, &json!({"op": "servers"})).is_none());

    // denied: no tunnel, and no second dialog within a minute; servers outside Connect get the note
    let denier = FakeApprover::new(false);
    let path = common::socket_path("d");
    let app = FakeApp::new(SERVERS);
    let _server = ControlServer::start(&path, handler(&app, &denier, CatalogStore::new(dir.join("catalog")))).unwrap();
    let denied = control::send(&path, &json!({"op": "connect", "server": "pgsrv"})).unwrap();
    assert_eq!(denied, json!({"ok": true, "result": "denied"}));
    let again = control::send(&path, &json!({"op": "connect", "server": "pgsrv"})).unwrap();
    assert_eq!(again, json!({"ok": true, "result": "denied", "recent": true}));
    let asked = denier.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].2.as_deref(),
        Some("Not selected in Connect – you may not have access.")
    );
    assert!(app.connects.lock().unwrap().is_empty());
    // MCP off → connect/query refused
    app.settings.lock().unwrap().mcp_enabled = false;
    let off = control::send(&path, &json!({"op": "connect", "server": "dbsrv"})).unwrap();
    assert_eq!(off["error"], control::DISABLED);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_stdio_round_trip() {
    let dir = common::temp_dir("mcp");
    let glossary = dir.join("glossary.yaml");
    std::fs::write(
        &glossary,
        "- term: Tracking\n  aliases: visits\n  description: Funnel events\n  tables:\n    - tracking.PageViews\n\
         - term: Tests\n  always: yes\n  instructions: Exclude test leads.\n",
    )
    .unwrap();
    let store = CatalogStore::new(dir.join("catalog"));
    store
        .save(&ServerSchema {
            server: "dbsrv".into(),
            updated: Timestamp(1_763_700_000),
            access: true,
            error: None,
            tables: vec![CatalogTable {
                schema: "tracking".into(),
                name: "PageViews".into(),
                comment: None,
                rows: Some(42),
                view: None,
                columns: vec![CatalogColumn {
                    name: "device".into(),
                    kind: "varchar(20)".into(),
                    comment: None,
                }],
            }],
            engine: None,
        })
        .unwrap();
    let app = FakeApp::new(SERVERS);
    app.settings.lock().unwrap().glossary_path = Some(glossary.to_string_lossy().into_owned());
    let path = common::socket_path("m");
    let _server = ControlServer::start(&path, handler(&app, &FakeApprover::new(true), store.clone())).unwrap();
    let env = McpEnv {
        link: mcp_stdio::Link::Socket(path.clone()),
        catalog: store,
        default_glossaries: vec![glossary.clone()],
        version: "7.0.0".into(),
        poll_interval: Duration::from_millis(20),
        connect_timeout: Duration::from_secs(2),
        tool_watch: None,
    };
    let input = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        json!({"jsonrpc": "2.0", "id": "f", "method": "tools/call", "params": {"name": "find_data", "arguments": {"keywords": "tracking device"}}}),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "list_servers", "arguments": {}}}),
        json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "connect_server", "arguments": {"server": "dbsrv"}}}),
        json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "query", "arguments": {"server": "dbsrv", "sql": "DROP TABLE x"}}}),
        json!({"jsonrpc": "2.0", "id": 7, "method": "nope"}),
    ]
    .iter()
    .map(|m| format!("{m}\n"))
    .collect::<String>()
        + "not json\n";
    let mut output = Vec::new();
    mcp_stdio::run(std::io::Cursor::new(input), &mut output, &env).unwrap();
    let replies: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 7, "the notification and the garbage line get no answer");
    // calls run on threads of their own (ADR 0068) – answers come in any order
    let by_id = |id: Value| replies.iter().find(|r| r["id"] == id).unwrap().clone();
    let replies = [
        by_id(json!(1)),
        by_id(json!(2)),
        by_id(json!("f")),
        by_id(json!(4)),
        by_id(json!(5)),
        by_id(json!(6)),
        by_id(json!(7)),
    ];
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-03-26");
    assert!(
        replies[0]["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("- Tests: Exclude test leads.")
    );
    assert_eq!(
        replies[1]["result"]["tools"].as_array().unwrap().len(),
        11,
        "the app's tools, run_parallel / run_parallel_result and find_tools / call_tool"
    );
    let find = &replies[2];
    assert_eq!(find["id"], "f");
    assert_eq!(find["result"]["isError"], false);
    let text = find["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("tracking.PageViews") && text.contains("dbsrv"), "{text}");
    let list = replies[3]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(list.starts_with("TEAM RULES"));
    // connect_server (id 5) runs at the same time (ADR 0068) – the tunnel may be up already
    assert!(list.contains("dbsrv\tsales\tdbalias\tMySQL\t3399\t"), "{list}");
    assert!(list.contains("(1 more server(s) in MoleCP are not selected for Connect"));
    assert_eq!(
        replies[4]["result"]["content"][0]["text"],
        "dbsrv is connected (local port 3399)."
    );
    let query = &replies[5]["result"];
    assert_eq!(query["isError"], true);
    assert!(
        query["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Rejected: only SELECT")
    );
    assert_eq!(replies[6]["error"]["code"], -32601);

    // app not running
    let gone = McpEnv {
        link: mcp_stdio::Link::Socket(common::socket_path("none")),
        ..env
    };
    let answer = mcp_stdio::call("list_servers", &json!({}), &gone);
    assert_eq!(
        (answer.text.as_str(), answer.is_error),
        (molecp_catalog::mcp::NOT_RUNNING, true)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// The Data tab's state of a remote MCP server (ADR 0036 addendum 2026-11-27): never "connected" just because the
/// URL is reachable – a tunnel shows its own state, a Connect its progress or failure, otherwise "disconnected"
/// until a session is open (session paths: `remote_e2e::data_tab_through_mcp`).
#[test]
fn mcp_source_is_disconnected_until_connected() {
    use molecp_data::TunnelInfo as _;
    use molecp_data::mcp_data::endpoint_state;
    use molecp_data::remote::{self, Progress, Remote};
    let app = FakeApp::with_connections(
        "format: molecp-connections\nversion: 1\nconnections:\n  - id: C1\n    name: direct-mcp\n    group: t\n    \
         modules:\n      - type: mcp\n        name: common\n        url: http://mcp.example.test/mcp\n  - id: C2\n    \
         name: tunnel-mcp\n    group: t\n    host: mcp.example.test\n    modules:\n      - type: mcp\n        \
         name: common\n        url: http://127.0.0.1:8080/mcp\n        local-port: 48980\n",
    );
    let dir = common::temp_dir("mcp-state");
    let remote = Remote::new(dir.clone(), "test");
    let direct = remote::endpoint(&app.servers(), "C1/common").unwrap();
    let tunnelled = remote::endpoint(&app.servers(), "C2/common").unwrap();
    let key = tunnelled.tunnel.as_ref().unwrap().2.clone();
    assert_eq!(
        endpoint_state(app.as_ref(), &remote, &direct),
        TunnelStatus::Disconnected
    );
    remote.set_progress(&direct, Some(Progress::Connecting("x".into())));
    assert_eq!(
        endpoint_state(app.as_ref(), &remote, &direct),
        TunnelStatus::Connecting("x".into())
    );
    remote.set_progress(&direct, Some(Progress::Failed("no".into())));
    assert_eq!(
        endpoint_state(app.as_ref(), &remote, &direct),
        TunnelStatus::Failed("no".into())
    );
    remote.disconnect(&direct);
    assert_eq!(
        endpoint_state(app.as_ref(), &remote, &direct),
        TunnelStatus::Disconnected
    );
    // a tunnel coming up shows its own text; connected tunnel without session is still "disconnected"
    app.set_state(&key, TunnelStatus::Connecting("Touch your security key".into()));
    assert_eq!(
        endpoint_state(app.as_ref(), &remote, &tunnelled),
        TunnelStatus::Connecting("Touch your security key".into())
    );
    app.set_state(&key, TunnelStatus::Connected);
    assert_eq!(
        endpoint_state(app.as_ref(), &remote, &tunnelled),
        TunnelStatus::Disconnected
    );
    // the change hook fires for progress and disconnect (the app relays the state from it)
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    remote.set_on_change(Box::new(move || {
        seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }));
    remote.set_progress(&tunnelled, Some(Progress::Connecting("y".into())));
    remote.disconnect(&tunnelled);
    assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// The log lines without call id, time, process id and duration – everything else stays to be checked.
fn without_run_numbers(lines: &str) -> String {
    lines
        .lines()
        .map(|line| {
            let mut entry: Value = serde_json::from_str(line).unwrap();
            for key in ["id", "time", "session", "ms"] {
                entry.as_object_mut().unwrap().remove(key);
            }
            entry.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn run_numbers_are_no_answer_content() {
    // the entry of the failed run, and one that really names the port
    let time =
        r#"{"id":"1428-1798152403364","time":1798152403399,"session":3399,"tool":"query","ms":3399,"bytes":132}"#;
    assert!(time.contains("3399") && !without_run_numbers(time).contains("3399"));
    let leak = r#"{"id":"1-2","time":3,"session":4,"tool":"query","error":"127.0.0.1:3399","ms":5}"#;
    assert!(without_run_numbers(leak).contains("3399"));
}

/// MCP activity log (ADR 0040): the stdio loop announces each call, the app attaches what it executed, the day file
/// holds requests and outcome – never the answer text. Off = nothing written.
#[test]
fn activity_log_records_requests_not_answers() {
    let dir = common::temp_dir("mlog");
    let store = CatalogStore::new(dir.join("catalog"));
    let app = FakeApp::new(SERVERS);
    let path = common::socket_path("l");
    let handler = handler(&app, &FakeApprover::new(true), store.clone());
    let log = Arc::new(molecp_data::mcp_log::McpLog::new(dir.join("log")));
    handler.set_log(log.clone());
    let _server = ControlServer::start(&path, handler).unwrap();
    let env = McpEnv {
        link: mcp_stdio::Link::Socket(path.clone()),
        catalog: store,
        default_glossaries: vec![dir.join("glossary.yaml")],
        version: "7.0.0".into(),
        poll_interval: Duration::from_millis(20),
        connect_timeout: Duration::from_secs(2),
        tool_watch: None,
    };
    let session = |calls: &[Value]| {
        let input: String = calls
            .iter()
            .enumerate()
            .map(|(i, c)| {
                format!(
                    "{}\n",
                    json!({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": c})
                )
            })
            .collect();
        let mut output = Vec::new();
        mcp_stdio::run(std::io::Cursor::new(input), &mut output, &env).unwrap();
        String::from_utf8(output).unwrap()
    };
    let list = json!({"name": "list_servers", "arguments": {}});
    session(std::slice::from_ref(&list));
    assert!(log.days().is_empty(), "log files are off by default");
    let live: Vec<String> = log.recent().into_iter().map(|e| e.tool).collect();
    assert_eq!(live, ["list_servers"], "the live view records without log files");
    log.delete_all();

    app.settings.lock().unwrap().mcp_log_enabled = true;
    let answers = session(&[
        list,
        json!({"name": "connect_server", "arguments": {"server": "dbsrv"}}),
        json!({"name": "query", "arguments": {"server": "dbsrv", "sql": "DROP TABLE x"}}),
    ]);
    assert!(answers.contains("TEAM RULES") || answers.contains("dbsrv"), "{answers}");
    let days = log.days();
    assert_eq!(days.len(), 1);
    let text = std::fs::read_to_string(dir.join("log").join(format!("mcp-{}.jsonl", days[0].day))).unwrap();
    // without the numbers that differ from run to run: a time ending in 3399 looked like the port (Windows CI, 2026-12-24)
    let recorded = without_run_numbers(&text);
    assert!(
        !recorded.contains("disconnected") && !recorded.contains("3399"),
        "no answer content: {text}"
    );
    let mut entries = log.day(&days[0].day, None, 10);
    // the calls ran in parallel (ADR 0068): start and end order differ from run to run – the query first
    let rank = |tool: &str| {
        ["query", "connect_server", "list_servers"]
            .iter()
            .position(|t| *t == tool)
    };
    entries.sort_by_key(|e| rank(&e.tool));
    let mut tools: Vec<&str> = entries.iter().map(|e| e.tool.as_str()).collect();
    tools.sort_unstable();
    assert_eq!(tools, ["connect_server", "list_servers", "query"], "{text}");
    assert_eq!(entries[0].status, Status::Rejected);
    assert_eq!(entries[0].request.as_deref(), Some("DROP TABLE x"));
    assert_eq!(entries[0].target.as_deref(), Some("dbsrv"));
    assert_eq!(entries[1].details.get("approval").map(String::as_str), Some("approved"));
    assert_eq!(entries[2].status, Status::Ok);
    assert!(entries[2].bytes.is_some_and(|b| b > 0));
    assert_eq!(
        entries[0].error.as_deref(),
        Some("Rejected: only SELECT, SHOW, DESCRIBE, EXPLAIN and WITH … SELECT are allowed"),
        "the error text without the team rules"
    );
    assert!(entries.iter().all(|e| e.session == std::process::id()));
    std::fs::remove_dir_all(dir).unwrap();
}

/// A `Write` the test can read while `mcp_stdio::run` still writes.
#[derive(Clone, Default)]
struct SharedOutput(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for SharedOutput {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl SharedOutput {
    fn messages(&self) -> Vec<Value> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn wait_for(&self, what: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..200 {
            if let Some(found) = self.messages().into_iter().find(|m| what(m)) {
                return found;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("no such message: {:?}", self.messages());
    }
}

/// A setting switched on while the assistant runs (ADR 0065 config tools) reaches it without a restart: the watcher
/// sends `notifications/tools/list_changed` once, the next `tools/list` has the new tools (ADR 0034 addendum).
#[test]
fn tool_list_change_reaches_a_running_session() {
    use std::io::Write as _;
    let dir = common::temp_dir("watch");
    let app = FakeApp::new(SERVERS);
    let path = common::socket_path("w");
    let store = CatalogStore::new(dir.join("catalog"));
    let _server = ControlServer::start(&path, handler(&app, &FakeApprover::new(true), store.clone())).unwrap();
    let env = McpEnv {
        link: mcp_stdio::Link::Socket(path.clone()),
        catalog: store,
        default_glossaries: Vec::new(),
        version: "7.0.0".into(),
        poll_interval: Duration::from_millis(20),
        connect_timeout: Duration::from_secs(2),
        tool_watch: Some(Duration::from_millis(250)),
    };
    let (reader, mut writer) = std::io::pipe().unwrap();
    let output = SharedOutput::default();
    let names = |reply: &Value| -> Vec<String> {
        reply["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    };
    std::thread::scope(|scope| {
        let out = output.clone();
        let env = &env;
        scope.spawn(move || mcp_stdio::run(std::io::BufReader::new(reader), out, env).unwrap());
        let mut send = |m: Value| writer.write_all(format!("{m}\n").as_bytes()).unwrap();
        send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25"}}));
        send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
        let first = output.wait_for(|m| m["id"] == 2);
        assert!(!names(&first).contains(&"read_config".to_owned()));

        app.settings.lock().unwrap().ai_changes.connections = true;
        output.wait_for(|m| m["method"] == "notifications/tools/list_changed");
        send(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}));
        let second = output.wait_for(|m| m["id"] == 3);
        assert!(names(&second).contains(&"read_config".to_owned()), "{second}");
        drop(writer);
    });
    let notices = output
        .messages()
        .iter()
        .filter(|m| m["method"] == "notifications/tools/list_changed")
        .count();
    assert_eq!(notices, 1, "one notice per change");
}

/// What the Activity page groups and acts on (ADR 0087): the task the client's hook reported, the connection behind any
/// alias, and why the user's refusal stopped a call.
#[test]
fn activity_log_knows_task_connection_and_refusal() {
    let dir = common::temp_dir("acts");
    let app = FakeApp::new(SERVERS);
    let control = handler(&app, &FakeApprover::new(false), CatalogStore::new(dir.join("catalog")));
    let log = Arc::new(molecp_data::mcp_log::McpLog::new(dir.join("log")));
    control.set_log(log.clone());
    let caller = molecp_data::ai_requests::Caller::session(Some("Claude Code"), 5);
    let call = |session: molecp_data::ai_requests::Caller<'_>, request: Value| control.handle(&request, session);
    let start = |session, server: &str| {
        let answer = call(
            session,
            json!({"op": "logStart", "tool": "connect_server", "arguments": {"server": server}, "session": 77}),
        );
        answer["call"].as_str().unwrap().to_owned()
    };
    let name = "dbsrv".to_owned();

    // without a report the entry has no task; a call of the model itself counts as none
    let first = start(caller, &name.to_uppercase());
    call(caller, json!({"op": "taskBoundary", "event": "start"}));
    assert_eq!(log.find(&first, None).unwrap().task, None);
    assert_eq!(
        log.find(&first, None).unwrap().connection.as_deref(),
        Some(name.as_str())
    );
    let second = start(caller, &name);
    assert_eq!(log.find(&second, None).unwrap().task, None);
    // the hook's report starts one – for this session only
    call(caller, json!({"op": "taskBoundary", "hook": true}));
    let third = start(caller, &name);
    assert!(log.find(&third, None).unwrap().task.is_some());
    let other = start(molecp_data::ai_requests::Caller::session(None, 6), "no such server");
    let other = log.find(&other, None).unwrap();
    assert_eq!((other.task, other.connection), (None, None));

    // the refusal is recorded; "Let It Ask Again" brings the dialog back
    let answer = call(caller, json!({"op": "connect", "server": name, "call": third}));
    assert_eq!(answer["result"], "denied", "{answer}");
    let entry = log.find(&third, None).unwrap();
    assert_eq!(entry.status, Status::Denied);
    assert_eq!(entry.details.get("refusal").map(String::as_str), Some("once"));
    let again = call(caller, json!({"op": "connect", "server": name}));
    assert_eq!(again["recent"], true, "no dialog right after the no: {again}");
    control.let_ask_again(&name);
    let asked = call(caller, json!({"op": "connect", "server": name}));
    assert!(asked["recent"].is_null(), "asked again: {asked}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `run_parallel` (ADR 0068): the parts run like single calls, the answer has all of them, the activity log keeps
/// the batch and each part; switched off it refuses, and a batch that was collected is gone.
#[test]
fn run_parallel_answers_all_parts_and_logs_them() {
    let dir = common::temp_dir("batch");
    let app = FakeApp::new(SERVERS);
    let path = common::socket_path("b");
    let store = CatalogStore::new(dir.join("catalog"));
    let control = handler(&app, &FakeApprover::new(true), store.clone());
    let log = Arc::new(molecp_data::mcp_log::McpLog::new(dir.join("log")));
    control.set_log(log.clone());
    let _server = ControlServer::start(&path, control).unwrap();
    let env = McpEnv {
        link: mcp_stdio::Link::Socket(path.clone()),
        catalog: store,
        default_glossaries: Vec::new(),
        version: "7.0.0".into(),
        poll_interval: Duration::from_millis(20),
        connect_timeout: Duration::from_secs(2),
        tool_watch: None,
    };
    let run = |calls: &[Value]| -> Vec<Value> {
        let input: String = calls
            .iter()
            .enumerate()
            .map(|(i, c)| {
                format!(
                    "{}\n",
                    json!({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": c})
                )
            })
            .collect();
        let mut output = Vec::new();
        mcp_stdio::run(std::io::Cursor::new(input), &mut output, &env).unwrap();
        let mut replies: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        replies.sort_by_key(|r| r["id"].as_u64());
        replies
    };
    let text = |reply: &Value| reply["result"]["content"][0]["text"].as_str().unwrap().to_owned();
    let batch = json!({"name": "run_parallel", "arguments": {"calls": [
        {"tool": "list_servers"},
        {"tool": "find_data", "arguments": {"keywords": "nothing here"}},
        {"tool": "query", "arguments": {"server": "dbsrv", "sql": "DROP TABLE x"}},
    ]}});
    let replies = run(std::slice::from_ref(&batch));
    let answer = text(&replies[0]);
    assert_eq!(replies[0]["result"]["isError"], false, "{answer}");
    let id = answer.split(' ').nth(1).unwrap().to_owned();
    assert!(
        id.starts_with("b1-"),
        "a suffix tells it from a batch before an app restart: {id}"
    );
    assert!(
        answer.starts_with(&format!("Batch {id} – all 3 calls finished (1 failed).")),
        "{answer}"
    );
    assert!(answer.contains("[1] list_servers – ok:"), "{answer}");
    assert!(
        answer.contains("[3] query dbsrv – error:\n") && answer.contains("Rejected: only SELECT"),
        "{answer}"
    );
    let entries = log.recent();
    let parent = entries.iter().find(|e| e.tool == "run_parallel").unwrap();
    assert_eq!((parent.batch.as_deref(), parent.part), (Some(id.as_str()), None));
    assert_eq!(
        parent.request.as_deref(),
        Some("list_servers × 1, find_data × 1, query × 1")
    );
    let mut parts: Vec<(u32, &str)> = entries
        .iter()
        .filter(|e| e.batch.as_deref() == Some(id.as_str()))
        .filter_map(|e| Some((e.part?, e.tool.as_str())))
        .collect();
    parts.sort_unstable();
    assert_eq!(parts, [(1, "list_servers"), (2, "find_data"), (3, "query")]);

    // checked before anything runs
    let refused = run(&[json!({"name": "run_parallel", "arguments": {"calls": [
        {"tool": "connect_server", "arguments": {"server": "dbsrv"}},
        {"tool": "list_servers"},
    ]}})]);
    assert_eq!(refused[0]["result"]["isError"], true);
    assert!(text(&refused[0]).contains("connect_server asks the user"));
    let unknown = run(&[json!({"name": "run_parallel_result", "arguments": {"batch": id}})]);
    assert!(
        text(&unknown[0]).starts_with("Unknown batch"),
        "collected batches are gone"
    );

    app.settings.lock().unwrap().mcp_parallel.enabled = false;
    let off = run(std::slice::from_ref(&batch));
    assert_eq!(text(&off[0]), molecp_catalog::parallel::SWITCHED_OFF);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The assistant starts before the app (both at login, 2026-12-22): the relay answered `tools/list` with the built-in
/// tools, so the first connection to the app must tell the client too – else it never sees the remote MCP tools.
#[test]
fn relay_announces_the_tools_when_the_app_starts_after_the_client() {
    use molecp_data::mcp_relay::{self, RelayEnv};
    use std::io::Write as _;
    let dir = common::temp_dir("late");
    let app = FakeApp::new(SERVERS);
    let path = common::socket_path("late");
    let store = CatalogStore::new(dir.join("catalog"));
    let env = RelayEnv {
        socket: path.clone(),
        retry: Duration::from_millis(200),
        version: "7.0.0".into(),
    };
    let (reader, mut writer) = std::io::pipe().unwrap();
    let output = SharedOutput::default();
    std::thread::scope(|scope| {
        let out = output.clone();
        let env = &env;
        scope.spawn(move || mcp_relay::run(std::io::BufReader::new(reader), out, env).unwrap());
        // dropped on a failed assertion too: the relay ends with its input, the test never hangs
        let mut send = move |m: Value| writer.write_all(format!("{m}\n").as_bytes()).unwrap();
        send(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
        output.wait_for(|m| m["id"] == 1);
        let _server = ControlServer::start(&path, handler(&app, &FakeApprover::new(true), store.clone())).unwrap();
        output.wait_for(|m| m["method"] == "notifications/tools/list_changed");
        send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
        output.wait_for(|m| m["id"] == 2);
    });
    let notices = output
        .messages()
        .iter()
        .filter(|m| m["method"] == "notifications/tools/list_changed")
        .count();
    assert_eq!(notices, 1);
    std::fs::remove_dir_all(dir).unwrap();
}

/// An MCP server set up while the assistant runs (2026-12-22): `find_tools` names it – first as waiting for the
/// review, then its tools – and `call_tool` reaches them like a direct call: a writing tool still asks, the
/// activity log shows the tool itself.
#[test]
fn a_new_mcp_server_is_found_without_listing_again() {
    use molecp_catalog::remote::{Access, RemoteTool};
    use molecp_data::TunnelInfo as _;
    use molecp_data::remote::{self, Remote, ToolCache};
    let dir = common::temp_dir("find");
    let app = FakeApp::with_connections(
        "format: molecp-connections\nversion: 1\nconnections:\n  - id: C1\n    name: infra\n    group: t\n    modules:\n\
         \x20     - type: mcp\n        name: docs\n        url: http://127.0.0.1:9/mcp\n        auth: none\n",
    );
    let gateway = Arc::new(Remote::new(dir.join("remote"), "test"));
    let approver = FakeApprover::new(false);
    let store = CatalogStore::new(dir.join("catalog"));
    let control = Arc::new(ControlHandler::new(
        app.clone(),
        Arc::new(FakeSecrets::default()),
        approver.clone(),
        CatalogUpdater::new(store.clone()),
        gateway.clone(),
    ));
    let log = Arc::new(molecp_data::mcp_log::McpLog::new(dir.join("log")));
    control.set_log(log.clone());
    let env = McpEnv {
        tool_watch: None,
        ..McpEnv::in_app(control, None, 1, 1, Vec::new())
    };
    let run = |name: &str, arguments: Value| -> (String, bool) {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        let mut output = Vec::new();
        mcp_stdio::run(std::io::Cursor::new(format!("{line}\n")), &mut output, &env).unwrap();
        let reply: Value = serde_json::from_slice(&output).unwrap();
        (
            reply["result"]["content"][0]["text"].as_str().unwrap().to_owned(),
            reply["result"]["isError"].as_bool().unwrap(),
        )
    };
    let (text, _) = run("find_tools", json!({"keywords": "infra docs"}));
    assert!(text.contains("infra · docs: its tools were not fetched yet"), "{text}");

    let tool = |name: &str| RemoteTool {
        name: name.into(),
        description: "Pages of the handbook".into(),
        schema: json!({"type": "object", "properties": {"q": {"type": "string"}}}).to_string(),
        read_only_hint: Some(true),
    };
    let ep = remote::endpoint(&app.servers(), "C1/docs").unwrap();
    let cache = ToolCache {
        fetched: String::new(),
        tools: vec![tool("search"), tool("save")],
    };
    std::fs::create_dir_all(dir.join("remote")).unwrap();
    std::fs::write(gateway.cache_file(&ep), serde_json::to_string(&cache).unwrap()).unwrap();
    let (text, _) = run("find_tools", json!({"keywords": "infra docs"}));
    assert!(
        text.contains("infra · docs: 2 tool(s) wait for the user's review"),
        "{text}"
    );
    assert!(
        !text.contains("infra__docs__search"),
        "not offered before the review: {text}"
    );
    let (text, failed) = run("call_tool", json!({"tool": "infra__docs__search"}));
    assert!(failed && text.starts_with("Unknown or not allowed tool"), "{text}");

    app.update_settings(&mut |s| {
        remote::set_review(s, &ep.key, &tool("search"), Access::Read);
        remote::set_review(s, &ep.key, &tool("save"), Access::Write);
        s.mcp_remote.get_mut(&ep.key).unwrap().write_access = true;
    });
    let (text, failed) = run("find_tools", json!({"keywords": "infra docs"}));
    assert!(
        !failed && text.contains("- infra__docs__search: ") && text.contains("\"q\""),
        "{text}"
    );
    assert!(!text.contains("cannot use yet"), "{text}");
    let (text, failed) = run(
        "call_tool",
        json!({"tool": "infra__docs__save", "arguments": {"q": "x"}}),
    );
    assert!(failed && text.starts_with("The user did not allow save"), "{text}");
    let logged: Vec<String> = log.recent().iter().map(|e| e.tool.clone()).collect();
    assert!(
        logged.contains(&"infra__docs__save".to_owned()) && !logged.contains(&"call_tool".to_owned()),
        "{logged:?}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// `--mcp` is a relay (ADR 0069): it answers by itself while the app does not run, reaches the MCP server inside the
/// app once it does, answers a call cut off by a stop, and after the app came back tells the client
/// `tools/list_changed` and relays again – without a new process.
#[test]
fn relay_survives_app_restarts() {
    use molecp_data::mcp_relay::{self, RelayEnv};
    use std::io::Write as _;
    let dir = common::temp_dir("relay");
    let app = FakeApp::new(SERVERS);
    let path = common::socket_path("r");
    let store = CatalogStore::new(dir.join("catalog"));
    let env = RelayEnv {
        socket: path.clone(),
        retry: Duration::from_millis(200),
        version: "7.0.0".into(),
    };
    let (reader, mut writer) = std::io::pipe().unwrap();
    let output = SharedOutput::default();
    let text = |reply: &Value| {
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    std::thread::scope(|scope| {
        let out = output.clone();
        let env = &env;
        scope.spawn(move || mcp_relay::run(std::io::BufReader::new(reader), out, env).unwrap());
        let mut send = |m: Value| writer.write_all(format!("{m}\n").as_bytes()).unwrap();
        let call = |id: i64| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "list_servers", "arguments": {}}});

        // no app: answered by the relay
        send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}));
        send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
        send(call(3));
        assert_eq!(
            output.wait_for(|m| m["id"] == 1)["result"]["serverInfo"]["name"],
            "MoleCP"
        );
        assert!(
            output.wait_for(|m| m["id"] == 2)["result"]["tools"]
                .as_array()
                .unwrap()
                .len()
                > 5
        );
        let reply = output.wait_for(|m| m["id"] == 3);
        assert_eq!(
            (text(&reply), reply["result"]["isError"].clone()),
            (molecp_catalog::mcp::NOT_RUNNING.to_owned(), json!(true))
        );

        // the app starts: the MCP server inside it answers
        let server = ControlServer::start(&path, handler(&app, &FakeApprover::new(true), store.clone())).unwrap();
        send(call(4));
        assert!(text(&output.wait_for(|m| m["id"] == 4)).contains("dbsrv"));

        // the app stops (MCP access off / quit): the session ends, the relay answers again
        drop(server);
        std::thread::sleep(Duration::from_millis(100));
        send(call(5));
        assert_eq!(
            text(&output.wait_for(|m| m["id"] == 5)),
            molecp_catalog::mcp::NOT_RUNNING
        );

        // the app is back: list_changed without a request, then relayed calls again
        let _server = ControlServer::start(&path, handler(&app, &FakeApprover::new(true), store.clone())).unwrap();
        output.wait_for(|m| m["method"] == "notifications/tools/list_changed");
        send(call(6));
        assert!(text(&output.wait_for(|m| m["id"] == 6)).contains("dbsrv"));
        drop(writer);
    });
    // every request got exactly one answer
    for id in 1..=6 {
        assert_eq!(output.messages().iter().filter(|m| m["id"] == id).count(), 1, "id {id}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Words no glossary term explains (ADR 0084): nothing is noted before the user switched it on; the tables read next
/// belong to the search.
#[test]
fn unexplained_words_are_noted_only_when_switched_on() {
    let dir = common::temp_dir("gaps");
    let store = CatalogStore::new(dir.join("catalog"));
    let table = |name: &str| CatalogTable {
        schema: "shop".into(),
        name: name.into(),
        comment: None,
        rows: None,
        view: None,
        columns: vec![CatalogColumn {
            name: "id".into(),
            kind: "int".into(),
            comment: None,
        }],
    };
    store
        .save(&ServerSchema {
            server: "dbsrv".into(),
            updated: Timestamp(0),
            access: true,
            error: None,
            tables: vec![table("orders"), table("subscriptions")],
            engine: None,
        })
        .unwrap();
    let app = FakeApp::new(SERVERS);
    let handler = handler(&app, &FakeApprover::new(true), store);
    let gaps = Arc::new(molecp_data::glossary_gaps::GlossaryGaps::new(&dir));
    handler.set_gaps(gaps.clone());
    let env = McpEnv {
        tool_watch: None,
        ..McpEnv::in_app(handler, Some("Claude Code".into()), 1, 7, Vec::new())
    };
    let call = |name: &str, arguments: Value| {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        let mut output = Vec::new();
        mcp_stdio::run(std::io::Cursor::new(format!("{line}\n")), &mut output, &env).unwrap();
        String::from_utf8(output).unwrap()
    };
    let file = dir.join("glossary-gaps.json");
    call("find_data", json!({"keywords": "churn per month"}));
    assert!(!file.exists(), "off by default");

    app.settings.lock().unwrap().glossary_gaps = true;
    let answer = call("find_data", json!({"keywords": "churn orders per month"}));
    call("describe_table", json!({"table": "shop.subscriptions"}));
    call("describe_table", json!({"table": "shop.nope"}));
    let stored = gaps.list(30).unwrap();
    let [search] = stored.searches.as_slice() else {
        panic!("{stored:?}")
    };
    assert_eq!(
        search.words.iter().map(|w| w.word.as_str()).collect::<Vec<_>>(),
        ["churn"]
    );
    assert_eq!(search.tables, ["shop.subscriptions"]);
    assert_eq!(search.client.as_deref(), Some("Claude Code"));
    assert!(!answer.contains("glossary-gaps"), "the assistant is not told: {answer}");
}
