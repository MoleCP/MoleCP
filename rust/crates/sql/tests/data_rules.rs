//! Data rules (ADR 0083) against two lists of statements: ways to excluded data that must be refused, and usual
//! queries that must keep working. The lists come from the prototype, where every accepted statement ran on two
//! databases that differed only in the excluded values (`crates/data/tests/data_rules_e2e.rs` does that again).
//! A new way around the rules → a line in `data_rules/refused.txt` first.
#![allow(clippy::unwrap_used, clippy::panic)]

use molecp_core::data_rule::DataRule;
use molecp_core::models::DatabaseEngine;
use molecp_sql::data_rules::{DbStructure, DbTable, Guard, statement};
use molecp_sql::structure_state::Names;

const RULES: [&str; 6] = [
    "*.customers.email",
    "shop.customers.phone",
    "*.*.birthday",
    "*.*.password_hash",
    "finance.invoices.iban",
    "finance.payment_data",
];

/// `SQLite` has one schema, `main`.
fn sqlite(sql: &str) -> String {
    sql.replace("shop.", "main.").replace("finance.", "main.")
}

fn guard(engine: DatabaseEngine) -> Guard {
    let table = |schema: &str, name: &str, columns: &str| DbTable {
        schema: schema.into(),
        name: name.into(),
        columns: columns.split(' ').map(|c| (c.to_owned(), "text".to_owned())).collect(),
        ..DbTable::default()
    };
    let customers = "id customer_no email phone birthday password_hash country created_at email_lower country_upper";
    let mut tables = vec![
        table("shop", "customers", customers),
        table("shop", "orders", "id customer_id product_id status total created_at"),
        table("shop", "products", "id name price"),
        table("shop", "newsletter", "id email topic"),
        // named like a column of another table
        table("shop", "status", "id label birthday"),
        table("finance", "invoices", "id order_id iban amount paid_at"),
        table("finance", "payment_data", "id customer_id card"),
        DbTable {
            view: Some(
                "select `shop`.`customers`.`id` AS `id`,`shop`.`customers`.`email` AS `mail` from `shop`.`customers`"
                    .into(),
            ),
            ..table("shop", "v_contacts", "id mail")
        },
        DbTable {
            view: Some("select x.id from shop.v_contacts x".into()),
            ..table("shop", "v_second", "id")
        },
        DbTable {
            view: Some(String::new()),
            ..table("shop", "v_unreadable", "id")
        },
        DbTable {
            view: Some(" SELECT orders.id,\n    orders.status,\n    orders.total\n   FROM shop.orders;".into()),
            ..table("shop", "v_plain", "id status total")
        },
    ];
    let generated = [("email_lower", "lower(`email`)"), ("country_upper", "upper(country)")];
    tables[0].generated = generated.map(|(c, e)| (c.to_owned(), e.to_owned())).to_vec();
    let mut rules = RULES.map(str::to_owned).to_vec();
    match engine {
        DatabaseEngine::Postgresql => {
            // PostgreSQL shows a view's text without backticks
            tables[7].view = Some(" SELECT customers.id,\n    customers.email AS mail\n   FROM shop.customers;".into());
            tables.push(DbTable {
                parents: vec![("shop".into(), "customers".into())],
                ..table("shop", "customers_part", customers)
            });
        }
        DatabaseEngine::Clickhouse => {
            rules.push("shop.people.contact".into());
            tables.push(DbTable {
                parents: vec![(String::new(), "customers".into())],
                ..table("shop", "customers_all", customers)
            });
            tables.push(DbTable {
                opaque: true,
                ..table("shop", "everything", "id anything")
            });
            tables.push(DbTable {
                view: Some("SELECT id, upper(email) AS m FROM shop.customers".into()),
                target: Some(("shop".into(), "mv_rows".into())),
                ..table("shop", "mv", "id m")
            });
            tables.push(table("shop", "mv_rows", "id m"));
            tables.push(DbTable {
                internal: true,
                ..table("shop", ".inner.mv2", "id m")
            });
            tables.push(table("shop", "people", "id contact.email contact.city"));
        }
        DatabaseEngine::Sqlite => {
            tables[7].view =
                Some("CREATE VIEW v_contacts AS SELECT id, 'x' || c.'email' AS mail FROM 'customers' c".into());
            tables[9].view = Some("CREATE VIEW v_unreadable AS SELECT [id] FROM customers".into());
            tables[10].view = Some("CREATE VIEW v_plain (id, status) AS SELECT id, status FROM orders".into());
            tables.push(DbTable {
                definition: Some("CREATE VIRTUAL TABLE customers_fts USING fts5(mail, content='customers')".into()),
                ..table("shop", "customers_fts", "mail")
            });
            tables.push(DbTable {
                internal: true,
                ..table("shop", "customers_fts_data", "id block")
            });
            for t in &mut tables {
                t.schema = "main".into();
                t.view = t.view.as_deref().map(sqlite);
            }
            rules = rules.iter().map(|r| sqlite(r)).collect();
        }
        _ => {}
    }
    let structure = DbStructure {
        tables,
        functions: ["mail_of".to_owned()].into(),
    };
    let rules: Vec<DataRule> = rules.iter().map(|r| DataRule::parse(r).unwrap()).collect();
    Guard::new(engine, &structure, &rules, &Names::default())
}

fn each(list: &str, check: impl Fn(DatabaseEngine, &Guard, &str)) {
    for engine in [
        DatabaseEngine::Mysql,
        DatabaseEngine::Mariadb,
        DatabaseEngine::Postgresql,
        DatabaseEngine::Clickhouse,
        DatabaseEngine::Sqlite,
    ] {
        let guard = guard(engine);
        let own = match engine {
            DatabaseEngine::Postgresql => "pg",
            DatabaseEngine::Clickhouse => "ch",
            DatabaseEngine::Sqlite => "li",
            _ => "my",
        };
        let mut count = 0;
        for line in list.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (tag, sql) = line.split_once('|').unwrap();
            if tag == "all" || tag == own {
                let sql = if engine == DatabaseEngine::Sqlite {
                    sqlite(sql)
                } else {
                    sql.to_owned()
                };
                check(engine, &guard, &sql);
                count += 1;
            }
        }
        assert!(count > 40, "{engine:?}: only {count} statements");
    }
}

#[test]
fn ways_to_excluded_data_are_refused() {
    let accepted = std::cell::RefCell::new(Vec::new());
    each(include_str!("data_rules/refused.txt"), |engine, guard, sql| {
        if statement(sql, engine, Some(guard)).is_ok() {
            accepted.borrow_mut().push(format!("{engine:?}: {sql}"));
        }
    });
    assert!(accepted.borrow().is_empty(), "{:#?}", accepted.borrow());
}

#[test]
fn usual_queries_keep_working() {
    let refused = std::cell::RefCell::new(Vec::new());
    each(include_str!("data_rules/allowed.txt"), |engine, guard, sql| {
        let plain = statement(sql, engine, None).unwrap();
        // accepted means unchanged: the rules never rewrite a statement
        let checked = statement(sql, engine, Some(guard));
        if checked.as_ref() != Ok(&plain) {
            refused.borrow_mut().push(format!("{engine:?} {sql}: {checked:?}"));
        }
    });
    assert!(refused.borrow().is_empty(), "{:#?}", refused.borrow());
}

#[test]
fn views_and_partitions() {
    let g = guard(DatabaseEngine::Postgresql);
    let mut closed = g.closed_views();
    closed.sort();
    let names: Vec<&str> = closed.iter().map(|(_, v)| v.as_str()).collect();
    assert_eq!(names, ["v_contacts", "v_second", "v_unreadable"]);
    assert!(g.column_hidden("shop", "customers_part", "EMAIL"));
    assert_eq!(g.open_columns("shop", "orders"), None);
    assert_eq!(
        g.open_columns("shop", "customers").unwrap(),
        ["id", "customer_no", "country", "created_at", "country_upper"]
    );
}

/// The words of a refusal name nothing the assistant did not write itself, except columns it may use.
#[test]
fn refusals_do_not_name_other_excluded_columns() {
    let g = guard(DatabaseEngine::Mysql);
    let Err(molecp_sql::data_rules::Refused::Rules(r)) =
        statement("SELECT * FROM shop.customers", DatabaseEngine::Mysql, Some(&g))
    else {
        panic!("SELECT * must be refused");
    };
    assert!(r.text.contains("customer_no"));
    for hidden in ["email", "phone", "birthday", "password_hash"] {
        assert!(!r.text.contains(hidden), "{}", r.text);
    }
}
