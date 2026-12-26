//! Data rules (ADR 0083 addendum) through the control handler for `SQLite`, `Redis` and `ClickHouse`.
//! `SQLite` runs wherever `sqlite3` is installed. `Redis`: `MOLECP_TEST_RULES_REDIS_PORT`, `ClickHouse` over HTTP:
//! `MOLECP_TEST_RULES_CLICKHOUSE_PORT` – both **throwaway** servers without login: `Redis` database 0 is flushed, the
//! `ClickHouse` databases `shop` and `finance` are dropped. `MongoDB`: `MOLECP_TEST_RULES_MONGO_PORT` (no login, the
//! database `shop` is dropped) and `MOLECP_TEST_MONGOSH` (the `mongosh` binary).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::Arc;

use molecp_core::data_rule::{DataRule, KeyRule};
use molecp_data::TunnelStatus;
use molecp_data::catalog_store::CatalogStore;
use molecp_data::control::ControlHandler;
use molecp_data::logins::{self, Logins};
use molecp_data::updater::CatalogUpdater;
use molecp_sql::data_rules::GrantTable;
use serde_json::{Value, json};

use common::{FakeApp, FakeApprover, FakeSecrets};

struct Ai {
    handler: ControlHandler,
    dir: std::path::PathBuf,
}

impl Ai {
    fn new(tag: &str, module: &str, host: &str) -> Self {
        let app = FakeApp::with_connections(&format!(
            "format: molecp-connections\nversion: 2\nconnections:\n- id: 44444444-4444-4444-8444-444444444444\n  \
             name: dbsrv\n{host}  modules:\n    - type: database\n      name: main\n{module}"
        ));
        app.set_state("dbsrv", TunnelStatus::Connected);
        if let Ok(client) = std::env::var("MOLECP_TEST_MONGOSH") {
            app.settings.lock().unwrap().mongosh_path = client;
        }
        let secrets = Arc::new(FakeSecrets::default());
        if tag == "rules-ch" {
            let login = logins::new_login("test", "default", "");
            let logins = Logins {
                app: app.as_ref(),
                secrets: secrets.as_ref(),
            };
            logins.save(&login, None);
            logins.assign(Some(&login.id), "dbsrv");
        }
        let dir = common::temp_dir(tag);
        let handler = ControlHandler::new(
            app,
            secrets,
            FakeApprover::new(true),
            CatalogUpdater::new(CatalogStore::new(dir.join("catalog"))),
            Arc::new(molecp_data::remote::Remote::new(dir.join("catalog"), "test")),
        );
        Self { handler, dir }
    }

    /// Whether it worked, and the text.
    fn ask(&self, mut request: Value) -> (bool, String) {
        request["server"] = json!("dbsrv");
        let a = self.handler.handle(&request, None);
        let field = |k: &str| a.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        (a["ok"] == true && a["failed"] != true, field("text") + &field("error"))
    }

    fn query(&self, sql: &str) -> (bool, String) {
        self.ask(json!({"op": "query", "sql": sql, "max_rows": 200}))
    }

    fn allowed(&self, sql: &str) -> String {
        let (ok, text) = self.query(sql);
        assert!(ok, "{sql}: {text}");
        text
    }

    fn refused(&self, sql: &str) {
        let (ok, text) = self.query(sql);
        assert!(!ok && text.starts_with("Refused"), "{sql}: {text}");
    }
}

fn run(program: &str, args: &[&str], input: &str) {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn sqlite_file() {
    if Command::new("sqlite3").arg("-version").output().is_err() {
        eprintln!("skipped: no sqlite3");
        return;
    }
    let dir = common::temp_dir("rules-lite");
    let file = dir.join("shop.db");
    let path = file.to_str().unwrap();
    run(
        "sqlite3",
        &[path],
        "CREATE TABLE customers (id INTEGER PRIMARY KEY, email TEXT, country TEXT, \
           email_lower TEXT GENERATED ALWAYS AS (lower(email)));
         INSERT INTO customers (id, email, country) VALUES (1, 'max@example.com', 'DE'), (2, 'eva@example.com', 'AT');
         CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INT, status TEXT);
         INSERT INTO orders VALUES (1, 1, 'paid');
         CREATE VIEW contacts AS SELECT id, email AS mail FROM customers;",
    );
    let ai = Ai::new(
        "rules-lite-app",
        &format!("      engine: sqlite\n      target: {path}\n      exclude:\n        - main.customers.email\n"),
        "",
    );
    assert_eq!(
        ai.allowed("SELECT country, COUNT(*) AS n FROM customers GROUP BY country ORDER BY country"),
        "country\tn\nAT\t1\nDE\t1\n"
    );
    ai.allowed("SELECT * FROM orders");
    for sql in [
        "SELECT email FROM customers",
        "SELECT c.'email' FROM customers c",
        "SELECT * FROM customers",
        "SELECT email_lower FROM customers",
        "SELECT mail FROM contacts",
        "SELECT id FROM customers WHERE email LIKE 'm%'",
        "SELECT data FROM sqlite_dbpage",
    ] {
        ai.refused(sql);
    }
    let (ok, page) = ai.ask(json!({"op": "browse", "table": "main.customers"}));
    assert!(ok && page.starts_with("id\tcountry\n"), "{page}");

    // the column moves while the module is in use
    run(
        "sqlite3",
        &[path],
        "DROP VIEW contacts; ALTER TABLE customers DROP COLUMN email_lower;
         CREATE TABLE contacts (customer_id INT, address TEXT); INSERT INTO contacts SELECT id, email FROM customers;
         ALTER TABLE customers DROP COLUMN email;",
    );
    ai.refused("SELECT address FROM contacts");
    ai.allowed("SELECT id FROM orders");
    std::fs::remove_dir_all(&ai.dir).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn redis_keys() {
    let Ok(port) = std::env::var("MOLECP_TEST_RULES_REDIS_PORT") else {
        eprintln!("skipped: MOLECP_TEST_RULES_REDIS_PORT not set");
        return;
    };
    run(
        "redis-cli",
        &["-p", &port],
        "FLUSHDB\nSET session:secret-token-1 max\nSET session:secret-token-2 eva\nSET order:1 paid\n\
         HSET user:1 name Max password hunter2 Email m@example.com\nSET user:1:token abc\nHSET profile:1 Email m@example.com password hunter2\nRPUSH queue a b\n",
    );
    let ai = Ai::new(
        "rules-redis",
        &format!(
            "      engine: redis\n      local-port: {port}\n      target: 127.0.0.1:6379\n      exclude:\n        \
             - session:*\n        - user:*:token\n        - '*->password'\n"
        ),
        "  host: db.example\n",
    );
    assert!(ai.allowed("GET order:1").contains("paid"));
    assert!(ai.allowed("HGET user:1 name").contains("Max"));
    let scan = ai.allowed("SCAN 0 COUNT 1000");
    assert!(
        scan.contains("order:1") && !scan.contains("session") && !scan.contains(":token"),
        "{scan}"
    );
    // the same answer whether a key with that beginning exists or not
    assert_eq!(
        ai.allowed("SCAN 0 MATCH session:secret* COUNT 1000"),
        ai.allowed("SCAN 0 MATCH session:nothing* COUNT 1000")
    );
    let fields = ai.allowed("HKEYS user:1");
    assert!(fields.contains("Email") && !fields.contains("password"), "{fields}");
    for command in [
        "GET session:secret-token-1",
        "EXISTS session:x",
        "GET \"\\x73ession:secret-token-1\"",
        "HGET user:1 password",
        "HGETALL user:1",
        "MGET order:1 user:1:token",
        "RANDOMKEY",
        "SORT_RO queue BY nosort GET session:*",
        "DUMP user:1",
    ] {
        ai.refused(command);
    }
    let (ok, page) = ai.ask(json!({"op": "browse", "table": "db0.*"}));
    assert!(ok && page.contains("order:1") && page.contains("user:1"), "{page}");
    assert!(
        !page.contains("session") && !page.contains("hunter2") && !page.contains(":token"),
        "{page}"
    );
    let (ok, group) = ai.ask(json!({"op": "browse", "table": "db0.session:*"}));
    assert!(!ok, "{group}");
    let (ok, filtered) = ai.ask(json!({"op": "browse", "table": "db0.*", "filter": "session:*"}));
    assert!(ok && !filtered.contains("secret-token"), "{filtered}");
    let (ok, text) = ai.ask(json!({"op": "refreshCatalog", "wait": true}));
    assert!(ok, "{text}");
    let catalog = ai.handler.catalog_for_assistants("dbsrv").unwrap();
    let names: Vec<&str> = catalog.tables.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"user:*") && !names.contains(&"session:*"), "{names:?}");
    // `profile:*`: the catalog reads the fields of one key per group, and `user:*` also has a key that is no hash
    let columns = catalog.tables.iter().flat_map(|t| &t.columns);
    assert!(columns.clone().any(|c| c.name == "Email") && !columns.clone().any(|c| c.name == "password"));

    // the user the Data Catalog suggests
    let groups = ["order:*", "session:*", "user:*", "queue"].map(str::to_owned);
    let rules = ["session:*", "user:*->password"].map(|r| KeyRule::parse(r).unwrap());
    let acl = molecp_sql::key_rules::acl(&groups, &rules).replace("<password>", "test");
    let line = acl.lines().find(|l| l.starts_with("ACL")).unwrap();
    run("redis-cli", &["-e", "-p", &port], &format!("{line}\n"));
    let reader = |command: &[&str]| {
        let out = Command::new("redis-cli")
            .args([
                "-p",
                &port,
                "--user",
                "ai_reader",
                "--pass",
                "test",
                "--no-auth-warning",
            ])
            .args(command)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(reader(&["GET", "order:1"]).trim(), "paid");
    for refused in [
        &["GET", "session:secret-token-1"][..],
        &["HGETALL", "user:1"],
        &["SET", "order:1", "x"],
        &["KEYS", "*"],
    ] {
        assert!(reader(refused).contains("NOPERM"), "{refused:?}");
    }
    assert!(!reader(&["INFO", "server"]).contains("NOPERM"));
    std::fs::remove_dir_all(&ai.dir).unwrap();
}

#[test]
fn clickhouse_over_http() {
    let Ok(port) = std::env::var("MOLECP_TEST_RULES_CLICKHOUSE_PORT") else {
        eprintln!("skipped: MOLECP_TEST_RULES_CLICKHOUSE_PORT not set");
        return;
    };
    let admin = |sql: &str| {
        run(
            "curl",
            &[
                "-sS",
                "--fail-with-body",
                "--data-binary",
                "@-",
                &format!("http://127.0.0.1:{port}/"),
            ],
            sql,
        );
    };
    for sql in [
        "DROP DATABASE IF EXISTS shop SYNC",
        "CREATE DATABASE shop",
        "CREATE TABLE shop.customers (id Int32, email String, country String, mail_domain String MATERIALIZED \
         domain(email), contact Nested(phone String, city String)) ENGINE = MergeTree ORDER BY id",
        "CREATE TABLE shop.customers_all AS shop.customers ENGINE = Distributed('default', 'shop', 'customers')",
        "CREATE TABLE shop.orders (id Int32, status String) ENGINE = MergeTree ORDER BY id",
        "CREATE MATERIALIZED VIEW shop.mv ENGINE = MergeTree ORDER BY id AS SELECT id, upper(email) AS m \
         FROM shop.customers",
        "INSERT INTO shop.customers VALUES (1, 'max@example.com', 'DE', ['1'], ['X']), (2, 'eva@example.com', 'AT', [], [])",
        "INSERT INTO shop.orders VALUES (1, 'paid')",
    ] {
        admin(sql);
    }
    let ai = Ai::new(
        "rules-ch",
        &format!(
            "      engine: clickhouse\n      protocol: http\n      local-port: {port}\n      target: 127.0.0.1:8123\n      \
             exclude:\n        - shop.customers.email\n        - '*.*.phone'\n"
        ),
        "  host: db.example\n",
    );
    assert_eq!(
        ai.allowed("SELECT country, count() AS n FROM shop.customers GROUP BY country ORDER BY country"),
        "country\tn\nAT\t1\nDE\t1\n"
    );
    ai.allowed("SELECT id FROM shop.customers_all ORDER BY id");
    ai.allowed("SELECT * FROM shop.orders");
    for sql in [
        "SELECT email FROM shop.customers",
        "SELECT `email` FROM `shop`.`customers_all`",
        "SELECT * EXCEPT (id) FROM shop.customers",
        "SELECT COLUMNS('ema') FROM shop.customers",
        "SELECT mail_domain FROM shop.customers",
        "SELECT contact.phone FROM shop.customers",
        "SELECT m FROM shop.mv",
        "SELECT * FROM merge('shop', '^cust')",
        "SELECT query FROM system.query_log",
    ] {
        ai.refused(sql);
    }
    let (ok, page) = ai.ask(json!({"op": "browse", "table": "shop.customers", "limit": 1, "order": "id"}));
    assert!(ok && page.starts_with("id\tcountry"), "{page}");
    admin("ALTER TABLE shop.orders ADD COLUMN note String");
    ai.allowed("SELECT note FROM shop.orders");
    std::fs::remove_dir_all(&ai.dir).unwrap();
}

/// `mongosh` as the administrator of the throwaway server.
fn mongosh(client: &str, port: &str, script: &str) -> String {
    // like the app: no telemetry, no logs in the user's home
    let home = molecp_data::mongo_session::shell_home();
    molecp_data::mongo_session::prepare_home(&home).unwrap();
    let out = Command::new(client)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .args([
            "--quiet",
            "--norc",
            &format!("mongodb://127.0.0.1:{port}/shop"),
            "--eval",
            script,
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn mongodb_documents() {
    let (Ok(port), Ok(client)) = (
        std::env::var("MOLECP_TEST_RULES_MONGO_PORT"),
        std::env::var("MOLECP_TEST_MONGOSH"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_RULES_MONGO_PORT / MOLECP_TEST_MONGOSH not set");
        return;
    };
    mongosh(
        &client,
        &port,
        "db.dropDatabase();
         for (let i = 1; i <= 12; i++) {
           db.customers.insertOne({_id: i, country: ['DE', 'AT'][i % 2], active: true, created: new Date(1767225600000 + i * 864e5),
             email: 'x', password: 'x', contact: {city: 'Bonn', email: 'x'}, contacts: [{email: 'x', kind: 'a'}]});
           db.orders.insertOne({_id: i, customer: i, total: i, status: 'paid'});
           db.cards.insertOne({_id: i, card: 'x'});
         }
         db.fs.files.insertOne({_id: 1});
         db.customers.createIndex({email: 1}); db.customers.createIndex({country: 1});
         db.createView('v_plain', 'customers', [{$project: {country: 1, contact: 1}}]);
         db.createView('v_mail', 'customers', [{$project: {mail: '$contact.email'}}]);
         db.createView('v_open', 'orders', [{$match: {status: 'paid'}}]);",
    );
    // other values, the same length and order of ids
    let secrets = |salt: &str| {
        mongosh(
            &client,
            &port,
            &format!(
                "db.customers.find().forEach((c) => {{
                   const h = require('crypto').createHash('md5').update('{salt}' + c._id).digest('hex');
                   const s = 'secret' + h.slice(0, 1 + parseInt(h[0], 16));
                   db.customers.updateOne({{_id: c._id}}, {{$set: {{email: s, password: s, contact: {{city: 'Bonn', email: s}},
                     contacts: [{{email: s, kind: 'a'}}]}}}});
                 }}); db.cards.updateMany({{}}, {{$set: {{card: 'secret{salt}'}}}});"
            ),
        );
    };
    let ai = Ai::new(
        "rules-mongo",
        &format!(
            "      engine: mongodb\n      local-port: {port}\n      target: 127.0.0.1:27017\n      exclude:\n        \
             - '*.*.email'\n        - shop.customers.password\n        - shop.cards\n        - shop.fs.files\n"
        ),
        "  host: db.example\n",
    );
    let ask = |text: &str| ai.ask(json!({"op": "query", "sql": text, "database": "shop", "max_rows": 200}));

    let mut requests: Vec<String> = Vec::new();
    for line in include_str!("../../sql/tests/data_rules/mongo.txt").lines() {
        match line.split_once('|') {
            Some(("yes", text)) => requests.push(text.to_owned()),
            Some(("no", text)) => {
                let (ok, answer) = ask(text);
                assert!(!ok && answer.starts_with("Refused"), "{text}: {answer}");
            }
            _ => {}
        }
    }
    let usual = requests.len();
    // every operator on whole documents that hold an excluded field: neither its answer nor its error shows a value
    for op in molecp_sql::doc_rules::OPERATORS {
        for path in ["$contact", "$contacts"] {
            for value in [
                format!("'{path}'"),
                format!("['{path}', '{path}']"),
                format!("['{path}', 1, 1]"),
                format!("[1, '{path}']"),
                format!("{{input: '{path}', in: '$$this', cond: true, n: 1, sortBy: 1, chars: '{path}'}}"),
                format!("{{input: '{path}', find: 'a', replacement: 'b', regex: 'a'}}"),
                format!("{{input: '{path}', initialValue: '', in: {{$concat: ['$$value', '$$this']}}}}"),
                format!("{{date: '{path}', unit: 'day'}}"),
                format!("{{dateString: '{path}'}}"),
            ] {
                requests.push(format!(
                    "db.customers.aggregate([{{$project: {{x: {{{op}: {value}}}}}}}, {{$sort: {{_id: 1}}}}])"
                ));
            }
            requests.push(format!("db.customers.aggregate([{{$group: {{_id: '$country', x: {{{op}: '{path}'}}}}}}, {{$sort: {{_id: 1}}}}])"));
        }
        requests.push(format!(
            "db.customers.aggregate([{{$project: {{x: {{{op}: '$$ROOT'}}}}}}, {{$sort: {{_id: 1}}}}])"
        ));
        requests.push(format!(
            "db.customers.find({{contact: {{{op}: {{a: 1}}}}}}).sort({{_id: 1}})"
        ));
    }
    // parallel: every assistant has its own request, the shell is started per request here
    let answers = || -> Vec<(bool, String)> {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let out = std::sync::Mutex::new(vec![(false, String::new()); requests.len()]);
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(text) = requests.get(i) else { return };
                        let answer = ask(text);
                        out.lock().unwrap()[i] = answer;
                    }
                });
            }
        });
        out.into_inner().unwrap()
    };
    secrets("a");
    let a = answers();
    secrets("b");
    let b = answers();
    let mut leaks = Vec::new();
    for (i, text) in requests.iter().enumerate() {
        assert!(i >= usual || a[i].0, "{text}: {}", a[i].1);
        // a set has no order
        let shown = |answer: &(bool, String)| {
            let mut text: Vec<char> = answer.1.chars().collect();
            if requests[i].contains("$addToSet") {
                text.sort_unstable();
            }
            (answer.0, text)
        };
        if shown(&a[i]) != shown(&b[i]) || a[i].1.contains("secret") {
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

    let (ok, page) = ai.ask(json!({"op": "browse", "table": "shop.customers", "order": "_id", "limit": 2}));
    assert!(
        ok && page.contains("Bonn") && !page.contains("secret") && !page.contains("email"),
        "{page}"
    );
    let (ok, _) = ai.ask(json!({"op": "browse", "table": "shop.customers", "filter": "{email: 'a'}"}));
    assert!(!ok);
    let (ok, keys) = ai.ask(json!({"op": "structure", "table": "shop.customers"}));
    assert!(ok && keys.contains("country") && !keys.contains("email"), "{keys}");
    let (ok, text) = ai.ask(json!({"op": "refreshCatalog", "wait": true}));
    assert!(ok, "{text}");
    let catalog = ai.handler.catalog_for_assistants("dbsrv").unwrap();
    let names: Vec<&str> = catalog.tables.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"customers") && names.contains(&"v_open"), "{names:?}");
    assert!(!names.contains(&"cards") && !names.contains(&"v_mail"), "{names:?}");
    let mut fields = catalog.tables.iter().flat_map(|t| &t.columns);
    assert!(fields.all(|c| !c.name.contains("email") && c.name != "password"));

    // the collection is renamed while the module is in use
    mongosh(&client, &port, "db.cards.renameCollection('payment_cards')");
    let (ok, answer) = ask("db.payment_cards.find()");
    assert!(!ok && !answer.contains("secret"), "{answer}");
    assert!(ask("db.orders.find()").0);

    // the role the Data Catalog suggests is one the server accepts
    let table = |name: &str| GrantTable {
        schema: "shop".into(),
        table: name.into(),
        view: false,
        columns: Vec::new(),
    };
    let rules = [DataRule::parse("shop.customers.email").unwrap()];
    let role = molecp_sql::doc_rules::role(&[table("orders"), table("customers")], &rules);
    mongosh(
        &client,
        &port,
        &format!("try {{ db.getSiblingDB('admin').dropRole('aiReader') }} catch (e) {{}}\n{role}"),
    );
    let shown = mongosh(
        &client,
        &port,
        "JSON.stringify(db.getSiblingDB('admin').getRole('aiReader', {showPrivileges: true}).privileges)",
    );
    assert!(shown.contains("orders") && !shown.contains("customers"), "{shown}");
    std::fs::remove_dir_all(&ai.dir).unwrap();
}
