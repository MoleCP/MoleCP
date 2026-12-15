//! The jq program against the local evaluator on the same lines (ADR 0062): both must give the same `Outcome`.
//! Runs only where `jq` ≥ 1.6 is installed (CI images and the dev machines have it); prints a note otherwise.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stderr,
    clippy::many_single_char_names,
    clippy::needless_pass_by_value
)]

use std::io::Write as _;
use std::process::{Command, Stdio};

use molecp_core::log_format::{CsvDelimiter, LogFormat, LogPattern};
use molecp_logs::eval::{Aggregation, Bucket, Evaluator, Metric, Mode, Outcome, Request};
use molecp_logs::jq::{PROGRAM, params, version_ok};
use molecp_logs::parse::LineParser;
use molecp_logs::query::{Condition, Query};
use serde_json::{Value, json};

fn jq_available() -> bool {
    Command::new("jq")
        .arg("--version")
        .output()
        .is_ok_and(|o| version_ok(&String::from_utf8_lossy(&o.stdout)))
}

fn run_jq(parser: &LineParser, request: &Request, input: &str) -> Outcome {
    let mut child = Command::new("jq")
        .args(["-n", "-R", "-c", "--argjson", "p"])
        .arg(params(parser, request).to_string())
        .arg(PROGRAM)
        .env("HOME", "/nonexistent")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "jq failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn local(parser: &LineParser, request: &Request, input: &str) -> Outcome {
    let mut e = Evaluator::new(parser, request);
    input.lines().for_each(|l| e.feed(l));
    e.finish()
}

fn cond(v: Value) -> Condition {
    Condition::from_json(&v).unwrap()
}

fn requests(conds: Vec<Condition>, group: &[&str], metric: Metric) -> Vec<Request> {
    let q = Query::new(conds, None, None, None).unwrap();
    vec![
        Request {
            query: q.clone(),
            mode: Mode::Rows {
                limit: 3,
                fields: None,
                by_time: false,
            },
        },
        Request {
            query: q.clone(),
            mode: Mode::Aggregate(
                Aggregation::new(group.iter().map(|g| (*g).to_owned()).collect(), None, metric.clone(), 3).unwrap(),
            ),
        },
        Request {
            query: q,
            mode: Mode::Aggregate(Aggregation::new(vec![], Some(Bucket::Hour), metric, 5).unwrap()),
        },
    ]
}

fn compare(parser: &LineParser, reqs: &[Request], input: &str) {
    for r in reqs {
        let a = run_jq(parser, r, input);
        let b = local(parser, r, input);
        if std::env::var_os("MOLECP_SHOW_JQ").is_some() {
            eprintln!("{}", serde_json::to_string(&a).unwrap());
        }
        assert_eq!(a, b, "request {r:?}");
    }
}

const ACCESS: &str = r#"192.0.2.10 - - [12/Dec/2026:09:14:05 +0100] "GET /admin HTTP/1.1" 404 153 "-" "curl/8.5"
192.0.2.11 - max [12/Dec/2026:09:15:05 +0100] "POST /login HTTP/1.1" 200 12 "https://shop.example.com/" "Mozilla/5.0 (X11) \"quoted\""
192.0.2.10 - - [12/Dec/2026:10:01:00 +0100] "GET /wp-login.php HTTP/1.1" 404 153 "-" "curl/8.5"
not an access log line
198.51.100.4 - - [12/Dec/2026:11:00:00 -0230] "GET /é HTTP/2.0" 404 - "-" "Bot Ünïcode"
192.0.2.10 - - [12/Dec/2026:11:30:00 +0100] "GET / HTTP/1.1" 301 0 "-" "curl/8.5"
"#;

#[test]
fn jq_matches_local() {
    if !jq_available() {
        eprintln!("jq ≥ 1.6 not installed – skipped");
        return;
    }
    let pattern = LogPattern::parse(
        r#"{remote_addr} - {remote_user} [{time_local:%d/%b/%Y:%H:%M:%S %z}] "{request}" {status} {body_bytes_sent} {http_referer:quoted} {http_user_agent:quoted}"#,
    )
    .unwrap();
    let p = LineParser::new(LogFormat::Pattern, Some(&pattern), &[], CsvDelimiter::Comma, None, None).unwrap();
    compare(
        &p,
        &requests(
            vec![cond(json!({"field": "status", "value": 404}))],
            &["remote_addr"],
            Metric::Count,
        ),
        ACCESS,
    );
    compare(
        &p,
        &requests(
            vec![cond(
                json!({"field": "remote_addr", "op": "cidr", "value": "192.0.2.0/24"}),
            )],
            &["remote_addr", "status"],
            Metric::Sum("body_bytes_sent".into()),
        ),
        ACCESS,
    );
    compare(
        &p,
        &requests(
            vec![cond(
                json!({"field": "http_user_agent", "op": "contains", "value": "BOT"}),
            )],
            &["request"],
            Metric::Max("status".into()),
        ),
        ACCESS,
    );
    let window = Query::new(vec![], Some(1_797_063_245_000), Some(1_797_070_000_000), Some("GET")).unwrap();
    compare(
        &p,
        &[Request {
            query: window,
            mode: Mode::Rows {
                limit: 10,
                fields: Some(vec!["remote_addr".into(), "status".into()]),
                by_time: false,
            },
        }],
        ACCESS,
    );

    let json_lines = r#"{"ts":"2026-12-12T08:00:00.5Z","level":"error","http":{"status":500,"ms":12.5},"user":"bob"}
{"ts":"2026-12-12T08:30:00+01:00","level":"info","http":{"status":200,"ms":3},"tags":["a"]}
{"ts":1765529000,"level":"error","http":{"status":502,"ms":99.25}}
[1,2,3]
{"ts":"garbage","level":"warn","http":{}}
"#;
    let mut j = LineParser::new(LogFormat::Json, None, &[], CsvDelimiter::Comma, None, None).unwrap();
    j.resolve_time(&json_lines.lines().collect::<Vec<_>>());
    compare(
        &j,
        &requests(
            vec![cond(json!({"field": "level", "value": "error"}))],
            &["http.status"],
            Metric::Avg("http.ms".into()),
        ),
        json_lines,
    );
    // several files of a wildcard path one after another: the newest rows by time, lines without one oldest
    for limit in [1, 2, 3] {
        compare(
            &j,
            &[Request {
                query: Query::default(),
                mode: Mode::Rows {
                    limit,
                    fields: None,
                    by_time: true,
                },
            }],
            json_lines,
        );
    }
    compare(
        &j,
        &requests(
            vec![cond(json!({"field": "http.ms", "op": ">=", "value": 3}))],
            &["level"],
            Metric::Min("http.ms".into()),
        ),
        json_lines,
    );

    let logfmt = "time=2026-12-12T08:00:00Z level=warn msg=\"disk \\\"almost\\\" full\" pct=91.5 retry\nlevel=info msg=ok code=007\nplain words\nlevel=error msg=\"open\n";
    let mut l = LineParser::new(LogFormat::Logfmt, None, &[], CsvDelimiter::Comma, None, None).unwrap();
    l.resolve_time(&logfmt.lines().collect::<Vec<_>>());
    compare(
        &l,
        &requests(
            vec![cond(json!({"field": "level", "op": "!=", "value": "debug"}))],
            &["level"],
            Metric::Count,
        ),
        logfmt,
    );

    let csv = "ts;user;host;query\n2026-12-12 08:00:00;bob;192.0.2.9;\"SELECT 1; \"\"x\"\"\"\n2026-12-12 09:00:00;max;192.0.2.8;UPDATE t\nts;user;host;query\n2026-12-12 09:30:00;bob;192.0.2.9;\"broken\n";
    let mut c = LineParser::new(
        LogFormat::Csv,
        None,
        &[],
        CsvDelimiter::Semicolon,
        Some("ts"),
        Some("ts;user;host;query"),
    )
    .unwrap();
    c.resolve_time(&csv.lines().collect::<Vec<_>>());
    compare(
        &c,
        &requests(
            vec![cond(json!({"field": "user", "op": "in", "value": ["bob", "eve"]}))],
            &["host"],
            Metric::Count,
        ),
        csv,
    );

    let text =
        "2026/12/12 08:00:00 [error] 12#12: *1 open() failed\n2026/12/12 09:00:00 [warn] 12#12: slow\ncontinued line\n";
    let mut t = LineParser::new(LogFormat::Text, None, &[], CsvDelimiter::Comma, None, None).unwrap();
    t.resolve_time(&text.lines().collect::<Vec<_>>());
    compare(
        &t,
        &requests(
            vec![cond(json!({"field": "line", "op": "contains", "value": "[error]"}))],
            &["line"],
            Metric::Count,
        ),
        text,
    );
}
