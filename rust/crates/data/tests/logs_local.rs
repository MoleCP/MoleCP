//! The log runner (ADR 0062) end to end without ssh: a fake session runs the remote scripts with the local `/bin/sh`
//! – once with jq on the PATH (full mode), once with a PATH without jq (reduced mode: grep + gzip, evaluated here).
//! Both must count the same. Needs jq ≥ 1.6, gzip and GNU tools (CI Linux image, dev machines); skipped otherwise.
#![cfg(unix)] // runs the remote scripts with the local /bin/sh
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
    fn stat(&self, _: &str, path: &str) -> Result<Listed, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("{e}: no such file"))?;
        Ok(Listed {
            name: path.into(),
            kind: molecp_ssh::remote_cmd::ListedKind::File,
            size: Some(meta.len()),
            modified: None,
        })
    }
    fn read_from(&self, _: &str, path: &str, start: u64, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        use std::io::{Seek as _, SeekFrom};
        let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
        let mut buf = vec![0; 64 * 1024];
        loop {
            let n = file.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 || !sink(&buf[..n]) {
                return Ok(());
            }
        }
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
        "sh", "cat", "gzip", "grep", "head", "tail", "find", "timeout", "nice", "tr", "stat", "uname", "jq", "ls",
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

/// A wildcard file name (ADR 0062 addendum 2026-12-15): every matching log is read, nothing else in the folder; the
/// newest rows are chosen by time although the file written last holds the older lines.
#[test]
fn wildcard_reads_several_logs() {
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
    let dir = std::env::temp_dir().join(format!("molecp-logs-wildcard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let newer: String = (100..200).map(|i| access_line(i) + "\n").collect();
    let older: String = (0..100).map(|i| access_line(i) + "\n").collect();
    std::fs::write(dir.join("b.access.log"), newer).unwrap();
    Command::new("touch")
        .args(["-t", "202612120900"])
        .arg(dir.join("b.access.log"))
        .status()
        .unwrap();
    std::fs::write(dir.join("a.access.log"), older).unwrap();
    std::fs::write(dir.join("error.log"), "not an access line\n").unwrap();

    let module = LogModule {
        name: "sites".into(),
        format: LogFormat::Pattern,
        path: Some(format!("{}/*.access.log", dir.display())),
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
        id: "log:web/sites".into(),
        connection: "web".into(),
        connection_id: "C1".into(),
        server: Some("web".into()),
        module,
        ai: AiAccess::Named,
        connect: true,
    };
    let lim = limits(&Settings::default(), &source.module);
    let rows = Request {
        query: Query::new(vec![], None, None, None).unwrap(),
        mode: EvalMode::Rows {
            limit: 5,
            fields: None,
            by_time: false,
        },
    };
    for with_jq in [true, false] {
        let server = LocalServer {
            path_env: tool_dir(&dir, with_jq),
            open: Mutex::new(HashMap::new()),
        };
        let folder = dir.join(if with_jq { "cat-jq" } else { "cat-nojq" });
        std::fs::create_dir_all(&folder).unwrap();
        let logs = Logs::new(folder);
        logs.open(&server, &source).unwrap();
        assert!(logs.current(&server, &source).unwrap().ends_with("/a.access.log"));
        let report = logs.run(&server, &source, &rows, &lim).unwrap();
        assert_eq!(report.files.len(), 2, "{report:?}");
        assert_eq!(report.outcome.matched, 200, "{report:?}");
        let times: Vec<i64> = report.outcome.rows.iter().map(|r| r.t.unwrap()).collect();
        let last = report.outcome.last.unwrap();
        assert_eq!(
            times,
            (0..5).rev().map(|m| last - m * 60_000).collect::<Vec<_>>(),
            "with jq: {with_jq}"
        );
        let catalog = logs.refresh_catalog(&server, &source).unwrap();
        assert_eq!(catalog.files.len(), 2);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Data tab's live view (ADR 0062 addendum): appended lines arrive, a replaced file is read from its start,
/// conditions filter – over the shell script (`ls` + `tail -c`) and over "SFTP" (`stat` + `read_from`).
#[test]
fn live_view_follows_appends_and_rotation() {
    use molecp_data::log_live::{LiveRequest, LiveTails};
    use std::fmt::Write as _;
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("molecp-logs-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path_env = tool_dir(&dir, false);
    for mode in [Mode::Reduced, Mode::Minimal] {
        let log = dir.join(format!("{}.log", mode.as_str()));
        let mut old = String::new();
        for i in 0..2000 {
            writeln!(old, "{{\"n\":{i},\"level\":\"info\"}}").unwrap();
        }
        std::fs::write(&log, old).unwrap();
        let module = LogModule {
            name: "app".into(),
            format: LogFormat::Json,
            path: Some(log.to_string_lossy().into_owned()),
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
        };
        let parser = molecp_data::logs::parser_of(&module, &[], &[]).unwrap();
        let source = LogSource {
            id: "log-data:web/app".into(),
            connection: "web".into(),
            connection_id: "C1".into(),
            server: Some("web".into()),
            module,
            ai: AiAccess::Named,
            connect: true,
        };
        let server: Arc<dyn RemoteFiles> = Arc::new(LocalServer {
            path_env: path_env.clone(),
            open: Mutex::new(HashMap::new()),
        });
        let tails = LiveTails::default();
        let level = Condition::from_json(&json!({"field": "level", "op": "!=", "value": "debug"})).unwrap();
        tails
            .start(
                "web/app",
                server,
                LiveRequest {
                    path: log.to_string_lossy().into_owned(),
                    source,
                    mode,
                    parser,
                    query: Query::new(vec![level], None, None, None).unwrap(),
                    interval: Duration::from_secs(1),
                    transfer_cap: 100 << 20,
                },
            )
            .unwrap();
        let wait = |pred: &dyn Fn(&molecp_data::log_live::LivePoll) -> bool| {
            for _ in 0..100 {
                let p = tails.poll("web/app", 0).unwrap();
                assert!(p.error.is_none(), "{mode:?}: {:?}", p.error);
                if pred(&p) {
                    return p;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            unreachable!("{mode:?}: {:?}", tails.poll("web/app", 0));
        };
        // the start shows the end of the file (64 KB back), never a cut line
        let first = wait(&|p| p.matched > 0);
        assert!(first.rows.last().unwrap().r["n"] == json!(1999), "{mode:?}");
        assert!(first.rows.iter().all(|r| r.r.contains_key("n")));
        let seen = first.last;
        // appended lines, one of them filtered out, one written in two parts
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        f.write_all(b"{\"n\":2000,\"level\":\"debug\"}\n{\"n\":2001,\"level\":\"error\"}\n{\"n\":20")
            .unwrap();
        drop(f);
        let p = wait(&|p| p.last > seen);
        let rows: Vec<_> = p.rows.iter().filter(|r| r.seq > seen).collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].r["n"], json!(2001));
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        f.write_all(b"02,\"level\":\"warn\"}\n").unwrap();
        drop(f);
        let p = wait(&|p| p.rows.last().is_some_and(|r| r.r["n"] == json!(2002)));
        let seen = p.last;
        // rotation: the file is moved away and a new one starts
        std::fs::rename(&log, dir.join("old.log")).unwrap();
        std::fs::write(&log, "{\"n\":1,\"level\":\"info\"}\n").unwrap();
        let p = wait(&|p| p.last > seen);
        assert_eq!(p.rows.last().unwrap().r["n"], json!(1), "{mode:?}");
        assert_eq!(p.rotations, 1, "{mode:?}");
        tails.stop("web/app");
        assert!(!tails.poll("web/app", 0).is_some_and(|p| p.running));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
