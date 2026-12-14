//! Assistants that look for server logs with the file or database tools are pointed to the log tools (2026-12-14:
//! `access_files` on a connection with only log modules answered "Unknown file source" and the assistant gave up –
//! the user should not need to know that logs are log sources, not files). Through the control socket handler, no
//! server.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use molecp_data::access::{Listed, RemoteFiles};
use molecp_data::catalog_store::CatalogStore;
use molecp_data::control::ControlHandler;
use molecp_data::files::FileAccess;
use molecp_data::logs::{LogAccess, Logs};
use molecp_data::updater::CatalogUpdater;
use molecp_data::{SecretAccess, TunnelInfo};
use serde_json::{Value, json};

use common::{FakeApp, FakeApprover, FakeSecrets};

/// Never logs in – the pointers come from the configuration alone.
struct NoServer;

impl RemoteFiles for NoServer {
    fn open(&self, _: &str, _: &str, _: &str, _: bool, _: bool) -> Result<String, String> {
        Err("no server".into())
    }
    fn is_open(&self, _: &str) -> bool {
        false
    }
    fn close(&self, _: &str) {}
    fn list(&self, _: &str, _: &str) -> Result<Vec<Listed>, String> {
        Err("no server".into())
    }
    fn stat(&self, _: &str, _: &str) -> Result<Listed, String> {
        Err("no server".into())
    }
    fn read(&self, _: &str, _: &str, _: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        Err("no server".into())
    }
    fn run(&self, _: &str, _: &str, _: &[u8]) -> Result<String, String> {
        Err("no server".into())
    }
}

/// `web` has only log modules (one shared, one only when named, one off), `other` has a log module too.
const CONNECTIONS: &str = "format: molecp-connections\nversion: 1\nconnections:\n  - id: C1\n    name: web\n    \
    group: t\n    host: web.example.test\n    modules:\n      - type: logs\n        name: access\n        format: json\n        \
    path: /var/log/app/access.json\n        ai: auto\n      - type: logs\n        name: audit\n        format: csv\n        \
    path: /var/log/app/audit.csv\n      - type: logs\n        name: hidden\n        format: json\n        \
    path: /var/log/app/hidden.json\n        ai: off\n  - id: C2\n    name: other\n    group: t\n    \
    host: other.example.test\n    modules:\n      - type: logs\n        name: events\n        format: json\n        \
    path: /var/log/events.json\n        ai: auto\n";

fn text(reply: &Value) -> &str {
    reply["text"].as_str().unwrap()
}

#[test]
fn file_tools_point_to_the_log_sources() {
    let dir = common::temp_dir("log-pointers");
    let app = FakeApp::with_connections(CONNECTIONS);
    app.update_settings(&mut |s| {
        s.connect_servers.insert("web".into());
    });
    let secrets: Arc<dyn SecretAccess> = Arc::new(FakeSecrets::default());
    let handler = ControlHandler::new(
        app.clone(),
        secrets,
        FakeApprover::new(true),
        CatalogUpdater::new(CatalogStore::new(dir.join("catalog"))),
        Arc::new(molecp_data::remote::Remote::new(dir.join("remote"), "test")),
    );
    let remote: Arc<dyn RemoteFiles> = Arc::new(NoServer);
    handler.set_files(Arc::new(FileAccess::new(
        app.clone(),
        remote.clone(),
        dir.join("catalog"),
    )));
    handler.set_logs(Arc::new(LogAccess::new(
        app.clone(),
        remote,
        Arc::new(Logs::new(dir.join("logs"))),
    )));
    let file = |name: &str, arguments: Value| {
        handler.handle(&json!({"op": "files", "name": name, "arguments": arguments}), None)
    };

    // the connection the user named: every shared log module, `ai: off` never
    for source in ["files:web", "files:WEB/mount", "web", "log:web/access"] {
        let reply = file("access_files", json!({"source": source}));
        assert_eq!(reply["isError"], true);
        let answer = text(&reply);
        assert!(answer.starts_with("Unknown file source"), "{answer}");
        assert!(
            answer.contains("“web” shares its server logs as log sources"),
            "{answer}"
        );
        assert!(answer.contains("- log:web/access (json log)"), "{answer}");
        assert!(answer.contains("- log:web/audit (csv log, explicit only)"), "{answer}");
        assert!(!answer.contains("hidden") && !answer.contains("log:other"), "{answer}");
    }
    // no log modules – the plain answer
    let reply = file("read_file", json!({"source": "files:nothing", "path": "a"}));
    assert_eq!(
        text(&reply),
        "Unknown file source “files:nothing” – call list_file_sources"
    );

    // the list and the search name the log tools
    let reply = file("list_file_sources", json!({}));
    assert!(
        text(&reply).contains("Server logs: 2 log sources are shared – list_log_sources"),
        "{}",
        text(&reply)
    );
    let reply = file("find_files", json!({"keywords": "events"}));
    assert!(
        text(&reply).contains("- log:other/events: json log"),
        "{}",
        text(&reply)
    );

    // list_servers gets the same line over the control socket
    let reply = handler.handle(&json!({"op": "logOverview"}), None);
    assert!(text(&reply).contains("2 log sources"));
    let _ = std::fs::remove_dir_all(&dir);
}
