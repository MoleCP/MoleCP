//! Log modules (ADR 0062) end to end over real ssh / sftp: the engine's file sessions (the app's own login path)
//! against the `testenv` log hosts – `ssh-logs` (jq: full mode), `ssh-logs-nojq` (`BusyBox` only: reduced mode) and
//! `sftp-only` (SFTP only: minimal mode), all with the same generated dummy logs (`testenv/sshd/entrypoint.sh`
//! `log_samples`).
//!
//! Runs only with `MOLECP_TEST_LOGS_KEY` (the test key, e.g. `testenv/keys/id_ed25519_dev`) and
//! `MOLECP_TEST_LOGS_KNOWN_HOSTS` (a `known_hosts` file with the hosts' keys – never the user's own); optional
//! `MOLECP_TEST_LOGS_HOST` (default 127.0.0.1) and `MOLECP_TEST_LOGS_TARGETS` (default
//! `full=dev@42130:/var/log reduced=dev@42131:/var/log minimal=upload@42125:/upload/logs`).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stderr,
    clippy::needless_pass_by_value
)]

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use molecp_core::connections::LogModule;
use molecp_core::log_format::{CsvDelimiter, LogFormat};
use molecp_core::models::AiAccess;
use molecp_data::access::{Listed, RemoteFiles, StreamEnd};
use molecp_data::logs::{LogSource, Logs, Mode, limits};
use molecp_engine::Engine;
use molecp_engine::config::EngineConfig;
use molecp_engine::events::{Event, EventSink};
use molecp_engine::files::FileTarget;
use molecp_engine::hooks::NoAuth;
use molecp_engine::servers::Catalog;
use molecp_engine::settings::Settings;
use molecp_logs::eval::{Aggregation, Metric, Mode as EvalMode, Request};
use molecp_logs::presets::COMBINED;
use molecp_logs::query::{Condition, Query};
use serde_json::json;

struct Quiet;

impl EventSink for Quiet {
    fn emit(&self, _: Event) {}
}

/// The app's adapter (`EngineFiles` in `molecp-app`), here for the test.
struct EngineFiles(Arc<Engine>);

impl RemoteFiles for EngineFiles {
    fn open(&self, key: &str, server: &str, module: &str, mount: bool, scp: bool) -> Result<String, String> {
        self.0.files_open(&FileTarget {
            key: key.to_owned(),
            server: server.to_owned(),
            module: module.to_owned(),
            mount,
            scp,
        })
    }
    fn is_open(&self, key: &str) -> bool {
        self.0.files_is_open(key)
    }
    fn close(&self, key: &str) {
        self.0.files_close(key);
    }
    fn list(&self, key: &str, path: &str) -> Result<Vec<Listed>, String> {
        self.0.files_list(key, path)
    }
    fn stat(&self, key: &str, path: &str) -> Result<Listed, String> {
        self.0.files_stat(key, path)
    }
    fn read(&self, key: &str, path: &str, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        self.0.files_read(key, path, sink)
    }
    fn run(&self, key: &str, command: &str, stdin: &[u8]) -> Result<String, String> {
        self.0.files_run(key, command, stdin)
    }
    fn run_stream(
        &self,
        key: &str,
        command: &str,
        stdin: &[u8],
        limit: Duration,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<StreamEnd, String> {
        self.0.files_run_stream(key, command, stdin, limit, None, sink)
    }
    fn read_from(&self, key: &str, path: &str, start: u64, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        self.0.files_read_from(key, path, start, sink)
    }
}

struct Target {
    mode: Mode,
    user: String,
    port: u16,
    dir: String,
}

fn targets() -> Vec<Target> {
    let text = std::env::var("MOLECP_TEST_LOGS_TARGETS").unwrap_or_else(|_| {
        "full=dev@42130:/var/log reduced=dev@42131:/var/log minimal=upload@42125:/upload/logs".into()
    });
    text.split_whitespace()
        .map(|t| {
            let (mode, rest) = t.split_once('=').unwrap();
            let (user, rest) = rest.split_once('@').unwrap();
            let (port, dir) = rest.split_once(':').unwrap();
            Target {
                mode: match mode {
                    "full" => Mode::Full,
                    "reduced" => Mode::Reduced,
                    _ => Mode::Minimal,
                },
                user: user.into(),
                port: port.parse().unwrap(),
                dir: dir.into(),
            }
        })
        .collect()
}

/// Executable wrapper written by a child process (no "Text file busy", see `engine/tests/common`).
fn script(path: &PathBuf, body: &str) {
    use std::io::Write as _;
    let mut writer = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
        .unwrap();
    assert!(writer.wait().unwrap().success());
}

fn which(tool: &str) -> String {
    ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"]
        .iter()
        .map(|d| format!("{d}/{tool}"))
        .find(|p| std::path::Path::new(p).exists())
        .unwrap_or_else(|| tool.into())
}

fn module(name: &str, format: LogFormat, path: String) -> LogModule {
    LogModule {
        name: name.into(),
        format,
        path: Some(path),
        rotated: true,
        pattern: None,
        columns: vec![],
        delimiter: CsvDelimiter::Comma,
        database: None,
        table: None,
        time_field: None,
        ai: AiAccess::Named,
        mask_ips: false,
        max_transfer_mb: None,
        max_seconds: None,
        max_rows: None,
    }
}

fn source(connection: &str, module: LogModule) -> LogSource {
    LogSource {
        id: format!("log:{connection}/{}", module.name),
        connection: connection.into(),
        connection_id: connection.to_uppercase(),
        server: Some(connection.into()),
        module,
        ai: AiAccess::Named,
        connect: true,
    }
}

fn condition(field: &str, op: &str, value: serde_json::Value) -> Condition {
    Condition::from_json(&json!({"field": field, "op": op, "value": value})).unwrap()
}

#[test]
fn log_hosts_in_every_mode() {
    let (Ok(key), Ok(known_hosts)) = (
        std::env::var("MOLECP_TEST_LOGS_KEY"),
        std::env::var("MOLECP_TEST_LOGS_KNOWN_HOSTS"),
    ) else {
        eprintln!("MOLECP_TEST_LOGS_KEY / MOLECP_TEST_LOGS_KNOWN_HOSTS not set – skipped");
        return;
    };
    let host = std::env::var("MOLECP_TEST_LOGS_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let dir = std::env::temp_dir().join(format!("molecp-le2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ssh = dir.join("ssh");
    script(
        &ssh,
        &format!(
            "exec {} -o UserKnownHostsFile={known_hosts} -o StrictHostKeyChecking=yes -o IdentityFile={key} \
             -o IdentitiesOnly=yes -o IdentityAgent=none \"$@\"",
            which("ssh")
        ),
    );
    script(&dir.join("sftp"), &format!("exec {} \"$@\"", which("sftp")));
    script(&dir.join("scp"), &format!("exec {} \"$@\"", which("scp")));

    let targets = targets();
    let mut yaml = String::new();
    for (i, t) in targets.iter().enumerate() {
        writeln!(
            yaml,
            "- name: logs{i}\n  group: test\n  host: {host}\n  port: {}\n  user: {}\n  modules:\n    - type: files",
            t.port, t.user
        )
        .unwrap();
    }
    let engine = Engine::new(
        EngineConfig::for_tests(&dir, ssh),
        Settings::with_default_login("dev", ""),
        Catalog {
            servers: molecp_core::connections::servers_of(&yaml).unwrap(),
            ..Catalog::default()
        },
        Arc::new(NoAuth::default()),
        Arc::new(Quiet),
    );
    let files = EngineFiles(engine);
    let settings = Settings::default();

    let mut by_ip = Vec::new();
    for (i, t) in targets.iter().enumerate() {
        let connection = format!("logs{i}");
        let cache = dir.join(format!("cat{i}"));
        std::fs::create_dir_all(&cache).unwrap();
        let logs = Logs::new(cache);

        // nginx access log with rotated copies (.1, .2.gz): 404s per client, top 3
        let mut access = module("access", LogFormat::Pattern, format!("{}/nginx/access.log", t.dir));
        access.pattern = Some(COMBINED.into());
        let access = source(&connection, access);
        assert_eq!(logs.open(&files, &access).unwrap(), t.mode, "{connection}");
        let request = Request {
            query: Query::new(vec![condition("status", "=", json!(404))], None, None, None).unwrap(),
            mode: EvalMode::Aggregate(Aggregation::new(vec!["remote_addr".into()], None, Metric::Count, 3).unwrap()),
        };
        let lim = limits(&settings, &access.module);
        let report = logs.run(&files, &access, &request, &lim).unwrap();
        assert_eq!(report.outcome.groups.len(), 3, "{connection}: {report:?}");
        assert_eq!(report.outcome.unparsed, 0, "{connection}: {report:?}");
        if t.mode == Mode::Minimal {
            assert!(report.partial, "minimal mode reads only the current file");
            assert_eq!(report.files.len(), 1);
            assert_eq!(report.outcome.scanned, 1500);
        } else {
            assert_eq!(report.files.len(), 3, "{connection}: {report:?}");
            if t.mode == Mode::Full {
                // the reduced mode counts only what passed the server's grep prefilter
                assert_eq!(report.outcome.scanned, 3300, "{connection}: {report:?}");
            }
            by_ip.push((report.outcome.matched, report.outcome.groups.clone()));
        }

        // JSON lines with nested keys: errors of pro customers, newest first
        let events = source(
            &connection,
            module("events", LogFormat::Json, format!("{}/app/events.json", t.dir)),
        );
        let request = Request {
            query: Query::new(
                vec![
                    condition("level", "=", json!("error")),
                    condition("user.plan", "in", json!(["pro", "plus"])),
                ],
                None,
                None,
                None,
            )
            .unwrap(),
            mode: EvalMode::Rows {
                limit: 5,
                fields: None,
                by_time: false,
            },
        };
        let report = logs
            .run(&files, &events, &request, &limits(&settings, &events.module))
            .unwrap();
        assert_eq!(report.outcome.rows.len(), 5, "{connection}: {report:?}");
        assert!(
            report
                .outcome
                .rows
                .iter()
                .all(|r| r.r.get("level") == Some(&json!("error")))
        );
        assert!(report.outcome.rows.iter().all(|r| r.t.is_some()), "time field found");
        let catalog = logs.refresh_catalog(&files, &events).unwrap();
        let names: Vec<&str> = catalog.fields.iter().map(|f| f.name.as_str()).collect();
        assert!(
            names.contains(&"user.plan") && names.contains(&"client.ip"),
            "{names:?}"
        );
        let stored = serde_json::to_string(&catalog).unwrap();
        assert!(!stored.contains("192.0.2."), "the catalog holds no values: {stored}");

        // csv with a header and `;`: denied actions (i % 11 == 0 of 300 lines)
        let mut audit = module("audit", LogFormat::Csv, format!("{}/app/audit.csv", t.dir));
        audit.delimiter = CsvDelimiter::Semicolon;
        let audit = source(&connection, audit);
        let request = Request {
            query: Query::new(vec![condition("result", "=", json!("denied"))], None, None, None).unwrap(),
            mode: EvalMode::Rows {
                limit: 100,
                fields: Some(vec!["user".into(), "object".into()]),
                by_time: false,
            },
        };
        let report = logs
            .run(&files, &audit, &request, &limits(&settings, &audit.module))
            .unwrap();
        assert_eq!(report.outcome.matched, 28, "{connection}: {report:?}");

        // the 0600 file of root: a clear error, nothing read
        let secure = source(
            &connection,
            module("secure", LogFormat::Text, format!("{}/secure.log", t.dir)),
        );
        let failed = logs.run(&files, &secure, &request, &limits(&settings, &secure.module));
        assert!(
            failed.is_err() || failed.as_ref().is_ok_and(|r| r.outcome.scanned == 0),
            "{failed:?}"
        );
        logs.close(&files, &access);
    }
    if by_ip.len() == 2 {
        assert_eq!(by_ip[0], by_ip[1], "full and reduced mode count the same");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
