//! Self-test cases of this crate (`dataQueries` with its nested `dataQueryTab`, `completion`, `valueAndExport`,
//! `structureAndFunctions`, `variables`) – check names and order are stable (tests/regression.sh counts the `ok`
//! lines).

use std::collections::{BTreeSet, HashSet};

use molecp_core::check::Checks;
use molecp_core::models::{DatabaseEngine, ForwardEntry, ForwardKind};

use crate::binary;
use crate::catalog::{CatalogColumn, CatalogTable};
use crate::completion::{self, Context, ItemKind};
use crate::explain;
use crate::export::{self, ExportFormat, ExportOptions};
use crate::format::{self, ValueFormat};
use crate::functions;
use crate::grid;
use crate::history::{self, Entry, History};
use crate::index_use;
use crate::kind::ColumnKind;
use crate::lexer::{self, TokenKind, Utf16Range};
use crate::overview::{SchemaOverview, TableInfo};
use crate::quote;
use crate::read_only;
use crate::saved::{self, SavedQuery};
use crate::source::{DataSourceKind, ServerStatusDot, TunnelState};
use crate::structure::{Column, ForeignKey, Key, TableStructure};
use crate::table::{self, SortKey, TableQuery, TableRef};
use crate::tabular::TabularResult;
use crate::text::utf16;
use crate::variables;

const MYSQL: DatabaseEngine = DatabaseEngine::Mysql;
const PG: DatabaseEngine = DatabaseEngine::Postgresql;

pub fn run(c: &mut Checks) {
    data_queries(c);
    client_noise(c);
    qualify_tables(c);
    pretty_sql(c);
    mariadb_dialect(c);
    clickhouse_sqlite_dialects(c);
    mongodb_redis(c);
    elasticsearch(c);
    explain_statements(c);
    query_history(c);
    data_rules(c);
}

/// Data rules for AI assistants (ADR 0083). The long lists of statements are in `tests/data_rules/`.
fn data_rules(c: &mut Checks) {
    use crate::data_rules::{DbStructure, DbTable, Guard, statement};
    use crate::structure_state::{Names, compare, looks_personal};
    use molecp_core::data_rule::DataRule;
    let table = |schema: &str, name: &str, columns: &[&str]| DbTable {
        schema: schema.into(),
        name: name.into(),
        columns: columns.iter().map(|c| ((*c).to_owned(), "text".to_owned())).collect(),
        ..DbTable::default()
    };
    let structure = |tables: Vec<DbTable>| DbStructure {
        tables,
        ..DbStructure::default()
    };
    let rules = |list: &[&str]| -> Vec<DataRule> { list.iter().filter_map(|r| DataRule::parse(r).ok()).collect() };
    let before = structure(vec![
        table("shop", "customers", &["id", "country", "email"]),
        table("shop", "orders", &["id", "customer_id"]),
    ]);
    let own = rules(&["shop.customers.email"]);
    for engine in [MYSQL, PG] {
        let guard = Guard::new(engine, &before, &own, &Names::default());
        let ok = |sql: &str| statement(sql, engine, Some(&guard)).is_ok();
        c.expect(
            ok("SELECT country, COUNT(*) FROM shop.customers GROUP BY country")
                && !ok("SELECT * FROM shop.orders o JOIN shop.customers c ON c.id = o.customer_id")
                && ok("SELECT o.*, c.country FROM shop.orders o JOIN shop.customers c ON c.id = o.customer_id"),
            "data rules: other columns stay usable, SELECT * is refused",
        );
        c.expect(
            [
                "SELECT email FROM shop.customers",
                "SELECT COUNT(*) FROM shop.customers WHERE email LIKE 'a%'",
                "SELECT id FROM shop.customers ORDER BY `email`",
                "SELECT x.c FROM (SELECT 1 a, 2 b, 3 c UNION ALL SELECT * FROM shop.customers) x",
                "SELECT row_to_json(c) FROM shop.customers c",
                "SELECT * FROM shop.customers NATURAL JOIN shop.orders",
                "SELECT most_common_vals FROM pg_stats",
                "TABLE shop.customers",
            ]
            .iter()
            .all(|sql| !ok(sql)),
            "data rules: excluded columns, whole rows and ways around the names are refused",
        );
    }
    // the column moves to another table under another name
    let after = structure(vec![
        table("shop", "customers", &["id", "country"]),
        table("shop", "contacts", &["customer_id", "address"]),
        table("shop", "orders", &["id", "customer_id"]),
    ]);
    let change = compare(&before.names(), &after.names(), &own, false);
    let guard = Guard::new(MYSQL, &after, &own, &change.waiting);
    let ok = |sql: &str| statement(sql, MYSQL, Some(&guard)).is_ok();
    c.expect(
        change.lost.len() == 1 && !ok("SELECT address FROM shop.contacts") && ok("SELECT id FROM shop.orders"),
        "data rules: when an excluded column disappears, new ones wait",
    );
    let everywhere = rules(&["*.*.email"]);
    let same_name = structure(vec![
        table("shop", "customers", &["id", "country"]),
        table("shop", "contacts", &["customer_id", "Email"]),
    ]);
    let moved = compare(&before.names(), &same_name.names(), &everywhere, false);
    let guard = Guard::new(MYSQL, &same_name, &everywhere, &moved.waiting);
    c.expect(
        moved.lost.is_empty()
            && moved.waiting.is_empty()
            && statement("SELECT email FROM shop.contacts", MYSQL, Some(&guard)).is_err(),
        "data rules: a rule for every table follows a moved column",
    );
    c.expect(
        ["email", "billingEmail", "e_mail", "first_name", "IBAN"]
            .iter()
            .all(|n| looks_personal(n))
            && !["id", "status", "shipping_method", "tokenizer_id", "zipper"]
                .iter()
                .any(|n| looks_personal(n)),
        "data rules: suggestions by column name",
    );
}

/// "Explain" (ADR 0080): a checked SELECT behind a fixed prefix – never ANALYZE, never an option from the user's text.
fn explain_statements(c: &mut Checks) {
    let engines = [
        (MYSQL, "EXPLAIN FORMAT=TRADITIONAL SELECT 1"),
        (DatabaseEngine::Mariadb, "EXPLAIN FORMAT=TRADITIONAL SELECT 1"),
        (PG, "EXPLAIN SELECT 1"),
        (DatabaseEngine::Sqlite, "EXPLAIN QUERY PLAN SELECT 1"),
        (DatabaseEngine::Clickhouse, "EXPLAIN indexes = 1 SELECT 1"),
    ];
    c.expect(
        engines
            .iter()
            .all(|(engine, sql)| explain::statement("/* a */ SELECT 1;", *engine).as_deref() == Ok(*sql)),
        "explain: the checked SELECT behind the engine's fixed prefix",
    );
    let refused = [
        "ANALYZE SELECT 1",
        "ANALYSE SELECT 1",
        "/**/ANALYZE SELECT 1",
        "VERBOSE SELECT 1",
        "(ANALYZE) SELECT 1",
        "(ANALYZE, BUFFERS) SELECT 1",
        "(SELECT 1)",
        "EXPLAIN ANALYZE SELECT 1",
        "EXPLAIN SELECT 1",
        "FORMAT=JSON SELECT 1",
        "extended SELECT 1",
        "FOR CONNECTION 5",
        "\"ANALYZE\" SELECT 1",
        "TABLE t",
        "VALUES (1)",
        "SELECT 1; DELETE FROM t",
        "SELECT 1; EXPLAIN ANALYZE SELECT 1",
        "WITH x AS (DELETE FROM t RETURNING *) SELECT * FROM x",
        "SELECT * INTO t2 FROM t",
        "DELETE FROM t",
        "SHOW TABLES",
        "",
    ];
    c.expect(
        engines
            .iter()
            .all(|(engine, _)| refused.iter().all(|sql| explain::statement(sql, *engine).is_err())),
        "explain: ANALYZE, options, parentheses, writes and further statements are refused on every engine",
    );
    c.expect(
        explain::statement(
            "SELECT 'ANALYZE' AS analyze_it, \"analyze\" FROM t WHERE a = 'x\ny'",
            PG,
        )
        .as_deref()
            == Ok("EXPLAIN SELECT 'ANALYZE' AS analyze_it, \"analyze\" FROM t WHERE a = 'x\ny'"),
        "explain: the word inside the SELECT stays part of it, strings unchanged",
    );
    c.expect(
        explain::statement("db.orders.find({})", DatabaseEngine::Mongodb).is_err()
            && explain::statement("GET a", DatabaseEngine::Redis).is_err()
            && explain::statement("GET a/_search", DatabaseEngine::Elasticsearch).is_err(),
        "explain: not for MongoDB, Redis and Elasticsearch",
    );
}

/// Query history (ADR 0079): the last run of a statement per database, no results, expiring.
fn query_history(c: &mut Checks) {
    let day = 24 * 60 * 60 * 1000;
    let entry = |id: &str, at: i64, sql: &str, database: Option<&str>, rows| Entry {
        id: id.into(),
        at,
        sql: sql.into(),
        database: database.map(str::to_owned),
        rows,
        more: false,
        ms: 3,
    };
    let mut h = History::new();
    history::record(&mut h, "shop", entry("1", day, "SELECT 1", None, Some(1)));
    history::record(&mut h, "shop", entry("2", 2 * day, "SELECT 2", None, Some(1)));
    history::record(&mut h, "shop", entry("3", 3 * day, "\n SELECT 1 \n", None, None));
    history::record(&mut h, "shop", entry("4", 4 * day, "SELECT 1", Some("b"), Some(1)));
    let ids = |h: &History| {
        h.get("shop")
            .map(|l| l.iter().map(|e| e.id.clone()).collect::<Vec<_>>())
    };
    c.expect(
        ids(&h) == Some(vec!["4".into(), "3".into(), "2".into()])
            && !history::record(&mut h, "shop", entry("5", 5, " \n", None, None)),
        "history: newest first, a repeated statement keeps only its last run (per database)",
    );
    let text = history::encode(&h).unwrap_or_default();
    c.expect(
        history::decode(&text) == Some(h.clone())
            && history::decode("{}").is_none()
            && history::decode(&text.replace("\"version\":1", "\"version\":2")).is_none(),
        "history: file round trip, an unknown file is not taken for an empty history",
    );
    c.expect(
        history::expire(&mut h, 33 * day, 30)
            && ids(&h) == Some(vec!["4".into(), "3".into()])
            && !history::expire(&mut h, 33 * day, 30)
            && history::expire(&mut h, 99 * day, 0)
            && h.is_empty(),
        "history: statements expire after the chosen days",
    );
    c.expect(
        !format!("{:?}", entry("1", 1, "SELECT 'max@example.com'", None, None)).contains("max"),
        "history: a statement never appears in debug output",
    );
}

/// `MongoDB` and `Redis` (ADR 0054): requests are parsed and checked, never evaluated – writes, server-side code and
/// blocking commands are refused; the checked words are what the client reads.
fn mongodb_redis(c: &mut Checks) {
    let (mongo, redis) = (DatabaseEngine::Mongodb, DatabaseEngine::Redis);
    c.expect(
        read_only::check_select("db.orders.find({status: 'paid'}).sort({total: -1}).limit(5)", mongo).is_ok()
            && read_only::check("db.orders.aggregate([{$group: {_id: '$plan', n: {$sum: 1}}}])", mongo).is_ok()
            && read_only::check("db.orders.deleteMany({})", mongo).is_err()
            && read_only::check("db.orders.find({$where: 'sleep(100)'})", mongo).is_err()
            && read_only::check("db.orders.find({\"\\u0024where\": '1'})", mongo).is_err()
            && read_only::check("db.orders.aggregate([{$out: 'copy'}])", mongo).is_err()
            && read_only::check("db.orders.aggregate([{$merge: {into: 'x'}}])", mongo).is_err()
            && read_only::check("db.orders.find({$expr: {$function: {body: 'x'}}})", mongo).is_err()
            && read_only::check("db.orders.find({}); db.dropDatabase()", mongo).is_err()
            && read_only::check("db.orders.find({a: this.b})", mongo).is_err(),
        "mongodb: read operations only, no JavaScript, $where/$function/$out/$merge refused",
    );
    let sorted = crate::mongo::parse("db.o.find({}).sort({zeta: 1, alpha: -1})")
        .ok()
        .and_then(|r| r.wire(Some("shop"), 5).ok());
    c.expect(
        sorted.is_some_and(|w| w.contains("\"sort\":{\"zeta\":1,\"alpha\":-1}")),
        "mongodb: key order of sort documents is kept",
    );
    c.expect(
        read_only::check("HGETALL user:1", redis).is_ok()
            && read_only::check("SCAN 0 MATCH user:* COUNT 100", redis).is_ok()
            && read_only::check("SET k v", redis).is_err()
            && read_only::check("FLUSHALL", redis).is_err()
            && read_only::check("KEYS *", redis).is_err()
            && read_only::check("EVAL_RO \"return 1\" 0", redis).is_err()
            && read_only::check("GET a\nDEL a", redis).is_err()
            && read_only::check("\"\\x53ET\" k v", redis).is_err()
            && read_only::check("OBJECT HELP", redis).is_err(),
        "redis: allowlisted read commands only, one per request",
    );
    let word = b"a b\"c\\\n\xff";
    let line = format!("GET {}", crate::redis::quote(word));
    c.expect(
        crate::redis::split(&line)
            .ok()
            .and_then(|w| w.get(1).cloned())
            .as_deref()
            == Some(&word[..]),
        "redis: the re-quoted words read back byte for byte",
    );
    // the own client (ADR 0054 addendum 2026-12-14): answers are untrusted – no allocation from a claimed length,
    // keys shown so the key browser reads them back byte for byte
    let key = b"k\xff\"\n";
    let get = crate::redis::Command::new(&[b"GET", key]);
    c.expect(
        crate::resp::encode(&get.words) == b"*2\r\n$3\r\nGET\r\n$4\r\nk\xff\"\n\r\n".to_vec()
            && crate::resp::decode(b"$999999999\r\n", 1024) == Err(crate::resp::DecodeError::TooLarge)
            && crate::resp::decode(b"*99999999999\r\n", 1 << 20) == Err(crate::resp::DecodeError::TooLarge)
            && matches!(
                crate::resp::decode(b"HTTP/1.1 400 Bad\r\n", 1024),
                Err(crate::resp::DecodeError::Invalid(_))
            )
            && crate::redis::key_bytes(&crate::redis::repr(key)) == key.to_vec(),
        "redis: own client – commands as bulk arrays, claimed sizes capped, keys read back byte for byte",
    );
}

/// `Elasticsearch` (ADR 0084): requests of a closed list are parsed and built anew, scripts refused; data rules follow the
/// mapping.
fn elasticsearch(c: &mut Checks) {
    use crate::elastic::{self, Cluster};
    use crate::mongo::Doc;
    use crate::structure_state::Names;
    use molecp_core::data_rule::DataRule;
    let es = DatabaseEngine::Elasticsearch;
    let refused = [
        "DELETE orders",
        "POST orders/_doc/1 {\"a\": 1}",
        "POST orders/_delete_by_query {}",
        "GET orders/../_all/_search",
        "GET other:orders/_search",
        "GET orders/_search {\"pit\": {\"id\": \"x\"}}",
        "GET orders/_search {\"query\": {\"\\u0073cript\": {}}}",
        "GET orders/_search {\"runtime_mappings\": {}}",
        "GET orders/_search {} DELETE orders",
    ];
    c.expect(
        read_only::check_select(
            "GET orders/_search\n{\"query\": {\"term\": {\"status\": \"paid\"}}}",
            es,
        )
        .is_ok()
            && refused.iter().all(|t| read_only::check(t, es).is_err()),
        "elasticsearch: listed read requests only, no scripts, paths built by MoleCP",
    );
    c.expect(
        elastic::parse("GET orders/_doc/..%2F_all")
            .and_then(|r| r.http(1))
            .is_ok_and(|h| h.path == "/orders/_doc/..%2F_all" && h.method == "GET"),
        "elasticsearch: a document id never becomes part of the path",
    );
    let json = |t: &str| Doc::parse_plain(t).unwrap_or(Doc::Null);
    let resolve = json(
        "{\"indices\": [{\"name\": \"customers\", \"attributes\": [\"open\"]}], \"aliases\": [], \"data_streams\": []}",
    );
    let mapping = json(
        "{\"customers\": {\"mappings\": {\"properties\": {\"email\": {\"type\": \"keyword\", \"copy_to\": \"all\"}, \
         \"all\": {\"type\": \"text\"}, \"mail\": {\"type\": \"alias\", \"path\": \"email\"}, \"city\": {\"type\": \"keyword\"}, \
         \"labels\": {\"type\": \"flattened\"}}}}}",
    );
    let rules: Vec<DataRule> = DataRule::parse_for("*->email", es).into_iter().collect();
    let guard = Cluster::parse(&resolve, &resolve, &mapping)
        .map(|c| crate::elastic_rules::ElasticGuard::new(&c, &rules, &Names::default()));
    let ok = |body: &str| {
        guard
            .as_ref()
            .is_ok_and(|g| g.statement(&format!("GET customers/_search {{query: {body}}}")).is_ok())
    };
    c.expect(
        ok("{term: {city: 'Bonn'}}")
            && [
                "{term: {email: 'a'}}",
                "{term: {'contact.email.keyword': 'a'}}",
                "{term: {mail: 'a'}}",
                "{match: {all: 'a'}}",
                "{term: {labels: 'a'}}",
                "{query_string: {query: 'a'}}",
                "{multi_match: {query: 'a'}}",
                "{terms: {city: {index: 'customers', id: '1', path: 'email'}}}",
            ]
            .iter()
            .all(|q| !ok(q)),
        "data rules: Elasticsearch – excluded fields, their copies and queries over unnamed fields are refused",
    );
}

/// `ClickHouse` and `SQLite` (ADR 0052): text the scanner could misread as code is refused, not parsed.
fn clickhouse_sqlite_dialects(c: &mut Checks) {
    let (ch, lite) = (DatabaseEngine::Clickhouse, DatabaseEngine::Sqlite);
    c.expect(
        read_only::check_select("SELECT `plan`, count() FROM analytics.page_views GROUP BY plan", ch).is_ok()
            && read_only::check("SELECT $$'$$; INSERT INTO t VALUES (1); SELECT '", ch).is_err()
            && read_only::check("SELECT 1 INTO OUTFILE 'x.csv'", ch).is_err()
            && read_only::check("INSERT INTO t VALUES (1)", ch).is_err()
            // external table functions (SSRF / files on the DB server) – readonly=2 still allows them (2026-12-22)
            && read_only::check("SELECT * FROM url('http://x/', 'TSV', 'a String')", ch).is_err()
            && read_only::check("SELECT * FROM file('/etc/passwd', 'LineAsString')", ch).is_err()
            // a quoted name is a call too, families by prefix (security re-check 2026-12-22)
            && read_only::check("SELECT * FROM `url`('http://x/', 'TSV', 'a String')", ch).is_err()
            && read_only::check("SELECT * FROM icebergS3('https://x')", ch).is_err()
            && read_only::check_select("SELECT URLHierarchy(url), count() FROM analytics.hits GROUP BY 1", ch).is_ok()
            && read_only::check_select("SELECT url, count() FROM analytics.hits GROUP BY url", ch).is_ok(),
        "clickhouse: heredocs, INTO OUTFILE, writes and external table functions (quoted names too) refused",
    );
    c.expect(
        read_only::check_select("SELECT \"name\", `type` FROM main.items", lite).is_ok()
            && read_only::check("SELECT [x'] ; DELETE FROM t; --']", lite).is_err()
            && read_only::check("SELECT 'a\n.shell rm -rf ~'", lite).is_err()
            && read_only::check("PRAGMA journal_mode = DELETE", lite).is_err()
            && read_only::check("ATTACH DATABASE 'x.db' AS x", lite).is_err(),
        "sqlite: [identifiers], dot-command lines, PRAGMA and ATTACH refused",
    );
    let probe = crate::sqlite::ServerProbe::parse;
    c.expect(
        probe("sqlite3=3.45.1 2024-01-30 16:01:20 e876e51a0ed5c5b3126f52e532044363a014bc594cfefa87ffb5b82257ccalt1\nshell=yes\n")
            .usable()
            && probe("sqlite3=3.37.0 2021-11-27\nshell=yes").usable()
            && !probe("sqlite3=3.31.1 2020-01-27\nshell=yes").usable()
            && !probe("sqlite3=3.9.2\nshell=yes").usable()
            && !probe("shell=yes\n").usable()
            && !probe("sqlite3=3.45.1\n").usable()
            && !probe("This service allows sftp connections only.\n").usable()
            && !probe("sqlite3=sqlite3: error while loading shared libraries\nshell=yes").usable()
            && !probe("sqlite3=4\nshell=yes").usable(),
        "sqlite: auto reads on the server only with sqlite3 3.37 or newer and a shell",
    );
}

/// `MariaDB` is checked, quoted and completed like `MySQL` (ADR 0051) – the read-only rules may not loosen for it.
fn mariadb_dialect(c: &mut Checks) {
    let maria = DatabaseEngine::Mariadb;
    c.expect(
        read_only::check_select("SELECT `plan` FROM shop.subscriptions", maria).is_ok()
            && read_only::check("DELETE FROM shop.subscriptions", maria).is_err()
            && read_only::check("SELECT 'a\\' ; DELETE FROM t; '", maria).is_err()
            && crate::quote::identifier("a`b", maria) == crate::quote::identifier("a`b", MYSQL),
        "mariadb: MySQL read-only rules and quoting",
    );
}

/// "Format" in the Query tab: whitespace and reserved words only – the result passes the same checks, a change that
/// would alter the SQL is refused.
fn pretty_sql(c: &mut Checks) {
    let one_liner = "select plan, count(*) as n from shop.subscriptions where cancelled_at >= '2026-01-01' and plan <> 'basic' group by plan order by n desc";
    let formatted = crate::pretty::format(one_liner, MYSQL);
    c.expect(
        formatted.as_deref()
            == Ok("SELECT\n    plan,\n    COUNT(*) AS n\nFROM\n    shop.subscriptions\nWHERE\n    cancelled_at >= '2026-01-01'\n    AND plan <> 'basic'\nGROUP BY\n    plan\nORDER BY\n    n DESC")
            && formatted
                .as_deref()
                .is_ok_and(|f| read_only::check_select(f, MYSQL).is_ok() && read_only::check_select(one_liner, MYSQL).is_ok()),
        "format: clause keywords on their own lines, content indented, the read-only check still passes",
    );
    c.expect(
        crate::pretty::format("SELECT 'a ; -- b', N'x', $1::int FROM user", PG).is_ok_and(|f| {
            f.contains("'a ; -- b'") && f.contains("N'x'") && f.contains("$1::int") && f.ends_with("FROM\n    user")
        }) && !matches!(crate::pretty::format("SELECT 1 = - -1", MYSQL), Ok(f) if f.contains("--")),
        "format: strings, prefixes, placeholders and table names stay; never creates a comment",
    );
}

/// The Query tab's database for a remote MCP query tool with only an SQL argument (ADR 0036): table names after FROM /
/// JOIN of that database get its prefix – nothing else (strings, CTEs, subqueries, EXTRACT(… FROM …)).
fn qualify_tables(c: &mut Checks) {
    let tables = vec!["contracts".to_owned(), "leads".to_owned()];
    let q = |sql: &str| crate::qualify::tables(sql, "shop_dev", &tables, MYSQL);
    c.expect(
        q("SELECT * FROM contracts c JOIN leads l ON l.id = c.lead_id")
            == "SELECT * FROM `shop_dev`.contracts c JOIN `shop_dev`.leads l ON l.id = c.lead_id",
        "qualify: FROM and JOIN tables of the chosen database",
    );
    c.expect(
        q("WITH contracts AS (SELECT 1) SELECT 'from leads', EXTRACT(YEAR FROM leads) FROM contracts, x.leads")
            == "WITH contracts AS (SELECT 1) SELECT 'from leads', EXTRACT(YEAR FROM leads) FROM contracts, x.leads",
        "qualify: CTE names, strings, EXTRACT and qualified names stay",
    );
    c.expect(
        crate::qualify::tables("SELECT * FROM contracts", "db", &tables, PG) == "SELECT * FROM contracts",
        "qualify: PostgreSQL unchanged",
    );
}

/// Warnings of the `mariadb` client must not hide the real error (Linux, seen with the test environment).
fn client_noise(c: &mut Checks) {
    use crate::client::{UnknownName, unknown_name};
    let cases: [(DatabaseEngine, &str, Option<UnknownName>); 12] = [
        (
            MYSQL,
            "ERROR 1146 (42S02) at line 1: Table 'shop.orders_old' doesn't exist",
            Some(UnknownName::Table("orders_old".into())),
        ),
        (
            MYSQL,
            "ERROR 1054 (42S22) at line 1: Unknown column 'o.legacy_flag' in 'where clause'",
            Some(UnknownName::Column("legacy_flag".into())),
        ),
        (
            DatabaseEngine::Mariadb,
            "ERROR 1054 (42S22): Unknown column 'status' in 'field list'",
            Some(UnknownName::Column("status".into())),
        ),
        (
            PG,
            "ERROR:  relation \"public.orders_old\" does not exist\nLINE 1: SELECT",
            Some(UnknownName::Table("orders_old".into())),
        ),
        (
            PG,
            "ERROR:  column \"legacy_flag\" does not exist",
            Some(UnknownName::Column("legacy_flag".into())),
        ),
        (
            PG,
            "ERROR:  column o.legacy_flag does not exist",
            Some(UnknownName::Column("legacy_flag".into())),
        ),
        (
            DatabaseEngine::Clickhouse,
            "Code: 60. DB::Exception: Table shop.orders_old does not exist. (UNKNOWN_TABLE)",
            Some(UnknownName::Table("orders_old".into())),
        ),
        (
            DatabaseEngine::Clickhouse,
            "Code: 47. DB::Exception: Unknown expression identifier `legacy_flag` in scope",
            Some(UnknownName::Column("legacy_flag".into())),
        ),
        (
            DatabaseEngine::Sqlite,
            "Parse error: no such column: o.legacy_flag",
            Some(UnknownName::Column("legacy_flag".into())),
        ),
        (
            DatabaseEngine::Sqlite,
            "Error: no such table: orders_old",
            Some(UnknownName::Table("orders_old".into())),
        ),
        (MYSQL, "ERROR 1064 (42000): You have an error in your SQL syntax", None),
        (PG, "FATAL:  role \"bob\" does not exist", None),
    ];
    for (engine, error, expected) in cases {
        c.expect(
            unknown_name(engine, error) == expected,
            &format!("client: unknown name in {error:?}"),
        );
    }
    let stderr = "WARNING: option --ssl-verify-server-cert is disabled, because of an insecure passwordless login.\n\
                  ERROR 1045 (28000): Access denied for user 'dev'@'localhost' (using password: NO)\n";
    c.expect(
        crate::client::client_error(stderr)
            == "ERROR 1045 (28000): Access denied for user 'dev'@'localhost' (using password: NO)",
        "client: MariaDB ssl-verify warning dropped, error kept",
    );
    c.expect(
        crate::client::client_error(
            "mysql: Deprecated program name. It will be removed in a future release, use '/usr/bin/mariadb' instead\n",
        )
        .is_empty(),
        "client: MariaDB program name warning dropped",
    );
    c.expect(
        crate::client::client_error("WARNING: something else\nERROR 2003") == "WARNING: something else\nERROR 2003",
        "client: other warnings stay",
    );
    c.expect(
        crate::client::undo_text_mode("id\tcity\r\n1\tK\u{f6}ln\r\n") == "id\tcity\n1\tK\u{f6}ln\n"
            && crate::client::undo_text_mode("a\r\r\n") == "a\r\n",
        "client: Windows text mode line ends undone, a value's own CR stays",
    );
}

#[allow(clippy::unnecessary_wraps)] // a non-NULL cell of an expected row
fn s(v: &str) -> Option<String> {
    Some(v.to_owned())
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_owned()).collect()
}

/// Location of `needle` in UTF-16 units.
fn utf16_find(text: &str, needle: &str) -> usize {
    text.find(needle).map_or(0, |i| text[..i].encode_utf16().count())
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Data tab (ADR 0027).
fn data_queries(c: &mut Checks) {
    let my = TableRef::new(MYSQL, "shop", "order`s");
    let mut q = TableQuery::new(my.clone());
    c.expect(
        q.select() == "SELECT * FROM `shop`.`order``s` LIMIT 100",
        "data: default select with 100 rows, backtick doubled",
    );
    q.filter = "id IN (10, 20, 33, 45)".into();
    q.order = vec![SortKey::desc("created at")];
    q.offset = 200;
    c.expect(
        q.select()
            == "SELECT * FROM `shop`.`order``s` WHERE id IN (10, 20, 33, 45) ORDER BY `created at` DESC LIMIT 100 OFFSET 200",
        "data: filter, order, offset",
    );
    c.expect(
        q.count() == "SELECT COUNT(*) FROM `shop`.`order``s` WHERE id IN (10, 20, 33, 45)",
        "data: count with filter",
    );
    let mut multi = TableQuery::new(my.clone());
    multi.filter = "a > 1".into();
    multi.order = vec![SortKey::asc("b"), SortKey::desc("c")];
    multi.limit = 50;
    multi.offset = 100;
    multi.columns = Some(strings(&["b", "c"]));
    c.expect(
        multi.select()
            == "SELECT `b`, `c` FROM `shop`.`order``s` WHERE a > 1 ORDER BY `b`, `c` DESC LIMIT 50 OFFSET 100"
            && multi.script()
                == "SELECT `b`, `c`\nFROM `shop`.`order``s`\nWHERE a > 1\nORDER BY `b`, `c` DESC\nLIMIT 50 OFFSET 100;",
        "data: several sort columns, explicit columns, readable script for Open in Query",
    );
    multi.columns = None;
    multi.order = Vec::new();
    multi.filter = String::new();
    multi.offset = 0;
    c.expect(
        multi.script() == "SELECT *\nFROM `shop`.`order``s`\nLIMIT 50;",
        "data: plain script without WHERE (PostgreSQL has no WHERE 1)",
    );
    let asc = TableQuery::toggled(&[], "a", false);
    let desc = TableQuery::toggled(&asc, "a", false);
    let off = TableQuery::toggled(&desc, "a", false);
    let added = TableQuery::toggled(&[SortKey::asc("a")], "b", true);
    let added_desc = TableQuery::toggled(&added, "b", true);
    let order = TableQuery::toggled(&added_desc, "b", true);
    c.expect(
        asc == [SortKey::asc("a")]
            && desc == [SortKey::desc("a")]
            && off.is_empty()
            && added == [SortKey::asc("a"), SortKey::asc("b")]
            && added_desc.last().is_some_and(|k| k.descending)
            && order == [SortKey::asc("a")]
            && TableQuery::toggled(&added, "c", false) == [SortKey::asc("c")],
        "data: header click ascending → descending → off, ⇧-click adds / flips / removes",
    );
    q.limit = 0;
    c.expect(q.select().ends_with("LIMIT 1 OFFSET 200"), "data: limit at least 1");
    q.limit = 10_000_000;
    c.expect(q.select().contains("LIMIT 100000"), "data: limit capped");
    let pg = TableRef::new(PG, "reporting.public", "my\"table");
    c.expect(
        pg.database.as_deref() == Some("reporting")
            && pg.schema == "public"
            && pg.qualified() == "\"public\".\"my\"\"table\"",
        "data: PostgreSQL database.schema split, double quote doubled",
    );
    c.expect(
        my.connection_database() == "shop" && pg.connection_database() == "reporting",
        "data: connects to the table's database (MySQL schema, PostgreSQL database)",
    );
    c.expect(
        TableQuery::new(pg.clone()).select() == "SELECT * FROM \"public\".\"my\"\"table\" LIMIT 100",
        "data: PostgreSQL select",
    );

    let refused = |filter: &str| {
        let mut query = TableQuery::new(my.clone());
        filter.clone_into(&mut query.filter);
        query.checked(&query.select()).is_err()
    };
    c.expect(
        refused("1=1; DROP TABLE x")
            && refused("1=1; UPDATE x SET a=1")
            && refused("1=1 INTO OUTFILE '/tmp/x'")
            && refused("name = 'a\\' OR 1=1 -- '"),
        "data: write statements, second statement, backslash before quote refused",
    );
    c.expect(
        !refused("id IN (10, 20, 33, 45)")
            && !refused("name LIKE 'Max%' AND created_at > '2026-11-01'")
            && !refused("note = 'a; b'"),
        "data: normal filters pass (also ; inside a string)",
    );

    c.expect(
        quote::value("42").as_deref() == Some("42")
            && quote::value("-1.5").as_deref() == Some("-1.5")
            && quote::value("O'Brien").as_deref() == Some("'O''Brien'")
            && quote::value("a\\b").is_none()
            && quote::value("x\ny").is_none()
            && quote::value("12abc").as_deref() == Some("'12abc'"),
        "data: quick filter values (numbers, quotes doubled, backslash/control chars refused)",
    );

    let tsv = "id\tname\tnote\n1\tA\\tB\tNULL\n2\tline\\nbreak\tback\\\\slash\n";
    let parsed = TabularResult::parse(tsv, true);
    c.expect(
        parsed.columns == strings(&["id", "name", "note"])
            && parsed.rows.len() == 2
            && parsed.rows[0] == vec![s("1"), s("A\tB"), None]
            && parsed.rows[1] == vec![s("2"), s("line\nbreak"), s("back\\slash")],
        "data: mysql batch output unescaped, NULL → nil",
    );
    c.expect(
        TabularResult::parse("(no rows)", true).columns.is_empty(),
        "data: no rows",
    );

    let structure = TableStructure::parse_text(
        "c\tt\tn\td\te\tm\nid\tint\tNO\tNULL\tauto_increment\t\nemail\tvarchar(200)\tYES\tNULL\t\tLogin\nshop_id\tint\tNO\t0\t\t\n",
        "n\tk\tc\tt\nPRIMARY\tPRIMARY\tid\tBTREE\nmail\tUNIQUE\temail\tBTREE\nidx_shop\tINDEX\tshop_id\tBTREE\nidx_shop\tINDEX\tid\tBTREE\n",
        "a\tb\tc\td\te\nfk_shop\tshop_id\tshop\tshops\tid\n",
        true,
    );
    c.expect(
        structure.columns.iter().map(|c| c.key.as_str()).collect::<Vec<_>>() == ["PRI", "UNI", "MUL"]
            && structure.columns.get(1).is_some_and(|c| c.nullable)
            && structure.columns.first().is_some_and(|c| c.default_value.is_none())
            && structure
                .columns
                .get(2)
                .is_some_and(|c| c.default_value.as_deref() == Some("0")),
        "data: columns with key markers, null, default",
    );
    c.expect(
        structure.keys.len() == 3
            && structure.keys[2].columns == strings(&["shop_id", "id"])
            && structure
                .foreign_keys
                .first()
                .is_some_and(|f| f.referenced_table == "shop.shops"),
        "data: keys (multi-column) and foreign keys",
    );
    c.expect(
        TableStructure::columns_query(&TableRef::new(MYSQL, "a\\b", "t")).is_none()
            && TableStructure::columns_query(&TableRef::new(MYSQL, "o'k", "t")).is_some_and(|q| q.contains("'o''k'")),
        "data: structure query literals (quote doubled, backslash refused)",
    );
    c.expect(
        structure.keys_text()
            == "Keys:\nPRIMARY KEY (id)\nUNIQUE mail (email)\nINDEX idx_shop (shop_id, id)\n\
                Foreign keys:\nfk_shop (shop_id) → shop.shops (id)"
            && TableStructure::default().keys_text() == "Keys:\nnone\nForeign keys:\nnone",
        "data: keys and foreign keys as MCP describe_table text",
    );
    mcp_browse_table(c);
    structure_collations(c);
    data_query_tab(c);
}

/// MCP `browse_table`: table names like the catalog's, a sort order as text, the Data tab's `TableQuery` + check.
fn mcp_browse_table(c: &mut Checks) {
    let pg = TableRef::from_name(PG, "webstats.tracking.sessions");
    c.expect(
        pg.as_ref().is_some_and(|t| {
            t.database.as_deref() == Some("webstats") && t.schema == "tracking" && t.table == "sessions"
        }) && TableRef::from_name(MYSQL, "orders").is_none()
            && TableRef::from_name(MYSQL, "shop.").is_none(),
        "mcp: browse_table names (schema.table, PostgreSQL database.schema.table, no bare table)",
    );
    let order = table::parse_order("created_at DESC, `id`");
    c.expect(
        order
            .as_ref()
            .is_ok_and(|o| *o == vec![SortKey::desc("created_at"), SortKey::asc("id")])
            && table::parse_order("RAND()").is_err()
            && table::parse_order("id; DELETE FROM t").is_err()
            && table::parse_order("id,").is_err(),
        "mcp: browse_table order (columns + ASC/DESC only, no expressions)",
    );
    let Some(reference) = TableRef::from_name(MYSQL, "shop.orders") else {
        return c.expect(false, "mcp: browse_table statement");
    };
    let mut query = TableQuery::new(reference);
    query.filter = "status = 'paid'".into();
    query.order = order.unwrap_or_default();
    query.limit = 20;
    c.expect(
        query.checked(&query.select()).as_deref()
            == Ok("SELECT * FROM `shop`.`orders` WHERE status = 'paid' ORDER BY `created_at` DESC, `id` LIMIT 20"),
        "mcp: browse_table statement built by TableQuery and checked",
    );
    query.filter = "1=1; DELETE FROM shop.orders".into();
    c.expect(
        query.checked(&query.select()).is_err(),
        "mcp: browse_table filter with a second statement refused",
    );
}

/// Column collations in the Structure pane and the schema overview – mixed collations break MySQL joins.
fn structure_collations(c: &mut Checks) {
    let info = TableInfo::parse(&TabularResult::parse(
        "n\tt\te\tr\td\ti\tf\ta\tc\trf\tct\tut\tcm\n\
         orders\tBASE TABLE\tInnoDB\t5000\t1589248\t360448\t0\t5001\tutf8mb4_0900_ai_ci\tDynamic\t2026-01-02 10:00:00\tNULL\t\n",
        true,
    ));
    let structure = TableStructure::parse_text(
        "c\tt\tn\td\te\tm\tl\nid\tint\tNO\tNULL\t\t\tNULL\nname\tvarchar(50)\tYES\tNULL\t\t\tutf8mb4_0900_ai_ci\n\
         code\tvarchar(10)\tYES\tNULL\t\t\tlatin1_swedish_ci\n",
        "n\tk\tc\tt\n",
        "a\tb\tc\td\te\n",
        true,
    )
    .with_table(info.into_iter().next(), MYSQL);
    let differs: Vec<bool> = structure
        .columns
        .iter()
        .map(|col| structure.collation_differs(col))
        .collect();
    c.expect(
        structure.columns.first().is_some_and(|col| col.collation.is_none())
            && differs == [false, false, true]
            && structure
                .table
                .as_ref()
                .is_some_and(|t| t.engine.as_deref() == Some("InnoDB") && t.rows == Some(5000)),
        "data: column collations, differing from the table's default",
    );
    let pg = TableStructure::parse_text(
        "c\tt\tn\td\te\tm\tl\nname\ttext\tYES\t\t\t\tdefault\nkey\ttext\tYES\t\t\t\tC\n",
        "",
        "",
        false,
    )
    .with_table(None, PG);
    c.expect(
        pg.columns
            .iter()
            .map(|col| pg.collation_differs(col))
            .collect::<Vec<_>>()
            == [false, true],
        "data: PostgreSQL collations differ from \"default\"",
    );
    let overview = SchemaOverview::parse(
        &TabularResult::parse("a\tb\nutf8mb4\tutf8mb4_0900_ai_ci\n", true),
        &TabularResult::parse(
            "n\tt\te\tr\td\ti\tf\ta\tc\trf\tct\tut\tcm\nv\tVIEW\tNULL\tNULL\tNULL\tNULL\tNULL\tNULL\tNULL\tNULL\tNULL\tNULL\tVIEW\n",
            true,
        ),
        &TabularResult::parse("t\tc\tl\norders\tcode\tlatin1_swedish_ci\n", true),
        false,
    );
    c.expect(
        overview.collation.as_deref() == Some("utf8mb4_0900_ai_ci")
            && overview.tables.first().is_some_and(|t| t.view && t.comment.is_empty())
            && overview
                .collation_uses()
                .first()
                .is_some_and(|u| u.collation == "latin1_swedish_ci" && u.columns == 1),
        "data: schema overview (views, collations in use)",
    );
    c.expect(
        TableInfo::query(MYSQL, "o'k", Some("t"))
            .is_some_and(|q| q.contains("'o''k'") && q.contains("TABLE_NAME = 't'"))
            && SchemaOverview::collations_query(PG, "a\\b").is_none(),
        "data: schema overview query literals",
    );
}

/// SET @variables put into the query; WITH queries pass the SELECT check.
fn variables_cases(c: &mut Checks) {
    let script = "SET @PRODUCT = 'PRO';\nSET @REGION = '5222' COLLATE utf8mb4_general_ci;\nSET @DATE_FROM = '2020-01-01', @n := 10;\n\
                  -- comment; with semicolon\nSELECT product, '@PRODUCT' AS literal FROM audit\n\
                  WHERE product = @PRODUCT AND region = @region AND d = @DATE_FROM\nLIMIT @n;\nSELECT 1";
    let cursor = utf16_find(script, "WHERE");
    let prepared = variables::prepare(script, Utf16Range::default(), cursor, MYSQL);
    let value = match prepared {
        Ok(value) => value,
        Err(rejection) => return c.expect(false, &format!("variables: prepare ({rejection})")),
    };
    c.expect(
        value.statement.ends_with(
            "WHERE product = 'PRO' AND region = ('5222' COLLATE utf8mb4_general_ci) AND d = '2020-01-01'\nLIMIT 10",
        ) && value.statement.contains("'@PRODUCT' AS literal")
            && value.variables.iter().map(|v| v.name.as_str()).collect::<Vec<_>>()
                == ["@product", "@region", "@date_from", "@n"],
        "variables: SET values put in (literal as is, expression in parentheses, case-insensitive, not inside strings)",
    );
    match read_only::check_select(&value.statement, MYSQL) {
        Ok(checked) => {
            c.expect(
                !checked.contains('@') || checked.contains("'@PRODUCT'"),
                "variables: result passes the SELECT check",
            );
        }
        Err(_) => c.expect(false, "variables: result passes the SELECT check"),
    }
    let refused = |text: &str, cursor: Option<usize>, selection: Utf16Range| {
        variables::prepare(text, selection, cursor.unwrap_or_else(|| utf16_len(text)), MYSQL).is_err()
    };
    let none = Utf16Range::default();
    c.expect(
        refused("SELECT @missing", None, none)
            && refused("SET NAMES utf8;\nSELECT 1", None, none)
            && refused("SET @a = 1;", Some(3), none)
            && refused("SET @a = 1;\nSELECT 1;\nSELECT 2", None, Utf16Range::new(0, 25)),
        "variables: unknown variable, SET other than @var, cursor on SET, two queries in a selection refused",
    );
    let script_of = |text: &str, engine| {
        variables::prepare_script(text, engine)
            .map(|s| s.trim().to_owned())
            .map_err(|r| r.message)
    };
    c.expect(
        script_of("SET @d = '2026-01-01';\nSELECT * FROM t WHERE d >= @d;", MYSQL).as_deref()
            == Ok("SELECT * FROM t WHERE d >= '2026-01-01'")
            && script_of("SELECT @x; DELETE FROM t", MYSQL).as_deref() == Ok("SELECT @x; DELETE FROM t")
            && script_of("SET @a = 1; SELECT @a; SELECT 2", MYSQL).is_err()
            && script_of("SET @a = 1; DELETE FROM t WHERE id = @a", MYSQL)
                .is_ok_and(|s| read_only::check(&s, MYSQL).is_err())
            && script_of("SET search_path = x; SELECT 1", PG).is_err(),
        "variables: MCP query scripts – SET values put in, no SET unchanged, one query only, check still refuses writes",
    );
    match variables::prepare("SET @a = 2; SET @b = @a * 3;\nSELECT @b, @@version", none, 40, MYSQL) {
        Ok(chained) => c.expect(
            chained.statement == "SELECT ((2) * 3), @@version" || chained.statement == "SELECT (2 * 3), @@version",
            &format!(
                "variables: a variable used in a later SET, system variables untouched ({})",
                chained.statement
            ),
        ),
        Err(_) => c.expect(false, "variables: chained"),
    }
    // a SET value cannot break out: ";" ends the SET (outside strings), parentheses must balance, strings stay strings
    let safe = variables::prepare("SET @x = '1; DROP TABLE t';\nSELECT @x", none, 35, MYSQL);
    c.expect(
        refused("SET @x = 1);\nSELECT @x", None, none)
            && refused("SET @x = (1;\nSELECT @x", None, none)
            && safe.ok().map(|p| p.statement).as_deref() == Some("SELECT '1; DROP TABLE t'"),
        "variables: values cannot break out of their place",
    );
    let with = "WITH monthly AS (\n  SELECT DATE_FORMAT(created_at, '%Y-%m') AS month, COUNT(*) AS n FROM orders GROUP BY month\n)\n\
                SELECT * FROM monthly ORDER BY month";
    c.expect(
        read_only::check_select(with, MYSQL).is_ok()
            && read_only::check_select(
                "WITH RECURSIVE n AS (SELECT 1 AS i UNION ALL SELECT i + 1 FROM n WHERE i < 5) SELECT * FROM n",
                PG,
            )
            .is_ok(),
        "variables: WITH … SELECT (also RECURSIVE) passes",
    );
    c.expect(
        lexer::statements("-- a\nSET @a=1; ;  SELECT 1 ; -- end", MYSQL).len() == 2,
        "variables: statement list skips empty parts",
    );
    // found while porting to Rust (2026-11-21): grapheme scanning let a combining mark hide a quote; NBSP crashed SET
    c.expect(
        read_only::check("SELECT '\u{301}' ; DELETE FROM t; '", MYSQL).is_err()
            && read_only::check("SELECT 1 ;\u{301} DELETE FROM t", MYSQL).is_err(),
        "read-only: combining mark after a quote or semicolon does not hide a second statement",
    );
    // found in the 2026-12-22 security check: PostgreSQL reads every non-ASCII byte as an identifier / dollar-quote
    // tag character, so $€$…$€$ is a string there; the scanner must not read it as code and let a `;` through
    c.expect(
        read_only::check(
            "SELECT $\u{20ac}$ ' $\u{20ac}$ AS x; COMMIT; BEGIN; INSERT INTO t VALUES (1); COMMIT; --'",
            PG,
        )
        .is_err()
            && read_only::check("SELECT 1 AS \u{20ac}$$ ; COMMIT; INSERT INTO t VALUES (1); $$", PG).is_err()
            && read_only::check("SELECT $\u{20ac}$a;b$\u{20ac}$ AS v", PG).is_ok(),
        "read-only: a dollar-quote tag with a non-ASCII character does not hide a second statement (PostgreSQL)",
    );
    // the Query tab outlines what ran: the SET statements used and the query (UTF-16, trimmed), nothing else
    let ran = "SELECT 0;\nSET @a = 1;\n  SELECT @a ;\nSELECT 2";
    let ranges = variables::prepare(ran, none, utf16_find(ran, "@a ;"), MYSQL).map(|p| p.ranges);
    c.expect(
        ranges.as_deref()
            == Ok(&[
                Utf16Range::new(utf16_find(ran, "SET"), 10),
                Utf16Range::new(utf16_find(ran, "SELECT @a"), 9),
            ][..])
            && variables::prepare("SELECT 1;\nSELECT 2", Utf16Range::new(10, 8), 10, MYSQL)
                .map(|p| p.ranges)
                .as_deref()
                == Ok(&[Utf16Range::new(10, 8)][..]),
        "variables: ranges of what ran (SETs used + query; a selection gives the statement inside it)",
    );
    let _ = variables::prepare("SET\u{00A0}@a = 1;\nSELECT @a", none, 20, MYSQL);
    c.expect(true, "variables: other whitespace before the name does not crash"); // reaching this line is the check
}

/// Column search, index markers, function help.
fn structure_and_functions(c: &mut Checks) {
    let structure = TableStructure {
        columns: vec![
            Column::new("id", "int", false, ""),
            Column::new("shop_id", "int", false, "Shop"),
            Column::new("created_at", "datetime", true, ""),
            Column::new("email", "varchar(200)", true, "Customer login"),
        ],
        keys: vec![
            Key::new("PRIMARY", "PRIMARY", &["id"], "BTREE"),
            Key::new("idx_shop_created", "INDEX", &["shop_id", "created_at"], "BTREE"),
            Key::new("uq_email", "UNIQUE", &["email"], "BTREE"),
        ],
        foreign_keys: vec![ForeignKey {
            name: "fk_shop".into(),
            columns: strings(&["shop_id"]),
            referenced_table: "shop.shops".into(),
            referenced_columns: strings(&["id"]),
        }],
        ..Default::default()
    };
    let found = structure.filtered("CREAT");
    let names = |s: &TableStructure| s.columns.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    c.expect(
        names(&found) == ["created_at"]
            && found.keys.iter().map(|k| k.name.as_str()).collect::<Vec<_>>() == ["idx_shop_created"]
            && found.foreign_keys.is_empty()
            && names(&structure.filtered("login")) == ["email"]
            && structure.filtered("varchar").columns.len() == 1
            && structure.filtered(" ").columns.len() == 4,
        "structure: column search (name, type, comment) with its keys",
    );
    let marks = structure.column_marks();
    let mark = |name: &str| marks.get(name).cloned().unwrap_or_default();
    c.expect(
        mark("id").primary
            && mark("email").unique
            && mark("shop_id").indexed
            && mark("shop_id").foreign_key.as_deref() == Some("shop.shops (id)")
            && mark("created_at").in_index
            && marks.get("created_at").is_some_and(|m| !m.indexed)
            && mark("created_at").notes == ["Index idx_shop_created (column 2 of 2)"],
        "structure: index markers per column (primary, unique, first / later index column, foreign key)",
    );
    let fulltext = TableStructure {
        columns: Vec::new(),
        keys: vec![
            Key::new("ft", "INDEX", &["body"], "FULLTEXT"),
            Key::new("sp", "INDEX", &["loc"], "SPATIAL"),
        ],
        ..Default::default()
    };
    let ft_marks = fulltext.column_marks();
    c.expect(
        fulltext.keys.iter().map(Key::display_kind).collect::<Vec<_>>() == ["FULLTEXT", "SPATIAL"]
            && ft_marks.get("body").is_some_and(|m| m.fulltext && !m.indexed)
            && ft_marks.get("loc").is_some_and(|m| m.spatial),
        "structure: FULLTEXT / SPATIAL indexes recognized (own colors)",
    );
    let indexed = [index_use::IndexedTable {
        name: "orders",
        alias: None,
        structure: &structure,
        rows: Some(5000),
    }];
    let found = |text: &str| -> Vec<index_use::HintKind> {
        index_use::hints(text, MYSQL, &indexed, true)
            .iter()
            .map(|h| h.kind)
            .collect()
    };
    c.expect(
        found("email = 'a' AND id IN (1, 2)").is_empty()
            && found("shop_id = 1 AND created_at > '2026-11-01'").is_empty()
            && found("created_at > '2026-11-01'") == [index_use::HintKind::LaterIndexColumn]
            && found("LOWER(email) = 'a'") == [index_use::HintKind::Function]
            && found("email LIKE '%@example.com'") == [index_use::HintKind::LeadingWildcard]
            && index_use::hints("email = 'a'", DatabaseEngine::Clickhouse, &indexed, true).is_empty(),
        "structure: index hints – later index column alone, function call, leading wildcard; ClickHouse none",
    );
    let typo = index_use::hints(
        "emial = 'a' AND id = @x AND created_at > CURRENT_DATE",
        MYSQL,
        &indexed,
        true,
    );
    c.expect(
        typo.iter().filter(|h| h.kind.is_error()).count() == 1
            && typo[0].kind == index_use::HintKind::UnknownColumn
            && typo[0].kind.is_error()
            && typo[0].message.ends_with("Did you mean email?"),
        "structure: unknown column in a filter is an error with a typo hint; variables and SQL words are no columns",
    );
    c.expect(
        binary::display("D9EADF256E1F450A90DCD04D4F5DA14B") == "d9eadf25-6e1f-450a-90dc-d04d4f5da14b"
            && binary::display("0A0B") == "0x0a0b"
            && binary::display("\\x0a0b") == "0x0a0b"
            && binary::display("") == "0x"
            && binary::literal("d9eadf25-6e1f-450a-90dc-d04d4f5da14b").as_deref()
                == Some("0xd9eadf256e1f450a90dcd04d4f5da14b")
            && binary::literal("0x0a0b").as_deref() == Some("0x0a0b")
            && binary::literal("hello").is_none()
            && binary::literal("0xabc").is_none(),
        "binary: 16 bytes as UUID, others 0x…, back to a hex literal",
    );
    let bin_query = TableQuery::new(TableRef::new(MYSQL, "sso", "users"))
        .with_binary(BTreeSet::from(["uuid".to_owned()]), strings(&["id", "uuid"]));
    let pg_query = TableQuery::new(TableRef::new(PG, "db.public", "t"))
        .with_binary(BTreeSet::from(["b".to_owned()]), strings(&["a", "b"]));
    c.expect(
        bin_query.select() == "SELECT `id`, HEX(`uuid`) AS `uuid` FROM `sso`.`users` LIMIT 100"
            && pg_query.select() == "SELECT * FROM \"public\".\"t\" LIMIT 100",
        "binary: MySQL selects HEX(col), PostgreSQL bytea as it is",
    );
    let mut history: Vec<String> = Vec::new();
    let filters: Vec<String> = ["a = 1", "b = 2", "a = 1"]
        .iter()
        .map(|f| (*f).to_owned())
        .chain((1..=12).map(|n| format!("n = {n}")))
        .collect();
    for filter in &filters {
        history = grid::remembered(filter, &history);
    }
    c.expect(
        history.len() == 10
            && history.first().map(String::as_str) == Some("n = 12")
            && history.iter().collect::<HashSet<_>>().len() == 10
            && grid::remembered("b = 2", &strings(&["a", "b = 2", "c"])) == strings(&["b = 2", "a", "c"]),
        "filters: history newest first, no duplicates, 10 at most",
    );
    c.expect(
        grid::short_type("enum('S','M','L')") == "enum(3)"
            && grid::short_type("set('a,b','c')") == "set(2)"
            && grid::short_type("varchar(50)") == "varchar(50)",
        "structure: enum/set types shortened in the column list",
    );

    let hint = |text: &str, engine: DatabaseEngine| -> Option<String> {
        let cursor = utf16_find(text, "|");
        let clean = text.replace('|', "");
        functions::hint(&clean, cursor, engine).map(|h| {
            format!(
                "{}:{}",
                h.entry.name,
                h.argument.map_or_else(|| "-".to_owned(), |a| a.to_string())
            )
        })
    };
    let my_hint = |text: &str| hint(text, MYSQL);
    c.expect(
        my_hint("SELECT MAX(|id) FROM t").as_deref() == Some("MAX:0")
            && my_hint("SELECT ma|x(id)").as_deref() == Some("MAX:-")
            && my_hint("SELECT IFNULL(a, |b)").as_deref() == Some("IFNULL:1")
            && my_hint("SELECT ROUND(AVG(|x), 2)").as_deref() == Some("AVG:0")
            && my_hint("SELECT ROUND(AVG(x), |2)").as_deref() == Some("ROUND:1")
            && my_hint("SELECT CONCAT(a, ',', b, |c)").as_deref() == Some("CONCAT:2")
            && my_hint("SELECT COUNT(*) |FROM t").is_none()
            && my_hint("SELECT DATE_FORMAT(d, '%Y(', |x").as_deref() == Some("DATE_FORMAT:1"),
        "functions: call around the cursor, argument index (strings ignored)",
    );
    c.expect(
        hint("SELECT IFNULL(|a, b)", PG).is_none()
            && hint("SELECT STRING_AGG(|a, ',')", PG).as_deref() == Some("STRING_AGG:0")
            && my_hint("SELECT ceiling(|x)").as_deref() == Some("CEIL:0")
            && my_hint("SELECT my_udf(|x)").is_none(),
        "functions: per engine, aliases, unknown functions",
    );
    let ctx = Context {
        engine: MYSQL,
        tables: &[],
        context_tables: &[],
        default_schema: None,
        manual: false,
    };
    let items = completion::suggestions("SELECT ma", 9, &ctx)
        .map(|s| s.items)
        .unwrap_or_default();
    let function = items.iter().find(|i| i.kind == ItemKind::Function);
    c.expect(
        function.is_some_and(|f| f.text == "max(" && f.detail == "MAX(expr)"),
        "functions: offered by the completion with signature",
    );
    let unique: HashSet<String> = functions::ENTRIES
        .iter()
        .map(|e| format!("{}|{}", e.name, e.engines))
        .collect();
    c.expect(
        unique.len() == functions::ENTRIES.len(),
        "functions: no duplicate entries",
    );
}

/// Value viewer formats and export rendering.
fn value_and_export(c: &mut Checks) {
    let json = r#"{"b":1,"a":[1,2,{"x":"a,b:{c}\"q"}],"e":{},"f":[]}"#;
    c.expect(
        format::pretty_json(json).as_deref()
            == Some("{\n  \"b\": 1,\n  \"a\": [\n    1,\n    2,\n    {\n      \"x\": \"a,b:{c}\\\"q\"\n    }\n  ],\n  \"e\": {},\n  \"f\": []\n}"),
        "value: JSON formatted, key order and string contents kept",
    );
    c.expect(
        format::pretty_json("{broken").is_none()
            && format::pretty_json("42").is_none()
            && format::formats(json) == [ValueFormat::Json, ValueFormat::Text, ValueFormat::Hex]
            && format::formats("plain") == [ValueFormat::Text, ValueFormat::Hex],
        "value: JSON only for valid objects/arrays, formats offered",
    );
    c.expect(
        format::pretty_xml("<a><b x=\"1\">t</b></a>").is_some_and(|x| x.contains("\n    <b x=\"1\">t</b>"))
            && format::formats("<a>x</a>").first() == Some(&ValueFormat::Xml)
            && format::pretty_xml("<a>").is_none(),
        "value: XML formatted",
    );
    c.expect(
        format::hex_dump("AB\nü", format::DEFAULT_HEX_LIMIT)
            == "00000000  41 42 0a c3 bc                                    |AB...|",
        "value: hex dump of the UTF-8 bytes",
    );

    let result = TabularResult::new(
        strings(&["id", "name", "meta", "note"]),
        vec![
            vec![s("1"), s("a;b \"q\""), s("{\"n\":1}"), None],
            vec![s("2"), s("line\nbreak"), None, s("x|y")],
        ],
    );
    let kinds = [
        ColumnKind::Integer,
        ColumnKind::Text,
        ColumnKind::Json,
        ColumnKind::Text,
    ];
    let mut options = ExportOptions::default();
    let csv = export::render(&result, &[0, 1, 3], &kinds, &options, MYSQL);
    c.expect(
        csv == "id,name,note\n1,a;b \"q\",\n2,\"line\nbreak\",x|y\n"
            || csv == "id,name,note\n1,\"a;b \"\"q\"\"\",\n2,\"line\nbreak\",x|y\n",
        "export: CSV quoting, NULL empty, chosen columns",
    );
    options = ExportOptions::excel();
    options.null_text = "NULL".into();
    let excel = export::render(&result, &[0, 1], &kinds, &options, MYSQL);
    c.expect(
        excel == "id;name\r\n1;\"a;b \"\"q\"\"\"\r\n2;\"line\nbreak\"\r\n"
            && export::data(&excel, &options).starts_with(&[0xEF, 0xBB, 0xBF]),
        "export: Excel preset (semicolon, BOM, CRLF)",
    );
    options = ExportOptions {
        format: ExportFormat::Json,
        ..ExportOptions::default()
    };
    c.expect(
        export::render(&result, &[0, 2, 3], &kinds, &options, MYSQL)
            == "[\n  {\"id\": 1, \"meta\": {\"n\":1}, \"note\": null},\n  {\"id\": 2, \"meta\": null, \"note\": \"x|y\"}\n]\n",
        "export: JSON (numbers, JSON columns, null)",
    );
    options.format = ExportFormat::Sql;
    options.table_name = "shop.orders".into();
    options.rows_per_insert = 1;
    let sql = export::render(
        &TabularResult::new(
            strings(&["id", "t"]),
            vec![vec![s("1"), s("it's \\ x")], vec![s("2"), None]],
        ),
        &[0, 1],
        &[ColumnKind::Integer, ColumnKind::Text],
        &options,
        MYSQL,
    );
    c.expect(
        sql == "INSERT INTO `shop`.`orders` (`id`, `t`) VALUES\n  (1, 'it''s \\\\ x');\nINSERT INTO `shop`.`orders` (`id`, `t`) VALUES\n  (2, NULL);\n",
        "export: SQL INSERT per chunk, quotes doubled, MySQL backslash escaped",
    );
    options.format = ExportFormat::Markdown;
    c.expect(
        export::render(&result, &[0, 3], &kinds, &options, MYSQL)
            == "| id | note |\n| ---: | --- |\n| 1 |  |\n| 2 | x\\|y |\n",
        "export: Markdown (pipe escaped, numbers right)",
    );
    let ids = |r: &TabularResult| {
        r.rows
            .iter()
            .map(|row| row[0].clone().unwrap_or_default())
            .collect::<Vec<_>>()
    };
    c.expect(
        export::reordered(&result, &[1, 0]).is_some_and(|r| ids(&r) == ["2", "1"])
            && export::reordered(&result, &[0, 0]).is_none()
            && export::reordered(&result, &[0]).is_none()
            && export::reordered(&result, &[0, 2]).is_none(),
        "export: locally sorted rows in display order (a permutation of all rows only)",
    );
    let mut sorted = TabularResult::new(
        strings(&["v"]),
        vec![
            vec![s("a10")],
            vec![s("10")],
            vec![None],
            vec![s("B")],
            vec![s("a2")],
            vec![s("9")],
        ],
    );
    export::sort_rows(&mut sorted, 0, false);
    let values: Vec<String> = sorted
        .rows
        .iter()
        .map(|r| r[0].clone().unwrap_or_else(|| "NULL".into()))
        .collect();
    c.expect(
        values == ["NULL", "9", "10", "a2", "a10", "B"],
        &format!("export: all rows sorted like the grid – NULL first, numbers by value, natural text ({values:?})"),
    );
}

fn table(schema: &str, name: &str, rows: Option<i64>, columns: &[(&str, &str)]) -> CatalogTable {
    CatalogTable {
        schema: schema.into(),
        name: name.into(),
        comment: None,
        rows,
        view: None,
        columns: columns.iter().map(|(n, t)| CatalogColumn::new(n, t)).collect(),
    }
}

/// Autocompletion of tables and columns from the catalog.
fn completion_cases(c: &mut Checks) {
    let orders = table(
        "shop",
        "orders",
        Some(250),
        &[
            ("id", "int"),
            ("shop_id", "int"),
            ("created_at", "datetime"),
            ("order", "int"),
        ],
    );
    let shops = table("shop", "shops", Some(2), &[("id", "int"), ("name", "varchar(50)")]);
    let other = table("crm", "customers", None, &[("email", "varchar(200)")]);
    let tables = vec![orders.clone(), shops, other];
    let context = std::slice::from_ref(&orders);
    let texts = |text: &str, cursor: Option<usize>, ctx_tables: &[CatalogTable], manual: bool| -> Vec<String> {
        let ctx = Context {
            engine: MYSQL,
            tables: &tables,
            context_tables: ctx_tables,
            default_schema: Some("shop"),
            manual,
        };
        completion::suggestions(text, cursor.unwrap_or_else(|| utf16_len(text)), &ctx)
            .map(|s| s.items.into_iter().map(|i| i.text).collect())
            .unwrap_or_default()
    };
    let t = |text: &str| texts(text, None, &[], false);
    c.expect(
        t("SELECT * FROM sh") == ["shops", "shop"],
        "complete: table after FROM (default schema unqualified), then schema",
    );
    c.expect(
        t("SELECT * FROM cu") == ["crm.customers"],
        "complete: table of another schema qualified",
    );
    c.expect(
        texts(
            "SELECT o. FROM orders o JOIN shops s ON s.id = o.shop_id",
            Some(9),
            &[],
            false,
        ) == ["id", "shop_id", "created_at", "`order`"],
        "complete: alias. → its columns (keyword column quoted)",
    );
    c.expect(
        texts("SELECT s.na FROM orders o, shops s", Some(11), &[], false) == ["name"],
        "complete: alias from a comma list",
    );
    c.expect(
        t("SELECT * FROM orders WHERE cr") == ["created_at", "crm.customers", "crm", "cross"],
        "complete: columns of the FROM table first",
    );
    c.expect(
        texts("shop_", None, context, false) == ["shop_id"]
            && texts("sh", None, context, false).get(..3) == Some(&strings(&["shop_id", "shops", "shop"])[..]),
        "complete: filter uses the shown table's columns",
    );
    c.expect(
        t("SELECT * FROM crm.") == ["customers"]
            && texts("SELECT shop.orders.cr FROM shop.orders", Some(21), &[], false) == ["created_at"],
        "complete: schema. → tables, schema.table. → columns",
    );
    c.expect(
        t("SELECT 'or").is_empty()
            && t("SELECT 1 -- or").is_empty()
            && t("SELECT 12").is_empty()
            && t("SELECT ").is_empty(),
        "complete: nothing inside strings/comments, after numbers or without a prefix",
    );
    c.expect(
        texts("SELECT ", None, &[], true).len() == 5
            && t("SEL").contains(&"SELECT".to_owned())
            && t("wh").contains(&"where".to_owned()),
        "complete: manual trigger without prefix, keywords in the typed case",
    );
    c.expect(
        !t("SELECT * FROM orders WHERE id").contains(&"id".to_owned())
            && t("SELECT * FROM orders WHERE cre").first().map(String::as_str) == Some("created_at"),
        "complete: no item for a word that is already complete",
    );
}

/// Query tab, colors: column kinds, SQL tokens, statement under the cursor, SELECT-only check.
fn data_query_tab(c: &mut Checks) {
    use ColumnKind::{Binary, Bool, Date, Decimal, Enumeration, Integer, Json, Other, Text};
    use TokenKind::{Comment, Function, Identifier, Keyword, Number, QuotedIdentifier, Semicolon, String as Str};
    let types: [(&str, ColumnKind); 21] = [
        ("int(10) unsigned", Integer),
        ("bigint", Integer),
        ("integer", Integer),
        ("tinyint(1)", Bool),
        ("boolean", Bool),
        ("interval", Date),
        ("timestamp without time zone", Date),
        ("datetime(6)", Date),
        ("year", Date),
        ("decimal(10,2)", Decimal),
        ("double precision", Decimal),
        ("character varying(255)", Text),
        ("longtext", Text),
        ("uuid", Text),
        ("jsonb", Json),
        ("varbinary(16)", Binary),
        ("bytea", Binary),
        ("enum('a','b')", Enumeration),
        ("set('x')", Enumeration),
        ("integer[]", Other),
        ("point", Other),
    ];
    let wrong: Vec<&str> = types
        .iter()
        .filter(|(t, k)| ColumnKind::of_type(t) != Some(*k))
        .map(|(t, _)| *t)
        .collect();
    // the check name contains the mismatches as an array ("[]" when all match)
    let wrong_text = format!(
        "[{}]",
        wrong.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(", ")
    );
    c.expect(
        wrong.is_empty(),
        &format!("query: column kinds from declared types {wrong_text}"),
    );
    c.expect(
        ColumnKind::of_type("").is_none()
            && ColumnKind::infer([s("1"), None, s("-20")]) == Integer
            && ColumnKind::infer([s("1.5"), s("2")]) == Decimal
            && ColumnKind::infer([s("2026-11-20 10:00:00"), s("2026-01-01")]) == Date
            && ColumnKind::infer([s("{\"a\":1}"), s("[]")]) == Json
            && ColumnKind::infer([s("12"), s("abc")]) == Text
            && ColumnKind::infer([None, None]) == Text,
        "query: column kinds guessed from values",
    );

    let sql = "SELECT `id`, COUNT(*) AS n -- c\nFROM t WHERE x = 'a;b' AND y IN (1, 2.5e3) # m\n; select 2";
    let kinds: Vec<TokenKind> = lexer::tokens(sql, MYSQL).iter().map(|t| t.kind).collect();
    c.expect(
        kinds
            == [
                Keyword,
                QuotedIdentifier,
                Function,
                Keyword,
                Identifier,
                Comment,
                Keyword,
                Identifier,
                Keyword,
                Identifier,
                Str,
                Keyword,
                Identifier,
                Keyword,
                Number,
                Number,
                Comment,
                Semicolon,
                Keyword,
                Number,
            ],
        "query: mysql tokens (backticks, function, comments, string with ;)",
    );
    let pg_kinds: Vec<TokenKind> = lexer::tokens("select \"Name\", $$a;b$$, t.select from s.t -- x", PG)
        .iter()
        .map(|t| t.kind)
        .collect();
    c.expect(
        pg_kinds
            == [
                Keyword,
                QuotedIdentifier,
                Str,
                Identifier,
                Identifier,
                Keyword,
                Identifier,
                Identifier,
                Comment,
            ],
        "query: postgres tokens (double quotes = identifier, dollar quote, qualified names are no keywords)",
    );

    let script = "SELECT 1;\n\n-- second\nSELECT 'x;y'\nFROM t WHERE id IN (1, 2);\n";
    let u = utf16(script);
    let at = |location: usize| lexer::statement(script, location, MYSQL).map(|r| lexer::text_of(&u, r));
    let second = "-- second\nSELECT 'x;y'\nFROM t WHERE id IN (1, 2)";
    c.expect(
        at(3).as_deref() == Some("SELECT 1")
            && at(9).as_deref() == Some("SELECT 1")
            && at(utf16_find(script, "FROM")).as_deref() == Some(second)
            && at(u.len()).as_deref() == Some(second)
            && lexer::statement(" -- only\n", 2, MYSQL).is_none(),
        "query: statement under the cursor (after ; = the one before, ; in strings ignored, closing parenthesis kept)",
    );

    let allowed = |sql: &str, engine: DatabaseEngine| read_only::check_select(sql, engine).is_ok();
    c.expect(
        allowed("SELECT * FROM t WHERE id IN (10, 20, 33, 45)", MYSQL)
            && allowed("with x as (select 1) select * from x", MYSQL)
            && allowed(
                "SELECT REPLACE(name, 'a', 'b'), INSERT(name, 1, 2, 'x'), CONVERT(n USING utf8mb4) FROM t",
                MYSQL,
            )
            && allowed("SELECT 'update; delete' AS note, `update` FROM t", MYSQL)
            && allowed("select \"delete\" from t", PG),
        "query: SELECTs pass (functions, write words in strings or quoted identifiers)",
    );
    c.expect(
        !allowed("SHOW TABLES", MYSQL)
            && !allowed("EXPLAIN SELECT 1", MYSQL)
            && !allowed("DESCRIBE t", MYSQL)
            && !allowed("UPDATE t SET a = 1", MYSQL)
            && !allowed("SELECT 1; DROP TABLE t", MYSQL)
            && !allowed("WITH d AS (DELETE FROM t RETURNING *) SELECT * FROM d", PG)
            && !allowed("WITH x AS (SELECT 1) UPDATE t SET a = 1", MYSQL)
            && !allowed("SELECT * INTO @a FROM t", MYSQL)
            && !allowed("SELECT * FROM t FOR UPDATE", MYSQL)
            && !allowed("SELECT * INTO new_table FROM t", PG)
            && !allowed("/* x */ DELETE FROM t", MYSQL)
            && !allowed("(SELECT 1)", MYSQL),
        "query: everything but SELECT refused",
    );

    let (limited, more) = TabularResult::parse_limited(
        "a\n1\n2\n3\n(row limit 3 reached – add LIMIT/WHERE or raise max_rows)",
        true,
        2,
    );
    c.expect(
        limited.rows == vec![vec![s("1")], vec![s("2")]] && more && !TabularResult::parse_limited("a\n1\n", true, 2).1,
        "query: rows over the limit dropped, client note removed",
    );
    let unsorted = TabularResult::new(
        strings(&["n", "s"]),
        vec![vec![s("10"), s("b")], vec![None, s("c")], vec![s("9"), s("a")]],
    );
    c.expect(
        unsorted
            .sorted(0, false)
            .rows
            .iter()
            .map(|r| r[0].clone())
            .collect::<Vec<_>>()
            == [None, s("9"), s("10")]
            && unsorted
                .sorted(1, true)
                .rows
                .iter()
                .map(|r| r[1].clone())
                .collect::<Vec<_>>()
                == [s("c"), s("b"), s("a")],
        "query: local sort (numbers numerically, NULL first)",
    );
    let tab = |name: &str| SavedQuery::new("id", name, "", None);
    c.expect(
        saved::new_name(&[tab("Query 2")]) == "Query 3"
            && saved::new_name(&[tab("Query 1"), tab("Query 3")]) == "Query 4",
        "query: new tab names",
    );
    completion_cases(c);
    value_and_export(c);
    structure_and_functions(c);
    variables_cases(c);
    let pg_out = format!(
        "id\u{1F}xml\u{1F}note\0{}{}",
        "9\u{1F}<a>\n  <b/>\n</a>\u{1F}\u{1E}\0", "10\u{1F}tab\there\u{1F}NULL\0"
    );
    let pg = TabularResult::parse_postgres(&pg_out);
    c.expect(
        pg.columns == strings(&["id", "xml", "note"])
            && pg.rows
                == vec![
                    vec![s("9"), s("<a>\n  <b/>\n</a>"), None],
                    vec![s("10"), s("tab\there"), s("NULL")],
                ]
            && TabularResult::parse_postgres(&pg_out.replace("NULL\0", "NULL\n"))
                .rows
                .len()
                == 2
            && TabularResult::parse_postgres("a\u{1F}b\0").rows.is_empty(),
        "data: PostgreSQL rows keep line breaks/tabs, NULL ≠ 'NULL'",
    );
    let forward = |name: &str, port: i64, target: &str, kind: ForwardKind| ForwardEntry {
        name: Some(name.into()),
        port: Some(port),
        target: target.into(),
        kind,
        ..ForwardEntry::default()
    };
    let mysql_forward = forward(
        "mysql",
        33238,
        "/var/run/mysqld/mysqld.sock",
        ForwardKind::Database(DatabaseEngine::Mysql),
    );
    let pg_forward = forward(
        "postgres",
        48202,
        "127.0.0.1:5432",
        ForwardKind::Database(DatabaseEngine::Postgresql),
    );
    let other = forward("web", 8080, "127.0.0.1:80", ForwardKind::Plain);
    c.expect(
        DataSourceKind::from_engine(mysql_forward.engine()) == DataSourceKind::Mysql
            && DataSourceKind::from_engine(pg_forward.engine()) == DataSourceKind::Postgresql
            && DataSourceKind::from_engine(other.engine()) == DataSourceKind::Sql
            && ServerStatusDot::from(TunnelState::Connected) == ServerStatusDot::Connected
            && ServerStatusDot::from(TunnelState::Connecting) == ServerStatusDot::Connecting
            && ServerStatusDot::from(TunnelState::Disconnected) == ServerStatusDot::Off,
        "data: picker icon kind from the forward, status dot",
    );
    // the JSON coding the engine stores
    let mut map = saved::QueryMap::new();
    saved::save(
        &mut map,
        vec![SavedQuery::new(
            "E621E1F8-C36C-495A-93FC-0D357A3E6E5F",
            "A",
            "SELECT 1",
            Some("shop"),
        )],
        "srv",
    );
    let loaded_map = saved::encode(&map).map(|data| saved::decode(&data)).unwrap_or_default();
    let loaded = saved::load(&loaded_map, "srv");
    c.expect(
        loaded.len() == 1
            && loaded[0].sql == "SELECT 1"
            && loaded[0].database.as_deref() == Some("shop")
            && saved::load(&loaded_map, "other").is_empty(),
        "query: tabs saved per server",
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn self_test_passes() {
        let mut c = molecp_core::check::Checks::default();
        super::run(&mut c);
        assert!(c.failures().is_empty(), "{:?}", c.failures());
    }
}
