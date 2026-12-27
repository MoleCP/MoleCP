//! Per-user data catalog (ADR 0016): the JSON model of `catalog/<server>.json` (dates as ISO 8601), the
//! `information_schema` queries the collector
//! sends, the parser of their output, the collect flow with the database access injected, freshness and the summary.
//! Reading/writing the files and running the clients is engine work.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fmt::Write as _;

use molecp_core::models::DatabaseEngine;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::text::{split_lf_lines, trim_ws_nl};

/// Seconds since 1970-01-01 UTC, stored in the JSON as ISO 8601 (`2026-11-03T10:12:05Z`, whole seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(pub i64);

impl Timestamp {
    /// `2026-11-03T10:12:05Z`.
    pub fn iso8601(self) -> String {
        let days = self.0.div_euclid(86_400);
        let secs = self.0.rem_euclid(86_400);
        let (y, m, d) = civil_from_days(days);
        format!(
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
            secs / 3600,
            secs % 3600 / 60,
            secs % 60
        )
    }

    /// Parses `YYYY-MM-DDTHH:MM:SS` followed by `Z`, `±HH:MM` or `±HHMM` (internet date-time format; no fractional
    /// seconds).
    pub fn parse_iso8601(text: &str) -> Option<Self> {
        let b = text.as_bytes();
        if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
            return None;
        }
        let num = |range: std::ops::Range<usize>| -> Option<i64> {
            let part = text.get(range)?;
            if part.bytes().all(|c| c.is_ascii_digit()) {
                part.parse().ok()
            } else {
                None
            }
        };
        let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
        let (hour, minute, second) = (num(11..13)?, num(14..16)?, num(17..19)?);
        if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) || hour > 23 || minute > 59 {
            return None;
        }
        if second > 59 {
            return None;
        }
        let zone = &text[19..];
        let offset = if zone == "Z" {
            0
        } else {
            let sign = match zone.as_bytes().first() {
                Some(b'+') => 1,
                Some(b'-') => -1,
                _ => return None,
            };
            let (hours, minutes) = match zone.len() {
                5 => (zone.get(1..3)?, zone.get(3..5)?),
                6 if zone.as_bytes()[3] == b':' => (zone.get(1..3)?, zone.get(4..6)?),
                _ => return None,
            };
            if !hours.bytes().chain(minutes.bytes()).all(|c| c.is_ascii_digit()) {
                return None;
            }
            let hours: i64 = hours.parse().ok()?;
            let minutes: i64 = minutes.parse().ok()?;
            if hours > 23 || minutes > 59 {
                return None;
            }
            sign * (hours * 3600 + minutes * 60)
        };
        let days = days_from_civil(year, month, day);
        Some(Self(days * 86_400 + hour * 3600 + minute * 60 + second - offset))
    }
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if month <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        month,
        day,
    )
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.iso8601())
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse_iso8601(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("Expected date string to be ISO8601-formatted: {text}")))
    }
}

/// Schema of one server as the current user sees it (databases, tables, columns) – collected by the app from
/// `information_schema` whenever a tunnel comes up, so the MCP mode can tell where data lives without opening tunnels.
/// Per user on purpose: every colleague only sees what their database grants allow; a server without access is
/// remembered as such. Only metadata is stored, never table contents.
/// `PostgreSQL`: `schema` is "database.schema" (a server has several databases, each with schemas).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerSchema {
    pub server: String,
    pub updated: Timestamp,
    /// false = the database denied the login (`MySQL` ERROR 1045, wrong password, …) – the server is not suggested.
    pub access: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub tables: Vec<CatalogTable>,
    /// "`PostgreSQL`"; `None` = `MySQL` (catalogs collected before 4.2 have no engine). Kept as text for the file format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
}

impl ServerSchema {
    pub fn database_engine(&self) -> DatabaseEngine {
        [
            DatabaseEngine::Postgresql,
            DatabaseEngine::Clickhouse,
            DatabaseEngine::Sqlite,
            DatabaseEngine::Mongodb,
            DatabaseEngine::Redis,
            DatabaseEngine::Elasticsearch,
        ]
        .into_iter()
        .find(|e| self.engine.as_deref() == Some(e.title()))
        .unwrap_or(DatabaseEngine::Mysql)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogTable {
    pub schema: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Estimate from `information_schema` (`InnoDB` statistics)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<bool>,
    pub columns: Vec<CatalogColumn>,
}

impl CatalogTable {
    pub fn qualified_name(&self) -> String {
        format!("{}.{}", self.schema, self.name)
    }

    pub fn is_view(&self) -> bool {
        self.view == Some(true)
    }

    /// Without the "VIEW" `MySQL` reports for views (catalogs collected before 4.1 still contain it)
    pub fn note(&self) -> Option<&str> {
        if self.is_view() && self.comment.as_deref() == Some("VIEW") {
            None
        } else {
            self.comment.as_deref()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogColumn {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// Decodes a catalog file (`None` for anything unreadable).
pub fn decode(json: &str) -> Option<ServerSchema> {
    serde_json::from_str(json).ok()
}

/// JSON of a catalog file (the caller writes it atomically, 0600 in a 0700 folder).
pub fn encode(schema: &ServerSchema) -> Result<String, serde_json::Error> {
    serde_json::to_string(schema)
}

/// A catalog younger than this (seconds) is not collected again on connect.
pub const MAX_AGE: i64 = 24 * 3600;

/// File name below `Application Support/MoleCP/catalog/`. Source ids of further databases (`server/postgres`,
/// ADR 0031) become `server@postgres.json` – `@` occurs in no server id, `_` does.
pub fn file_name(server: &str) -> String {
    format!("{}.json", server.replace('/', "@"))
}

/// Server of a file in the catalog folder (every `*.json` is read; a bare ".json" counts as a name without
/// extension and is skipped).
pub fn server_from_file_name(name: &str) -> Option<&str> {
    name.strip_suffix(".json").filter(|s| !s.is_empty())
}

/// Whether the catalog file (its modification time) is recent enough to skip collecting on connect.
pub fn is_fresh(modified: Option<Timestamp>, now: Timestamp) -> bool {
    modified.is_some_and(|m| now.0 - m.0 < MAX_AGE)
}

/// Should a connect collect the catalog? (`CatalogUpdater.update`: not while running, forced or stale.)
pub fn needs_update(running: bool, force: bool, modified: Option<Timestamp>, now: Timestamp) -> bool {
    !running && (force || !is_fresh(modified, now))
}

pub const QUERY: &str = "SELECT c.TABLE_SCHEMA, c.TABLE_NAME, t.TABLE_TYPE, t.TABLE_ROWS, t.TABLE_COMMENT, \
    c.COLUMN_NAME, c.COLUMN_TYPE, c.COLUMN_COMMENT \
    FROM information_schema.COLUMNS c \
    JOIN information_schema.TABLES t ON t.TABLE_SCHEMA = c.TABLE_SCHEMA AND t.TABLE_NAME = c.TABLE_NAME \
    WHERE c.TABLE_SCHEMA NOT IN ('mysql', 'information_schema', 'performance_schema', 'sys') \
    ORDER BY c.TABLE_SCHEMA, c.TABLE_NAME, c.ORDINAL_POSITION";

/// Tables, views and columns of every `ClickHouse` database the user sees (system databases left out).
pub const CLICKHOUSE_QUERY: &str = "SELECT c.database, c.table, if(t.engine LIKE '%View', 'VIEW', 'BASE TABLE'), \
    t.total_rows, replaceRegexpAll(t.comment, '[\\t\\r\\n]+', ' '), c.name, c.type, \
    replaceRegexpAll(c.comment, '[\\t\\r\\n]+', ' ') \
    FROM system.columns c JOIN system.tables t ON t.database = c.database AND t.name = c.table \
    WHERE c.database NOT IN ('system', 'INFORMATION_SCHEMA', 'information_schema') AND NOT t.is_temporary \
    ORDER BY c.database, c.table, c.position";

/// Tables, views and columns of a `SQLite` file – one schema, `main` (ADR 0052).
pub const SQLITE_QUERY: &str = "SELECT 'main', m.name, CASE m.type WHEN 'view' THEN 'VIEW' ELSE 'BASE TABLE' END, \
    NULL, '', p.name, p.type, '' FROM sqlite_master m JOIN pragma_table_info(m.name) p \
    WHERE m.type IN ('table', 'view') AND substr(m.name, 1, 7) <> 'sqlite_' ORDER BY m.name, p.cid";

/// Tables, views and columns of the connected `PostgreSQL` database (tabs/newlines in comments replaced –
/// psql does not escape them).
pub const POSTGRES_QUERY: &str = "SELECT n.nspname, c.relname, CASE WHEN c.relkind IN ('v', 'm') THEN 'VIEW' ELSE \
    'BASE TABLE' END, \
    CASE WHEN c.reltuples < 0 THEN NULL ELSE c.reltuples::bigint END, \
    regexp_replace(coalesce(obj_description(c.oid, 'pg_class'), ''), '[\\t\\r\\n]+', ' ', 'g'), \
    a.attname, format_type(a.atttypid, a.atttypmod), \
    regexp_replace(coalesce(col_description(c.oid, a.attnum), ''), '[\\t\\r\\n]+', ' ', 'g') \
    FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
    JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped \
    WHERE c.relkind IN ('r', 'v', 'm', 'p', 'f') AND n.nspname NOT IN ('pg_catalog', 'information_schema') \
    AND n.nspname NOT LIKE 'pg\\_toast%' AND n.nspname NOT LIKE 'pg\\_temp%' \
    AND has_table_privilege(c.oid, 'SELECT') \
    ORDER BY 1, 2, a.attnum";

pub const POSTGRES_DATABASES: &str = "SELECT datname FROM pg_database WHERE datallowconn AND NOT datistemplate \
    AND has_database_privilege(datname, 'CONNECT') ORDER BY 1";

/// At most this many `PostgreSQL` databases per server are read.
pub const MAX_DATABASES: usize = 20;

/// Row limits the collector passes to the client.
pub const MAX_ROWS: usize = 5_000_000;
pub const MAX_DATABASE_ROWS: usize = 1000;

/// Output of one client run: the text (result or error) and whether it failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutput {
    pub text: String,
    pub failed: bool,
}

/// The catalog flow of `DataCatalog.collect` with the database access injected:
/// `run(statement, database, max_rows)` runs one statement through the tunnel (blocking), `is_access_denied`
/// classifies an error text (`DatabaseConnection.isAccessDenied`).
/// `Ok` = save this catalog (may be a "no access" catalog); `Err` = an error that should keep the previous catalog
/// (tunnel gone, timeout, …), shown as the last failed update.
pub fn collect(
    server: &str,
    engine: DatabaseEngine,
    now: Timestamp,
    run: &mut dyn FnMut(&str, Option<&str>, usize) -> RunOutput,
    is_access_denied: &dyn Fn(&str) -> bool,
) -> Result<ServerSchema, String> {
    let postgres = engine == DatabaseEngine::Postgresql;
    // MySQL / MariaDB catalogs carry no engine (files from before 4.2 neither) – every other engine its title
    let engine_title = || (!engine.is_mysql()).then(|| engine.title().to_owned());
    let denied = |text: String| {
        if !is_access_denied(&text) {
            return Err(trim_ws_nl(&text).to_owned());
        }
        Ok(ServerSchema {
            server: server.to_owned(),
            updated: now,
            access: false,
            error: Some(text),
            tables: Vec::new(),
            engine: engine_title(),
        })
    };
    if !postgres {
        // ClickHouse and SQLite answer in the MySQL batch format (escaped TSV, NULL as "NULL") – ADR 0052
        let query = match engine {
            DatabaseEngine::Clickhouse => CLICKHOUSE_QUERY,
            DatabaseEngine::Sqlite => SQLITE_QUERY,
            _ => QUERY,
        };
        let output = run(query, None, MAX_ROWS);
        if output.failed {
            return denied(output.text);
        }
        return Ok(ServerSchema {
            server: server.to_owned(),
            updated: now,
            access: true,
            error: None,
            tables: parse(&output.text, true),
            engine: engine_title(),
        });
    }
    // PostgreSQL: one connection per database
    let list = run(POSTGRES_DATABASES, None, MAX_DATABASE_ROWS);
    if list.failed {
        return denied(list.text);
    }
    let databases: Vec<String> = split_lf_lines(&list.text, true)
        .into_iter()
        .skip(1)
        .map(str::to_owned)
        .collect();
    let mut tables: Vec<CatalogTable> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for database in databases.iter().take(MAX_DATABASES) {
        let output = run(POSTGRES_QUERY, Some(database), MAX_ROWS);
        if output.failed {
            errors.push(format!("{database}: {}", trim_ws_nl(&output.text)));
            continue;
        }
        tables.extend(parse(&output.text, false).into_iter().map(|mut table| {
            table.schema = format!("{database}.{}", table.schema);
            table
        }));
    }
    if tables.is_empty() && !errors.is_empty() && errors.len() == databases.len().min(MAX_DATABASES) {
        return Err(errors.join("\n"));
    }
    if databases.len() > MAX_DATABASES {
        errors.push(format!(
            "only the first {MAX_DATABASES} of {} databases were read",
            databases.len()
        ));
    }
    Ok(ServerSchema {
        server: server.to_owned(),
        updated: now,
        access: true,
        error: if errors.is_empty() {
            None
        } else {
            Some(errors.join("\n"))
        },
        tables,
        engine: engine_title(),
    })
}

/// `mysql --batch` output: tab separated, header line, `\t` `\n` `\\` escaped, NULL as "NULL".
/// `escaped` false: psql unaligned output (nothing escaped).
pub fn parse(tsv: &str, escaped: bool) -> Vec<CatalogTable> {
    let mut tables: Vec<CatalogTable> = Vec::new();
    for line in split_lf_lines(tsv, true).into_iter().skip(1) {
        let fields: Vec<String> = line
            .split('\t')
            .map(|f| if escaped { unescape(f) } else { f.to_owned() })
            .collect();
        if fields.len() < 8 {
            continue;
        }
        let column = CatalogColumn {
            name: fields[5].clone(),
            kind: fields[6].clone(),
            comment: non_empty(&fields[7]),
        };
        if let Some(last) = tables.last_mut()
            && last.schema == fields[0]
            && last.name == fields[1]
        {
            last.columns.push(column);
        } else {
            // MySQL reports "VIEW" as the comment of every view
            let comment = if fields[2] == "VIEW" && fields[4] == "VIEW" {
                None
            } else {
                non_empty(&fields[4])
            };
            tables.push(CatalogTable {
                schema: fields[0].clone(),
                name: fields[1].clone(),
                comment,
                rows: fields[3].parse().ok(),
                view: (fields[2] == "VIEW").then_some(true),
                columns: vec![column],
            });
        }
    }
    tables
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() || value == "NULL" {
        None
    } else {
        Some(value.to_owned())
    }
}

fn unescape(value: &str) -> String {
    if !value.contains('\\') {
        return value.to_owned();
    }
    let mut result = String::with_capacity(value.len());
    let mut escaped = false;
    for ch in value.chars() {
        if escaped {
            match ch {
                't' => result.push('\t'),
                'n' => result.push('\n'),
                '0' => result.push('\0'),
                other => result.push(other),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else {
            result.push(ch);
        }
    }
    result
}

/// Short facts about one collected catalog (MCP tab server list, Settings summary).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogInfo {
    pub updated: Timestamp,
    pub access: bool,
    pub tables: usize,
    pub databases: usize,
}

/// AI Assistants → Access summary and the per-server overview (`CatalogUpdater.refreshSummary`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSummary {
    /// "24 servers, oldest from 2026-11-03 10:12 · no database access: research-ml1"
    pub text: String,
    pub overview: BTreeMap<String, CatalogInfo>,
}

/// `date_text` formats a time as local `yyyy-MM-dd HH:mm` (see `search::minute_text`).
pub fn summary(catalogs: &[ServerSchema], date_text: &dyn Fn(Timestamp) -> String) -> CatalogSummary {
    let overview = catalogs
        .iter()
        .map(|c| {
            let databases = c
                .tables
                .iter()
                .map(|t| t.schema.as_str())
                .collect::<BTreeSet<_>>()
                .len();
            let info = CatalogInfo {
                updated: c.updated,
                access: c.access,
                tables: c.tables.len(),
                databases,
            };
            (c.server.clone(), info)
        })
        .collect();
    let mut text = if catalogs.is_empty() {
        "No catalog yet – it is collected when a tunnel connects.".to_owned()
    } else {
        format!("{} servers", catalogs.len())
    };
    if let Some(oldest) = catalogs.iter().map(|c| c.updated).min() {
        let _ = write!(text, ", oldest from {}", date_text(oldest));
    }
    let mut denied: Vec<&str> = catalogs
        .iter()
        .filter(|c| !c.access)
        .map(|c| c.server.as_str())
        .collect();
    denied.sort_unstable();
    if !denied.is_empty() {
        let _ = write!(text, " · no database access: {}", denied.join(", "));
    }
    CatalogSummary { text, overview }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.iso8601())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let t = Timestamp::parse_iso8601("2026-11-03T10:12:05Z").unwrap();
        assert_eq!(t.0, 1_793_700_725);
        assert_eq!(t.iso8601(), "2026-11-03T10:12:05Z");
        assert_eq!(Timestamp::parse_iso8601("2026-11-03T11:12:05+01:00"), Some(t));
        assert_eq!(Timestamp::parse_iso8601("2026-11-03T11:12:05+0100"), Some(t));
        assert_eq!(Timestamp(0).iso8601(), "1970-01-01T00:00:00Z");
        assert_eq!(
            Timestamp::parse_iso8601("2024-02-29T00:00:00Z").unwrap().iso8601(),
            "2024-02-29T00:00:00Z"
        );
        assert!(Timestamp::parse_iso8601("2025-02-29T00:00:00Z").is_none());
        assert!(Timestamp::parse_iso8601("2026-11-03T10:12:05.123Z").is_none());
        assert!(Timestamp::parse_iso8601("2026-11-03 10:12:05Z").is_none());
    }

    #[test]
    fn stored_json_is_readable_and_written_alike() {
        // stored form: escaped slash, no null keys
        let json = r#"{"server":"prod\/x","updated":"2026-11-03T10:12:05Z","access":true,"tables":[{"schema":"shop",
            "name":"orders","rows":12,"columns":[{"name":"id","type":"int(11)"},{"name":"state","type":"tinyint",
            "comment":"1 = open"}]},{"schema":"shop","name":"v","view":true,"comment":"VIEW","columns":[]}]}"#;
        let schema = decode(json).unwrap();
        assert_eq!(schema.server, "prod/x");
        assert_eq!(schema.database_engine(), DatabaseEngine::Mysql);
        assert_eq!(schema.tables[0].columns[1].comment.as_deref(), Some("1 = open"));
        assert_eq!(schema.tables[1].note(), None);
        let again = encode(&schema).unwrap();
        assert!(!again.contains("error") && !again.contains("engine") && again.contains("\"type\":\"int(11)\""));
        assert_eq!(decode(&again).unwrap(), schema);
        assert!(decode(r#"{"server":"x","updated":"yesterday","access":true,"tables":[]}"#).is_none());
        assert_eq!(file_name("a/b"), "a@b.json");
        assert_eq!(server_from_file_name("srv-x.json"), Some("srv-x"));
        assert_eq!(server_from_file_name("notes.txt"), None);
    }

    #[test]
    fn parse_mysql_and_psql() {
        let tsv = "h\nshop\torders\tBASE TABLE\t12\tOrders\\tlist\tid\tint\tNULL\nshop\torders\tBASE TABLE\t12\t\
                   Orders\tstate\ttinyint\ta\\nb\nshop\tv\tVIEW\tNULL\tVIEW\tx\tint\t\nshort\tline\n";
        let tables = parse(tsv, true);
        assert_eq!(tables.len(), 2);
        assert_eq!(tables[0].comment.as_deref(), Some("Orders\tlist"));
        assert_eq!(tables[0].rows, Some(12));
        assert_eq!(tables[0].columns[1].comment.as_deref(), Some("a\nb"));
        assert_eq!(
            (tables[1].view, tables[1].comment.as_deref(), tables[1].rows),
            (Some(true), None, None)
        );
        assert_eq!(
            parse("h\np\tt\tBASE TABLE\t1\ta\\tb\tc\tint\t\n", false)[0]
                .comment
                .as_deref(),
            Some("a\\tb")
        );
    }

    #[test]
    fn collect_flow() {
        let now = Timestamp(100);
        let denied = |t: &str| t.contains("1045");
        let mut mysql = |_: &str, _: Option<&str>, _: usize| RunOutput {
            text: "ERROR 1045 denied\n".into(),
            failed: true,
        };
        let schema = collect("s", DatabaseEngine::Mysql, now, &mut mysql, &denied).unwrap();
        assert!(!schema.access && schema.engine.is_none() && schema.error.as_deref() == Some("ERROR 1045 denied\n"));
        let mut gone = |_: &str, _: Option<&str>, _: usize| RunOutput {
            text: " timeout \n".into(),
            failed: true,
        };
        assert_eq!(
            collect("s", DatabaseEngine::Mysql, now, &mut gone, &denied),
            Err("timeout".into())
        );

        let mut pg = |sql: &str, db: Option<&str>, _: usize| {
            if sql == POSTGRES_DATABASES {
                RunOutput {
                    text: "datname\na\nb\n".into(),
                    failed: false,
                }
            } else if db == Some("a") {
                RunOutput {
                    text: "h\npublic\tt\tBASE TABLE\t5\t\tid\tinteger\t\n".into(),
                    failed: false,
                }
            } else {
                RunOutput {
                    text: "permission denied".into(),
                    failed: true,
                }
            }
        };
        let schema = collect("p", DatabaseEngine::Postgresql, now, &mut pg, &denied).unwrap();
        assert_eq!(schema.tables[0].qualified_name(), "a.public.t");
        assert_eq!(schema.error.as_deref(), Some("b: permission denied"));
        assert_eq!(schema.engine.as_deref(), Some("PostgreSQL"));
    }

    #[test]
    fn freshness_and_summary() {
        assert!(is_fresh(Some(Timestamp(0)), Timestamp(MAX_AGE - 1)));
        assert!(!is_fresh(Some(Timestamp(0)), Timestamp(MAX_AGE)));
        assert!(!is_fresh(None, Timestamp(0)));
        assert!(needs_update(false, true, Some(Timestamp(0)), Timestamp(1)));
        assert!(!needs_update(true, true, None, Timestamp(1)));
        let fmt = |t: Timestamp| t.0.to_string();
        assert_eq!(
            summary(&[], &fmt).text,
            "No catalog yet – it is collected when a tunnel connects."
        );
        let a = ServerSchema {
            server: "b".into(),
            updated: Timestamp(5),
            access: false,
            error: None,
            tables: vec![],
            engine: None,
        };
        let b = ServerSchema {
            server: "a".into(),
            updated: Timestamp(3),
            access: false,
            ..a.clone()
        };
        assert_eq!(
            summary(&[a, b], &fmt).text,
            "2 servers, oldest from 3 · no database access: a, b"
        );
    }
}
