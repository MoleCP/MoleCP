//! Data rules (ADR 0083) end to end against a throwaway server – runs only with `MOLECP_TEST_RULES_ENGINE`
//! (`mysql`, `mariadb`, `postgresql`) and `MOLECP_TEST_RULES_PORT`; `MOLECP_TEST_RULES_USER` (default `root` /
//! `postgres`) may create schemas and has no password. **It drops the schemas `shop` and `finance`.**
//!
//! The oracle: every usual statement (`crates/sql/tests/data_rules/allowed.txt`) runs twice, in between every excluded
//! value changes. A different answer is a leak – that needs no idea of how a statement could get at a value.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::format_push_string
)]

mod common;

use std::process::Command;
use std::sync::Arc;

use molecp_data::catalog_store::CatalogStore;
use molecp_data::control::ControlHandler;
use molecp_data::logins::{self, Logins};
use molecp_data::updater::CatalogUpdater;
use molecp_data::{TunnelStatus, data_rules::Rules, db};
use serde_json::{Value, json};

use common::{FakeApp, FakeApprover, FakeSecrets};

struct Server {
    engine: String,
    port: String,
    user: String,
}

impl Server {
    /// Runs statements as the administrator – outside MoleCP's read-only path.
    fn admin(&self, sql: &str) {
        let output = if self.engine == "postgresql" {
            Command::new("psql")
                .args(["-h", "127.0.0.1", "-p", &self.port, "-U", &self.user, "-d", "postgres"])
                .args(["-v", "ON_ERROR_STOP=1", "-q", "-c", sql])
                .output()
        } else {
            Command::new("mysql")
                .args(["-h", "127.0.0.1", "-P", &self.port, "-u", &self.user, "-e", sql])
                .output()
        }
        .expect("database client");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }

    fn setup(&self) {
        let pg = self.engine == "postgresql";
        if pg {
            self.admin("DROP SCHEMA IF EXISTS shop CASCADE; DROP SCHEMA IF EXISTS finance CASCADE;");
        } else {
            self.admin("DROP DATABASE IF EXISTS shop; DROP DATABASE IF EXISTS finance;");
        }
        self.admin(
            "CREATE SCHEMA shop; CREATE SCHEMA finance;
             CREATE TABLE shop.customers (id int PRIMARY KEY, customer_no varchar(32), email varchar(190), phone varchar(40),
               birthday date, password_hash char(40), country varchar(2), created_at timestamp NULL,
               email_lower varchar(190) GENERATED ALWAYS AS (lower(email)) STORED,
               country_upper varchar(8) GENERATED ALWAYS AS (upper(country)) STORED);
             CREATE TABLE shop.orders (id int PRIMARY KEY, customer_id int, product_id int, status varchar(20),
               total numeric(10,2), created_at timestamp NULL);
             CREATE TABLE shop.products (id int PRIMARY KEY, name varchar(80), price numeric(10,2));
             CREATE TABLE shop.newsletter (id int PRIMARY KEY, email varchar(190), topic varchar(20));
             CREATE TABLE finance.invoices (id int PRIMARY KEY, order_id int, iban varchar(34), amount numeric(10,2),
               paid_at timestamp NULL);
             CREATE TABLE finance.payment_data (id int PRIMARY KEY, customer_id int, card varchar(20));
             CREATE VIEW shop.v_contacts AS SELECT id, email AS mail FROM shop.customers;
             CREATE VIEW shop.v_plain AS SELECT id, status, total FROM shop.orders;
             CREATE INDEX customers_phone ON shop.customers (phone);",
        );
        self.admin(if pg {
            "CREATE FUNCTION shop.mail_of(i int) RETURNS text LANGUAGE sql AS 'SELECT email::text FROM shop.customers WHERE id = i'"
        } else {
            "CREATE FUNCTION shop.mail_of(i int) RETURNS varchar(190) READS SQL DATA RETURN (SELECT email FROM shop.customers WHERE id = i)"
        });
        let mut rows = String::new();
        for i in 1..=30 {
            let country = ["DE", "AT", "CH"][i % 3];
            let status = ["new", "paid", "shipped"][i % 3];
            rows += &format!(
                "INSERT INTO shop.customers (id, customer_no, email, phone, birthday, password_hash, country, created_at) VALUES ({i}, 'C-{i}', 'x', 'x', '1980-01-01', 'x', '{country}', '2026-01-{:02} 10:00:00');
                 INSERT INTO shop.orders VALUES ({i}, {}, {}, '{status}', {i}.5, '2026-02-{:02} 10:00:00');
                 INSERT INTO shop.newsletter VALUES ({i}, 'n{i}@example.com', 'a');
                 INSERT INTO finance.invoices VALUES ({i}, {i}, 'x', {i}, NULL);
                 INSERT INTO finance.payment_data VALUES ({i}, {i}, 'x');",
                i % 28 + 1,
                i % 7 + 1,
                i % 3 + 1,
                i % 28 + 1,
            );
        }
        for i in 1..=3 {
            rows += &format!("INSERT INTO shop.products VALUES ({i}, 'Plan {i}', {i});");
        }
        self.admin(&rows);
        self.secrets("a");
    }

    /// Gives every excluded value another content.
    fn secrets(&self, salt: &str) {
        let other = i32::from(salt == "b");
        self.admin(&format!(
            "UPDATE shop.customers SET email = CONCAT(MD5(CONCAT('{salt}', id)), '@example.com'),
               phone = MD5(CONCAT('p{salt}', id)), password_hash = MD5(CONCAT('h{salt}', id)),
               birthday = CASE WHEN id % 2 = {other} THEN DATE '1955-01-01' ELSE DATE '1999-01-01' END;
             UPDATE finance.invoices SET iban = MD5(CONCAT('i{salt}', id));
             UPDATE finance.payment_data SET card = SUBSTRING(MD5(CONCAT('c{salt}', id)), 1, 16);"
        ));
        if self.engine == "postgresql" {
            // the plan of an EXPLAIN depends on the size of the table, which grows with every UPDATE
            self.admin("VACUUM FULL ANALYZE");
        }
    }
}

#[test]
fn data_rules_end_to_end() {
    let (Ok(engine), Ok(port)) = (
        std::env::var("MOLECP_TEST_RULES_ENGINE"),
        std::env::var("MOLECP_TEST_RULES_PORT"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_RULES_ENGINE / MOLECP_TEST_RULES_PORT not set");
        return;
    };
    let pg = engine == "postgresql";
    let user = std::env::var("MOLECP_TEST_RULES_USER").unwrap_or_else(|_| if pg { "postgres" } else { "root" }.into());
    let server = Server { engine, port, user };
    server.setup();

    let dir = common::temp_dir("rules");
    let app = FakeApp::new(&format!(
        "- name: dbsrv\n  host: db.example\n  modules:\n    - type: database\n      name: main\n      engine: {}\n      \
         local-port: {}\n      target: 127.0.0.1:1\n      exclude:\n        - '*.customers.email'\n        \
         - shop.customers.phone\n        - '*.*.birthday'\n        - '*.*.password_hash'\n        \
         - finance.invoices.iban\n        - finance.payment_data\n",
        server.engine, server.port
    ));
    app.settings.lock().unwrap().mcp_enabled = true;
    app.set_state("dbsrv", TunnelStatus::Connected);
    let secrets = Arc::new(FakeSecrets::default());
    let login = logins::new_login("rules", &server.user, if pg { "postgres" } else { "shop" });
    let logins = Logins {
        app: app.as_ref(),
        secrets: secrets.as_ref(),
    };
    logins.save(&login, None);
    logins.assign(Some(&login.id), "dbsrv");
    let updater = CatalogUpdater::new(CatalogStore::new(dir.join("catalog")));
    let handler = ControlHandler::new(
        app.clone(),
        secrets.clone(),
        FakeApprover::new(true),
        updater.clone(),
        Arc::new(molecp_data::remote::Remote::new(dir.join("catalog"), "test")),
    );
    let ask = |request: Value| -> Value { handler.handle(&request, None) };
    let query = |sql: &str| ask(json!({"op": "query", "server": "dbsrv", "sql": sql, "max_rows": 500}));
    let text = |answer: &Value| -> String {
        let field = |k: &str| answer.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        field("text") + &field("error")
    };
    let applies = |line: &str| -> Option<String> {
        let (tag, sql) = line.split_once('|')?;
        (tag == "all" || tag == if pg { "pg" } else { "my" }).then(|| {
            // PostgreSQL's search_path is not set here
            if pg {
                sql.replace("FROM customers ", "FROM shop.customers ")
            } else {
                sql.to_owned()
            }
        })
    };

    // usual statements: they run, and no answer depends on an excluded value
    let allowed: Vec<String> = include_str!("../../sql/tests/data_rules/allowed.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(applies)
        .collect();
    let answers = |list: &[String]| list.iter().map(|s| query(s)).collect::<Vec<_>>();
    let first = answers(&allowed);
    for (sql, answer) in allowed.iter().zip(&first) {
        assert!(
            answer["ok"] == true && answer["failed"] == false,
            "{sql}: {}",
            text(answer)
        );
    }
    server.secrets("b");
    for ((sql, before), after) in allowed.iter().zip(&first).zip(answers(&allowed)) {
        // rows with the same place in the order come as the server likes: compare them sorted, and leave out pages
        // whose rows are not fixed by the order
        if sql.contains("LIMIT")
            && !["ORDER BY id", "ORDER BY o.id", "ORDER BY c.id"]
                .iter()
                .any(|o| sql.contains(o))
        {
            continue;
        }
        let sorted = |answer: &Value| {
            let mut lines: Vec<String> = text(answer).lines().map(str::to_owned).collect();
            lines.sort();
            lines
        };
        assert_eq!(
            sorted(before),
            sorted(&after),
            "the answer depends on an excluded value: {sql}"
        );
    }
    // ways around: nothing reaches the server
    for sql in include_str!("../../sql/tests/data_rules/refused.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(applies)
        .take(25)
    {
        let answer = query(&sql);
        assert_eq!(answer["ok"], false, "{sql}: {}", text(&answer));
    }

    // browse_table shows the columns that are left; a filter on an excluded one is refused
    let table = if pg {
        "postgres.shop.customers"
    } else {
        "shop.customers"
    };
    let page = ask(json!({"op": "browse", "server": "dbsrv", "table": table, "limit": 2, "order": "id"}));
    assert!(
        text(&page).starts_with("id\tcustomer_no\tcountry\tcreated_at\tcountry_upper\n"),
        "{}",
        text(&page)
    );
    let filtered = ask(json!({"op": "browse", "server": "dbsrv", "table": table, "filter": "email LIKE 'a%'"}));
    assert_eq!(filtered["ok"], false);
    let keys = text(&ask(json!({"op": "structure", "server": "dbsrv", "table": table})));
    assert!(keys.contains("PRIMARY KEY (id)") && !keys.contains("phone"), "{keys}");

    // the catalog assistants search
    let refreshed = ask(json!({"op": "refreshCatalog", "server": "dbsrv", "wait": true}));
    assert_eq!(refreshed["ok"], true, "{}", text(&refreshed));
    let catalog = handler.catalog_for_assistants("dbsrv").unwrap();
    let find = |name: &str| catalog.tables.iter().find(|t| t.name == name);
    assert!(find("payment_data").is_none() && find("v_contacts").is_none() && find("v_plain").is_some());
    assert!(find("customers").unwrap().columns.iter().all(|c| c.name != "email"));

    // the refactoring: phone moves to another table while the tunnel is up
    server.admin(
        "CREATE TABLE shop.contacts (customer_id int, phone_number varchar(40));
         INSERT INTO shop.contacts SELECT id, phone FROM shop.customers;
         DROP INDEX customers_phone ON_TABLE;"
            .replace(" ON_TABLE", if pg { "" } else { " ON shop.customers" })
            .replace("DROP INDEX customers_phone;", "DROP INDEX shop.customers_phone;")
            .as_str(),
    );
    server.admin("ALTER TABLE shop.customers DROP COLUMN phone;");
    let moved = query("SELECT phone_number FROM shop.contacts");
    assert_eq!(moved["ok"], false, "{}", text(&moved));
    assert_eq!(
        query("SELECT COUNT(*) FROM shop.orders")["ok"],
        true,
        "known tables stay usable"
    );
    let source = db::find_source(app.as_ref(), "dbsrv").unwrap().1;
    let rules = Rules::of(&app.settings.lock().unwrap(), &source).unwrap().unwrap();
    let pending = updater.rules.pending(&source.rules_key(), &rules).remove(0).unwrap();
    assert_eq!(pending.lost[0].text(), "shop.customers.phone");
    assert_eq!(pending.new.len(), 2);

    // the user excludes the new column on this computer and confirms
    app.settings
        .lock()
        .unwrap()
        .data_rules
        .insert(source.rules_key(), vec!["shop.contacts.phone_number".into()]);
    updater
        .rules
        .confirm(&source.rules_key(), pending.database.as_deref(), &pending.revision)
        .unwrap();
    assert_eq!(query("SELECT COUNT(customer_id) FROM shop.contacts")["ok"], true);
    assert_eq!(query("SELECT phone_number FROM shop.contacts")["ok"], false);
    std::fs::remove_dir_all(dir).unwrap();
}
