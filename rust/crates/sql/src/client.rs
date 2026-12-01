//! Pure parts of the database clients (MySQL, PostgreSQL, the database connection): argument lists, the read-only
//! wrapper script, output post-processing and error classification. Starting the clients (environment with
//! `MYSQL_PWD`/`PGPASSWORD`, timeouts) belongs to the engine.
//! The statement passed in must already have passed `read_only::check` (or `check_select`).

use std::fmt::Write as _;

use molecp_core::models::DatabaseEngine;

/// Output is capped so a big result does not flood the AI assistant's context.
pub const MAX_OUTPUT: usize = 80_000;

/// psql options for every session: read-only by default, statement timeout 120 s (environment `PGOPTIONS`).
pub const PG_OPTIONS: &str = "-c default_transaction_read_only=on -c statement_timeout=120000";

/// `max_rows` of an MCP query: default 1000, 1…10 000.
pub fn clamp_max_rows(requested: Option<i64>) -> i64 {
    requested.unwrap_or(1000).clamp(1, 10_000)
}

/// Arguments of the Homebrew `mysql` client (connects to the tunnel's local port; the password goes via `MYSQL_PWD`).
pub fn mysql_arguments(port: u16, user: &str, database: Option<&str>) -> Vec<String> {
    let mut arguments: Vec<String> = vec![
        "--no-defaults".into(), // no ~/.my.cnf (passwords, pager, …)
        "--protocol=TCP".into(),
        "--host=127.0.0.1".into(),
        format!("--port={port}"),
        format!("--user={user}"),
        "--batch".into(),
        "--binary-mode".into(), // binary mode: no client commands like \! or system
        "--connect-timeout=10".into(),
        "--default-character-set=utf8mb4".into(),
    ];
    if let Some(database) = database.filter(|d| !d.is_empty()) {
        arguments.push(format!("--database={database}"));
    }
    arguments
}

/// The statement goes through stdin, wrapped in a read-only transaction.
pub fn mysql_script(statement: &str, max_rows: i64) -> String {
    format!(
        "SET SESSION TRANSACTION READ ONLY;\nSTART TRANSACTION READ ONLY;\nSET SESSION sql_select_limit = {max_rows};\n\
         {statement};\nROLLBACK;\n"
    )
}

/// Client stderr lines that are no error: the `mariadb` client (Linux) warns before every message of a login without
/// password ("WARNING: option --ssl-verify-server-cert is disabled, because of an insecure passwordless login.") and,
/// invoked as `mysql`, about the program name – they hid the real error ("ERROR 1045 …") behind them.
const NOISE_PREFIXES: [&str; 2] = [
    "WARNING: option --ssl-verify-server-cert is disabled",
    "mysql: Deprecated program name",
];

/// The client's error text without the known warning lines (see [`NOISE_PREFIXES`]), trimmed.
pub fn client_error(stderr: &str) -> String {
    stderr
        .lines()
        .filter(|line| !NOISE_PREFIXES.iter().any(|p| line.trim_start().starts_with(p)))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// First word of the statement in lower case (letters only).
fn first_word(statement: &str) -> String {
    statement
        .to_lowercase()
        .chars()
        .take_while(|c| c.is_alphabetic())
        .collect()
}

/// A cursor limits the rows of a query in PostgreSQL (there is no `sql_select_limit`); EXPLAIN/SHOW run directly.
pub fn postgres_uses_cursor(statement: &str) -> bool {
    matches!(first_word(statement).as_str(), "select" | "with")
}

/// The `-d` value of `psql`: always a connection string with only `dbname`. libpq reads a `-d` value containing `=` (or
/// starting with `postgresql://`) as a connection string whose `host`/`port` override `-h`/`-p` – a database name
/// from an MCP request (`"host=attacker.example dbname=x"`) sent `PGPASSWORD` to another server (audit 2026-11-30,
/// ADR 0046). Quoted, the name is only ever a database name.
pub fn dbname_conninfo(database: &str) -> String {
    format!("dbname='{}'", database.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// Arguments of `psql`. `structured`: output for the Data tab (`TabularResult::parse_postgres`) – rows end with NUL,
/// fields are separated by U+001F, NULL is U+001E; otherwise tab separated text. Each `-c` is sent to the server as
/// it is (no psql backslash commands).
pub fn psql_arguments(
    port: u16,
    user: &str,
    database: &str,
    statement: &str,
    max_rows: i64,
    structured: bool,
) -> Vec<String> {
    let mut arguments: Vec<String> = vec!["-X".into(), "-q".into(), "-A".into()]; // -X: no ~/.psqlrc
    if structured {
        arguments.extend([
            "-F".into(),
            crate::tabular::POSTGRES_FIELD_SEPARATOR.into(),
            "--record-separator-zero".into(),
        ]);
        arguments.extend(["-P".into(), format!("null={}", crate::tabular::POSTGRES_NULL_MARKER)]);
    } else {
        arguments.extend(["-F".into(), "\t".into(), "-P".into(), "null=NULL".into()]);
    }
    arguments.extend(
        [
            "-P",
            "footer=off",
            "-v",
            "ON_ERROR_STOP=1",
            "-w", // never prompt for a password
            "-h",
            "127.0.0.1",
            "-p",
        ]
        .map(String::from),
    );
    arguments.push(port.to_string());
    arguments.extend(["-U".into(), user.to_owned(), "-d".into(), dbname_conninfo(database)]);
    arguments.extend(["-c".into(), "BEGIN TRANSACTION READ ONLY".into()]);
    if postgres_uses_cursor(statement) {
        arguments.extend([
            "-c".into(),
            format!("DECLARE molecp_query NO SCROLL CURSOR FOR {statement}"),
            "-c".into(),
            format!("FETCH FORWARD {max_rows} FROM molecp_query"),
        ]);
    } else {
        arguments.extend(["-c".into(), statement.to_owned()]);
    }
    arguments.extend(["-c".into(), "ROLLBACK".into()]);
    arguments
}

/// Text answer of a successful query (MCP format): "(no rows)", output capped at `max_output` characters, a note
/// when the row limit was reached. `limited`: the row limit applies (MySQL always, PostgreSQL only with a cursor).
pub fn finish_output(out: &str, max_rows: i64, max_output: Option<usize>, limited: bool) -> String {
    let mut result = if out.is_empty() {
        "(no rows)".to_owned()
    } else {
        out.to_owned()
    };
    if let Some(max) = max_output
        && result.chars().count() > max
    {
        result = result.chars().take(max).collect::<String>()
            + "\n… output truncated – narrow the query (columns, WHERE, LIMIT)";
    }
    // header + trailing newline
    let rows = i64::try_from(out.split('\n').count()).unwrap_or(i64::MAX) - 2;
    if limited && rows >= max_rows {
        let _ = write!(
            result,
            "\n(row limit {max_rows} reached – add LIMIT/WHERE or raise max_rows)"
        );
    }
    result
}

/// `"<quote>[^"]*" does not exist` after one of `words` (regular expression written out by hand).
fn quoted_does_not_exist(error: &str, words: &[&str]) -> bool {
    words.iter().any(|word| {
        let needle = format!("{word} \"");
        error.match_indices(&needle).any(|(i, _)| {
            let rest = &error[i + needle.len()..];
            rest.find('"')
                .is_some_and(|end| rest[end + 1..].starts_with(" does not exist"))
        })
    })
}

/// Login refused (wrong user/password, no grants) – the server is remembered as "no access".
pub fn is_access_denied(engine: DatabaseEngine, error: &str) -> bool {
    match engine {
        DatabaseEngine::Mysql => error.contains("ERROR 1045") || error.contains("ERROR 1044"),
        DatabaseEngine::Postgresql => {
            [
                "password authentication failed",
                "no pg_hba.conf entry",
                "pg_hba.conf rejects",
                "permission denied for database",
                "no password supplied",
                "Peer authentication failed",
            ]
            .iter()
            .any(|m| error.contains(m))
                || quoted_does_not_exist(error, &["role"])
        }
    }
}

/// Unknown table or database: the catalog of the server is probably outdated.
pub fn is_unknown_object(engine: DatabaseEngine, error: &str) -> bool {
    match engine {
        DatabaseEngine::Mysql => error.contains("ERROR 1146") || error.contains("ERROR 1049"),
        DatabaseEngine::Postgresql => quoted_does_not_exist(error, &["relation", "database", "schema"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clients() {
        assert_eq!(
            mysql_script("SELECT 1", 1000),
            "SET SESSION TRANSACTION READ ONLY;\nSTART TRANSACTION READ ONLY;\nSET SESSION sql_select_limit = 1000;\nSELECT 1;\nROLLBACK;\n"
        );
        let args = psql_arguments(48202, "u", "db", "WITH x AS (SELECT 1) SELECT * FROM x", 5, true);
        assert!(
            args.contains(&"DECLARE molecp_query NO SCROLL CURSOR FOR WITH x AS (SELECT 1) SELECT * FROM x".to_owned())
        );
        assert!(args.contains(&"null=\u{1E}".to_owned()));
        assert!(psql_arguments(1, "u", "db", "SHOW x", 5, false).contains(&"SHOW x".to_owned()));
        assert!(args.contains(&"dbname='db'".to_owned()));
        assert_eq!(
            dbname_conninfo("host=attacker.example dbname=x"),
            "dbname='host=attacker.example dbname=x'"
        );
        assert_eq!(dbname_conninfo(r"it's\x"), r"dbname='it\'s\\x'");
        assert_eq!(
            finish_output("a\n1\n2\n", 2, None, true),
            "a\n1\n2\n\n(row limit 2 reached – add LIMIT/WHERE or raise max_rows)"
        );
        assert_eq!(finish_output("", 2, None, true), "(no rows)");
        assert!(is_unknown_object(
            DatabaseEngine::Postgresql,
            "ERROR:  relation \"x.y\" does not exist"
        ));
        assert!(is_access_denied(
            DatabaseEngine::Postgresql,
            "FATAL:  role \"bob\" does not exist"
        ));
        assert!(!is_unknown_object(
            DatabaseEngine::Postgresql,
            "ERROR:  column \"x\" does not exist"
        ));
        assert_eq!(clamp_max_rows(Some(99_999)), 10_000);
    }
}
