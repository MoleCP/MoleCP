//! The log runner (ADR 0062) end to end without ssh: a fake session runs the remote scripts with the local `/bin/sh`
//! – once with jq on the PATH (full mode), once with a PATH without jq (reduced mode: grep + gzip, evaluated here).
//! Both must count the same. Needs jq ≥ 1.6, gzip and GNU tools (CI Linux image, dev machines); skipped otherwise.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use molecp_core::connections::LogModule;
use molecp_core::log_format::{CsvDelimiter, LogFormat};
use molecp_core::models::AiAccess;
use molecp_data::access::{Listed, RemoteFiles, StreamEnd};
use molecp_data::logs::{LogSource, Logs, Mode, limits};
use molecp_engine::settings::Settings;
use molecp_logs::eval::{Aggregation, Metric, Mode as EvalMode, Request};
use molecp_logs::presets::COMBINED;
use molecp_logs::query::{Condition, Query};
use serde_json::json;

struct LocalServer {
    path_env: String,
    open: Mutex<HashMap<String, bool>>,
}

impl RemoteFiles for LocalServer {
    fn open(&self, key: &str, _: &str, _: &str, _: bool, _: bool) -> Result<String, String> {
        self.open.lock().unwrap().insert(key.to_owned(), true);
        Ok("/".into())
    }
    fn is_open(&self, key: &str) -> bool {
        self.open.lock().unwrap().contains_key(key)
    }
    fn close(&self, key: &str) {
        self.open.lock().unwrap().remove(key);
    }
    fn list(&self, _: &str, _: &str) -> Result<Vec<Listed>, String> {
        Err("no SFTP".into())
    }
    fn stat(&self, _: &str, _: &str) -> Result<Listed, String> {
        Err("no SFTP".into())
    }
    fn read(&self, _: &str, _: &str, _: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        Err("no SFTP".into())
    }
    fn run(&self, _: &str, _: &str, _: &[u8]) -> Result<String, String> {
        Err("unused".into())
    }
    fn run_stream(
        &self,
        _: &str,
        command: &str,
        stdin: &[u8],
        _: Duration,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<StreamEnd, String> {
        let mut child = Command::new("/bin/sh")
            .args(["-c", command])
            .env_clear()
            .env("PATH", &self.path_env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        child.stdin.take().unwrap().write_all(stdin).unwrap();
        let mut out = Vec::new();
        child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
        sink(&out);
        let o = child.wait_with_output().unwrap();
        Ok(StreamEnd {
            code: o.status.code().unwrap_or(-1),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
            stopped: false,
            timed_out: false,
        })
    }
}

fn tool_dir(dir: &Path, with_jq: bool) -> String {
    let bin = dir.join(if with_jq { "bin-jq" } else { "bin-nojq" });
    std::fs::create_dir_all(&bin).unwrap();
    for tool in [
        "sh", "cat", "gzip", "grep", "head", "tail", "find", "timeout", "nice", "tr", "stat", "uname", "jq",
    ] {
        if tool == "jq" && !with_jq {
            continue;
        }
        let found = ["/usr/bin", "/bin"]
            .iter()
            .map(|d| PathBuf::from(d).join(tool))
            .find(|p| p.exists());
        if let Some(p) = found {
            let _ = std::os::unix::fs::symlink(p, bin.join(tool));
        }
    }
    bin.to_string_lossy().into_owned()
}

fn access_line(i: usize) -> String {
    let ip = format!("192.0.2.{}", i % 7);
    let status = if i.is_multiple_of(3) { 404 } else { 200 };
    let hour = 8 + i / 60;
    format!(
        r#"{ip} - - [12/Dec/2026:{hour:02}:{:02}:00 +0000] "GET /p{} HTTP/1.1" {status} {} "-" "agent {}""#,
        i % 60,
        i % 5,
        100 + i,
        i % 2
    )
}

#[test]
fn full_and_reduced_modes_count_the_same() {
    let has = |t: &str| {
        Command::new(t)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if !has("jq") || !has("gzip") {
        eprintln!("jq / gzip missing – skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("molecp-logs-local-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("access.log");
    let old: String = (0..150).map(|i| access_line(i) + "\n").collect();
    let new: String = (150..300).map(|i| access_line(i) + "\n").collect();
    std::fs::write(dir.join("access.log.1"), old).unwrap();
    Command::new("gzip").arg(dir.join("access.log.1")).status().unwrap();
    std::fs::write(&log, new).unwrap();

    let module = LogModule {
        name: "access".into(),
        format: LogFormat::Pattern,
        path: Some(log.to_string_lossy().into_owned()),
        rotated: true,
        pattern: Some(COMBINED.into()),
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
    };
    let source = LogSource {
        id: "log:web/access".into(),
        connection: "web".into(),
        connection_id: "C1".into(),
        server: Some("web".into()),
        module,
        ai: AiAccess::Named,
        connect: true,
    };
    let lim = limits(&Settings::default(), &source.module);
    let request = Request {
        query: Query::new(
            vec![Condition::from_json(&json!({"field": "status", "value": 404})).unwrap()],
            None,
            None,
            None,
        )
        .unwrap(),
        mode: EvalMode::Aggregate(Aggregation::new(vec!["remote_addr".into()], None, Metric::Count, 3).unwrap()),
    };
    let mut results = Vec::new();
    for with_jq in [true, false] {
        let server = LocalServer {
            path_env: tool_dir(&dir, with_jq),
            open: Mutex::new(HashMap::new()),
        };
        let logs = Logs::new(dir.join(if with_jq { "cat-jq" } else { "cat-nojq" }));
        std::fs::create_dir_all(dir.join(if with_jq { "cat-jq" } else { "cat-nojq" })).unwrap();
        let mode = logs.open(&server, &source).unwrap();
        assert_eq!(mode, if with_jq { Mode::Full } else { Mode::Reduced });
        let report = logs.run(&server, &source, &request, &lim).unwrap();
        assert_eq!(report.files.len(), 2, "{report:?}");
        assert_eq!(report.outcome.matched, 100, "{report:?}");
        let catalog = logs.refresh_catalog(&server, &source).unwrap();
        assert_eq!(catalog.files.len(), 2);
        assert!(catalog.fields.iter().any(|f| f.name == "status"));
        assert_eq!(catalog.parsed_percent, 100);
        results.push(report.outcome.groups);
    }
    assert_eq!(results[0], results[1]);
    assert_eq!(results[0].len(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}
