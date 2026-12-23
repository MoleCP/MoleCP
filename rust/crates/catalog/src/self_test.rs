//! Self-test cases of this crate (`mcpScope`, ADR 0025) – check names are stable.

use molecp_core::check::Checks;
use serde_json::{Value, json};

use crate::mcp::{in_connect, not_in_connect_note};

pub fn run(c: &mut Checks) {
    mcp_scope(c);
    remote_gateway(c);
    remote_data(c);
    files(c);
    mcp_log(c);
    glossary_scopes(c);
    parallel(c);
}

/// Parallel calls (ADR 0068): a batch only reads, and its limits stay in range.
fn parallel(c: &mut Checks) {
    use crate::parallel::{Limits, parse_calls};
    let batch = |tool: &str| json!({"calls": [{"tool": tool}, {"tool": "find_data"}]});
    c.expect(
        [
            "connect_server",
            "access_files",
            "access_logs",
            "propose_config_change",
            "save_file_summary",
            "run_parallel",
            "call_tool",
        ]
        .iter()
        .all(|t| parse_calls(&batch(t), 16, &[]).is_err())
            && parse_calls(&batch("shop__mcp__drop"), 16, &["shop__mcp__drop".to_owned()]).is_err()
            && parse_calls(&batch("search_logs"), 16, &[]).is_ok(),
        "parallel: a batch refuses calls that ask the user or write",
    );
    let wild = Limits {
        enabled: false,
        overall: 0,
        per_server: 99,
        max_calls: 999,
        wait_seconds: 99_999,
    }
    .clamped();
    c.expect(
        wild.effective_overall() == 1 && wild.per_server <= 4 && wild.max_calls <= 32 && wild.wait_seconds <= 600,
        "parallel: limits stay in range, switched off = one call at a time",
    );
    let exclusive = |tool: &str, arguments: Value| crate::parallel::slot(tool, &arguments).map(|s| s.exclusive);
    c.expect(
        exclusive("search_logs", json!({"source": "web1/access"})) == Some(true)
            && exclusive("query", json!({"server": "db1"})) == Some(true)
            && exclusive("read_file", json!({"source": "files:web1", "path": "a"})) == Some(true)
            && exclusive("shop__docs__search", json!({})) == Some(false)
            && exclusive("api_call", json!({"api": "shop/billing", "operation": "getInvoice"})) == Some(false),
        "parallel: one call per log / database / file source, remote MCP and API calls share their target",
    );
}

/// Glossary scopes and bound tables (ADR 0042): names only, a moved table is still found, scoped rules stay scoped.
fn glossary_scopes(c: &mut Checks) {
    use crate::glossary::{GlossaryEntry, SourceScope, load};
    use crate::search::rules_text_for_server;
    c.expect(
        ["-oProxyCommand=x", "a b", "a/b/c", "a\nb", "a;b", "/x", "x/"]
            .iter()
            .all(|bad| SourceScope::parse(bad).is_err())
            && SourceScope::parse("reports1/mysql").is_ok(),
        "glossary: scopes and bound sources are connection[/module] names only",
    );
    c.expect(
        load("- term: A\n  scope: \"-x\"\n").is_err()
            && load("- term: A\n  tables:\n    - table: s.t\n      source: \"a b\"\n").is_err()
            && load("- term: A\n  scope: r1\n  tables:\n    - table: s.t\n      source: r1/pg\n").is_ok(),
        "glossary: a file with an invalid scope or source is refused",
    );
    let first = SourceScope::parse("reports1/mysql").ok();
    c.expect(
        first
            .as_ref()
            .is_some_and(|s| s.matches("reports1", Some("mysql")) && !s.matches("reports10", Some("mysql"))),
        "glossary: a module scope matches the first database by its module label",
    );
    let rule = GlossaryEntry {
        term: "R".into(),
        scopes: vec!["live".into()],
        instructions: "x".into(),
        always: true,
        ..GlossaryEntry::new()
    };
    let rules = [rule];
    c.expect(
        rules_text_for_server(&rules, &json!({"id": "other"})).is_empty()
            && !rules_text_for_server(&rules, &json!({"id": "live/pg", "module": "pg"})).is_empty(),
        "glossary: scoped team rules come only with answers about their sources",
    );
    // ADR 0044: a glossary dedicated to a database
    let dedicated = load("scope: reports1\nterms:\n  - term: A\n  - term: B\n    scope: reports1/pg\n");
    c.expect(
        dedicated.as_ref().is_ok_and(|f| {
            let e = f.effective_entries();
            e[0].scopes == ["reports1"] && e[1].scopes == ["reports1/pg"]
        }) && load("scope: reports1\nterms:\n  - term: A\n    scope: archive\n").is_err()
            && load("scope: \"a b\"\nterms:\n").is_err(),
        "glossary: a dedicated file's scope applies to its terms, a term outside it is refused",
    );
}

/// MCP activity log (ADR 0040): requests only, the user's no is kept, retention by the file's date.
fn mcp_log(c: &mut Checks) {
    use crate::mcp_log::{BUSY_LINGER_MS, Entry, MAX_REQUEST_CHARS, Status, busy, cap, describe, expired};
    let summary = describe(
        "save_file_summary",
        &json!({"source": "files:a", "path": "x", "summary": "Max Mustermann, Straße 1"}),
    );
    c.expect(
        summary.2.as_deref() == Some("x") && describe("unknown_tool", &json!({"sql": "x"})).2.is_none(),
        "mcp log: records requests, never summaries or unknown tools' arguments",
    );
    c.expect(
        cap(&"a".repeat(MAX_REQUEST_CHARS * 2)).chars().count() < MAX_REQUEST_CHARS + 20,
        "mcp log: request texts are capped",
    );
    let mut entry = Entry::start(
        "1-1".into(),
        0,
        String::new(),
        1,
        "connect_server",
        &json!({"server": "a"}),
    );
    entry.set_status(Status::Denied);
    entry.finish(Some("denied"), 1, None);
    c.expect(
        entry.status == Status::Denied,
        "mcp log: a denial is not overwritten by the generic error",
    );
    let running = Entry::start(
        "1-2".into(),
        1_000,
        String::new(),
        1,
        "query",
        &json!({"sql": "SELECT 1"}),
    );
    let ended_at = 1; // `entry` started at 0 and took 1 ms; `running` has no end
    c.expect(
        busy([&running], 1_000_000)
            && busy([&entry], ended_at + BUSY_LINGER_MS - 1)
            && !busy([&entry], ended_at + BUSY_LINGER_MS)
            && !busy(std::iter::empty(), 0),
        "mcp log: tray badge while a call runs and shortly after it ended",
    );
    c.expect(
        expired("mcp-2026-11-21.jsonl", "2026-11-28", 7)
            && !expired("mcp-2026-11-22.jsonl", "2026-11-28", 7)
            && !expired("glossary.yaml", "2026-11-28", 1),
        "mcp log: retention by the date in the file name, foreign files never",
    );
}

/// Files for AI assistants (ADR 0037): paths stay inside the source, summaries need the read version and pass the
/// personal-data check.
fn files(c: &mut Checks) {
    use crate::files::{
        Attachment, EntryKind, FileCatalog, FileContent, FileEntry, IMAGE_LIMIT, check_summary, content_kind,
        read_limit_bytes, relative_path, resource_uri, sha256_hex,
    };
    c.expect(
        relative_path("/srv/data", "../etc/passwd").is_err()
            && relative_path("/srv/data", "/srv/database/x").is_err()
            && relative_path("/srv/data", "a/\nb").is_err()
            && relative_path("/srv/data", "/srv/data/a/./b").as_deref() == Ok("a/b"),
        "files: paths cannot leave the source's root",
    );
    let mut catalog = FileCatalog::new("files:x", "x", "/r");
    catalog.merge(
        "",
        vec![FileEntry::new("a.txt", EntryKind::File, Some(3), Some(1))],
        1,
        None,
    );
    let unread = catalog
        .set_summary("a.txt", &sha256_hex(b"abc"), "x".into(), 2, None)
        .is_err();
    catalog.set_hash("a.txt", Some(3), Some(1), sha256_hex(b"abc"));
    let wrong = catalog
        .set_summary("a.txt", &sha256_hex(b"abd"), "x".into(), 2, None)
        .is_err();
    let right = catalog
        .set_summary("a.txt", &sha256_hex(b"abc"), "x".into(), 2, None)
        .is_ok();
    c.expect(
        unread && wrong && right,
        "files: a summary needs the hash of the version that was read",
    );
    c.expect(
        check_summary("Contact max.mustermann@example.com").is_err()
            && check_summary("IBAN DE89 3704 0044 0532 0130 00").is_err()
            && check_summary("password=hunter2").is_err()
            && check_summary("Monthly revenue per plan, CSV with 12 columns").is_ok(),
        "files: summaries with personal data or secrets are refused",
    );
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    c.expect(
        content_kind("a.png", png) == FileContent::Image("image/png")
            && content_kind("photo", &[0xFF, 0xD8, 0xFF, 0xE0]) == FileContent::Image("image/jpeg")
            && content_kind("notes.txt", "Grüße\n".as_bytes()) == FileContent::Text
            && content_kind("x.pdf", b"%PDF-1.4\n1 0 obj") == FileContent::Binary("application/pdf")
            && content_kind("t.XLSX", b"PK\x03\x04\x14\0")
                == FileContent::Binary("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
            && content_kind("a.zip", b"PK\x03\x04\x14\0") == FileContent::Binary("application/zip")
            && content_kind("random.bin", &[0, 1, 2, 0xFF]) == FileContent::Binary("application/octet-stream")
            && content_kind("fake.txt", png) == FileContent::Image("image/png"),
        "files: content kind by magic bytes first, then extension",
    );
    let big = Attachment::of(FileContent::Image("image/png"), "s", "a.png", vec![0; IMAGE_LIMIT + 1]);
    let small = Attachment::of(FileContent::Image("image/png"), "s", "a.png", vec![0; 4]);
    c.expect(
        small.as_ref().is_some_and(Attachment::is_image)
            && big.as_ref().is_some_and(|a| !a.is_image() && a.mime() == "image/png")
            && Attachment::of(FileContent::Text, "s", "a.txt", vec![b'a']).is_none()
            && !format!("{small:?}").contains("[0"),
        "files: images go as images up to the limit, bigger ones as a file; no content in Debug",
    );
    c.expect(
        resource_uri("files:reports1/mount", "/Q1 2026/Ümsatz.xlsx")
            == "molecp://files/files%3Areports1%2Fmount/Q1%202026/%C3%9Cmsatz.xlsx"
            && read_limit_bytes(None, 10) == 10 * 1024 * 1024
            && read_limit_bytes(Some(2), 10) == 2 * 1024 * 1024
            && read_limit_bytes(Some(0), 10) == 1024 * 1024
            && read_limit_bytes(None, 100_000) == 100 * 1024 * 1024,
        "files: resource URIs are encoded; the module's size limit wins and is bounded",
    );
}

/// Remote MCP gateway (ADR 0034): PKCE, URLs the app may call, the tool review.
fn remote_gateway(c: &mut Checks) {
    use crate::remote::{Access, RemoteTool, Reviewed, ToolState, parse_auth_server, pkce_challenge};
    c.expect(
        pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk") == "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
        "remote mcp: PKCE S256 challenge (RFC 7636 example)",
    );
    c.expect(
        parse_auth_server(&json!({"authorization_endpoint": "file:///x", "token_endpoint": "https://a/t"})).is_err(),
        "remote mcp: login server endpoints must be http/https",
    );
    let tool = RemoteTool {
        name: "query".into(),
        description: "read".into(),
        schema: String::new(),
        read_only_hint: Some(true),
    };
    let reviewed = Reviewed {
        fingerprint: tool.fingerprint(),
        access: Access::Read,
    };
    let mut changed = tool.clone();
    changed.description = "now deletes".into();
    c.expect(
        ToolState::of(&tool, None).offered(true).is_none()
            && ToolState::of(&tool, Some(&reviewed)).offered(false) == Some(Access::Read)
            && ToolState::of(&changed, Some(&reviewed)).offered(true).is_none(),
        "remote mcp: only reviewed, unchanged tools are offered (readOnlyHint is a suggestion)",
    );
    let write = Reviewed {
        fingerprint: tool.fingerprint(),
        access: Access::Write,
    };
    c.expect(
        ToolState::of(&tool, Some(&write)).offered(false).is_none(),
        "remote mcp: write tools only with write access",
    );
}

/// MCP servers in the Data tab (ADR 0036): only callable tools are used, answers become rows, forms check input.
fn remote_data(c: &mut Checks) {
    use crate::remote::RemoteTool;
    use crate::remote_data::{DataRoles, RoleChoice, answer, arguments, data_tools, form};
    let tool = |name: &str, schema: serde_json::Value| RemoteTool {
        name: name.into(),
        description: String::new(),
        schema: schema.to_string(),
        read_only_hint: None,
    };
    let tools = [
        tool(
            "query",
            json!({"properties": {"sql": {"type": "string"}}, "required": ["sql"]}),
        ),
        tool(
            "list_tables",
            json!({"properties": {"token": {"type": "string"}}, "required": ["token"]}),
        ),
    ];
    let found = data_tools(&tools, &DataRoles::default());
    c.expect(
        found.query.is_some_and(|q| q.argument.as_deref() == Some("sql")) && found.list_tables.is_none(),
        "remote data: tools needing arguments the Data tab can't fill are not used",
    );
    let chosen = DataRoles {
        tables: Some(RoleChoice::Tool("rebuild_cache".into())),
        query: Some(RoleChoice::Off),
    };
    let found = data_tools(&tools, &chosen);
    c.expect(
        found.query.is_none() && found.list_tables.is_none(),
        "remote data: a chosen tool outside the tools confirmed for read is not used",
    );
    let rows = answer(&json!({"content": [{"type": "text", "text": "a\tb\n1\tNULL"}]})).table;
    c.expect(
        rows.is_some_and(|r| r.rows == vec![vec![Some("1".to_owned()), None]]),
        "remote data: tab separated answers become rows (NULL = NULL)",
    );
    let fields = form(&json!({"properties": {"n": {"type": "integer"}}, "required": ["n"]}).to_string());
    let mut values = std::collections::BTreeMap::new();
    values.insert("n".to_owned(), "1; DROP".to_owned());
    c.expect(
        arguments(&fields, &values).is_err(),
        "remote data: tool browser checks the argument types",
    );
}

fn mcp_scope(c: &mut Checks) {
    let servers = [
        json!({"id": "ticked", "connect": true}),
        json!({"id": "other", "connect": false}),
        json!({"id": "unmarked"}),
    ];
    let ids: Vec<String> = in_connect(&servers)
        .iter()
        .filter_map(|s| s.get("id").and_then(|v| v.as_str()).map(str::to_owned))
        .collect();
    c.expect(
        ids == ["ticked"],
        "mcp: lists only Connect servers (no flag = not listed)",
    );
    c.expect(
        not_in_connect_note(&servers[1]).contains("not selected for Connect"),
        "mcp: named server outside Connect gets a note",
    );
    c.expect(
        not_in_connect_note(&servers[0]).is_empty() && not_in_connect_note(&servers[2]).is_empty(),
        "mcp: no note for Connect servers",
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn self_test_passes() {
        let mut c = molecp_core::check::Checks::default();
        super::run(&mut c);
        assert_eq!(c.results.len(), 30);
        assert!(c.failures().is_empty(), "{:?}", c.failures());
    }
}
