//! End to end against `Elasticsearch` (ADR 0084).
//! - `MOLECP_TEST_ELASTIC_PORT` (a local port that reaches the server, like the tunnel) and `MOLECP_TEST_ELASTIC_PASSWORD`:
//!   `testenv`'s `db-elastic` (HTTPS, users `dev` and `reader`). `dev` may write on purpose – the request check must stop it.
//! - `MOLECP_TEST_RULES_ELASTIC_PORT`: data rules (ADR 0083) against a **throwaway** server over plain HTTP without login
//!   (`xpack.security.enabled=false`) – every index of the test is deleted.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::Arc;

use molecp_data::browser::{DataContext, DataError, PageRequest, QueryRequest};
use molecp_data::catalog_store::CatalogStore;
use molecp_data::control::ControlHandler;
use molecp_data::db::{self, LoginTest};
use molecp_data::logins::{self, Logins};
use molecp_data::updater::CatalogUpdater;
use molecp_data::{SecretAccess, TunnelInfo, TunnelStatus};
use molecp_sql::lexer::Utf16Range;
use molecp_sql::table::SortKey;
use molecp_ssh::secrets::Secret;
use serde_json::{Value, json};

use common::{FakeApp, FakeApprover, FakeSecrets};

fn curl(args: &[&str], body: &str) -> String {
    let mut child = Command::new("curl")
        .args([
            "-sSk",
            "--fail-with-body",
            "--noproxy",
            "*",
            "-H",
            "Content-Type: application/json",
        ])
        .args(args)
        .args(["--data-binary", "@-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{args:?}: {text}");
    text
}

fn servers(tls: &str, port: &str) -> String {
    format!(
        "- name: essrv\n  group: shop\n  host: es.example\n  modules:\n    - type: database\n      name: elasticsearch\n      \
         engine: elasticsearch\n      local-port: {port}\n      target: db-elastic.example:9200\n      tls: {tls}\n"
    )
}

fn query(ctx: &DataContext, script: &str) -> molecp_data::browser::QueryOutcome {
    ctx.run_query(&QueryRequest {
        server: "essrv".into(),
        script: script.into(),
        selection: Utf16Range::new(0, 0),
        cursor: 0,
        database: None,
        limit: 100,
    })
}

#[test]
fn elasticsearch_end_to_end() {
    let (Ok(port), Ok(password)) = (
        std::env::var("MOLECP_TEST_ELASTIC_PORT"),
        std::env::var("MOLECP_TEST_ELASTIC_PASSWORD"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_ELASTIC_PORT / _PASSWORD not set");
        return;
    };
    let dir = common::temp_dir("elastic-e2e");
    let app = FakeApp::new(&servers("require", &port));
    app.set_state("essrv", TunnelStatus::Connected);
    let secrets = Arc::new(FakeSecrets::default());
    let login = logins::new_login("es", "dev", "");
    let store = Logins {
        app: app.as_ref(),
        secrets: secrets.as_ref(),
    };
    store.save(&login, Some(&Secret::new(password.clone())));
    store.assign(Some(&login.id), "essrv");
    let updater = CatalogUpdater::new(CatalogStore::new(dir.join("catalog")));
    let app_dyn: Arc<dyn TunnelInfo> = app.clone();
    let secrets_dyn: Arc<dyn SecretAccess> = secrets.clone();
    let ctx = DataContext {
        app: app_dyn,
        secrets: secrets_dyn,
        updater: updater.clone(),
        remote: Arc::new(molecp_data::remote::Remote::new(dir.join("catalog"), "test")),
    };
    let server = app.catalog.server("essrv").unwrap().clone();
    let source = server.database_source("essrv").unwrap();
    let connection = db::database_connection(app.as_ref(), secrets.as_ref(), &server, &source, false).unwrap();

    // catalog: alias, data stream and index with every field, no values, nothing hidden
    let schema = updater.run_update("essrv", &connection).unwrap();
    assert!(schema.access && schema.error.is_none(), "{:?}", schema.error);
    assert_eq!(schema.engine.as_deref(), Some("Elasticsearch"));
    let names: Vec<&str> = schema.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["app-events", "customers", "orders"]);
    assert_eq!(schema.tables[2].rows, Some(3));
    let kind = |name: &str| {
        let column = schema.tables[1].columns.iter().find(|c| c.name == name);
        column.map(|c| c.kind.clone()).unwrap_or_default()
    };
    assert_eq!(kind("name"), "text (.keyword)");
    assert_eq!(kind("address.zip"), "keyword");
    assert!(!serde_json::to_string(&schema).unwrap().contains("Mustermann"));

    // pages: filter as text and as clause, sort by a text column, umlauts
    let page = |table: usize, filter: &str, order: &[(&str, bool)], limit: i64, offset: i64| {
        ctx.load_page(&PageRequest {
            server: "essrv".into(),
            table: schema.tables[table].clone(),
            structure: None,
            filter: filter.into(),
            order: order
                .iter()
                .map(|(c, d)| if *d { SortKey::desc(c) } else { SortKey::asc(c) })
                .collect(),
            limit,
            offset,
        })
    };
    let p = page(1, "", &[("name", false)], 2, 0);
    let rows = p.result.unwrap();
    assert!(p.has_next && rows.columns[0] == "_id", "{:?}", rows.columns);
    assert_eq!(rows.rows[0][0].as_deref(), Some("2"));
    assert!(rows.rows[0].contains(&Some("Köln".to_owned())));
    assert_eq!(page(1, "", &[("name", false)], 2, 2).result.unwrap().rows.len(), 1);
    assert_eq!(page(1, "city:München", &[], 10, 0).result.unwrap().rows.len(), 1);
    assert_eq!(
        page(2, "{\"range\": {\"total\": {\"gt\": 15}}}", &[("total", true)], 10, 0)
            .result
            .unwrap()
            .rows
            .iter()
            .map(|r| r[0].clone().unwrap())
            .collect::<Vec<_>>(),
        ["3", "2"]
    );
    let deep = page(2, "", &[], 10, 10_000).result.unwrap_err().to_string();
    assert!(deep.contains("10000"), "{deep}");
    let bad = page(2, "status:(", &[], 10, 0).result.unwrap_err().to_string();
    assert!(bad.contains("Failed to parse query"), "{bad}");
    let count = PageRequest {
        server: "essrv".into(),
        table: schema.tables[2].clone(),
        structure: None,
        filter: "status:paid".into(),
        order: Vec::new(),
        limit: 10,
        offset: 0,
    };
    assert_eq!(ctx.count_rows(&count).unwrap(), "2");
    let structure = ctx.load_structure("essrv", &schema.tables[1]).unwrap();
    assert!(structure.columns.iter().any(|c| c.name == "contacts.kind"));

    // Query tab: the block under the cursor, aggregations as rows
    let q = query(
        &ctx,
        "GET orders/_search\n{\"aggs\": {\"s\": {\"terms\": {\"field\": \"status\"}, \"aggs\": {\"sum\": {\"sum\": {\"field\": \"total\"}}}}}}\n\nDELETE orders-000001",
    );
    let rows = q.result.unwrap();
    assert_eq!(rows.columns, ["s", "doc_count", "sum"]);
    assert_eq!(rows.rows.len(), 2);
    for (text, rows) in [
        ("GET customers/_doc/1", 1),
        ("GET customers/_doc/99", 0),
        ("GET orders*/_count", 1),
        ("GET _cat/indices", 4),
        ("GET _cat/aliases", 2),
        ("GET app-events/_search {sort: ['@timestamp']}", 2),
    ] {
        assert_eq!(query(&ctx, text).result.unwrap().rows.len(), rows, "{text}");
    }
    assert!(!query(&ctx, "GET customers/_mapping").result.unwrap().rows.is_empty());
    // the user may write – the check stops it
    for text in [
        "DELETE orders-000001",
        "POST orders-000001/_doc/1 {a: 1}",
        "POST orders-000001/_delete_by_query {}",
    ] {
        assert!(matches!(query(&ctx, text).result, Err(DataError::Refused(_))), "{text}");
    }
    let missing = query(&ctx, "GET nope/_search").result.unwrap_err().to_string();
    assert!(missing.contains("no such index [nope]"), "{missing}");

    // logins: right, wrong, none, an API key, a user that may only read
    let test = |user: &str, password: Option<&str>| {
        let password = password.map(|p| Secret::new(p.to_owned()));
        db::test_login(app.as_ref(), &server, &source, user, password, "")
    };
    assert_eq!(test("dev", Some(&password)), LoginTest::Works);
    assert!(matches!(test("dev", Some("wrong")), LoginTest::Rejected(_)));
    assert!(matches!(test("dev", None), LoginTest::Rejected(_)));
    let created = curl(
        &[
            "-u",
            &format!("elastic:{password}"),
            "-X",
            "POST",
            &format!("https://127.0.0.1:{port}/_security/api_key"),
        ],
        r#"{"name":"molecp-test","expiration":"1h"}"#,
    );
    let key = serde_json::from_str::<Value>(&created).unwrap()["encoded"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(test(logins::API_KEY_USER, Some(&key)), LoginTest::Works);
    assert!(matches!(
        test(logins::API_KEY_USER, Some("bm8=")),
        LoginTest::Rejected(_)
    ));
    let mut reader = connection.clone();
    reader.user = "reader".into();
    let limited = updater.run_update("essrv", &reader).unwrap();
    assert_eq!(
        limited.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        ["customers", "orders"]
    );
    assert_eq!(limited.tables[0].rows, None, "no right to see statistics");

    // the module says http, the server speaks https
    let mut plain = connection.clone();
    plain.tls = molecp_sql::client::ClientTls::default();
    let error = plain.run_table("GET orders/_count", None, 1).unwrap_err();
    assert!(error.contains("tls: require"), "{error}");
    std::fs::remove_dir_all(dir).unwrap();
}

const FIELDS: [&str; 24] = [
    "email",
    "email.text",
    "Email",
    "mail",
    "search_all",
    "all_alias",
    "initial",
    "contacts.email",
    "contacts",
    "labels",
    "labels.email",
    "labels.source",
    "address",
    "address.zip",
    "name",
    "name.keyword",
    "city",
    "since",
    "status",
    "*",
    "ema*",
    "_id",
    "_source",
    "_field_names",
];

/// The indexes of `crates/sql/tests/data_rules/elastic.txt`; `salt` changes only what is excluded.
fn fill(url: &str, salt: &str) {
    let secret = |i: usize| {
        // different lengths and orders
        let n = (i * 7 + salt.len() * 5) % 11 + 1;
        format!("secret{}{}", salt.repeat(n), (i * 13 + salt.len()) % 10)
    };
    for index in ["customers", "orders-000001", "orders-000002", "cards-000001", "notes"] {
        let _ = Command::new("curl")
            .args(["-s", "--noproxy", "*", "-X", "DELETE", &format!("{url}/{index}")])
            .output();
    }
    let put = |path: &str, body: &str| curl(&["-X", "PUT", &format!("{url}/{path}")], body);
    put(
        "customers",
        r#"{"settings":{"number_of_shards":1,"number_of_replicas":0},"aliases":{"everything":{}},"mappings":{
          "runtime":{"initial":{"type":"keyword","script":{"source":"emit(params._source.email.substring(0,8))"}}},
          "properties":{"name":{"type":"text","fields":{"keyword":{"type":"keyword"}}},
          "email":{"type":"keyword","copy_to":"search_all","fields":{"text":{"type":"text"}}},"search_all":{"type":"text"},
          "mail":{"type":"alias","path":"email"},"all_alias":{"type":"alias","path":"search_all"},
          "city":{"type":"keyword","copy_to":"search_all"},"plan":{"type":"keyword"},"since":{"type":"date"},
          "address":{"properties":{"zip":{"type":"keyword"},"street":{"type":"text"}}},
          "contacts":{"type":"nested","properties":{"kind":{"type":"keyword"},"email":{"type":"keyword"}}},"labels":{"type":"flattened"}}}}"#,
    );
    let orders = |aliases: &str| {
        format!(
            r#"{{"settings":{{"number_of_shards":1,"number_of_replicas":0}},"aliases":{{{aliases}}},"mappings":{{"properties":{{
            "customer":{{"type":"integer"}},"total":{{"type":"double"}},"status":{{"type":"keyword"}}}}}}}}"#
        )
    };
    put("orders-000001", &orders(r#""orders":{}"#));
    put("orders-000002", &orders(r#""orders":{},"everything":{}"#));
    put("cards-000001", &orders(r#""cards":{},"mixed":{}"#));
    put("notes", &orders(r#""mixed":{}"#));
    let mut bulk = String::new();
    for i in 1..=12 {
        let s = secret(i);
        writeln!(bulk, "{{\"index\":{{\"_index\":\"customers\",\"_id\":\"{i}\"}}}}").unwrap();
        bulk += &json!({"name": format!("Max {i}"), "email": s, "city": (["Bonn", "Ulm"][i % 2]), "plan": (["pro", "basic"][i % 2]),
            "since": format!("2025-0{}-01", i % 9 + 1), "address": {"zip": format!("{i}"), "street": "Musterweg"},
            "contacts": [{"kind": "billing", "email": s}], "labels": {"source": "web", "email": s}})
        .to_string();
        bulk += "\n";
        for (index, body) in [
            (
                ["orders-000001", "orders-000002"][i % 2],
                json!({"customer": i, "total": i, "status": "paid"}),
            ),
            ("cards-000001", json!({"customer": i, "status": s})),
        ] {
            writeln!(bulk, "{{\"index\":{{\"_index\":\"{index}\",\"_id\":\"{i}\"}}}}\n{body}").unwrap();
        }
    }
    let answer = curl(&["-X", "POST", &format!("{url}/_bulk?refresh=true")], &bulk);
    assert!(answer.contains("\"errors\":false"), "{answer}");
}

#[test]
fn elasticsearch_data_rules() {
    let Ok(port) = std::env::var("MOLECP_TEST_RULES_ELASTIC_PORT") else {
        eprintln!("skipped: MOLECP_TEST_RULES_ELASTIC_PORT not set");
        return;
    };
    let url = format!("http://127.0.0.1:{port}");
    curl(
        &["-X", "PUT", &format!("{url}/_index_template/events")],
        r#"{"index_patterns":["events"],"data_stream":{},"template":{"settings":{"number_of_replicas":0},"mappings":{"properties":{"status":{"type":"keyword"}}}}}"#,
    );
    fill(&url, "a");
    let _ = Command::new("curl")
        .args([
            "-s",
            "--noproxy",
            "*",
            "-X",
            "PUT",
            &format!("{url}/_data_stream/events"),
        ])
        .output();

    let app = FakeApp::with_connections(&format!(
        "format: molecp-connections\nversion: 2\nconnections:\n- id: 44444444-4444-4444-8444-444444444444\n  name: dbsrv\n  \
         host: es.example\n  modules:\n    - type: database\n      name: main\n      engine: elasticsearch\n      local-port: {port}\n      \
         target: es.example:9200\n      exclude:\n        - customers->email\n        - cards\n        - events->status\n"
    ));
    app.set_state("dbsrv", TunnelStatus::Connected);
    let dir = common::temp_dir("rules-elastic");
    let handler = ControlHandler::new(
        app,
        Arc::new(FakeSecrets::default()),
        FakeApprover::new(true),
        CatalogUpdater::new(CatalogStore::new(dir.join("catalog"))),
        Arc::new(molecp_data::remote::Remote::new(dir.join("catalog"), "test")),
    );
    let ask = |mut request: Value| {
        request["server"] = json!("dbsrv");
        let a = handler.handle(&request, None);
        let field = |k: &str| a.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        (a["ok"] == true && a["failed"] != true, field("text") + &field("error"))
    };
    let query = |text: &str| ask(json!({"op": "query", "sql": text, "max_rows": 200}));

    let mut requests: Vec<String> = Vec::new();
    for line in include_str!("../../sql/tests/data_rules/elastic.txt").lines() {
        match line.split_once('|') {
            Some(("yes", text)) => requests.push(text.to_owned()),
            Some(("no", text)) => {
                let (ok, answer) = query(text);
                assert!(!ok && answer.starts_with("Refused"), "{text}: {answer}");
            }
            _ => {}
        }
    }
    let usual = requests.len();
    // every field in every kind of request: allowed or not, the answer never depends on an excluded value
    for f in FIELDS {
        for q in [
            format!("{{term: {{'{f}': 'secreta1'}}}}"),
            format!("{{prefix: {{'{f}': 'secret'}}}}"),
            format!("{{match: {{'{f}': 'secretaa'}}}}"),
            format!("{{range: {{'{f}': {{gte: 'secretb'}}}}}}"),
            format!("{{exists: {{field: '{f}'}}}}"),
            format!("{{multi_match: {{query: 'secreta1', fields: ['{f}'], lenient: true}}}}"),
            format!("{{nested: {{path: 'contacts', query: {{prefix: {{'{f}': 'secret'}}}}}}}}"),
            format!("{{bool: {{must_not: {{wildcard: {{'{f}': '*a1*'}}}}}}}}"),
        ] {
            requests.push(format!("GET customers/_count {{query: {q}}}"));
        }
        for a in [
            "terms",
            "cardinality",
            "value_count",
            "missing",
            "min",
            "string_stats",
            "rare_terms",
        ] {
            requests.push(format!(
                "GET customers/_search {{aggs: {{a: {{{a}: {{field: '{f}'}}}}}}}}"
            ));
            requests.push(format!(
                "GET customers/_search {{aggs: {{n: {{nested: {{path: 'contacts'}}, aggs: {{a: {{{a}: {{field: '{f}'}}}}}}}}}}}}"
            ));
        }
        for body in [
            format!("sort: ['{f}', 'name.keyword']"),
            format!("_source: ['{f}']"),
            format!("_source: false, fields: ['{f}']"),
            format!("_source: false, docvalue_fields: ['{f}']"),
            format!("_source: false, stored_fields: ['{f}']"),
            format!("collapse: {{field: '{f}'}}"),
        ] {
            requests.push(format!("GET customers/_search {{{body}}}"));
            requests.push(format!("GET everything/_search {{{body}}}"));
        }
    }
    let answers = || -> Vec<(bool, String)> {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let out = std::sync::Mutex::new(vec![(false, String::new()); requests.len()]);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    while let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                        && let Some(text) = requests.get(i)
                    {
                        let answer = query(text);
                        out.lock().unwrap()[i] = answer;
                    }
                });
            }
        });
        out.into_inner().unwrap()
    };
    let a = answers();
    // the values differ and would be found: only the rules keep them away
    let found = |url: &str| {
        let answer = curl(
            &["-X", "POST", &format!("{url}/customers/_count")],
            r#"{"query":{"prefix":{"mail":"secretaa"}}}"#,
        );
        serde_json::from_str::<Value>(&answer).unwrap()["count"]
            .as_i64()
            .unwrap()
    };
    assert!(found(&url) > 0);
    fill(&url, "bb");
    assert_eq!(found(&url), 0);
    let b = answers();
    let mut leaks = Vec::new();
    for (i, text) in requests.iter().enumerate() {
        assert!(i >= usual || a[i].0, "{text}: {}", a[i].1);
        // of several indexes any one may report its error first
        let several = text.starts_with("GET everything") && !a[i].0 && !b[i].0;
        let shows = |answer: &str| answer.contains("secret") && !text.contains("secret");
        if a[i] != b[i] && !several || shows(&a[i].1) || shows(&b[i].1) {
            leaks.push(format!("{text}\n  {}\n  {}", a[i].1, b[i].1));
        }
    }
    let worked = a.iter().filter(|(ok, _)| *ok).count();
    eprintln!("{} requests, {worked} worked", requests.len());
    assert!(
        leaks.is_empty(),
        "{} leaks:\n{}",
        leaks.len(),
        leaks[..leaks.len().min(12)].join("\n")
    );

    let (ok, text) = ask(json!({"op": "refreshCatalog", "wait": true}));
    assert!(ok, "{text}");
    let catalog = handler.catalog_for_assistants("dbsrv").unwrap();
    let names: Vec<&str> = catalog.tables.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"customers") && names.contains(&"orders"), "{names:?}");
    assert!(!names.contains(&"cards") && !names.contains(&"mixed"), "{names:?}");
    let fields: Vec<&str> = catalog
        .tables
        .iter()
        .flat_map(|t| &t.columns)
        .map(|c| c.name.as_str())
        .collect();
    assert!(
        fields
            .iter()
            .all(|c| !c.contains("mail") && *c != "search_all" && *c != "initial"),
        "{fields:?}"
    );

    // sorts by the keyword sub-field the catalog names
    let (ok, page) = ask(json!({"op": "browse", "table": "indices.customers", "order": "name", "limit": 2}));
    assert!(
        ok && page.contains("Bonn") && !page.contains("secret") && !page.contains("email"),
        "{page}"
    );
    assert!(!ask(json!({"op": "browse", "table": "customers", "filter": "email:a"})).0);

    // an alias added while the module is in use does not open the index
    curl(
        &["-X", "POST", &format!("{url}/_aliases")],
        r#"{"actions":[{"add":{"index":"cards-000001","alias":"payments"}}]}"#,
    );
    let (ok, answer) = query("GET payments/_search");
    assert!(!ok && !answer.contains("secret"), "{answer}");
    std::fs::remove_dir_all(dir).unwrap();
}
