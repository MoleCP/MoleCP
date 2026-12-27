//! Pure parts of the database clients (MySQL, PostgreSQL, the database connection): argument lists, the read-only
//! wrapper script, output post-processing and error classification. Starting the clients (environment with
//! `MYSQL_PWD`/`PGPASSWORD`, timeouts) belongs to the engine.
//! The statement passed in must already have passed `read_only::check` (or `check_select`).

use std::fmt::Write as _;

use molecp_core::models::{DatabaseEngine, DatabaseTls};

/// Output is capped so a big result does not flood the AI assistant's context.
pub const MAX_OUTPUT: usize = 80_000;

/// psql options for every session: read-only by default, statement timeout 120 s (environment `PGOPTIONS`).
pub const PG_OPTIONS: &str = "-c default_transaction_read_only=on -c statement_timeout=120000";

/// `max_rows` of an MCP query: default 1000, 1…10 000.
pub fn clamp_max_rows(requested: Option<i64>) -> i64 {
    requested.unwrap_or(1000).clamp(1, 10_000)
}

/// TLS of a client run (ADR 0047): the module's `tls:` and the target's host name (`tls: verify` checks the
/// certificate against it; the client itself only ever connects to the tunnel on `127.0.0.1`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientTls {
    pub mode: DatabaseTls,
    pub name: String,
}

/// Which MySQL client is installed – their TLS options differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MysqlFlavor {
    #[default]
    Mysql,
    /// The `mariadb` client (Linux distributions, also installed as `mysql`).
    Mariadb,
}

impl MysqlFlavor {
    /// From the client's resolved file name (`/usr/bin/mysql` is often a link to `mariadb`).
    pub fn from_file_name(name: &str) -> Self {
        if name.to_lowercase().contains("mariadb") {
            Self::Mariadb
        } else {
            Self::Mysql
        }
    }
}

/// TLS options of the MySQL client. `prefer` adds nothing (the clients' default). The MySQL client has no way to
/// check a certificate against another name than the one it connects to (`127.0.0.1`): `verify` is refused when the
/// connections file is loaded, and here it maps to the strict mode, which then fails visibly instead of quietly
/// connecting without the check.
pub fn mysql_tls_arguments(tls: DatabaseTls, flavor: MysqlFlavor) -> Vec<String> {
    let options: &[&str] = match (tls, flavor) {
        (DatabaseTls::Prefer, _) => &[],
        (DatabaseTls::Require, MysqlFlavor::Mysql) => &["--ssl-mode=REQUIRED"],
        // MariaDB 11.4+ checks the certificate by default – against 127.0.0.1 that always fails
        (DatabaseTls::Require, MysqlFlavor::Mariadb) => &["--ssl", "--disable-ssl-verify-server-cert"],
        (DatabaseTls::Verify, MysqlFlavor::Mysql) => &["--ssl-mode=VERIFY_IDENTITY"],
        (DatabaseTls::Verify, MysqlFlavor::Mariadb) => &["--ssl", "--ssl-verify-server-cert"],
    };
    options.iter().map(|o| (*o).to_owned()).collect()
}

/// Next step for a TLS error of a client (ADR 0047) – appended to its message, "" for any other error.
pub fn tls_hint(stderr: &str) -> &'static str {
    let lowered = stderr.to_lowercase();
    if lowered.contains("root certificate file \"system\"") {
        "\n(tls: verify uses the system's certificate store – that needs psql / libpq 16 or newer)"
    } else if lowered.contains("server does not support ssl") || lowered.contains("ssl is required but the server") {
        "\n(the connection module says tls: require, but the server offers no TLS)"
    } else if lowered.contains("certificate verify failed") || lowered.contains("does not match host name") {
        "\n(tls: verify – the certificate is not signed by a trusted CA or does not name the target host; \
         add the provider's CA to the system store or use tls: require)"
    } else {
        ""
    }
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
        // the server (or a MITM) may ask the client to upload a local file for LOAD DATA LOCAL INFILE even without a
        // LOAD statement – turn that off so a rogue server cannot read files off this computer (security check
        // 2026-12-22, defense in depth next to the read-only transaction)
        "--local-infile=0".into(),
        "--connect-timeout=10".into(),
        "--default-character-set=utf8mb4".into(),
    ];
    if let Some(database) = database.filter(|d| !d.is_empty()) {
        arguments.push(format!("--database={database}"));
    }
    arguments
}

/// Arguments of `clickhouse-client` (ADR 0052) – the statement goes through stdin. `readonly=2`: the server refuses
/// every write, settings stay changeable (with `1` it would refuse `max_result_rows` set here). Over the tunnel the
/// client sees `127.0.0.1`, so a TLS certificate cannot be checked against its name: `require`/`verify` = `--secure`
/// without the check (like the MySQL clients).
pub fn clickhouse_arguments(
    port: u16,
    user: &str,
    database: Option<&str>,
    max_rows: i64,
    tls: &ClientTls,
) -> Vec<String> {
    let mut arguments: Vec<String> = vec![
        "--host=127.0.0.1".into(),
        format!("--port={port}"),
        format!("--user={user}"),
        "--readonly=2".into(),
        format!("--max_result_rows={max_rows}"),
        "--result_overflow_mode=break".into(),
        "--max_execution_time=110".into(),
        "--connect_timeout=10".into(),
        "--format=TabSeparatedWithNames".into(),
        "--format_tsv_null_representation=NULL".into(),
        "--output_format_tsv_crlf_end_of_line=0".into(),
    ];
    if let Some(database) = database.filter(|d| !d.is_empty()) {
        arguments.push(format!("--database={database}"));
    }
    if tls.mode != DatabaseTls::Prefer {
        arguments.push("--secure".into());
        arguments.push("--accept-invalid-certificate".into());
    }
    arguments
}

/// The URL of a `ClickHouse` HTTP request (`protocol: http`, ADR 0052 addendum 2026-12-14) with the settings of
/// [`clickhouse_arguments`]: `readonly=2`, the row limit that breaks instead of failing, the server's time limit, the
/// MySQL-like batch output. `tls` other than prefer = `https` (`ClickHouse`'s HTTPS port; the certificate cannot be
/// checked through the tunnel – curl runs with `insecure`, like the native client).
pub fn clickhouse_http_url(port: u16, database: Option<&str>, max_rows: i64, tls: &ClientTls) -> String {
    let scheme = if tls.mode == DatabaseTls::Prefer {
        "http"
    } else {
        "https"
    };
    let mut url = format!(
        "{scheme}://127.0.0.1:{port}/?readonly=2&max_result_rows={max_rows}&result_overflow_mode=break\
         &max_execution_time=110&wait_end_of_query=1&default_format=TabSeparatedWithNames\
         &format_tsv_null_representation=NULL&output_format_tsv_crlf_end_of_line=0"
    );
    if let Some(database) = database.filter(|d| !d.is_empty()) {
        url.push_str("&database=");
        url.push_str(&percent_encode(database));
    }
    url
}

/// URL query value: everything but unreserved characters as `%HH` (a database name never adds a parameter).
fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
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

/// Windows: the MySQL and PostgreSQL clients write every `\n` as `\r\n`. The last column of each row then ended with
/// a `\r` – table names in the catalog, values and the header (test PC, 2026-12-23). Exactly the reverse of what the C
/// runtime did, so a `\r` that belongs to a value stays.
pub fn undo_text_mode(output: &str) -> String {
    output.replace("\r\n", "\n")
}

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
    format!("dbname={}", conninfo_value(database))
}

/// A quoted connection string value – nothing in it can start another key.
fn conninfo_value(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The `-d` connection string with the TLS keys of the module (ADR 0047). `verify`: libpq connects to `hostaddr`
/// (the tunnel, never anything else – a `host` from a shared file only names the certificate) and checks the
/// certificate against `host` and the system's CAs (`sslrootcert=system`, libpq 16+).
pub fn psql_conninfo(database: &str, tls: &ClientTls) -> String {
    let mut conninfo = dbname_conninfo(database);
    match tls.mode {
        DatabaseTls::Prefer => {}
        DatabaseTls::Require => conninfo.push_str(" sslmode='require'"),
        DatabaseTls::Verify => {
            conninfo.push_str(" sslmode='verify-full' sslrootcert='system' host=");
            conninfo.push_str(&conninfo_value(&tls.name));
            conninfo.push_str(" hostaddr='127.0.0.1'");
        }
    }
    conninfo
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
    tls: &ClientTls,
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
    arguments.extend(["-U".into(), user.to_owned(), "-d".into(), psql_conninfo(database, tls)]);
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
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => error.contains("ERROR 1045") || error.contains("ERROR 1044"),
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
        // AUTHENTICATION_FAILED, UNKNOWN_USER, ACCESS_DENIED, REQUIRED_PASSWORD
        DatabaseEngine::Clickhouse => ["Code: 516.", "Code: 192.", "Code: 497.", "Code: 194."]
            .iter()
            .any(|code| error.contains(code)),
        // a file has no login – an unreadable file is "unable to open", not a denied login
        DatabaseEngine::Sqlite => false,
        DatabaseEngine::Mongodb => crate::mongo::is_access_denied(error),
        DatabaseEngine::Redis => crate::redis::is_access_denied(error),
        DatabaseEngine::Elasticsearch => crate::elastic::is_access_denied(error),
    }
}

/// The table or column an "unknown …" error of the server names (ADR 0027 addendum 2026-12-17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnknownName {
    Table(String),
    Column(String),
}

/// The name an "unknown table / column" error names – the last part of a qualified name, without quotes. Only a
/// fact for the stale-catalog check: when the stored table list still names it, the list is outdated (a typo names
/// nothing the list knows and reads nothing again). `None` for every other error and for `MongoDB` / `Redis`.
pub fn unknown_name(engine: DatabaseEngine, error: &str) -> Option<UnknownName> {
    let (table, column) = match engine {
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => (
            between(error, "Table '", "' doesn't exist"),
            between(error, "Unknown column '", "' in "),
        ),
        DatabaseEngine::Postgresql => (
            between(error, "relation \"", "\" does not exist"),
            // qualified names come without quotes: `column o.status does not exist`
            between(error, "column \"", "\" does not exist").or_else(|| between(error, "column ", " does not exist")),
        ),
        DatabaseEngine::Clickhouse => (
            between(error, "Table ", " does not exist")
                .or_else(|| between(error, "Table ", " doesn't exist"))
                .or_else(|| quoted_after(error, "Unknown table expression identifier ")),
            between(error, "Missing columns: '", "'").or_else(|| quoted_after(error, "Unknown expression identifier ")),
        ),
        DatabaseEngine::Sqlite => (
            word_after(error, "no such table: "),
            word_after(error, "no such column: "),
        ),
        DatabaseEngine::Elasticsearch => (crate::elastic::missing_index(error), None),
        DatabaseEngine::Mongodb | DatabaseEngine::Redis => (None, None),
    };
    // index names contain dots
    if let (DatabaseEngine::Elasticsearch, Some(name)) = (engine, table) {
        return Some(UnknownName::Table(name.to_owned()));
    }
    let last = |name: &str| {
        let part = name.rsplit('.').next().unwrap_or(name);
        let part = part.trim_matches(|c| matches!(c, '`' | '"' | '\'' | '[' | ']'));
        (!part.is_empty() && !part.contains(char::is_whitespace)).then(|| part.to_owned())
    };
    if let Some(name) = table.and_then(last) {
        return Some(UnknownName::Table(name));
    }
    column.and_then(last).map(UnknownName::Column)
}

/// The text between `start` and the next `end` on the same line.
fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let rest = &text[from..];
    let rest = &rest[..rest.find('\n').unwrap_or(rest.len())];
    rest.find(end).map(|to| &rest[..to])
}

/// A name in quotes (`'x'` or `` `x` ``) right after `start`.
fn quoted_after<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    let rest = &text[text.find(start)? + start.len()..];
    let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '`'))?;
    let rest = &rest[1..];
    rest.find(quote).map(|to| &rest[..to])
}

/// The word (up to white space) right after `start`.
fn word_after<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    let rest = &text[text.find(start)? + start.len()..];
    Some(rest.split(char::is_whitespace).next().unwrap_or(rest))
}

/// Unknown table or database: the catalog of the server is probably outdated.
pub fn is_unknown_object(engine: DatabaseEngine, error: &str) -> bool {
    match engine {
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => error.contains("ERROR 1146") || error.contains("ERROR 1049"),
        DatabaseEngine::Postgresql => quoted_does_not_exist(error, &["relation", "database", "schema"]),
        // UNKNOWN_TABLE, UNKNOWN_DATABASE
        DatabaseEngine::Clickhouse => error.contains("Code: 60.") || error.contains("Code: 81."),
        DatabaseEngine::Sqlite => error.contains("no such table"),
        // a missing collection is simply empty; Redis has no tables
        DatabaseEngine::Mongodb | DatabaseEngine::Redis => false,
        DatabaseEngine::Elasticsearch => crate::elastic::missing_index(error).is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR 0047: `prefer` adds nothing; `verify` always connects to the tunnel (`hostaddr`), the target only names
    /// the certificate – even a hostile value stays one quoted value.
    #[test]
    fn tls_options() {
        let tls = |mode, name: &str| ClientTls {
            mode,
            name: name.to_owned(),
        };
        assert_eq!(psql_conninfo("db", &tls(DatabaseTls::Prefer, "x")), "dbname='db'");
        assert_eq!(
            psql_conninfo("db", &tls(DatabaseTls::Require, "x")),
            "dbname='db' sslmode='require'"
        );
        assert_eq!(
            psql_conninfo(
                "db",
                &tls(DatabaseTls::Verify, "db1.abc.eu-central-1.rds.amazonaws.com")
            ),
            "dbname='db' sslmode='verify-full' sslrootcert='system' host='db1.abc.eu-central-1.rds.amazonaws.com' \
             hostaddr='127.0.0.1'"
        );
        assert!(
            psql_conninfo("db", &tls(DatabaseTls::Verify, "x' hostaddr='192.0.2.1"))
                .ends_with("host='x\\' hostaddr=\\'192.0.2.1' hostaddr='127.0.0.1'")
        );
        assert!(mysql_tls_arguments(DatabaseTls::Prefer, MysqlFlavor::Mysql).is_empty());
        assert_eq!(
            mysql_tls_arguments(DatabaseTls::Require, MysqlFlavor::Mysql),
            ["--ssl-mode=REQUIRED"]
        );
        assert_eq!(
            mysql_tls_arguments(DatabaseTls::Require, MysqlFlavor::Mariadb),
            ["--ssl", "--disable-ssl-verify-server-cert"]
        );
        assert_eq!(MysqlFlavor::from_file_name("mariadb"), MysqlFlavor::Mariadb);
        assert_eq!(MysqlFlavor::from_file_name("mysql"), MysqlFlavor::Mysql);
    }

    #[test]
    fn clients() {
        assert_eq!(
            mysql_script("SELECT 1", 1000),
            "SET SESSION TRANSACTION READ ONLY;\nSTART TRANSACTION READ ONLY;\nSET SESSION sql_select_limit = 1000;\nSELECT 1;\nROLLBACK;\n"
        );
        let args = psql_arguments(
            48202,
            "u",
            "db",
            "WITH x AS (SELECT 1) SELECT * FROM x",
            5,
            true,
            &ClientTls::default(),
        );
        assert!(
            args.contains(&"DECLARE molecp_query NO SCROLL CURSOR FOR WITH x AS (SELECT 1) SELECT * FROM x".to_owned())
        );
        assert!(args.contains(&"null=\u{1E}".to_owned()));
        assert!(psql_arguments(1, "u", "db", "SHOW x", 5, false, &ClientTls::default()).contains(&"SHOW x".to_owned()));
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
        let url = clickhouse_http_url(48902, Some("a&b=c"), 5, &ClientTls::default());
        assert!(
            url.starts_with("http://127.0.0.1:48902/?readonly=2&max_result_rows=5&"),
            "{url}"
        );
        assert!(url.ends_with("&database=a%26b%3Dc"), "{url}");
        let tls = ClientTls {
            mode: DatabaseTls::Require,
            name: String::new(),
        };
        assert!(clickhouse_http_url(1, None, 1, &tls).starts_with("https://"));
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
