//! Requests of AI assistants (ADR 0076): one dialog per session that collects parallel calls, access per task, closing
//! what an assistant opened, blocked connections. The dialog is a fake the test answers from outside, like the user.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use molecp_catalog::ai_access::{AccessAnswer, AccessDialog, AskMode, Decision, Refusal};
use molecp_data::ai_requests::Caller;
use molecp_data::catalog_store::CatalogStore;
use molecp_data::control::ControlHandler;
use molecp_data::mcp_stdio::{self, McpEnv};
use molecp_data::updater::CatalogUpdater;
use molecp_data::{Approver, TunnelInfo, TunnelStatus};
use serde_json::{Value, json};

use common::{FakeApp, FakeSecrets, SERVERS};

/// The dialog window: what it shows, and the user's answer.
#[derive(Debug, Default)]
struct Window {
    shown: Mutex<Option<AccessDialog>>,
    answer: Mutex<Option<AccessAnswer>>,
    opened: Mutex<u32>,
    changed: Condvar,
}

impl Approver for Window {
    fn ask_access(&self, _: u64, dialog: &AccessDialog) -> AccessAnswer {
        *self.opened.lock().unwrap() += 1;
        *self.shown.lock().unwrap() = Some(dialog.clone());
        let mut answer = self.answer.lock().unwrap();
        loop {
            if let Some(answer) = answer.take() {
                *self.shown.lock().unwrap() = None;
                return answer;
            }
            answer = self.changed.wait(answer).unwrap();
        }
    }
    fn update_access(&self, _: u64, dialog: &AccessDialog) {
        *self.shown.lock().unwrap() = Some(dialog.clone());
    }
    fn withdraw_access(&self, _: u64) {
        self.reply(AccessAnswer::default());
    }
}

impl Window {
    fn reply(&self, answer: AccessAnswer) {
        *self.answer.lock().unwrap() = Some(answer);
        self.changed.notify_all();
    }

    /// Waits until the dialog shows `rows` requests.
    fn wait(&self, rows: usize) -> AccessDialog {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if let Some(d) = self.shown.lock().unwrap().as_ref()
                && d.items.len() == rows
            {
                return d.clone();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no dialog with {rows} rows: {:?}", self.shown.lock().unwrap());
    }

    /// Allows the rows with these titles, refuses the other shown ones.
    fn decide(&self, dialog: &AccessDialog, allowed: &[&str], refusal: Refusal, mode: Option<AskMode>) {
        let items = dialog.items.iter().map(|i| Decision {
            id: i.id,
            allow: allowed.contains(&i.title.as_str()),
            refusal: Some(refusal),
        });
        self.reply(AccessAnswer {
            mode,
            items: Some(items.collect()),
        });
    }

    fn opened(&self) -> u32 {
        *self.opened.lock().unwrap()
    }
}

fn setup(tag: &str, mode: AskMode) -> (Arc<FakeApp>, Arc<Window>, Arc<ControlHandler>) {
    let dir = common::temp_dir(tag);
    let app = FakeApp::new(SERVERS);
    app.settings.lock().unwrap().ai_ask_mode = mode;
    let window = Arc::new(Window::default());
    let handler = Arc::new(ControlHandler::new(
        app.clone(),
        Arc::new(FakeSecrets::default()),
        window.clone(),
        CatalogUpdater::new(CatalogStore::new(dir.join("catalog"))),
        Arc::new(molecp_data::remote::Remote::new(dir.join("remote"), "test")),
    ));
    (app, window, handler)
}

fn caller(session: u64) -> Caller<'static> {
    Caller::session(Some("Claude Code"), session)
}

fn ask(handler: &Arc<ControlHandler>, session: u64, request: Value) -> std::thread::JoinHandle<Value> {
    let handler = Arc::clone(handler);
    std::thread::spawn(move || handler.handle_call(&request, caller(session)))
}

fn hook(handler: &Arc<ControlHandler>, session: u64) {
    handler.handle_call(&json!({"op": "taskBoundary", "hook": true}), caller(session));
}

#[test]
fn requests_of_a_session_share_one_dialog() {
    let (app, window, handler) = setup("req-share", AskMode::Once);
    let first = ask(&handler, 1, json!({"op": "connect", "server": "dbsrv"}));
    let dialog = window.wait(1);
    assert!(!dialog.items[0].fresh && dialog.requester.as_deref() == Some("Claude Code"));
    // a second request (and the same one again) joins the open dialog
    let second = ask(&handler, 1, json!({"op": "connect", "server": "pgsrv"}));
    let dialog = window.wait(2);
    let again = ask(&handler, 1, json!({"op": "connect", "server": "pgsrv"}));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(window.wait(2), dialog);
    assert!(
        dialog.items[1].fresh && dialog.items[1].warning.is_some(),
        "not selected in Connect"
    );
    window.decide(&dialog, &["dbsrv"], Refusal::Session, None);
    assert_eq!(first.join().unwrap()["result"], "approved");
    let refused = second.join().unwrap();
    assert_eq!(refused["result"], "denied");
    assert!(refused["text"].as_str().unwrap().contains("for this session"));
    assert_eq!(again.join().unwrap(), refused);
    assert_eq!(window.opened(), 1);
    assert_eq!(*app.connects.lock().unwrap(), ["dbsrv+mysql"]);
    // refused for the session: no dialog; another session may ask
    let again = handler.handle_call(&json!({"op": "connect", "server": "pgsrv"}), caller(1));
    assert_eq!((again["result"].as_str(), window.opened()), (Some("denied"), 1));
    let other = ask(&handler, 2, json!({"op": "connect", "server": "pgsrv"}));
    window.decide(&window.wait(1), &["pgsrv"], Refusal::Once, None);
    assert_eq!(other.join().unwrap()["result"], "approved");
}

#[test]
fn a_request_after_the_click_stays_open() {
    let (_, window, handler) = setup("req-late", AskMode::Once);
    let first = ask(&handler, 1, json!({"op": "connect", "server": "dbsrv"}));
    let clicked = window.wait(1);
    let second = ask(&handler, 1, json!({"op": "connect", "server": "pgsrv"}));
    window.wait(2);
    // the user's window still showed one row
    window.decide(&clicked, &["dbsrv"], Refusal::Once, None);
    assert_eq!(first.join().unwrap()["result"], "approved");
    let dialog = window.wait(1);
    assert_eq!(dialog.items[0].title, "pgsrv");
    window.decide(&dialog, &["pgsrv"], Refusal::Once, None);
    assert_eq!(second.join().unwrap()["result"], "approved");
}

#[test]
fn several_servers_in_one_call() {
    let (app, window, handler) = setup("req-many", AskMode::Close);
    app.set_state("dbsrv", TunnelStatus::Connected);
    hook(&handler, 1);
    let call = ask(
        &handler,
        1,
        json!({"op": "connect", "servers": ["dbsrv", "nope", "pgsrv"]}),
    );
    let dialog = window.wait(2);
    assert_eq!(dialog.mode, AskMode::Close);
    assert!(!dialog.timed, "this client reports its tasks");
    assert!(dialog.items[0].open && !dialog.items[1].open, "an open tunnel asks too");
    window.decide(&dialog, &["dbsrv", "pgsrv"], Refusal::Once, None);
    let results = call.join().unwrap()["results"].clone();
    assert_eq!(results[0]["result"], "active");
    assert!(results[0]["scope"].as_str().unwrap().contains("this task"));
    assert!(results[1]["error"].as_str().unwrap().contains("nope"));
    assert_eq!(results[2]["result"], "approved");
    // the end of the task closes only what the assistant opened
    hook(&handler, 1);
    assert_eq!(*app.disconnects.lock().unwrap(), ["pgsrv+postgres"]);
    assert_eq!(app.tunnel_state("dbsrv+mysql"), TunnelStatus::Connected);
    // … and the next query asks again, inside the call
    let query = ask(
        &handler,
        1,
        json!({"op": "query", "server": "dbsrv", "sql": "SELECT 1"}),
    );
    window.decide(&window.wait(1), &[], Refusal::Once, None);
    assert!(
        query.join().unwrap()["error"]
            .as_str()
            .unwrap()
            .contains("did not allow")
    );
}

#[test]
fn a_tunnel_the_user_works_with_stays_open() {
    let (app, window, handler) = setup("req-claim", AskMode::Close);
    hook(&handler, 1);
    let call = ask(&handler, 1, json!({"op": "connect", "server": "dbsrv"}));
    window.decide(&window.wait(1), &["dbsrv"], Refusal::Once, None);
    call.join().unwrap();
    assert!(handler.requests.grants()[0].closes);
    handler
        .requests
        .claim(&molecp_catalog::ai_access::Resource::Tunnel("dbsrv+mysql".into()));
    assert!(!handler.requests.grants()[0].closes);
    hook(&handler, 1);
    assert!(app.disconnects.lock().unwrap().is_empty() && handler.requests.grants().is_empty());
}

#[test]
fn never_blocks_every_assistant_until_the_user_lifts_it() {
    let (app, window, handler) = setup("req-block", AskMode::Once);
    let call = ask(&handler, 1, json!({"op": "connect", "server": "dbsrv"}));
    window.decide(&window.wait(1), &[], Refusal::Never, None);
    assert!(
        call.join().unwrap()["text"]
            .as_str()
            .unwrap()
            .contains("blocked by the user")
    );
    // also while the tunnel is up, for every session, without a dialog
    app.set_state("dbsrv", TunnelStatus::Connected);
    let query = handler.handle_call(&json!({"op": "query", "server": "dbsrv", "sql": "SELECT 1"}), caller(2));
    assert!(
        query["error"].as_str().unwrap().contains("blocked by the user"),
        "{query}"
    );
    let list = handler.handle_call(&json!({"op": "servers"}), caller(2));
    assert_eq!(list["servers"][0]["blocked"], true);
    handler.set_ai_blocked("dbsrv", false);
    let connect = handler.handle_call(&json!({"op": "connect", "server": "dbsrv"}), caller(2));
    assert_eq!((connect["result"].as_str(), window.opened()), (Some("active"), 1));
}

/// The dialog of an assistant that quit goes away, and its waiting call ends.
#[test]
fn the_end_of_a_session_withdraws_its_dialog() {
    let (app, window, handler) = setup("req-gone", AskMode::Close);
    hook(&handler, 1);
    let call = ask(&handler, 1, json!({"op": "connect", "server": "dbsrv"}));
    window.wait(1);
    handler.session_ended(1);
    assert_eq!(call.join().unwrap()["result"], "denied");
    assert!(app.connects.lock().unwrap().is_empty());
}

/// "Not this time", then "count again" within the minute: the dialog comes back (user, 2026-12-23).
#[test]
fn a_new_message_asks_again_after_not_this_time() {
    let (_, window, handler) = setup("req-again", AskMode::Once);
    let request = json!({"op": "connect", "server": "dbsrv"});
    let call = ask(&handler, 1, request.clone());
    let dialog = window.wait(1);
    window.decide(&dialog, &[], Refusal::Once, None);
    call.join().unwrap();
    assert_eq!(ask(&handler, 1, request.clone()).join().unwrap()["recent"], true);
    *window.shown.lock().unwrap() = None;
    hook(&handler, 1);
    let call = ask(&handler, 1, request);
    let dialog = window.wait(1);
    window.decide(&dialog, &["dbsrv"], Refusal::Once, None);
    assert_ne!(call.join().unwrap()["result"], "denied");
}

/// Claude Code's hook arrives as a call without `_meta`; a call of the model never counts as a report.
#[test]
fn hook_calls_over_mcp() {
    let (_, window, handler) = setup("req-hook", AskMode::Task);
    let env = McpEnv {
        tool_watch: None,
        ..McpEnv::in_app(Arc::clone(&handler), Some("Test client".into()), 1, 7, Vec::new())
    };
    let run = |params: Value| -> Value {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params});
        let mut output = Vec::new();
        mcp_stdio::run(std::io::Cursor::new(format!("{line}\n")), &mut output, &env).unwrap();
        serde_json::from_slice(&output).unwrap()
    };
    let timed = || {
        let handler = Arc::clone(&handler);
        let call = std::thread::spawn(move || {
            handler.handle_call(
                &json!({"op": "connect", "servers": ["dbsrv", "pgsrv"]}),
                Caller::session(Some("Test client"), 7),
            )
        });
        let dialog = window.wait(2);
        window.decide(&dialog, &["dbsrv", "pgsrv"], Refusal::Once, None);
        call.join().unwrap();
        dialog.timed
    };
    run(json!({"name": "task_boundary", "arguments": {}, "_meta": {"claudecode/toolUseId": "t"}}));
    assert!(timed(), "a call of the model is no report");
    let reply = run(json!({"name": "task_boundary", "arguments": {"event": "stop"}}));
    assert_eq!(reply["result"]["content"][0]["text"], "{}");
    assert!(reply["result"].get("isError").is_none());
    assert!(!timed());
    // connect_server names every server in one answer
    let reply = run(json!({"name": "connect_server", "arguments": {"servers": ["dbsrv", "pgsrv", "x"]}}));
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("dbsrv is connected") && text.contains("Allowed for this task."),
        "{text}"
    );
    assert!(text.contains("pgsrv is connected") && text.contains('x'), "{text}");
}

/// `molecp-cli --agent-hook` of a coding agent: found by the processes – this test is the agent that started both.
#[test]
fn hook_commands_find_their_session() {
    let (app, window, handler) = setup("req-agent", AskMode::Close);
    let program = |name: &str| {
        let mut command = std::process::Command::new(name);
        command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null());
        command.spawn().unwrap()
    };
    // both wait for their input; `sort` is an .exe on Windows too (`more` is a .com file, which is not found)
    let (mut relay, mut report) = (program("sort"), program("sort"));
    let pid = |child: &std::process::Child| i32::try_from(child.id()).ok();
    handler.session_started(1, pid(&relay));
    handler.session_started(2, None);
    handler.task_hook(pid(&report));
    let call = ask(&handler, 1, json!({"op": "connect", "server": "dbsrv"}));
    let dialog = window.wait(1);
    window.decide(&dialog, &["dbsrv"], Refusal::Once, None);
    call.join().unwrap();
    assert_eq!(handler.requests.grants().len(), 1);
    handler.task_hook(None);
    assert_eq!(handler.requests.grants().len(), 1, "an unknown process ends nothing");
    handler.task_hook(pid(&report));
    assert!(handler.requests.grants().is_empty());
    assert_eq!(*app.disconnects.lock().unwrap(), ["dbsrv+mysql"]);
    for child in [&mut relay, &mut report] {
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
