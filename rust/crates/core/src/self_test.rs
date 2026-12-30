//! Self-test cases of this crate (YAML, connections files as untrusted input, login resolution).

use crate::check::Checks;
use crate::config::{self, GlobalOptions, PersonalLogin};
use crate::connections;
use crate::models::{LoginAuth, ServerEntry, source_server_id};
use crate::yaml;

pub fn run(c: &mut Checks) {
    yaml_cases(c);
    servers_file(c);
    logins(c);
    database_sources(c);
    reset(c);
    transport(c);
    cloud_access(c);
    file_modules(c);
    mariadb(c);
    clickhouse_http(c);
    sqlite_modules(c);
    ssh_config_reader(c);
    ssh_config_import(c);
    ssh_options(c);
    update_check(c);
    search_texts(c);
    monitor_checks(c);
    log_modules(c);
    proposals(c);
    connection_versions(c);
    merged_connections(c);
    data_rules(c);
}

/// Merging two connections (ADR 0086) must not open anything: rules add up, no module reaches another team.
fn merged_connections(c: &mut Checks) {
    use crate::connections::ModuleKind;
    use crate::merge::{Choices, duplicates, merge};
    use crate::models::AiAccess;
    let item = |id: &str, team: &str, port: u16, rules: &str| {
        format!(
            "- id: {id}\n  name: n{id}\n  teams:\n    - {team}\n  host: h.example.com\n  modules:\n    - type: database\n      name: db\n\
             \x20     engine: mysql\n      local-port: {port}\n      target: 127.0.0.1:3306\n{rules}    - type: forward\n      name: web{id}\n\
             \x20     local-port: 4{port}\n      target: 127.0.0.1:{port}\n"
        )
    };
    let text = format!(
        "format: molecp-connections\nversion: 2\nconnections:\n{}{}",
        item("A", "finance", 3301, "      exclude:\n        - shop.a\n"),
        item("B", "sales", 3302, "      ai: off\n      exclude:\n        - shop.b\n"),
    );
    let merged = connections::load(&text).ok().and_then(|f| {
        c.expect(duplicates(&f.connections) == [(0, 1)], "merge: same server found");
        merge(&f, ("A", "B"), (None, None), &Choices::default()).ok()
    });
    let Some(connection) = merged.as_ref().and_then(|m| m.file.connections.first()) else {
        c.expect(false, "merge: fixture merges");
        return;
    };
    c.expect(
        merged.as_ref().is_some_and(|m| m.file.problem().is_none()) && connection.names == ["nA", "nB"],
        "merge: valid, the former name stays an ssh name",
    );
    c.expect(
        matches!(&connection.modules[0].kind, ModuleKind::Database(d) if d.rules.exclude == ["shop.a", "shop.b"] && d.ai == AiAccess::Off),
        "merge: a database in both keeps the rules of both and the stricter AI access",
    );
    let teams = |i: usize| connection.module_teams(&connection.modules[i]);
    c.expect(
        teams(0) == ["finance", "sales"] && teams(1) == ["finance"] && teams(2) == ["sales"],
        "merge: no module reaches a team it was not shared with",
    );
}

/// Data rules in connections.yaml (ADR 0083): checked like every untrusted value, and an older app must not read a file
/// whose protection it would ignore.
fn data_rules(c: &mut Checks) {
    use crate::connections::ModuleKind;
    use crate::data_rule::{hidden_in, keep, loosened, renamed_keys};
    let file = |rules: &str, engine: &str| {
        format!(
            "format: molecp-connections\nversion: 1\nconnections:\n- id: A\n  name: a\n  host: a\n  modules:\n    - type: database\n\
             \x20     name: db\n      engine: {engine}\n      local-port: 33238\n      target: 127.0.0.1:3306\n{rules}"
        )
    };
    let rules = "      exclude:\n        - shop.customers.email\n        - '*.*.iban'\n      new-columns: review\n";
    let (Ok(with), Ok(without)) = (
        connections::load(&file(rules, "mysql")),
        connections::load(&file("", "mysql")),
    ) else {
        c.expect(false, "data rules: fixture loads");
        return;
    };
    let text = connections::render(&with);
    c.expect(
        text.contains("version: 2") && connections::load(&text).is_ok_and(|f| connections::render(&f) == text),
        "data rules: a file with rules is version 2 and round-trips",
    );
    c.expect(
        connections::render(&without).contains("version: 1"),
        "data rules: a file without rules stays readable for older versions",
    );
    let refused = [
        ("      exclude:\n        - customers\n", "mysql"),
        ("      exclude:\n        - 'shop.cust*'\n", "mysql"),
        ("      exclude:\n        - '*.*'\n", "mysql"),
        ("      new-columns: revew\n", "mysql"),
        ("      new-columns: review\n", "redis"),
        ("      exclude:\n        - '*'\n", "redis"),
        ("      exclude:\n        - a.b.c.d\n", "mongodb"),
        ("      exclude:\n        - session:*\n", "clickhouse"),
    ];
    c.expect(
        refused.iter().all(|(r, e)| connections::load(&file(r, e)).is_err()),
        "data rules: typos and engines without the check are refused",
    );
    let keys = file(
        "      exclude:\n        - session:*\n        - 'user:*->password'\n",
        "redis",
    );
    c.expect(
        connections::load(&keys).is_ok_and(|f| connections::render(&f).contains("version: 2")),
        "data rules: Redis takes key patterns and hash fields",
    );
    let (old, new) = (&with.connections[0], &without.connections[0]);
    c.expect(
        loosened(old, new).len() == 3 && loosened(new, old).is_empty(),
        "data rules: a dropped rule is a risk, a new one is not",
    );
    let mut renamed = new.clone();
    if let ModuleKind::Database(d) = &mut renamed.modules[0].kind {
        d.name = "other".into();
    }
    c.expect(
        loosened(old, &renamed).len() == 3,
        "data rules: a renamed module without its rules is a risk",
    );
    let mut to = without.clone();
    to.connections[0] = renamed.clone();
    c.expect(
        renamed_keys(&with, &to) == [("a/db".to_owned(), "a/other".to_owned())],
        "data rules: own rules follow a renamed module",
    );
    let mut proposed = hidden_in(old);
    c.expect(
        proposed.data_rules().is_empty() && keep(Some(old), &mut proposed).is_ok() && proposed == *old,
        "data rules: an AI proposal neither shows nor changes them",
    );
    c.expect(
        keep(Some(old), &mut renamed).is_err() && keep(None, &mut old.clone()).is_err(),
        "data rules: an AI proposal cannot rename the module or bring own rules",
    );
}

/// Earlier versions of connections.yaml (ADR 0082): the web view names a version by its file name – nothing else may
/// pass; a version is never lost to a clock set back, never written twice, and survives Clear Cache.
fn connection_versions(c: &mut Checks) {
    use crate::reset::{is_early_leftover, is_rebuilt_catalog};
    use crate::versions::{FOLDER, VersionId, needed, next_time};
    c.expect(
        VersionId::parse("1766577600123-import.yaml").is_some_and(|v| v.file_name() == "1766577600123-import.yaml"),
        "versions: a version's file name",
    );
    let refused = [
        "../connections.yaml",
        "1766577600123-../x.yaml",
        "/etc/passwd",
        "-1-edited.yaml",
        "+1-edited.yaml",
        "01-edited.yaml",
        "1-other.yaml",
        "1-edited.yaml/..",
        "99999999999999999999-edited.yaml",
        "",
    ];
    c.expect(
        refused.iter().all(|n| VersionId::parse(n).is_none()),
        "versions: no other name (path, unknown reason, another spelling of the number)",
    );
    c.expect(
        needed(b"a", b"b", None)
            && needed(b"a", b"b", Some(b"x"))
            && !needed(b"a", b"a", None)
            && !needed(b"a", b"b", Some(b"a")),
        "versions: none without a change, none twice",
    );
    c.expect(
        next_time(5, VersionId::parse("9-ai.yaml")) == 10,
        "versions: the order holds when the clock was set back",
    );
    c.expect(
        !is_early_leftover(FOLDER) && !is_rebuilt_catalog(FOLDER),
        "reset: Clear Cache keeps the versions of connections.yaml",
    );
}

/// Configuration changes proposed by AI assistants (ADR 0065): the app names the change from the difference, never
/// from the assistant's words – a moved host is a change with a risk line, a new module only an extension.
fn proposals(c: &mut Checks) {
    use crate::proposal::{self, ChangeKind};
    let old = "- id: A1\n  name: db\n  host: db.example.com\n  modules:\n    - type: terminal\n    - type: files\n";
    let kind = |new: &str| proposal::diff(Some(old), new, &proposal::CONNECTIONS).map(|d| d.kind);
    c.expect(
        kind(&format!(
            "{old}    - type: forward\n      name: web\n      local-port: 48300\n      target: 127.0.0.1:80\n"
        )) == Ok(ChangeKind::Extend),
        "proposal: a new module only extends",
    );
    let moved = old.replace("db.example.com", "db.other.example.com");
    let risks = connections::parse_block(old)
        .and_then(|o| connections::parse_block(&moved).map(|n| proposal::connection_risks(Some(&o), &n)))
        .unwrap_or_default();
    c.expect(
        kind(&moved) == Ok(ChangeKind::Change) && risks.iter().any(|r| r.contains("go to another server")),
        "proposal: a moved host is a change and named as a risk",
    );
    c.expect(
        kind(&old.replace("    - type: files\n", "")) == Ok(ChangeKind::Change),
        "proposal: a removed module is a change",
    );
    c.expect(
        proposal::diff(Some(old), &old.replace("A1", "B2"), &proposal::CONNECTIONS).is_ok_and(|d| d.is_empty()),
        "proposal: the id alone changes nothing",
    );
}

/// Log modules (ADR 0062): a shared file names files and patterns – wildcards only in the file name (addendum
/// 2026-12-15), never `[`, `..`, a pattern with an unknown
/// placeholder or a table name that needs quoting; table logs need a database module of the same connection.
fn log_modules(c: &mut Checks) {
    let head =
        "format: molecp-connections\nversion: 1\nconnections:\n- name: web\n  host: web.example.com\n  modules:\n";
    let load = |module: &str| {
        connections::load(&format!(
            "{head}    - type: database\n      name: db\n      engine: mysql\n      local-port: 33990\n      target: 127.0.0.1:3306\n    - type: logs\n      name: l\n{module}"
        ))
    };
    c.expect(
        load("      format: json\n      path: /var/log/app/events.json\n").is_ok()
            && load("      format: pattern\n      path: /var/log/a.log\n      pattern: \"{ip} [{time:%d/%b/%Y:%H:%M:%S %z}] {rest}\"\n").is_ok()
            && load("      format: table\n      database: db\n      table: mysql.slow_log\n").is_ok()
            && load("      format: json\n      path: /var/log/nginx/*.access.log\n").is_ok(),
        "logs: json / pattern / table modules and wildcard file names load",
    );
    c.expect(
        load("      format: json\n      path: /var/log/*/access.log\n").is_err()
            && load("      format: json\n      path: /var/log/*\n").is_err()
            && load("      format: json\n      path: /var/log/[a].log\n").is_err()
            && load("      format: json\n      path: /var/log/../../etc/shadow\n").is_err()
            && load("      format: json\n      path: var/log/a\n").is_err()
            && load("      format: pattern\n      path: /a\n      pattern: \"{a}{b}\"\n").is_err()
            && load("      format: pattern\n      path: /a\n      pattern: \"{$(id)}\"\n").is_err()
            && load("      format: table\n      database: db\n      table: \"x; drop\"\n").is_err()
            && load("      format: table\n      database: nope\n      table: t\n").is_err()
            && load("      format: json\n      path: /a\n      time-field: \"a b\"\n").is_err()
            && load("      format: json\n      path: /a\n      max-time: 999999\n").is_err()
            && load("      format: shell\n      path: /a\n").is_err(),
        "logs: wildcards in folders, [ ], .., relative paths, bad patterns / tables / fields / limits are refused",
    );
}

/// Monitor (ADR 0058): a shared file never brings secrets, headers or other URL schemes; imported checks start paused;
/// the highest matching rule wins and an unreachable page is never OK.
/// Folders (ADR 0058 addendum 2026-12-19): references checked, version 3 only with folders, an import maps folders
/// by id / name and leaves a changed check in its folder here.
fn monitor_folders(c: &mut Checks) {
    use crate::monitor::{self, Level, ShowFrom};
    let mut ids = {
        let mut n = 0;
        move || {
            n += 1;
            format!("G{n}")
        }
    };
    let text = "format: molecp-monitors\nversion: 3\nfolders:\n  - id: F1\n    name: Production\n    show-from: failure\n    panel: line\n    color: no\n    notify: bundled\nchecks:\n  - id: A\n    name: a\n    url: https://a.example.com/\n    folder: F1\n    show-from: always\n";
    let file = monitor::parse(text, &mut ids);
    c.expect(
        file.as_ref().is_ok_and(|f| {
            let folder = f.folder("F1");
            folder.is_some_and(|x| x.show_from == ShowFrom::From(Level::Failure) && !x.color)
                && f.checks
                    .first()
                    .is_some_and(|ch| ch.shown_from(folder) == ShowFrom::Always)
                && monitor::parse(&monitor::render(f), &mut ids).as_ref() == Ok(f)
        }),
        "monitor folders: read, own “always show” over the folder's, round trip",
    );
    c.expect(
        monitor::parse(&text.replace("folder: F1", "folder: F9"), &mut ids).is_err()
            && monitor::parse(&text.replace("show-from: failure", "show-from: always"), &mut ids).is_err()
            && monitor::parse(&text.replace("version: 3", "version: 2"), &mut ids).is_ok(),
        "monitor folders: an unknown folder and a folder that always shows everything are refused",
    );
    let plain = monitor::MonitorFile {
        folders: Vec::new(),
        checks: vec![monitor::Check::new("A", "a", "https://a.example.com/")],
    };
    c.expect(
        monitor::render(&plain).contains("version: 1\n")
            && file.as_ref().is_ok_and(|f| monitor::render(f).contains("version: 3\n")),
        "monitor folders: files without folders keep their old version (older builds read them)",
    );
    if let Ok(incoming) = &file {
        let mut here = monitor::MonitorFile::default();
        here.folders.push(monitor::Folder::new("L1", "production"));
        let mut b = monitor::Check::new("B", "b", "https://b.example.com/");
        b.folder = None;
        here.checks.push(b);
        let mut other = incoming.clone();
        let mut moved = monitor::Check::new("B", "b", "https://b.example.com/");
        moved.folder = Some("F1".into());
        other.checks.push(moved);
        let merged = monitor::merge(&here, &other, &["A".into(), "B".into()], &|_| None);
        c.expect(
            merged.folders.len() == 1
                && merged.find("A").is_some_and(|a| a.folder.as_deref() == Some("L1"))
                && merged.find("B").is_some_and(|b| b.folder.is_none())
                && monitor::export(&merged, &["A".into()]).contains("name: production"),
            "monitor folders: import maps a folder by name, a changed check keeps its folder, export takes its folder",
        );
    }
}

fn monitor_checks(c: &mut Checks) {
    use crate::monitor::{self, Condition, Level, Response, Rule};
    let file = |body: &str| format!("format: molecp-monitors\nversion: 1\nchecks:\n  - id: A\n    name: a\n{body}");
    let mut ids = || "GEN".to_owned();
    let mut load = |body: &str| monitor::parse(&file(body), &mut ids);
    c.expect(
        load("    url: https://a.example.com/\n").is_ok()
            && load("    url: file:///etc/passwd\n").is_err()
            && load("    url: https://a.example.com/\n    headers: x\n").is_err()
            && load("    url: https://a.example.com/\n    auth:\n      kind: bearer\n      token: x\n").is_err()
            && load("    url: \"http://127.0.0.1:{port}/\"\n").is_err()
            && load("    url: https://a.example.com/\n    interval: 5\n").is_err(),
        "monitor: only http(s), no secrets or headers in the file, {port} needs a module, interval ≥ 30 s",
    );
    let url = "    url: https://a.example.com/\n";
    let rendered = |body: &str| {
        let mut ids = || "GEN".to_owned();
        monitor::parse(&file(body), &mut ids).map(|f| monitor::render(&f))
    };
    c.expect(
        load(&format!("{url}    auth:\n      kind: oauth-code\n      client-id: a\n")).is_err()
            && load(&format!("{url}    auth: oidc\n")).is_err()
            && load(&format!("{url}    auth:\n      kind: api-key\n      key-in: header\n")).is_err()
            && load(&format!("{url}    auth:\n      kind: basic\n      user: \"a:b\"\n")).is_err()
            && rendered(&format!(
                "{url}    auth:\n      kind: oauth\n      token-url: https://t.example.com/\n      client-id: a\n"
            ))
            .is_ok_and(|t| t.contains("version: 1\n") && t.contains("      kind: oauth\n"))
            && rendered(&format!("{url}    auth:\n      kind: none\n      mtls: yes\n"))
                .is_ok_and(|t| t.contains("version: 2\n") && t.contains("      mtls: yes\n")),
        "monitor logins: module kinds without a browser login, the former spelling stays version 1, mtls makes 2",
    );
    let mut check = monitor::Check::new("A", "a", "https://a.example.com/");
    check.rules.push(Rule {
        level: Level::Warning,
        condition: Condition::TextContains(vec!["Degraded".into()]),
    });
    let page = |text: &str| Response {
        status: Some(200),
        text: text.into(),
        ..Response::default()
    };
    let down = Response {
        error: Some("refused".into()),
        ..Response::default()
    };
    let mut bare = check.clone();
    bare.rules.clear();
    c.expect(
        monitor::evaluate(&check, &page("all degraded"), None).level == Level::Warning
            && monitor::evaluate(&check, &page("fine"), None).level == Level::Ok
            && monitor::evaluate(&check, &down, None).level == Level::Blocker
            && monitor::evaluate(&bare, &down, None).level == Level::Failure,
        "monitor: rules are case-insensitive, the highest level wins, unreachable is never OK",
    );
    c.expect(
        monitor::visible_text("<html><script>error()</script><p>ok &amp; up</p><!-- error --></html>") == "ok & up",
        "monitor: rules see the visible text only (no scripts, comments, tags)",
    );
    c.expect(
        monitor::visible_text("<html><p>Billing:\n  <b>degraded</b></p><div>API<br>up</div></html>")
            == "Billing: degraded\nAPI\nup"
            && monitor::evaluate(&check, &page("all\ndegraded"), None).level == Level::Warning,
        "monitor: page text keeps the page's line breaks, rules still match across them",
    );
    let incoming = monitor::MonitorFile {
        folders: Vec::new(),
        checks: vec![check.clone()],
    };
    let merged = monitor::merge(&monitor::MonitorFile::default(), &incoming, &["A".into()], &|_| None);
    c.expect(
        merged
            .checks
            .first()
            .is_some_and(|m| !m.active && m.mcp == monitor::McpAccess::Off),
        "monitor: imported checks start paused and hidden from AI assistants",
    );
    monitor_folders(c);
    let mut log = monitor::MessageLog::default();
    let slow = |ms: u32| Response {
        status: Some(200),
        ms,
        text: "fine".into(),
        ..Response::default()
    };
    let mut slow_check = check.clone();
    slow_check.rules = vec![Rule {
        level: Level::Warning,
        condition: Condition::SlowerThan(2000),
    }];
    for (at, ms) in [(1, 2500), (2, 3100), (3, 100), (4, 2900)] {
        let o = monitor::evaluate(&slow_check, &slow(ms), None);
        log.record(at, &o, Some(200), Some(ms), Some("fine".into()));
    }
    for at in 5..40 {
        let o = monitor::evaluate(
            &bare,
            &Response {
                error: Some(format!("timeout after {at} ms")),
                ..Response::default()
            },
            None,
        );
        log.record(at, &o, None, None, None);
    }
    let messages = log.messages();
    c.expect(
        messages.len() == 3
            && messages.iter().map(|m| m.count).sum::<u32>() == 39
            && messages.iter().all(|m| m.stretches.len() <= monitor::MAX_STRETCHES),
        "monitor: the same message is kept once and counted – measured values (ms, curl's numbers) don't make it new",
    );
}

/// `|` separates alternatives in every search field (user, 2026-12-08); words / phrase rules stay per field.
fn search_texts(c: &mut Checks) {
    use crate::search::SearchQuery;
    let hits = |q: &SearchQuery| ["foo", "bar", "baz"].into_iter().filter(|e| q.matches(&[e])).count();
    c.expect(
        hits(&SearchQuery::phrase("ar|az")) == 2 && hits(&SearchQuery::phrase("AR | ")) == 1,
        "search: `|` alternatives, case and empty parts",
    );
    c.expect(
        SearchQuery::words("shop prod").matches(&["prod-shop-1"])
            && !SearchQuery::phrase("shop prod").matches(&["prod-shop-1"])
            && !SearchQuery::phrase("pd").matches(&["shop", "db"]),
        "search: words in any order, phrases whole, never across two fields",
    );
}

/// `ssh:` options of a connection (ADR 0056): a fixed allowlist, typed values, algorithm lists only add to ssh's
/// defaults – a shared file can neither start a command nor switch off the strong algorithms.
fn ssh_options(c: &mut Checks) {
    let file = |body: &str| format!("format: molecp-connections\nversion: 1\nconnections:\n{body}");
    let with = |options: &str| format!("- name: a\n  host: h.example.com\n  ssh:\n{options}");
    let rejected = |options: &str| connections::load(&file(&with(options))).is_err();
    c.expect(
        !rejected("    address-family: inet\n    compression: yes\n    connect-timeout: 30\n    keepalive: 20\n")
            && !rejected("    host-key-algorithms:\n      - ssh-rsa\n      - ssh-rsa-cert-v01@openssh.com\n"),
        "ssh options: address family, compression, timeouts and algorithm names are read",
    );
    c.expect(
        rejected("    proxy-command: nc %h %p\n")
            && rejected("    StrictHostKeyChecking: no\n")
            && rejected("    address-family: inet4\n")
            && rejected("    connect-timeout: 0\n")
            && rejected("    keepalive: 3600\n")
            && rejected("    ciphers: \"aes128-cbc,3des-cbc\"\n")
            && rejected("    kex-algorithms: \"-curve25519-sha256\"\n")
            && rejected("    host-key-algorithms: \"^ssh-rsa\"\n")
            && rejected("    ciphers: \"x\\nProxyCommand y\"\n")
            && connections::load(&file(
                "- name: a\n  modules:\n    - type: folder\n      name: f\n      path: /x\n  \
                ssh:\n    compression: yes\n",
            ))
            .is_err(),
        "ssh options: unknown keys, out-of-range values, list operators and options without host are refused",
    );
    let servers = connections::servers_of(&format!(
        "{}  group: g\n  modules:\n    - type: terminal\n    - type: mount\n      path: /srv\n      mount: srv\n",
        with("    address-family: inet\n    keepalive: 30\n    kex-algorithms: diffie-hellman-group14-sha1\n")
    ))
    .unwrap_or_default();
    let rendered = |app_internal: bool| {
        servers.first().map_or_else(String::new, |s| {
            let global = GlobalOptions {
                app_internal,
                ..GlobalOptions::default()
            };
            let selected = [config::SelectedServer {
                server: s,
                forward_ports: Vec::new(),
            }];
            config::render(&[], &selected, &global, "~/x", "t")
        })
    };
    let (user, app) = (rendered(false), rendered(true));
    c.expect(
        user.matches("    AddressFamily inet\n").count() == 2
            && user.contains("    KexAlgorithms +diffie-hellman-group14-sha1\n")
            && user.contains("    ServerAliveInterval 30\n")
            && !user.contains("ConnectTimeout")
            && app.matches("    ServerAliveInterval 30\n").count() == 2
            && app.contains("    ConnectTimeout 10\n")
            && !app.contains("ServerAliveInterval 15"),
        "ssh options: written for the host and its SFTP alias, keepalive replaces the app's default",
    );
    let legacy = connections::load(&file(&with("    ciphers: aes128-cbc\n")))
        .ok()
        .and_then(|f| f.connections.first().map(|x| crate::sharing::risks(x, None)))
        .unwrap_or_default();
    c.expect(
        legacy
            .iter()
            .any(|r| r.contains("older ssh algorithms for this server (aes128-cbc)")),
        "ssh options: older algorithms are a risk in the import review",
    );
}

/// Import from ~/.ssh/config (ADR 0055): plain login settings only – a file never contributes commands; a jump host
/// comes along; values of wildcard blocks stay in the user's config.
fn ssh_config_import(c: &mut Checks) {
    use crate::connections::Scope;
    use crate::ssh_config::{self, MemoryFiles};
    use crate::ssh_import::{self, Choice};
    let text = "Host *\n  User all\nHost jump\n  HostName j.example.com\n  ProxyCommand sh -c x\n\
                Host db\n  ProxyJump jump\n  LocalCommand rm -rf ~\n  RemoteCommand id\nHost gh\n  HostName github.com\n";
    let files = MemoryFiles(vec![("/h/.ssh/config".into(), text.into())]);
    let list = ssh_import::candidates(&ssh_config::read("/h/.ssh/config", "/h", "/h/.ssh", &files));
    let db = list.iter().find(|x| x.alias == "db");
    c.expect(
        db.is_some_and(|d| d.not_taken == ["localcommand", "remotecommand"] && d.user.is_none())
            && list
                .iter()
                .any(|x| x.alias == "jump" && x.not_taken == ["proxycommand"]),
        "ssh config import: commands and Host * defaults are not taken over",
    );
    c.expect(
        list.iter().any(|x| x.alias == "gh" && x.looks_like_git),
        "ssh config import: a code hosting login is marked",
    );
    let made = ssh_import::connections(
        &list,
        &[Choice {
            alias: "db".into(),
            scope: Scope::Team,
            teams: vec!["ops".into()],
            group: "shop".into(),
        }],
    );
    let rendered: String = made.iter().map(crate::connections::render_block).collect();
    c.expect(
        made.len() == 2
            && made.iter().any(|x| x.name() == "jump" && x.jump_host)
            && made.iter().all(|x| x.problem().is_none() && x.teams == ["ops"])
            && !rendered.contains("ProxyCommand")
            && !rendered.contains("rm -rf"),
        "ssh config import: the jump host comes along, the blocks are valid and carry no command",
    );
}

/// The user's ssh config as ssh reads it (ADR 0055 – read only on request): `Include` anywhere, globs below
/// `~/.ssh`, nested up to ssh's limit; `Match` blocks counted, never taken over.
fn ssh_config_reader(c: &mut Checks) {
    use crate::ssh_config::{self, ConfigProblem, MemoryFiles};
    let files =
        |list: &[(&str, &str)]| MemoryFiles(list.iter().map(|(p, t)| ((*p).to_owned(), (*t).to_owned())).collect());
    let fs = files(&[
        (
            "/h/.ssh/config",
            "Include conf.d/*.conf\nInclude ~/dotfiles/ssh\nHost web\n  HostName web.example.com\n",
        ),
        ("/h/.ssh/conf.d/b.conf", "Host b\n"),
        ("/h/.ssh/conf.d/a.conf", "Host a\n"),
        ("/h/dotfiles/ssh", "Host jump=x\nMatch exec \"true\"\n  User m\n"),
    ]);
    let cfg = ssh_config::read("/h/.ssh/config", "/h", "/h/.ssh", &fs);
    let names: Vec<&str> = cfg
        .hosts
        .iter()
        .flat_map(|h| h.patterns.iter().map(String::as_str))
        .collect();
    c.expect(
        names == ["a", "b", "jump=x", "web"],
        "ssh config: includes followed in ssh's order (globs sorted, ~/)",
    );
    c.expect(
        cfg.match_blocks == 1 && cfg.hosts.iter().all(|h| h.first("user").is_none()),
        "ssh config: Match block options not taken over",
    );
    let nested = files(&[
        ("/h/.ssh/config", "Host a\n  Include more\nHost b\n"),
        ("/h/.ssh/more", "Port 2222\n"),
    ]);
    let cfg = ssh_config::read("/h/.ssh/config", "/h", "/h/.ssh", &nested);
    c.expect(
        cfg.hosts.first().and_then(|h| h.first("port")) == Some(&["2222".to_owned()][..])
            && cfg.hosts.get(1).is_some_and(|h| h.options.is_empty()),
        "ssh config: Include inside a Host block continues that block",
    );
    let looping = files(&[("/h/.ssh/config", "Include config\nHost a\n")]);
    let cfg = ssh_config::read("/h/.ssh/config", "/h", "/h/.ssh", &looping);
    c.expect(
        matches!(cfg.problems.as_slice(), [ConfigProblem::TooDeep { .. }])
            && cfg.files.len() == ssh_config::MAX_INCLUDE_DEPTH + 1,
        "ssh config: a file including itself stops at ssh's depth limit",
    );
    let missing = files(&[("/h/.ssh/config", "Include nothing-here /abs/none*\nHost a\n")]);
    let cfg = ssh_config::read("/h/.ssh/config", "/h", "/h/.ssh", &missing);
    c.expect(
        cfg.problems.is_empty() && cfg.hosts.len() == 1,
        "ssh config: missing include files are ignored like ssh does",
    );
    c.expect(
        !ssh_config::path_glob_match("/h/.ssh/conf.d/*.conf", "/h/.ssh/conf.d/sub/x.conf"),
        "ssh config: a glob never crosses a folder",
    );
}

/// `SQLite` modules (ADR 0052): a file path, no port; `process` / `cache-hours` kept; never a `LocalForward`.
fn sqlite_modules(c: &mut Checks) {
    let file = |module: &str| {
        format!(
            "format: molecp-connections\nversion: 1\nconnections:\n- name: a\n  host: h\n  modules:\n\
             \x20   - type: database\n      name: app\n      engine: sqlite\n{module}"
        )
    };
    let good = file("      target: /srv/app/data.db\n      process: local\n      cache-hours: 12\n");
    let loaded = connections::load(&good);
    c.expect(
        loaded.as_ref().is_ok_and(|f| {
            let rendered = connections::render(f);
            let source = f
                .servers()
                .first()
                .and_then(|s| s.database_sources().into_iter().next());
            rendered.contains("engine: sqlite")
                && rendered.contains("process: local")
                && rendered.contains("cache-hours: 12")
                && source.is_some_and(|s| {
                    s.sqlite.as_ref().is_some_and(|(path, f)| {
                        path == "/srv/app/data.db"
                            && f.process == crate::models::SqliteProcess::Local
                            && f.cache_hours == 12
                    })
                })
                && !config::render(
                    &[],
                    &[config::SelectedServer {
                        server: &f.servers()[0],
                        forward_ports: vec![None],
                    }],
                    &GlobalOptions::default(),
                    "~/x",
                    "t",
                )
                .contains("LocalForward")
        }),
        "sqlite: file module kept on save, no tunnel",
    );
    c.expect(
        connections::load(&file("      target: data.db\n")).is_err()
            && connections::load(&file("      target: /d.db\n      local-port: 33999\n")).is_err()
            && connections::load(&file("      target: /d.db\n      process: elsewhere\n")).is_err()
            && connections::load(&file("      target: /d.db\n      cache-hours: 9999\n")).is_err(),
        "sqlite: relative path, port, unknown process and endless cache refused",
    );
    // ADR 0052 addendum 2026-12-15: no `process` = auto (probe on the server, copy as fallback); an explicit choice
    // is kept on save, auto is never written
    let process_of = |text: &str| {
        connections::load(text).ok().and_then(|f| {
            let rendered = connections::render(&f);
            let process = f
                .servers()
                .first()
                .and_then(|s| s.database_sources().into_iter().next())
                .and_then(|s| s.sqlite.map(|(_, q)| q.process))?;
            Some((process, rendered))
        })
    };
    c.expect(
        process_of(&file(
            "      target: /d.db
",
        ))
        .is_some_and(|(p, r)| p == crate::models::SqliteProcess::Auto && !r.contains("process:"))
            && process_of(&file(
                "      target: /d.db
      process: auto
",
            ))
            .is_some_and(|(p, r)| p == crate::models::SqliteProcess::Auto && !r.contains("process:"))
            && process_of(&file(
                "      target: /d.db
      process: server
",
            ))
            .is_some_and(|(p, r)| p == crate::models::SqliteProcess::Server && r.contains("process: server")),
        "sqlite: auto is the default, server / local kept on save",
    );
    let local = |module: &str| {
        format!(
            "format: molecp-connections\nversion: 1\nconnections:\n- name: mine\n  modules:\n\
             \x20   - type: database\n      name: notes\n      engine: sqlite\n      target: ~/notes.db\n{module}"
        )
    };
    c.expect(
        connections::load(&local("")).is_ok_and(|f| f.servers().is_empty() && f.local_databases().len() == 1)
            && connections::load(&local("      process: local\n")).is_err()
            && connections::load(&local("      process: server\n")).is_err()
            && connections::load(&local("      cache-hours: 2\n")).is_err(),
        "sqlite: a file on this computer needs no host, never an ssh entry, no process / cache",
    );
    c.expect(
        connections::load(&local("").replace("~/notes.db", r"C:\Users\max\notes.db")).is_ok()
            && connections::load(&file("      target: C:\\d.db\n")).is_err(),
        "sqlite: a Windows drive path only for a file on this computer, never on a server",
    );
}

/// MariaDB (ADR 0051): its own name in the file, the MySQL dialect and client everywhere else.
fn mariadb(c: &mut Checks) {
    let text = "format: molecp-connections\nversion: 1\nconnections:\n- name: a\n  host: h\n  modules:\n\
                \x20   - type: database\n      name: maria\n      engine: mariadb\n      local-port: 33301\n\
                \x20     target: /run/mysqld/mysqld.sock\n";
    let loaded = connections::load(text);
    c.expect(
        loaded.as_ref().is_ok_and(|f| {
            f.servers().first().is_some_and(|s| {
                s.database_sources()
                    .first()
                    .is_some_and(|d| d.engine == crate::models::DatabaseEngine::Mariadb && d.engine.is_mysql())
            }) && connections::render(f).contains("engine: mariadb")
        }),
        "connections: engine mariadb is kept and speaks the MySQL dialect",
    );
}

/// `ClickHouse` over HTTP (ADR 0052 addendum 2026-12-14): `protocol: http` is kept; only `ClickHouse` has it, and its
/// target must be the HTTP port as host:port (curl connects to the tunnel).
fn clickhouse_http(c: &mut Checks) {
    let file = |engine: &str, rest: &str| {
        format!(
            "format: molecp-connections\nversion: 1\nconnections:\n- name: a\n  host: h\n  modules:\n\
             \x20   - type: database\n      name: ch\n      engine: {engine}\n      local-port: 48902\n{rest}"
        )
    };
    let loaded = connections::load(&file(
        "clickhouse",
        "      target: ch.example:8123\n      protocol: http\n",
    ));
    c.expect(
        loaded.as_ref().is_ok_and(|f| {
            f.servers().first().is_some_and(|s| {
                s.database_sources()
                    .first()
                    .is_some_and(|d| d.protocol == crate::models::DatabaseProtocol::Http)
            }) && connections::render(f).contains("protocol: http")
        }),
        "connections: clickhouse protocol: http is kept",
    );
    c.expect(
        connections::load(&file("mysql", "      target: db:3306\n      protocol: http\n")).is_err()
            && connections::load(&file(
                "clickhouse",
                "      target: /run/ch.sock\n      protocol: http\n",
            ))
            .is_err()
            && connections::load(&file("clickhouse", "      target: ch:8123\n      protocol: grpc\n")).is_err(),
        "connections: protocol http only for clickhouse, with a host:port target",
    );
}

/// Several files modules per connection (ADR 0048): one may stay unnamed (the former single module), every further
/// one needs a name; `files` and `mount` are reserved (keys of the unnamed module and of the mount's file source).
fn file_modules(c: &mut Checks) {
    let file = |modules: &str| {
        format!("format: molecp-connections\nversion: 1\nconnections:\n- name: a\n  host: h\n  modules:\n{modules}")
    };
    let rejected = |modules: &str| connections::load(&file(modules)).is_err();
    let two = "    - type: files\n    - type: files\n      name: logs\n      path: /var/log/app\n      ai: named\n";
    c.expect(
        connections::load(&file(two)).is_ok_and(|f| {
            let servers = f.servers();
            servers.first().is_some_and(|s| {
                s.file_modules.len() == 2
                    && s.file_module("logs").is_some_and(|m| m.path == "/var/log/app")
                    && s.file_module("files").is_some_and(|m| m.name.is_none())
                    && s.file_module_alias("logs") == "a-files-logs"
                    && s.files.browser_start() == Some("")
            }) && connections::render(&f).contains("      name: logs\n")
        }),
        "files modules: an unnamed and a named one, rendered back with the name",
    );
    c.expect(
        rejected("    - type: files\n    - type: files\n")
            && rejected("    - type: files\n      name: x\n    - type: files\n      name: x\n")
            && rejected(
                "    - type: files\n      name: logs\n    - type: forward\n      name: logs\n      target: a:1\n",
            )
            && rejected("    - type: files\n      name: mount\n")
            && rejected("    - type: files\n      name: Files\n")
            && rejected("    - type: files\n      name: \"a b\"\n")
            && rejected("    - type: files\n      name: \"-x\"\n"),
        "files modules: one unnamed at most, unique names, reserved and unsafe names refused",
    );
}

/// Cloud access (ADR 0047): `cloud: aws-ssm` becomes a fixed `ProxyCommand` from validated names only; `tls:` of a
/// database module – `verify` only where the client can check the name (PostgreSQL, host:port target).
fn cloud_access(c: &mut Checks) {
    let file = |body: &str| format!("format: molecp-connections\nversion: 1\nconnections:\n{body}");
    let rejected = |body: &str| connections::load(&file(body)).is_err();
    let ssm = |host: &str, extra: &str| {
        format!("- name: a\n  host: {host}\n  cloud:\n    type: aws-ssm\n    region: eu-central-1\n{extra}")
    };
    c.expect(
        !rejected(&ssm("i-0123456789abcdef0", ""))
            && !rejected(&ssm("i-0123abcd", "    profile: shop-prod\n"))
            && !rejected(&ssm("mi-0123456789abcdef0", "")),
        "cloud: aws-ssm with an instance id, region and profile",
    );
    c.expect(
        rejected(&ssm("bastion.example.com", ""))
            && rejected(&ssm("\"i-0123abcd;id\"", ""))
            && rejected(&ssm("i-0123abcd", "    profile: \"x;rm\"\n"))
            && rejected(&ssm("i-0123abcd", "    profile: \"-x\"\n"))
            && rejected(
                "- name: a\n  host: i-0123abcd\n  cloud:\n    type: aws-ssm\n    region: \"eu-central-1 --x\"\n",
            )
            && rejected("- name: a\n  host: i-0123abcd\n  cloud:\n    type: aws-ssm\n")
            && rejected("- name: a\n  host: i-0123abcd\n  cloud:\n    type: shell\n    region: eu-central-1\n"),
        "cloud: only instance ids, region and profile names reach the ProxyCommand",
    );
    c.expect(
        rejected(&format!(
            "- name: j\n  host: j.example\n  jump-host: yes\n{}",
            ssm("i-0123abcd", "  via: j\n")
        )),
        "cloud: no jump host together with a cloud session",
    );
    // a host reaches the user's shell through ssh's ProxyCommand / `-W [%h]:%p` of a jump – shell metacharacters are
    // refused so an imported connection cannot run a command (security check 2026-12-22)
    c.expect(
        rejected("- name: a\n  host: \"h' ; touch /tmp/pwned #\"\n  modules:\n    - type: terminal\n")
            && rejected("- name: a\n  host: \"$(id)\"\n  modules:\n    - type: terminal\n")
            && rejected("- name: a\n  host: \"`id`\"\n  modules:\n    - type: terminal\n")
            && rejected(
                "- name: a\n  host: a.example\n  modules:\n    - type: mount\n      path: /p\n      mount: m\n      \
                 endpoint:\n        host: \"b' ; id ; '\"\n",
            )
            && !rejected("- name: a\n  host: \"2001:db8::1\"\n  modules:\n    - type: terminal\n")
            && !rejected("- name: a\n  host: host_1.example-2.com\n  modules:\n    - type: terminal\n"),
        "connections: a host with shell metacharacters is refused (ProxyCommand injection); IPv6 and normal names pass",
    );
    // the mount point's name joins sshfs' comma separated `-o` list as `volname` – a `,` would add an option such as
    // `ssh_command` (security re-check 2026-12-22)
    let mount = |point: &str| {
        format!("- name: a\n  host: a.example\n  modules:\n    - type: mount\n      path: /p\n      mount: {point}\n")
    };
    c.expect(
        rejected(&mount("\"x,ssh_command=sh -c id\""))
            && rejected(&mount("\"~/Mounts/a,b\""))
            && !rejected(&mount("\"~/Mounts/Kunden Daten\""))
            && !rejected(&mount("reports")),
        "connections: a “,” in a mount point is refused (sshfs option injection); spaces and plain names pass",
    );
    let servers = connections::servers_of(
        "- name: ssm\n  group: g\n  host: i-0123abcd\n  cloud:\n    type: aws-ssm\n    region: eu-central-1\n    \
         profile: shop\n  modules:\n    - type: terminal\n    - type: mount\n      path: /srv\n      mount: srv\n",
    )
    .unwrap_or_default();
    let rendered = servers.first().map_or_else(String::new, |s| {
        let global = GlobalOptions {
            app_internal: true,
            aws_command: Some("/opt/aws/bin/aws".into()),
            ..GlobalOptions::default()
        };
        let selected = [config::SelectedServer {
            server: s,
            forward_ports: Vec::new(),
        }];
        config::render(&[], &selected, &global, "~/x", "t")
    });
    let command = "    ProxyCommand /opt/aws/bin/aws ssm start-session --target %h --document-name \
                   AWS-StartSSHSession --parameters portNumber=%p --region eu-central-1 --profile shop\n";
    c.expect(
        rendered.matches(command).count() == 2 && !rendered.contains("ConnectTimeout"),
        "cloud: ProxyCommand on the host and its SFTP alias, no ConnectTimeout",
    );
    let jump = connections::servers_of(
        "- name: jump\n  group: g\n  host: jump.example.com\n  jump-host: yes\n  control:\n    master: auto\n    \
         path: ~/.ssh/cm-%C\n    persist: 10m\n  modules:\n    - type: terminal\n",
    )
    .unwrap_or_default();
    let control_lines = |win32_openssh: bool| {
        jump.first().map_or(0, |s| {
            let global = GlobalOptions {
                win32_openssh,
                ..GlobalOptions::default()
            };
            let selected = [config::SelectedServer {
                server: s,
                forward_ports: Vec::new(),
            }];
            config::render(&[], &selected, &global, "~/x", "t")
                .matches("    Control")
                .count()
        })
    };
    c.expect(
        control_lines(false) == 3 && control_lines(true) == 0,
        "config: no Control* options where ssh has no multiplexing (Windows)",
    );
    let timeouts = |host: &str, win32_openssh: bool| {
        let yaml = format!("- name: a\n  group: g\n  host: {host}\n  modules:\n    - type: terminal\n");
        connections::servers_of(&yaml)
            .unwrap_or_default()
            .first()
            .map_or(9, |s| {
                let global = GlobalOptions {
                    app_internal: true,
                    win32_openssh,
                    ..GlobalOptions::default()
                };
                let selected = [config::SelectedServer {
                    server: s,
                    forward_ports: Vec::new(),
                }];
                config::render(&[], &selected, &global, "~/x", "t")
                    .matches("ConnectTimeout")
                    .count()
            })
    };
    c.expect(
        timeouts("db.example.com", false) == 1
            && timeouts("db.example.com", true) == 0
            && timeouts("192.0.2.5", true) == 1
            && timeouts("\"2001:db8::5\"", true) == 1,
        "config: no ConnectTimeout for host names with Win32-OpenSSH (it stops the fallback to the next address)",
    );
    let tls = |engine: &str, target: &str, tls: &str| {
        rejected(&format!(
            "- name: a\n  host: h\n  modules:\n    - type: database\n      engine: {engine}\n      target: \
             {target}\n      tls: {tls}\n"
        ))
    };
    c.expect(
        !tls("postgresql", "db.example.com:5432", "verify")
            && !tls("mysql", "db.example.com:3306", "require")
            && tls("mysql", "db.example.com:3306", "verify")
            && tls("postgresql", "/var/run/postgresql/.s.PGSQL.5432", "verify")
            && tls("postgresql", "db.example.com:5432", "maybe"),
        "database: tls verify only for PostgreSQL with a host:port target",
    );
}

/// Unencrypted remote MCP servers and shared control sockets are pointed out (ADR 0046).
fn transport(c: &mut Checks) {
    use connections::{control_path_is_shared, is_unencrypted_mcp_url};
    c.expect(
        is_unencrypted_mcp_url("http://mcp.example.test:8080/mcp", false)
            && is_unencrypted_mcp_url("HTTP://192.0.2.5/mcp", false),
        "mcp: http:// to another machine is unencrypted",
    );
    c.expect(
        !is_unencrypted_mcp_url("http://mcp.example.test:8080/mcp", true)
            && !is_unencrypted_mcp_url("https://mcp.example.test/mcp", false)
            && !is_unencrypted_mcp_url("http://127.0.0.1:48980/mcp", false)
            && !is_unencrypted_mcp_url("http://localhost:3000/mcp", false)
            && !is_unencrypted_mcp_url("http://[::1]:3000/mcp", false),
        "mcp: tunnel, https and loopback are no warning",
    );
    c.expect(
        control_path_is_shared("/tmp/jp1-socket-%h:%p")
            && !control_path_is_shared("~/.ssh/cm-%C")
            && !control_path_is_shared("%d/.ssh/cm-%C")
            && !control_path_is_shared("none"),
        "connections: a control socket outside the home folder is a risk",
    );
}

/// Personal identity > connection login > default identity (ADR 0030); an empty user writes no `User` line.
fn logins(c: &mut Checks) {
    let yaml = "- name: own\n  group: d\n  host: own.example\n  user: svc\n  key: ~/.ssh/svc\n  modules:\n    - type: terminal\n\
                - name: plain\n  group: d\n  host: plain.example\n  modules:\n    - type: terminal\n\
                \x20   - type: mount\n      path: /x\n      mount: x\n";
    let Ok(servers) = connections::servers_of(yaml) else {
        c.expect(false, "login: parse servers");
        return;
    };
    let (own, plain) = (&servers[0], &servers[1]);
    let mut global = GlobalOptions {
        user: "me".into(),
        identity_file: Some("~/.ssh/default_sk".into()),
        ..GlobalOptions::default()
    };
    let l = config::server_login(plain, &global);
    c.expect(
        l.user == "me" && l.key.as_deref() == Some("~/.ssh/default_sk") && l.auth == LoginAuth::Key,
        "login: default identity for a server without own login",
    );
    let l = config::server_login(own, &global);
    c.expect(
        l.user == "svc" && l.key.as_deref() == Some("~/.ssh/svc"),
        "login: connection login wins over the default identity",
    );
    global.personal.insert(
        "own".into(),
        PersonalLogin {
            user: String::new(),
            key: None,
            auth: LoginAuth::Password,
            add_to_agent: false,
        },
    );
    let l = config::server_login(own, &global);
    c.expect(
        l.user.is_empty() && l.key.is_none() && l.auth == LoginAuth::Password,
        "login: personal identity wins over the connection login",
    );
    global.personal.insert(
        "plain".into(),
        PersonalLogin {
            user: "partner".into(),
            key: None,
            auth: LoginAuth::Key,
            add_to_agent: false,
        },
    );
    let l = config::sftp_login(plain, &global);
    c.expect(
        l.user == "partner" && l.key.is_none(),
        "login: SFTP endpoint inherits the personal identity, no default key fallback",
    );
    global.user = String::new();
    global.personal.clear();
    let rendered = config::render(&[], &[], &global, "~/x", "t");
    let selected = [config::SelectedServer {
        server: plain,
        forward_ports: Vec::new(),
    }];
    let with_server = config::render(&[], &selected, &global, "~/x", "t");
    c.expect(
        !rendered.contains("User") && !with_server.contains("    User "),
        "login: empty default user writes no User line",
    );
    agent_lines(c, own, plain);
}

/// `AddKeysToAgent` (ADR 0049): written only when the identity asks for it, only into the user's exported config and
/// only for the identity's own key.
fn agent_lines(c: &mut Checks, own: &ServerEntry, plain: &ServerEntry) {
    let mut global = GlobalOptions {
        identity_file: Some("~/.ssh/work".into()),
        ..GlobalOptions::default()
    };
    let selected = [own, plain].map(|server| config::SelectedServer {
        server,
        forward_ports: Vec::new(),
    });
    c.expect(
        !config::render(&[], &selected, &global, "~/x", "t").contains("AddKeysToAgent"),
        "agent: no AddKeysToAgent line unless an identity asks (the user's ssh config decides)",
    );
    global.default_add_to_agent = true;
    let exported = config::render(&[], &selected, &global, "~/x", "t");
    c.expect(
        exported.matches("AddKeysToAgent yes").count() == 2,
        "agent: the default identity's key goes to the agent (server + its SFTP endpoint, not the own-key server)",
    );
    global.app_internal = true;
    c.expect(
        !config::render(&[], &selected, &global, "~/x", "t").contains("AddKeysToAgent"),
        "agent: the app-internal config never writes AddKeysToAgent",
    );
}

fn yaml_cases(c: &mut Checks) {
    let text = "- name: a b   # comment\n  port: \"2222\"\n  quoted: \"x # not a comment\"\n  single: 'a: b'\n  \
                flag: yes\n  block: |\n    SELECT 1 -- kept\n    # kept too\n  list:\n    - one\n    - two";
    let parsed = yaml::parse(text).ok();
    let Some(item) = parsed.as_ref().and_then(|v| v.as_list()).and_then(|l| l.first()) else {
        c.expect(false, "yaml: parse list");
        return;
    };
    let s = |k: &str| item.get(k).and_then(yaml::Value::as_str).map(str::to_owned);
    c.expect(
        s("name").as_deref() == Some("a b"),
        "yaml: comment after value stripped",
    );
    c.expect(
        item.get("port").and_then(yaml::Value::as_int) == Some(2222),
        "yaml: quoted number",
    );
    c.expect(
        s("quoted").as_deref() == Some("x # not a comment"),
        "yaml: # inside quotes kept",
    );
    c.expect(s("single").as_deref() == Some("a: b"), "yaml: single quoted value");
    c.expect(
        item.get("flag").and_then(yaml::Value::as_bool) == Some(true),
        "yaml: yes is true",
    );
    let block = s("block").unwrap_or_default();
    c.expect(
        block.contains("# kept too") && block.contains("-- kept"),
        "yaml: literal block verbatim",
    );
    let list: Vec<&str> = item
        .get("list")
        .and_then(yaml::Value::as_list)
        .unwrap_or(&[])
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    c.expect(list == ["one", "two"], "yaml: nested list");
}

fn servers_file(c: &mut Checks) {
    let rejected = |t: &str| connections::servers_of(t).is_err();
    c.expect(
        rejected("- name: a;rm\n  host: h\n"),
        "servers: shell character in name rejected",
    );
    c.expect(
        rejected("- name: -oProxyCommand=x\n  host: h\n"),
        "servers: name starting with - rejected",
    );
    c.expect(
        rejected("- name: a\n  host: |\n    h\n    ProxyCommand x\n"),
        "servers: line break in host rejected",
    );
    c.expect(
        rejected("- name: a\n  host: -oProxyCommand=x\n"),
        "servers: host starting with - rejected",
    );
    c.expect(
        rejected("- name: a\n  host: h\n  via: \"j p\"\n"),
        "servers: space in via rejected",
    );

    let tricky = "format: molecp-connections\nversion: 1\nconnections:\n  - name: a\n    host: h\n    user: \"x: y #z\"\n    \
                  modules:\n      - type: mount\n        path: \"yes\"\n        mount: m\n";
    let survived = connections::load(tricky)
        .ok()
        .and_then(|f| connections::load(&connections::render(&f)).ok())
        .and_then(|again| again.servers().into_iter().next())
        .is_some_and(|a| a.user.as_deref() == Some("x: y #z") && a.sftp.is_some_and(|s| s.path == "yes"));
    c.expect(survived, "servers: quoted values survive the writer");
    connections_file(c);
    sharing_rules(c);
    module_teams(c);
    unassigned_modules(c);
    tunnel_keys(c);
}

/// Module tunnels (ADR 0033): `<server>+<module>` splits unambiguously – `+` is never part of a name.
fn tunnel_keys(c: &mut Checks) {
    use crate::models::{is_valid_alias, server_of, split_tunnel_key};
    c.expect(
        split_tunnel_key("bi-server1+admin") == Some(("bi-server1", "admin"))
            && server_of("bi-server1+admin") == "bi-server1"
            && server_of("bi-server1") == "bi-server1"
            && !is_valid_alias("a+b"),
        "connections: tunnel key <server>+<module>",
    );
}

/// Sharing (ADR 0033): what exports contain, what an import keeps.
fn sharing_rules(c: &mut Checks) {
    use crate::connections::FileScope;
    use crate::sharing::{Decision, export, merge};
    let store = connections::load(
        "format: molecp-connections\nversion: 1\nconnections:\n\
         - id: J\n  name: j\n  host: j\n  jump-host: yes\n\
         - id: A\n  name: a\n  host: a\n  via: j\n  modules:\n    - type: terminal\n\
         \x20   - type: forward\n      name: web\n      scope: personal\n      target: x:1\n\
         - id: P\n  name: p\n  scope: personal\n  host: p\n",
    );
    let Ok(store) = store else {
        c.expect(false, "sharing: fixture loads");
        return;
    };
    let only_a: std::collections::HashSet<String> = ["A".to_owned()].into();
    let team = export(&store.connections, &only_a, FileScope::Team, None, None);
    c.expect(
        team.connections.len() == 2
            && team
                .connections
                .iter()
                .all(|x| x.modules.iter().all(|m| m.kind.name() != Some("web"))),
        "sharing: team export leaves personal modules out and takes the jump host along",
    );
    let all: std::collections::HashSet<String> = ["J", "A", "P"].map(str::to_owned).into();
    let personal = export(&store.connections, &all, FileScope::Personal, None, None);
    c.expect(
        personal.connections.iter().any(|x| x.id == "A" && x.modules.len() == 1)
            && personal.connections.iter().any(|x| x.id == "P"),
        "sharing: personal export carries personal modules with their connection",
    );
    let merged = merge(&store, &team, &[Decision::Import, Decision::Import]);
    c.expect(
        merged
            .connections
            .iter()
            .any(|x| x.id == "A" && x.modules.iter().any(|m| m.kind.name() == Some("web"))),
        "sharing: a team import keeps local personal modules",
    );
}

/// Teams per module (ADR 0063): a team export for one team takes only its modules; importing it keeps the modules of
/// the other teams; a module never reaches a team its connection is not shared with.
fn module_teams(c: &mut Checks) {
    use crate::connections::FileScope;
    use crate::sharing::{Decision, export, merge, review};
    let store = connections::load(
        "format: molecp-connections\nversion: 1\nconnections:\n\
         - id: J\n  name: j\n  teams:\n    - finance\n    - sales\n  host: j\n  jump-host: yes\n\
         \x20 modules:\n    - type: terminal\n      teams:\n        - sales\n\
         - id: A\n  name: a\n  teams:\n    - finance\n    - sales\n  host: a\n  via: j\n  modules:\n\
         \x20   - type: terminal\n\
         \x20   - type: database\n      name: billing\n      teams:\n        - finance\n      engine: postgresql\n\
         \x20     local-port: 48320\n      target: 127.0.0.1:5432\n\
         \x20   - type: forward\n      name: grafana\n      teams:\n        - sales\n      local-port: 48300\n\
         \x20     target: 127.0.0.1:3000\n\
         - id: C\n  name: crm\n  teams:\n    - finance\n    - sales\n  host: c\n  modules:\n\
         \x20   - type: forward\n      name: crm\n      teams:\n        - sales\n      local-port: 48310\n\
         \x20     target: 127.0.0.1:80\n",
    );
    let Ok(store) = store else {
        c.expect(false, "module teams: fixture loads");
        return;
    };
    let all: std::collections::HashSet<String> = ["J", "A", "C"].map(str::to_owned).into();
    let finance = export(
        &store.connections,
        &all,
        FileScope::Team,
        Some("finance".into()),
        Some("finance"),
    );
    let names = |f: &connections::ConnectionsFile, id: &str| -> Vec<String> {
        f.connections
            .iter()
            .filter(|x| x.id == id)
            .flat_map(|x| x.modules.iter().map(|m| m.kind.device_key()))
            .collect()
    };
    c.expect(
        names(&finance, "A") == [":terminal", "billing"],
        "module teams: a team export takes the modules for that team only",
    );
    c.expect(
        !finance.connections.iter().any(|x| x.id == "C")
            && finance.connections.iter().any(|x| x.id == "J" && x.modules.is_empty()),
        "module teams: a connection without a module for the team stays out, its jump host travels without them",
    );
    // a colleague of finance changed billing; this device also has sales' grafana – it must survive the import
    let mut incoming = finance.clone();
    if let Some(a) = incoming.connections.iter_mut().find(|x| x.id == "A")
        && let Some(m) = a.modules.iter_mut().find(|m| m.kind.name() == Some("billing"))
        && let connections::ModuleKind::Database(d) = &mut m.kind
    {
        d.target = "127.0.0.1:5433".into();
    }
    let decisions = vec![Decision::Import; incoming.connections.len()];
    let merged = merge(&store, &incoming, &decisions);
    c.expect(
        names(&merged, "A") == [":terminal", "billing", "grafana"]
            && names(&merged, "J") == [":terminal"]
            && merged.problem().is_none(),
        "module teams: importing one team's file keeps the other teams' modules in their place",
    );
    c.expect(
        review(&store, &incoming)
            .iter()
            .any(|r| r.kept.iter().any(|k| k.contains("grafana") && k.contains("sales"))),
        "module teams: the import review names the modules it keeps",
    );
    let mut no_header = incoming.clone();
    no_header.team = None;
    c.expect(
        names(&merge(&store, &no_header, &decisions), "A") == [":terminal", "billing"],
        "module teams: a file without team header replaces every team module (as before)",
    );
    let file = |body: &str| format!("format: molecp-connections\nversion: 1\nconnections:\n{body}");
    let rejected = |body: &str| connections::load(&file(body)).is_err();
    c.expect(
        rejected("- name: a\n  teams:\n    - finance\n  host: h\n  modules:\n    - type: terminal\n      teams:\n        - sales\n"),
        "module teams: only teams of the connection",
    );
    c.expect(
        rejected("- name: a\n  teams:\n    - finance\n  host: h\n  modules:\n    - type: terminal\n      scope: personal\n      teams:\n        - finance\n"),
        "module teams: a personal module has no teams",
    );
    c.expect(
        rejected("- name: a\n  teams:\n    - finance\n  host: h\n  modules:\n    - type: terminal\n      teams:\n        - \"-x\"\n"),
        "module teams: team names follow the tag rule",
    );
    let text = connections::render(&store);
    c.expect(
        connections::load(&text).is_ok_and(|f| connections::render(&f) == text && f == store),
        "module teams: round trip",
    );
}

/// Modules nobody chose teams for yet (ADR 0078): never in one team's file, in a file without team filter still marked.
fn unassigned_modules(c: &mut Checks) {
    use crate::connections::FileScope;
    use crate::sharing::{Decision, export, merge, review};
    let file = |body: &str| format!("format: molecp-connections\nversion: 1\nconnections:\n{body}");
    let head = "- id: A\n  name: a\n  teams:\n    - finance\n    - sales\n  host: a\n  modules:\n";
    let new = "    - type: database\n      name: new\n      unassigned: yes\n      engine: mysql\n\
               \x20     local-port: 33101\n      target: 127.0.0.1:3306\n";
    let Ok(store) = connections::load(&file(&format!("{head}    - type: terminal\n{new}"))) else {
        c.expect(false, "unassigned module: fixture loads");
        return;
    };
    let all: std::collections::HashSet<String> = ["A".to_owned()].into();
    let keys = |f: &connections::ConnectionsFile| -> Vec<String> {
        f.connections
            .iter()
            .flat_map(|x| x.modules.iter().map(|m| m.kind.device_key()))
            .collect()
    };
    let for_team = |t: &str| export(&store.connections, &all, FileScope::Team, Some(t.into()), Some(t));
    c.expect(
        keys(&for_team("finance")) == [":terminal"] && keys(&for_team("sales")) == [":terminal"],
        "unassigned module: in no team's export",
    );
    let everything = export(&store.connections, &all, FileScope::Team, None, None);
    c.expect(
        keys(&everything) == [":terminal", "new"] && everything.connections[0].modules[1].unassigned,
        "unassigned module: a file without team filter takes it, still unassigned",
    );
    let finance = for_team("finance");
    let merged = merge(&store, &finance, &[Decision::Import]);
    c.expect(
        merged.connections[0].modules == store.connections[0].modules && merged.problem().is_none(),
        "unassigned module: importing one team's file keeps it and assigns nothing",
    );
    c.expect(
        review(&store, &finance)
            .iter()
            .any(|r| r.kept.iter().any(|k| k.contains("new") && k.contains("no team yet"))),
        "unassigned module: the import review names it",
    );
    c.expect(
        store.connections[0]
            .module_teams_map()
            .get("new")
            .is_some_and(Vec::is_empty),
        "unassigned module: hidden by the panel's team filter",
    );
    let only_new = connections::load(&file(&format!("{head}{new}")));
    c.expect(
        only_new.is_ok_and(|f| {
            export(&f.connections, &all, FileScope::Team, None, Some("sales"))
                .connections
                .is_empty()
        }),
        "unassigned module: a connection with nothing else stays out of a team's export",
    );
    let rejected = |module: &str| connections::load(&file(&format!("{head}{module}"))).is_err();
    c.expect(
        rejected("    - type: terminal\n      unassigned: yes\n      teams:\n        - sales\n")
            && rejected("    - type: terminal\n      unassigned: yes\n      scope: personal\n")
            && rejected("    - type: terminal\n      unassigned: maybe\n"),
        "unassigned module: not together with teams or personal, only yes / no",
    );
    let text = connections::render(&store);
    c.expect(
        connections::load(&text).is_ok_and(|f| connections::render(&f) == text && f == store),
        "unassigned module: round trip",
    );
}

/// connections.yaml (ADR 0033): shared files come from chat – the same rules plus the module rules.
fn connections_file(c: &mut Checks) {
    let file = |body: &str| format!("format: molecp-connections\nversion: 1\nconnections:\n{body}");
    let rejected = |body: &str| connections::load(&file(body)).is_err();
    c.expect(
        rejected("- name: a\n  host: \"-oProxyCommand=x\"\n"),
        "connections: host starting with - rejected",
    );
    c.expect(
        rejected("- name: a\n  host: |\n    h\n    ProxyCommand x\n"),
        "connections: line breaks rejected",
    );
    c.expect(
        rejected("- name: a\n  host: h\n  modules:\n    - type: forward\n      name: w\n      target: x:1\n      open: \"file:///etc/passwd\"\n"),
        "connections: a forward opens http/https URLs only",
    );
    c.expect(
        rejected(
            "- name: a\n  host: h\n  modules:\n    - type: mcp\n      name: m\n      url: \"javascript:alert(1)\"\n",
        ),
        "connections: an MCP server needs an http/https URL",
    );
    // MCP servers log in like API modules (ADR 0034 addendum 2026-12-15); values never in the file
    let mcp = |login: &str| {
        format!("- name: a\n  modules:\n    - type: mcp\n      name: m\n      url: https://m.example.com/mcp\n{login}")
    };
    c.expect(
        !rejected(&mcp("      auth: bearer\n")) && !rejected(&mcp("      auth: oauth\n")),
        "connections: an MCP server takes the API login kinds and its own oauth",
    );
    c.expect(
        rejected(&mcp("      auth: api-key\n")),
        "connections: an MCP api-key login names where the key goes",
    );
    c.expect(
        rejected(&mcp(
            "      auth: oauth-client\n      token-url: http://login.example.com/token\n      client-id: c\n",
        )),
        "connections: MCP login URLs are https or loopback",
    );
    c.expect(
        rejected("- name: a\n  modules:\n    - type: api\n      name: b\n      base-url: https://a.example.com\n      auth: oauth\n"),
        "connections: the MCP server's own oauth is no API login",
    );
    // a client registered for MoleCP and its fixed redirect port (like Claude Code's --client-id / --callback-port)
    c.expect(
        !rejected(&mcp(
            "      auth: oauth\n      client-id: molecp\n      callback-port: 8765\n",
        )) && !rejected(&mcp(
            "      auth: oidc\n      discovery-url: https://login.example.com/.well-known/openid-configuration\n\
                 \x20     client-id: c\n      callback-port: 8765\n",
        )),
        "connections: a browser login takes a client id and a callback port",
    );
    c.expect(
        rejected(&mcp("      auth: oauth\n      callback-port: 80\n"))
            && rejected(&mcp("      auth: oauth\n      callback-port: 70000\n"))
            && rejected(&mcp("      auth: oauth\n      callback-port: \"8765; x\"\n"))
            && rejected(&mcp("      auth: bearer\n      callback-port: 8765\n")),
        "connections: callback-port is a port from 1024 and only for a browser login",
    );
    c.expect(
        rejected("- name: a\n  scope: personal\n  host: h\n  modules:\n    - type: terminal\n      scope: team\n"),
        "connections: no team module in a personal connection",
    );
    c.expect(
        rejected("- name: j\n  host: j\n- name: a\n  host: h\n  via: j\n"),
        "connections: via must name a jump host",
    );
    // jump host chains must end at this computer – a loop would make ssh's ProxyJump go round (connection map plan)
    c.expect(
        rejected(
            "- name: a\n  host: a\n  jump-host: yes\n  via: b\n- name: b\n  host: b\n  jump-host: yes\n  via: a\n",
        ),
        "connections: a jump host chain that loops is rejected",
    );
    c.expect(
        connections::load(&file(
            "- name: a\n  host: a\n  jump-host: yes\n- name: b\n  host: b\n  jump-host: yes\n  via: a\n\
             - name: s\n  host: s\n  via: b\n",
        ))
        .is_ok_and(|f| crate::topology::build(&f).chain("s") == [crate::topology::THIS, "a", "b", "s"]),
        "connections: a chain of two jump hosts is fine and the map follows it",
    );
    c.expect(
        connections::load("format: molecp-connections\nversion: 99\n").is_err(),
        "connections: newer versions rejected",
    );
    // local folders (ADR 0037): only in a connection without SSH, absolute paths only; files modules are no AI
    // file source unless the module says so
    c.expect(
        rejected("- name: a\n  host: h\n  modules:\n    - type: folder\n      name: f\n      path: /x\n")
            && rejected("- name: a\n  modules:\n    - type: folder\n      name: f\n      path: docs\n")
            && !rejected("- name: a\n  modules:\n    - type: folder\n      name: f\n      path: ~/docs\n"),
        "connections: folder modules only without SSH, with an absolute path",
    );
    // Windows drive paths (ADR 0064): only for files on this computer, and they survive a save unchanged
    let drive =
        "- name: a\n  modules:\n    - type: folder\n      name: f\n      path: C:\\Users\\Max Mustermann\\Docs\n";
    c.expect(
        !rejected(drive)
            && !rejected("- name: a\n  modules:\n    - type: folder\n      name: f\n      path: D:/shared\n")
            && rejected("- name: a\n  modules:\n    - type: folder\n      name: f\n      path: C:docs\n")
            && rejected("- name: a\n  modules:\n    - type: folder\n      name: f\n      path: \\\\server\\share\n")
            && connections::load(&file(drive))
                .ok()
                .map(|f| connections::render(&f))
                .is_some_and(|text| text.contains(r"path: C:\Users\Max Mustermann\Docs")),
        "connections: folder modules take Windows drive paths, kept verbatim on save",
    );
    let files = file("- id: A\n  name: a\n  host: h\n  modules:\n    - type: files\n");
    c.expect(
        connections::load(&files).is_ok_and(|f| {
            f.connections[0].modules[0]
                .kind
                .file_ai()
                .is_some_and(|ai| ai.access.is_none() && !ai.hidden)
        }),
        "connections: files modules are no AI file source by default, hidden files stay out",
    );
    let ok = file(
        "- id: A\n  name: a\n  host: h\n  modules:\n    - type: database\n      name: pg\n      engine: postgresql\n      target: x:5432\n    - type: forward\n      name: pgweb\n      target: y:80\n",
    );
    let servers = connections::load(&ok).map(|f| f.servers()).unwrap_or_default();
    c.expect(
        servers.first().is_some_and(|s| {
            s.forwards.len() == 2 && s.forwards[0].engine().is_some() && s.forwards[1].engine().is_none()
        }),
        "connections: the database type is explicit, never guessed from a name",
    );
}

/// Several databases per server (ADR 0031): the first keeps the server id, further ones `<server>/<label>`.
fn database_sources(c: &mut Checks) {
    let yaml = concat!(
        "- name: multi\n  host: h\n  modules:\n",
        "    - type: forward\n      name: mcp\n      target: m:8080\n",
        "    - type: database\n      name: mysql\n      engine: mysql\n      target: db:3306\n",
        "    - type: database\n      name: postgres\n      engine: postgresql\n      target: pg:5432\n",
        "    - type: database\n      name: mysql-socket\n      engine: mysql\n      target: /run/mysqld2/mysqld.sock\n",
        "    - type: database\n      name: pg\n      engine: postgresql\n      target: pg2:5432\n",
        "    - type: database\n      name: pg2\n      engine: postgresql\n      target: pg3:5432\n",
    );
    let Ok(servers) = connections::servers_of(yaml) else {
        c.expect(false, "sources: parse servers");
        return;
    };
    let sources = servers[0].database_sources();
    let ids: Vec<&str> = sources.iter().map(|s| s.id.as_str()).collect();
    c.expect(
        ids == ["multi", "multi/postgres", "multi/mysql-socket", "multi/pg", "multi/pg2"],
        "sources: first keeps the server id, then the module name",
    );
    c.expect(
        sources
            .first()
            .is_some_and(|s| s.forward == 1 && s.engine.is_mysql() && s.primary),
        "sources: forwards without a database are skipped",
    );
    c.expect(
        servers[0].database_source("multi/mysql").is_some_and(|s| s.primary),
        "sources: <server>/<label> also names the first database",
    );
    c.expect(
        servers[0].database_source("other/postgres").is_none() && servers[0].database_source("multi/x").is_none(),
        "sources: unknown source ids are not found",
    );
    c.expect(
        source_server_id("multi/postgres") == "multi" && source_server_id("multi") == "multi",
        "sources: server of a source id",
    );
}

/// Reset (ADR 0039): only what is clearly the app's – the remote tool caches stay at Clear Cache, a user's Include and
/// a foreign file named like the SSH export are never touched.
fn reset(c: &mut Checks) {
    use crate::reset::{INCLUDE_COMMENT, INCLUDE_LINE, is_generated_config, is_rebuilt_catalog, remove_added_include};
    c.expect(
        is_rebuilt_catalog("db1.json") && is_rebuilt_catalog("filecat-x.json") && !is_rebuilt_catalog("mcp-1@a.json"),
        "reset: Clear Cache keeps the remote MCP tool caches",
    );
    c.expect(
        remove_added_include(&format!("{INCLUDE_COMMENT}\n{INCLUDE_LINE}\n\nHost *\n")).as_deref() == Some("Host *\n")
            && remove_added_include(&format!("{INCLUDE_LINE}\nHost *\n")).is_none(),
        "reset: only the Include the SSH export added is removed",
    );
    c.expect(
        !is_generated_config("Host mine\n  HostName example.com\n"),
        "reset: a foreign generated-servers.conf stays",
    );
}

/// Update check (ADR 0057): only regular releases newer than this build, the file for this computer, links only of
/// this repository – the release list is untrusted network input.
fn update_check(c: &mut Checks) {
    use crate::update::{Arch, Package, Release, Version, newest};
    let current = Version {
        major: 0,
        minor: 13,
        patch: 0,
    };
    let release = |tag: &str, files: &[&str]| Release {
        tag: tag.to_owned(),
        assets: files
            .iter()
            .map(|f| {
                (
                    (*f).to_owned(),
                    format!("https://github.com/MoleCP/MoleCP/releases/download/{tag}/{f}"),
                )
            })
            .collect(),
        ..Release::default()
    };
    let mac = Some(Package::MacDmg);
    let all = |v: &str| {
        vec![
            format!("MoleCP_{v}_macos_universal.dmg"),
            format!("MoleCP_{v}_amd64.AppImage"),
            format!("MoleCP_{v}_aarch64.AppImage"),
            format!("MoleCP_{v}_amd64.deb"),
            format!("MoleCP_{v}_arm64.deb"),
            format!("MoleCP_{v}_x64-setup.exe"),
            format!("MoleCP_{v}_arm64-setup.exe"),
        ]
    };
    let files_014 = all("0.14.0");
    let files_014: Vec<&str> = files_014.iter().map(String::as_str).collect();
    let r014 = release("v0.14.0", &files_014);

    c.expect(
        newest(&[release("v0.13.0", &[]), release("v0.12.1", &[])], current, mac).is_none(),
        "update: the same or an older version is no update",
    );
    let mut pre = release("v0.15.0", &[]);
    pre.prerelease = true;
    let mut draft = release("v0.16.0", &[]);
    draft.draft = true;
    c.expect(
        newest(&[pre, draft, release("v0.14.0-beta.2", &[])], current, mac).is_none(),
        "update: drafts, pre-releases and suffixed tags are never offered",
    );
    let offer = newest(&[release("v0.13.1", &[]), r014.clone()], current, mac);
    c.expect(
        offer.as_ref().is_some_and(|o| {
            o.version.to_string() == "0.14.0"
                && o.release_url == "https://github.com/MoleCP/MoleCP/releases/tag/v0.14.0"
                && o.download.as_ref().is_some_and(|d| {
                    d.url == "https://github.com/MoleCP/MoleCP/releases/download/v0.14.0/MoleCP_0.14.0_macos_universal.dmg"
                })
        }),
        "update: the newest release and the disk image for macOS",
    );
    let file = |package: Package| {
        newest(std::slice::from_ref(&r014), current, Some(package)).and_then(|o| o.download.map(|d| d.file_name))
    };
    c.expect(
        file(Package::AppImage(Arch::X86_64)).as_deref() == Some("MoleCP_0.14.0_amd64.AppImage")
            && file(Package::AppImage(Arch::Aarch64)).as_deref() == Some("MoleCP_0.14.0_aarch64.AppImage")
            && file(Package::Deb(Arch::X86_64)).as_deref() == Some("MoleCP_0.14.0_amd64.deb")
            && file(Package::Deb(Arch::Aarch64)).as_deref() == Some("MoleCP_0.14.0_arm64.deb")
            && file(Package::WindowsSetup(Arch::X86_64)).as_deref() == Some("MoleCP_0.14.0_x64-setup.exe")
            && file(Package::WindowsSetup(Arch::Aarch64)).as_deref() == Some("MoleCP_0.14.0_arm64-setup.exe"),
        "update: the Linux file matches architecture and package type",
    );
    c.expect(
        Package::detect("linux", "x86_64", true) == Some(Package::AppImage(Arch::X86_64))
            && Package::detect("linux", "aarch64", false) == Some(Package::Deb(Arch::Aarch64))
            && Package::detect("macos", "aarch64", false) == mac
            && Package::detect("linux", "riscv64", false).is_none()
            && Package::detect("windows", "x86_64", false) == Some(Package::WindowsSetup(Arch::X86_64))
            && Package::detect("windows", "x86", false).is_none(),
        "update: the package is detected from OS, architecture and $APPIMAGE",
    );
    let mut foreign = r014.clone();
    foreign.assets = vec![(
        "MoleCP_0.14.0_macos_universal.dmg".to_owned(),
        "https://example.com/MoleCP_0.14.0_macos_universal.dmg".to_owned(),
    )];
    let offer = newest(&[foreign], current, mac);
    c.expect(
        offer.is_some_and(|o| {
            o.download.is_none() && o.release_url == "https://github.com/MoleCP/MoleCP/releases/tag/v0.14.0"
        }),
        "update: a link outside the repository's release files is never used",
    );
    c.expect(
        newest(&[release("v0.14.0", &["MoleCP_0.14.0_amd64.deb"])], current, mac).is_some_and(|o| o.download.is_none()),
        "update: without a file for this computer only the release page is linked",
    );
    update_notes(c);
}

/// Release notes in the What's new window: untrusted text from the release page – plain blocks only, the install
/// part `release.yml` appends is dropped, the size is capped.
fn update_notes(c: &mut Checks) {
    use crate::update::{NoteBlock, Release, Span, Version, newest, note_blocks};
    let text = |s: &str| Span::Text(s.to_owned());
    let blocks = note_blocks(
        "- **Monitor – groups**: checks can be grouped\n  and paused together.\n  - nested `Ctrl+Enter`\n\n\
         ### Build 2026-12-18\n\nA paragraph.\n\n## Install\n\n| Your computer | File |\n- not shown",
    );
    c.expect(
        blocks
            == vec![
                NoteBlock::Item {
                    depth: 0,
                    spans: vec![
                        Span::Bold("Monitor – groups".to_owned()),
                        text(": checks can be grouped and paused together."),
                    ],
                },
                NoteBlock::Item {
                    depth: 1,
                    spans: vec![text("nested "), Span::Code("Ctrl+Enter".to_owned())],
                },
                NoteBlock::Heading(vec![text("Build 2026-12-18")]),
                NoteBlock::Paragraph(vec![text("A paragraph.")]),
            ],
        "update notes: items, nesting, headings, bold and code; the install part is dropped",
    );
    c.expect(
        note_blocks("<img src=x onerror=alert(1)> [click](javascript:alert(1)) **[docs](https://example.com)**")
            == vec![NoteBlock::Paragraph(vec![
                text("<img src=x onerror=alert(1)> click "),
                Span::Bold("docs".to_owned()),
            ])],
        "update notes: HTML stays text, link targets are dropped",
    );
    c.expect(
        note_blocks("a\u{1b}[31mred\u{7}\r\n**unclosed `tick")
            == vec![NoteBlock::Paragraph(vec![text("a[31mred **unclosed `tick")])],
        "update notes: control characters are dropped, unclosed markers stay text",
    );
    let long = "- é item\n".repeat(4000);
    let blocks = note_blocks(&long);
    c.expect(
        blocks.len() <= 201 && blocks.last() == Some(&NoteBlock::Paragraph(vec![text("… more on the release page")])),
        "update notes: long notes are cut and point to the release page",
    );
    let release = |tag: &str, notes: &str| Release {
        tag: tag.to_owned(),
        published: Some("2026-12-18T09:12:00Z".to_owned()),
        notes: notes.to_owned(),
        ..Release::default()
    };
    let current = Version {
        major: 0,
        minor: 13,
        patch: 0,
    };
    let mut pre = release("v0.16.0", "pre");
    pre.prerelease = true;
    let offer = newest(
        &[
            release("v0.14.0", "- b"),
            pre,
            release("v0.15.0", "- a"),
            release("v0.13.0", "- old"),
        ],
        current,
        None,
    );
    c.expect(
        offer.is_some_and(|o| {
            o.notes.iter().map(|n| n.version.to_string()).collect::<Vec<_>>() == ["0.15.0", "0.14.0"]
                && o.notes[0].published.as_deref() == Some("2026-12-18")
        }),
        "update notes: every newer regular release, newest first, with its date",
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn self_test_passes() {
        let mut c = crate::check::Checks::default();
        super::run(&mut c);
        assert!(c.failures().is_empty(), "{:?}", c.failures());
    }
}
