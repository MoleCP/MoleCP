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

fn guard(engine: DatabaseEngine) -> Guard {
    let table = |schema: &str, name: &str, columns: &str| DbTable {
        schema: schema.into(),
        name: name.into(),
        columns: columns.split(' ').map(|c| (c.to_owned(), "text".to_owned())).collect(),
        ..DbTable::default()
    };
    let customers = "id customer_no email phone birthday password_hash country created_at";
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
    if engine == DatabaseEngine::Postgresql {
        // PostgreSQL shows a view's text without backticks
        tables[7].view = Some(" SELECT customers.id,\n    customers.email AS mail\n   FROM shop.customers;".into());
        tables.push(DbTable {
            parents: vec![("shop".into(), "customers".into())],
            ..table("shop", "customers_part", customers)
        });
    }
    let structure = DbStructure {
        tables,
        functions: ["mail_of".to_owned()].into(),
    };
    let rules: Vec<DataRule> = RULES.iter().map(|r| DataRule::parse(r).unwrap()).collect();
    Guard::new(engine, &structure, &rules, &Names::default())
}

fn each(list: &str, check: impl Fn(DatabaseEngine, &Guard, &str)) {
    for engine in [
        DatabaseEngine::Mysql,
        DatabaseEngine::Mariadb,
        DatabaseEngine::Postgresql,
    ] {
        let guard = guard(engine);
        let own = if engine.is_mysql() { "my" } else { "pg" };
        let mut count = 0;
        for line in list.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (tag, sql) = line.split_once('|').unwrap();
            if tag == "all" || tag == own {
                check(engine, &guard, sql);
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
    each(include_str!("data_rules/allowed.txt"), |engine, guard, sql| {
        let checked = statement(sql, engine, Some(guard));
        // accepted means unchanged: the rules never rewrite a statement
        let plain = statement(sql, engine, None).unwrap();
        assert_eq!(checked.map_err(|e| format!("{engine:?} {sql}: {e:?}")), Ok(plain));
    });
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
        ["id", "customer_no", "country", "created_at"]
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
