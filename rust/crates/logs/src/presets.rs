//! Presets (ADR 0062): data that fills the generic settings of a log module – format, pattern, csv columns, time
//! field – for well-known logs. Nothing here is code per product; connections.yaml stores only the generic values, so
//! a file never depends on this list. Extend it freely (with a sample line in the tests).

use molecp_core::log_format::{CsvDelimiter, LogFormat, LogPattern};

use crate::parse::{LineParser, Parsed};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub format: LogFormat,
    pub pattern: Option<&'static str>,
    /// csv columns (empty = header line).
    pub columns: &'static [&'static str],
    pub delimiter: CsvDelimiter,
    pub time_field: Option<&'static str>,
    /// `table` presets: the table of a database module.
    pub table: Option<&'static str>,
    /// Well-known places ("Detect Logs…" checks them – readable files only, ADR 0055).
    pub paths: &'static [&'static str],
    /// Shown under the preset in the editor.
    pub note: &'static str,
}

const fn file(id: &'static str, label: &'static str, format: LogFormat) -> Preset {
    Preset {
        id,
        label,
        format,
        pattern: None,
        columns: &[],
        delimiter: CsvDelimiter::Comma,
        time_field: None,
        table: None,
        paths: &[],
        note: "",
    }
}

const fn table(
    id: &'static str,
    label: &'static str,
    table: &'static str,
    time: &'static str,
    note: &'static str,
) -> Preset {
    Preset {
        table: Some(table),
        time_field: Some(time),
        note,
        ..file(id, label, LogFormat::Table)
    }
}

pub const COMBINED: &str = r#"{remote_addr} - {remote_user} [{time_local:%d/%b/%Y:%H:%M:%S %z}] "{request}" {status} {body_bytes_sent} {http_referer:quoted} {http_user_agent:quoted}"#;

pub const PRESETS: &[Preset] = &[
    Preset {
        pattern: Some(COMBINED),
        paths: &[
            "/var/log/nginx/access.log",
            "/var/log/apache2/access.log",
            "/var/log/httpd/access_log",
        ],
        note: "nginx `combined`, Apache `combined` – a changed log_format needs its own pattern",
        ..file("combined", "Combined Log Format (nginx, Apache)", LogFormat::Pattern)
    },
    Preset {
        pattern: Some(
            r#"{remote_addr} {ident} {remote_user} [{time_local:%d/%b/%Y:%H:%M:%S %z}] "{request}" {status} {body_bytes_sent}"#,
        ),
        paths: &["/var/log/apache2/other_vhosts_access.log"],
        ..file("common", "Common Log Format", LogFormat::Pattern)
    },
    Preset {
        pattern: Some("{time:%Y/%m/%d %H:%M:%S} [{level}] {pid}#{tid}: {message}"),
        paths: &["/var/log/nginx/error.log"],
        ..file("nginx-error", "nginx error log", LogFormat::Pattern)
    },
    Preset {
        pattern: Some("[{weekday} {time:%b %d %H:%M:%S%f %Y}] [{module}:{level}] [pid {pid}] {message}"),
        paths: &["/var/log/apache2/error.log", "/var/log/httpd/error_log"],
        note: "Apache 2.4 default ErrorLogFormat",
        ..file("apache-error", "Apache error log", LogFormat::Pattern)
    },
    Preset {
        pattern: Some("{time:%Y-%m-%dT%H:%M:%S%f%z} {host} {program}: {message}"),
        paths: &["/var/log/syslog", "/var/log/messages", "/var/log/auth.log"],
        note: "ISO times (rsyslog high precision); classic “Dec 12 …” lines have no year – use text",
        ..file("syslog", "syslog (ISO time)", LogFormat::Pattern)
    },
    Preset {
        time_field: Some("time"),
        paths: &["/var/log/mysql/error.log.00.json"],
        note: "log_sink_json of MySQL 8",
        ..file("mysql-error-json", "MySQL error log (JSON sink)", LogFormat::Json)
    },
    Preset {
        time_field: Some("audit_record.timestamp"),
        paths: &["/var/lib/mysql/audit.log", "/var/log/mysql/audit.log"],
        note: "audit_log_format = JSON",
        ..file("percona-audit", "Percona audit log (JSON)", LogFormat::Json)
    },
    Preset {
        time_field: Some("time"),
        note: "/var/lib/docker/containers/<id>/<id>-json.log",
        ..file("docker-json", "Docker json-file log", LogFormat::Json)
    },
    Preset {
        columns: &[
            "timestamp",
            "serverhost",
            "username",
            "host",
            "connectionid",
            "queryid",
            "operation",
            "database",
            "object",
            "retcode",
        ],
        time_field: Some("timestamp"),
        paths: &["/var/lib/mysql/server_audit.log", "/var/log/mysql/server_audit.log"],
        note: "MariaDB server_audit plugin (file output); a query with a comma is cut at it",
        ..file("mariadb-audit", "MariaDB audit log", LogFormat::Csv)
    },
    Preset {
        columns: &[
            "log_time",
            "user_name",
            "database_name",
            "process_id",
            "connection_from",
            "session_id",
            "session_line_num",
            "command_tag",
            "session_start_time",
            "virtual_transaction_id",
            "transaction_id",
            "error_severity",
            "sql_state_code",
            "message",
            "detail",
            "hint",
            "internal_query",
            "internal_query_pos",
            "context",
            "query",
            "query_pos",
            "location",
            "application_name",
            "backend_type",
            "leader_pid",
            "query_id",
        ],
        time_field: Some("log_time"),
        paths: &[
            "/var/lib/postgresql/data/log/postgresql.csv",
            "/var/log/postgresql/postgresql.csv",
        ],
        note: "PostgreSQL 14+ csvlog with log_timezone = UTC; records spanning lines are not read",
        ..file("postgres-csvlog", "PostgreSQL csvlog", LogFormat::Csv)
    },
    file("json", "JSON (any)", LogFormat::Json),
    file("logfmt", "logfmt (any)", LogFormat::Logfmt),
    file("csv", "CSV with header line", LogFormat::Csv),
    file("text", "Text lines", LogFormat::Text),
    table(
        "mysql-slow",
        "MySQL slow query log (table)",
        "mysql.slow_log",
        "start_time",
        "log_output = TABLE",
    ),
    table(
        "mysql-general",
        "MySQL general log (table)",
        "mysql.general_log",
        "event_time",
        "log_output = TABLE",
    ),
    table(
        "mysql-error",
        "MySQL error log (table)",
        "performance_schema.error_log",
        "LOGGED",
        "MySQL 8.0.22+",
    ),
];

pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

impl Preset {
    /// The line parser of a file preset (csv without columns takes `header`).
    pub fn parser(&self, header: Option<&str>) -> Option<LineParser> {
        let pattern = self.pattern.and_then(|p| LogPattern::parse(p).ok());
        let columns: Vec<String> = self.columns.iter().map(|c| (*c).to_owned()).collect();
        LineParser::new(
            self.format,
            pattern.as_ref(),
            &columns,
            self.delimiter,
            self.time_field,
            header,
        )
        .ok()
    }
}

/// How well a preset reads sample lines.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    pub preset: &'static str,
    /// Share of non-empty lines read (0–100).
    pub percent: u8,
    /// The lines had a time in the preset's time field.
    pub timed: bool,
}

/// Presets that read at least 80 % of the sample, best first (specific before generic: more fields, a time).
pub fn detect(lines: &[&str]) -> Vec<Fit> {
    let lines: Vec<&str> = lines.iter().copied().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let mut fits: Vec<(Fit, usize)> = Vec::new();
    for (order, preset) in PRESETS.iter().enumerate() {
        if preset.format == LogFormat::Table || preset.format == LogFormat::Text {
            continue;
        }
        let header = (preset.format == LogFormat::Csv && preset.columns.is_empty()).then(|| lines[0]);
        let Some(mut parser) = preset.parser(header) else {
            continue;
        };
        parser.resolve_time(&lines);
        let mut read = 0usize;
        let mut timed = 0usize;
        let mut wide = true;
        let mut records = 0usize;
        for line in &lines {
            match parser.parse(line) {
                Parsed::Record(r) => {
                    read += 1;
                    records += 1;
                    timed += usize::from(r.time.is_some());
                    wide &= r.fields.len() >= (preset.columns.len() / 2).max(2);
                }
                Parsed::Header => read += 1,
                Parsed::Unparsed => {}
            }
        }
        let percent = u8::try_from(read * 100 / lines.len()).unwrap_or(100);
        // csv reads almost anything as one column – only when lines really split into the columns
        if percent >= 80 && (preset.format != LogFormat::Csv || (wide && records > 0)) {
            let timed = timed * 2 >= read && preset.time_field.is_some();
            fits.push((
                Fit {
                    preset: preset.id,
                    percent,
                    timed,
                },
                order,
            ));
        }
    }
    fits.sort_by(|(a, ao), (b, bo)| b.percent.cmp(&a.percent).then(b.timed.cmp(&a.timed)).then(ao.cmp(bo)));
    let mut out: Vec<Fit> = fits.into_iter().map(|(f, _)| f).collect();
    if out.is_empty() {
        out.push(Fit {
            preset: "text",
            percent: 100,
            timed: false,
        });
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn presets_parse() {
        for p in PRESETS {
            if p.format != LogFormat::Table {
                assert!(p.parser(Some("a,b")).is_some(), "{}", p.id);
            }
        }
    }

    #[test]
    fn detects() {
        let access = [
            r#"192.0.2.10 - - [12/Dec/2026:09:14:05 +0100] "GET / HTTP/1.1" 200 15 "-" "curl/8.5""#,
            r#"192.0.2.11 - - [12/Dec/2026:09:14:06 +0100] "GET /x HTTP/1.1" 404 15 "-" "curl/8.5""#,
        ];
        assert_eq!(detect(&access)[0].preset, "combined");
        let nginx = ["2026/12/12 09:14:05 [error] 12#12: *3 open() \"/x\" failed (2: No such file)"];
        assert_eq!(detect(&nginx)[0].preset, "nginx-error");
        let apache = ["[Sat Dec 12 09:14:05.123456 2026] [core:error] [pid 42] [client 192.0.2.1:5000] AH00126: bad"];
        assert_eq!(detect(&apache)[0].preset, "apache-error");
        let docker = [r#"{"log":"started\n","stream":"stdout","time":"2026-12-12T09:14:05.1Z"}"#];
        assert!(detect(&docker)[0].timed);
        let audit = ["20261212 09:14:05,db1,shop,192.0.2.4,7,31,QUERY,shop,'SELECT 1',0"];
        assert_eq!(detect(&audit)[0].preset, "mariadb-audit");
        assert_eq!(detect(&["level=info msg=ok"])[0].preset, "logfmt");
        assert_eq!(detect(&["just some words"])[0].preset, "text");
    }
}
