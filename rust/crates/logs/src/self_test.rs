//! Self-test cases of log modules (ADR 0062) – check names are stable. The safety rules are fixed here: a request's
//! values stay data (inside the jq `$p` JSON, never program text), field names are checked, the `grep -F` prefilter
//! only carries plain words, the catalog keeps structure and never values, AI answers can mask addresses.

use molecp_core::check::Checks;
use molecp_core::log_format::{CsvDelimiter, LogFormat, LogPattern};
use serde_json::{Value, json};

use crate::catalog::sample_fields;
use crate::eval::{Mode, Request};
use crate::jq::{PROGRAM, params, version_ok};
use crate::mask::mask_text;
use crate::parse::{LineParser, Parsed};
use crate::presets::{COMBINED, detect};
use crate::query::{Condition, Query, prefilter};

const HOSTILE: &str = "'; rm -rf / ; $(id) `id` \" | env | input_filename \\";

pub fn run(c: &mut Checks) {
    values(c);
    formats(c);
    catalog(c);
    live(c);
    pointers(c);
}

fn pointers(c: &mut Checks) {
    use crate::tools::{Pointer, connection_pointer, keyword_pointer, overview_pointer};
    let sources = [
        Pointer {
            id: "log:web/access".into(),
            format: "pattern".into(),
            named: false,
        },
        Pointer {
            id: "log:web/audit".into(),
            format: "csv".into(),
            named: true,
        },
    ];
    let text = connection_pointer("web", &sources);
    c.expect(
        text.contains("log:web/access (pattern log)")
            && text.contains("log:web/audit (csv log, explicit only)")
            && text.contains("access_logs")
            && connection_pointer("web", &[]).is_empty()
            && keyword_pointer(&[]).is_empty()
            && keyword_pointer(&[("log:web/access".into(), "pattern log, fields: status".into())])
                .contains("- log:web/access: pattern log")
            && overview_pointer(0).is_empty()
            && overview_pointer(2).contains("2 log sources"),
        "logs: other tools point to the shared log sources",
    );
}

fn values(c: &mut Checks) {
    c.expect(
        Condition::from_json(&json!({"field": "a\"]|env|.[\"", "value": 1})).is_err()
            && Condition::from_json(&json!({"field": "$__loc__", "value": 1})).is_err()
            && Condition::from_json(&json!({"field": "a..b", "value": 1})).is_err(),
        "logs: condition fields must be field names",
    );
    let hostile = Condition::from_json(&json!({"field": "path", "op": "contains", "value": HOSTILE}));
    let query = hostile.map(|h| Query::new(vec![h], None, None, Some(HOSTILE)));
    let Ok(Ok(query)) = query else {
        c.expect(false, "logs: a hostile value is accepted as data");
        return;
    };
    let Ok(parser) = LineParser::new(LogFormat::Json, None, &[], CsvDelimiter::Comma, None, None) else {
        return;
    };
    let request = Request {
        query: query.clone(),
        mode: Mode::Rows {
            limit: 10,
            fields: None,
            by_time: false,
        },
    };
    let p = params(&parser, &request);
    c.expect(
        p["conds"][0]["v"] == Value::String(HOSTILE.to_owned()) && !PROGRAM.contains("rm -rf"),
        "logs: a hostile value stays a string inside the jq argument",
    );
    c.expect(
        ![
            "env",
            "$ENV",
            "input_filename",
            "include",
            "import",
            "test(",
            "match(",
            "splits(",
        ]
        .iter()
        .any(|w| PROGRAM.contains(w)),
        "logs: the jq program uses no environment, file names, modules or regular expressions",
    );
    let words: Vec<String> = prefilter(&query).into_iter().flat_map(|s| s.words).collect();
    c.expect(
        !words.is_empty()
            && words.iter().all(|w| {
                w.chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || " _.:-@,;=+".contains(ch))
            }),
        "logs: prefilter words hold only characters a log writer never escapes",
    );
    c.expect(
        Condition::from_json(&json!({"field": "ip", "op": "cidr", "value": "192.0.2.0/33"})).is_err()
            && Condition::from_json(&json!({"field": "ip", "op": "in", "value": []})).is_err()
            && Condition::from_json(&json!({"field": "ip", "value": {"$gt": 1}})).is_err(),
        "logs: ranges, lists and objects as values are refused",
    );
    c.expect(
        version_ok("jq-1.6") && version_ok("jq-1.7.1") && !version_ok("jq-1.5"),
        "logs: jq 1.6 or newer is the full mode",
    );
}

fn formats(c: &mut Checks) {
    c.expect(
        LogPattern::parse("{$(id)}").is_err() && LogPattern::parse("{a}{b}").is_err(),
        "logs: pattern placeholders are field names with text between them",
    );
    let parsed = LogPattern::parse(COMBINED)
        .ok()
        .and_then(|p| LineParser::new(LogFormat::Pattern, Some(&p), &[], CsvDelimiter::Comma, None, None).ok());
    let line = r#"192.0.2.9 - - [12/Dec/2026:09:14:05 +0100] "GET /?q=1 HTTP/1.1" 404 9 "-" "x \"y\"""#;
    c.expect(
        matches!(parsed.map(|p| p.parse(line)), Some(Parsed::Record(r))
            if r.fields.get("status") == Some(&json!(404)) && r.time == Some(1_797_063_245_000)),
        "logs: a Combined Log Format line is read with its time",
    );
    c.expect(
        detect(&[line]).first().is_some_and(|f| f.preset == "combined"),
        "logs: detection proposes the matching preset",
    );
    c.expect(
        mask_text("client 192.0.2.77 via 2001:db8:5:6::1") == "client 192.0.2.x via 2001:db8:5::x",
        "logs: AI answers can mask IPv4 and IPv6 addresses",
    );
}

fn catalog(c: &mut Checks) {
    let Ok(parser) = LineParser::new(LogFormat::Json, None, &[], CsvDelimiter::Comma, None, None) else {
        return;
    };
    let lines = [r#"{"by_ip":{"192.0.2.5":3},"user":"max@example.com","pw":"secret-value"}"#];
    let (fields, _) = sample_fields(&parser, &lines);
    let text = serde_json::to_string(&fields).unwrap_or_default();
    c.expect(
        !text.contains("192.0.2") && !text.contains("secret-value") && !text.contains("max@"),
        "logs: the catalog keeps field names and kinds, never values",
    );
}

fn live(c: &mut Checks) {
    use crate::live::{LiveFeed, Position, step};
    let at = Position {
        offset: Some(9_000),
        file: Some("7".into()),
    };
    let rotated = step(&at, 200, Some("8"), 4096, 1000);
    let behind = step(&at, 1_000_000, Some("7"), 4096, 1000);
    c.expect(
        rotated.rotated && rotated.start == 0 && behind.start == 1_000_000 - 4096 && behind.skipped > 0,
        "logs: live view reads a replaced file from its start and only the newest part when behind",
    );
    let Ok(parser) = LineParser::new(LogFormat::Json, None, &[], CsvDelimiter::Comma, None, None) else {
        return;
    };
    let Ok(query) = Query::new(Vec::new(), None, None, None) else {
        return;
    };
    let mut feed = LiveFeed::new(parser, query, 10);
    feed.feed(format!("{HOSTILE}\n").as_bytes(), false);
    let (rows, _) = feed.after(0, 10);
    c.expect(
        rows.len() == 1 && rows[0].r.get("line") == Some(&Value::String(HOSTILE.to_owned())),
        "logs: a live line the format cannot read is shown as text, never run",
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn self_test_passes() {
        let mut c = molecp_core::check::Checks::default();
        super::run(&mut c);
        assert_eq!(c.results.len(), 14);
        assert!(c.failures().is_empty(), "{:?}", c.failures());
    }
}
