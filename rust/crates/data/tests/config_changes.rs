//! Configuration changes proposed by AI assistants (ADR 0065) over the control socket (temp socket in /tmp, never the
//! app's): the areas the user allowed, the dialog's view, Apply / Decline with a note, stale revisions, the Connect
//! tick of a new connection and the glossary file.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::field_reassign_with_default)]

mod common;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use molecp_core::connections::ConnectionsFile;
use molecp_data::access::{ProposalAnswer, ProposalDecision};
use molecp_data::catalog_store::CatalogStore;
use molecp_data::control::{self, ControlHandler, ControlServer};
use molecp_data::updater::CatalogUpdater;
use molecp_data::{Approver, SecretAccess, TunnelInfo, TunnelStatus};
use molecp_engine::servers::Catalog;
use molecp_engine::settings::Settings;
use serde_json::{Value, json};

use common::FakeSecrets;

const FILE: &str = "\
format: molecp-connections
version: 1
scope: complete
connections:
  - id: 11111111-1111-4111-8111-111111111111
    name: ShopJump
    group: Jump hosts
    host: jump.shop.example.com
    port: 2222
    jump-host: yes
    modules:
      - type: terminal
  - id: 22222222-2222-4222-8222-222222222222
    name: stats1
    group: shop
    host: stats1.shop.example.com
    via: ShopJump
    modules:
      - type: terminal
";

/// The app side: a connections file that `save_connections` replaces, settings in memory.
struct ConfigApp {
    catalog: Mutex<Arc<Catalog>>,
    settings: Mutex<Settings>,
    saves: Mutex<usize>,
}

impl std::fmt::Debug for ConfigApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigApp").finish_non_exhaustive()
    }
}

fn catalog(file: ConnectionsFile) -> Arc<Catalog> {
    let mut catalog = Catalog::default();
    catalog.set_file(file);
    Arc::new(catalog)
}

impl TunnelInfo for ConfigApp {
    fn servers(&self) -> Arc<Catalog> {
        Arc::clone(&self.catalog.lock().unwrap())
    }
    fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }
    fn update_settings(&self, change: &mut dyn FnMut(&mut Settings)) {
        change(&mut self.settings.lock().unwrap());
    }
    fn tunnel_state(&self, _id: &str) -> TunnelStatus {
        TunnelStatus::Disconnected
    }
    fn is_active(&self, _id: &str) -> bool {
        false
    }
    fn forward_port(&self, _id: &str, _index: usize) -> Option<u16> {
        None
    }
    fn connect(&self, _id: &str) {}
    fn connection_blocker(&self) -> Option<String> {
        None
    }
    fn save_connections(&self, file: &ConnectionsFile, _renames: &BTreeMap<String, String>) -> Result<(), String> {
        *self.catalog.lock().unwrap() = catalog(file.clone());
        *self.saves.lock().unwrap() += 1;
        Ok(())
    }
}

/// Answers the proposal dialogs from a script and keeps what each dialog showed.
#[derive(Debug, Default)]
struct Scripted {
    answers: Mutex<VecDeque<ProposalAnswer>>,
    shown: Mutex<Vec<Value>>,
}

impl Approver for Scripted {
    fn ask_config_change(&self, proposal: &Value, _timeout: Duration) -> ProposalAnswer {
        self.shown.lock().unwrap().push(proposal.clone());
        self.answers.lock().unwrap().pop_front().unwrap_or(ProposalAnswer {
            decision: ProposalDecision::Decline,
            note: None,
            option: false,
        })
    }
}

fn answer(decision: ProposalDecision, note: Option<&str>, option: bool) -> ProposalAnswer {
    ProposalAnswer {
        decision,
        note: note.map(str::to_owned),
        option,
    }
}

fn call(path: &std::path::Path, tool: &str, arguments: &Value) -> (String, bool) {
    let reply = control::send(path, &json!({"op": "config", "name": tool, "arguments": arguments})).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    (
        reply["text"].as_str().unwrap_or_default().to_owned(),
        reply["isError"].as_bool().unwrap_or(false),
    )
}

fn revision(text: &str) -> String {
    text.lines()
        .find_map(|l| l.strip_prefix("revision: "))
        .expect("a revision line")
        .to_owned()
}

#[test]
fn proposals_need_the_users_ok() {
    let dir = common::temp_dir("cfg");
    let glossary = dir.join("glossary.yaml");
    std::fs::write(&glossary, "- term: MRR\n  description: Monthly recurring revenue\n").unwrap();
    let mut settings = Settings::default();
    settings.mcp_enabled = true;
    settings.ai_changes.connections = true;
    settings.glossary_path = Some(glossary.to_string_lossy().into_owned());
    let app = Arc::new(ConfigApp {
        catalog: Mutex::new(catalog(molecp_core::connections::load(FILE).unwrap())),
        settings: Mutex::new(settings),
        saves: Mutex::new(0),
    });
    let approver = Arc::new(Scripted::default());
    let secrets: Arc<dyn SecretAccess> = Arc::new(FakeSecrets::default());
    let handler = Arc::new(ControlHandler::new(
        app.clone(),
        secrets,
        approver.clone(),
        CatalogUpdater::new(CatalogStore::new(dir.join("catalog"))),
        Arc::new(molecp_data::remote::Remote::new(dir.join("remote"), "test")),
    ));
    let path = common::socket_path("cfg");
    let _server = ControlServer::start(&path, handler).unwrap();

    // only the areas the user switched on are offered and answered
    let tools = control::send(&path, &json!({"op": "configTools"})).unwrap();
    let names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names, ["read_config", "propose_config_change"]);
    assert_eq!(
        tools["tools"][0]["inputSchema"]["properties"]["area"]["enum"],
        json!(["connections"])
    );
    let (text, error) = call(&path, "read_config", &json!({"area": "glossary"}));
    assert!(error && text.contains("not allowed"), "{text}");

    // the list names hosts and modules
    let (text, error) = call(&path, "read_config", &json!({"area": "connections"}));
    assert!(!error && text.contains("stats1") && text.contains("ShopJump"), "{text}");

    // add: the dialog shows it, Apply with the Connect box ticked saves it and ticks it in Connect
    approver
        .answers
        .lock()
        .unwrap()
        .push_back(answer(ProposalDecision::Apply, None, true));
    let web2 =
        "name: shop-web2\ngroup: shop\nhost: web2.shop.example.com\nvia: ShopJump\nmodules:\n  - type: terminal\n";
    let (text, error) = call(
        &path,
        "propose_config_change",
        &json!({"area": "connections", "action": "add", "yaml": web2, "reason": "New web server"}),
    );
    assert!(!error && text.starts_with("Applied"), "{text}");
    let shown = approver.shown.lock().unwrap().last().cloned().unwrap();
    assert_eq!(shown["kind"], "configChange");
    assert_eq!(shown["change"], "add");
    assert_eq!(shown["item"], "shop-web2");
    assert_eq!(shown["reason"], "New web server");
    assert_eq!(shown["option"]["value"], true);
    assert!(
        shown["risks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r.as_str().unwrap().contains("host key")),
        "{shown}"
    );
    assert_eq!(*app.saves.lock().unwrap(), 1);
    assert!(app.servers().file.connections.iter().any(|c| c.name() == "shop-web2"));
    assert!(app.settings().connect_servers.contains("shop-web2"));

    // the same name again is refused without a dialog
    let before = approver.shown.lock().unwrap().len();
    let (text, error) = call(
        &path,
        "propose_config_change",
        &json!({"area": "connections", "action": "add", "yaml": web2}),
    );
    assert!(error, "{text}");
    assert_eq!(approver.shown.lock().unwrap().len(), before);

    // change: needs the revision read_config gave; a declined change keeps the file and returns the note
    let (text, _) = call(&path, "read_config", &json!({"area": "connections", "name": "stats1"}));
    let rev = revision(&text);
    let changed = "id: 22222222-2222-4222-8222-222222222222\nname: stats1\ngroup: shop\nhost: stats2.shop.example.com\n\
                   via: ShopJump\nmodules:\n  - type: terminal\n";
    let (text, error) = call(
        &path,
        "propose_config_change",
        &json!({"area": "connections", "action": "change", "yaml": changed, "revision": "0000"}),
    );
    assert!(error && text.contains("read_config"), "stale revision: {text}");
    approver
        .answers
        .lock()
        .unwrap()
        .push_back(answer(ProposalDecision::Decline, Some("Not before Monday"), false));
    let (text, error) = call(
        &path,
        "propose_config_change",
        &json!({"area": "connections", "action": "change", "yaml": changed, "revision": rev}),
    );
    assert!(
        !error && text.contains("Declined") && text.contains("Not before Monday"),
        "{text}"
    );
    let shown = approver.shown.lock().unwrap().last().cloned().unwrap();
    assert_eq!(shown["change"], "change");
    assert!(
        shown["risks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r.as_str().unwrap().contains("stats2.shop.example.com")),
        "another server is a risk: {shown}"
    );
    assert_eq!(*app.saves.lock().unwrap(), 1, "declined = not saved");
    let host = |name: &str| {
        app.servers()
            .file
            .connections
            .iter()
            .find(|c| c.name() == name)
            .map(|c| c.host.clone())
    };
    assert_eq!(host("stats1").as_deref(), Some("stats1.shop.example.com"));

    // glossary once allowed: Apply writes the term into the chosen file
    app.update_settings(&mut |s| s.ai_changes.glossary = true);
    approver
        .answers
        .lock()
        .unwrap()
        .push_back(answer(ProposalDecision::Apply, None, false));
    let (text, error) = call(
        &path,
        "propose_config_change",
        &json!({"area": "glossary", "action": "add", "yaml": "term: Churn\ndescription: Cancelled subscriptions per month\n"}),
    );
    assert!(!error && text.starts_with("Applied"), "{text}");
    let written = std::fs::read_to_string(&glossary).unwrap();
    assert!(
        written.contains("term: MRR") && written.contains("term: Churn"),
        "{written}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// An applied change is recorded with the item before and after it and can be taken back (ADR 0087) – later edits of
/// other values stay, an edit of the same value is never overwritten.
#[test]
fn an_applied_change_can_be_undone() {
    use molecp_data::config_undo;
    let dir = common::temp_dir("undo");
    let mut settings = Settings::default();
    settings.mcp_enabled = true;
    settings.ai_changes.connections = true;
    let app = Arc::new(ConfigApp {
        catalog: Mutex::new(catalog(molecp_core::connections::load(FILE).unwrap())),
        settings: Mutex::new(settings),
        saves: Mutex::new(0),
    });
    let approver = Arc::new(Scripted::default());
    let secrets: Arc<dyn SecretAccess> = Arc::new(FakeSecrets::default());
    let handler = Arc::new(ControlHandler::new(
        app.clone(),
        secrets,
        approver.clone(),
        CatalogUpdater::new(CatalogStore::new(dir.join("catalog"))),
        Arc::new(molecp_data::remote::Remote::new(dir.join("remote"), "test")),
    ));
    let log = Arc::new(molecp_data::mcp_log::McpLog::new(dir.join("log")));
    handler.set_log(log.clone());
    let path = common::socket_path("undo");
    let _server = ControlServer::start(&path, handler).unwrap();
    let propose = |arguments: Value| {
        approver
            .answers
            .lock()
            .unwrap()
            .push_back(answer(ProposalDecision::Apply, None, false));
        let started = control::send(
            &path,
            &json!({"op": "logStart", "tool": "propose_config_change", "arguments": arguments, "session": 7}),
        )
        .unwrap();
        let call = started["call"].as_str().unwrap().to_owned();
        let reply = control::send(
            &path,
            &json!({"op": "config", "name": "propose_config_change", "arguments": arguments, "call": call}),
        )
        .unwrap();
        assert!(reply["text"].as_str().unwrap().starts_with("Applied"), "{reply}");
        control::send(&path, &json!({"op": "logEnd", "call": call, "ms": 5, "bytes": 10}));
        *log.find(&call, None).unwrap().change.expect("the change is recorded")
    };
    let find = |name: &str| {
        app.servers()
            .file
            .connections
            .iter()
            .find(|c| c.name() == name)
            .cloned()
    };
    let edit = |change: &dyn Fn(&mut molecp_core::connections::Connection)| {
        let mut file = app.servers().file.clone();
        change(file.connections.iter_mut().find(|c| c.name() == "stats1").unwrap());
        app.save_connections(&file, &BTreeMap::new()).unwrap();
    };

    // change the host, the user edits the group afterwards: undo takes back the host only
    let (text, _) = call(&path, "read_config", &json!({"area": "connections", "name": "stats1"}));
    let yaml = "id: 22222222-2222-4222-8222-222222222222\nname: stats1\ngroup: shop\nhost: stats2.shop.example.com\n\
                via: ShopJump\nmodules:\n  - type: terminal\n";
    let change = propose(json!({
        "area": "connections", "action": "change", "yaml": yaml, "revision": revision(&text), "reason": "moved",
    }));
    assert_eq!(config_undo::view(app.as_ref(), &change).unwrap()["state"], "applied");
    edit(&|c| c.group = "reports".into());
    assert_eq!(
        config_undo::apply(app.as_ref(), &change, false).as_deref(),
        Ok("stats1")
    );
    let now = find("stats1").unwrap();
    assert_eq!(
        (now.host.as_str(), now.group.as_str()),
        ("stats1.shop.example.com", "reports")
    );
    assert_eq!(config_undo::view(app.as_ref(), &change).unwrap()["state"], "undone");
    assert!(
        config_undo::apply(app.as_ref(), &change, false).is_err(),
        "nothing left to undo"
    );
    // and again
    config_undo::apply(app.as_ref(), &change, true).unwrap();
    assert_eq!(find("stats1").unwrap().host, "stats2.shop.example.com");

    // the user changed the same value: never overwritten
    edit(&|c| c.host = "stats3.shop.example.com".into());
    let view = config_undo::view(app.as_ref(), &change).unwrap();
    assert_eq!(view["state"], "changed");
    assert!(view["since"].as_array().unwrap().iter().any(|l| l == "host"), "{view}");
    assert!(config_undo::apply(app.as_ref(), &change, false).is_err());
    assert_eq!(find("stats1").unwrap().host, "stats3.shop.example.com");

    // an added connection goes again
    let change = propose(json!({
        "area": "connections", "action": "add", "reason": "new",
        "yaml": "name: shop-web2\nhost: web2.shop.example.com\nvia: ShopJump\nmodules:\n  - type: terminal\n",
    }));
    assert!(find("shop-web2").is_some());
    config_undo::apply(app.as_ref(), &change, false).unwrap();
    assert!(find("shop-web2").is_none());
    let view = config_undo::view(app.as_ref(), &change).unwrap();
    assert_eq!(
        (view["state"].as_str(), view["kind"].as_str()),
        (Some("undone"), Some("add"))
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Data rules (ADR 0083): an assistant neither sees them nor gets rid of them by a proposal.
#[test]
fn proposals_never_touch_data_rules() {
    let dir = common::temp_dir("cfgr");
    let file = "format: molecp-connections\nversion: 2\nconnections:\n- id: 33333333-3333-4333-8333-333333333333\n  \
                name: db1\n  group: shop\n  host: db1.shop.example.com\n  modules:\n    - type: database\n      \
                name: main\n      engine: mysql\n      local-port: 33238\n      target: 127.0.0.1:3306\n      \
                exclude:\n        - shop.customers.secret_note\n      new-columns: review\n";
    let mut settings = Settings::default();
    settings.mcp_enabled = true;
    settings.ai_changes.connections = true;
    let app = Arc::new(ConfigApp {
        catalog: Mutex::new(catalog(molecp_core::connections::load(file).unwrap())),
        settings: Mutex::new(settings),
        saves: Mutex::new(0),
    });
    let approver = Arc::new(Scripted::default());
    let handler = Arc::new(ControlHandler::new(
        app.clone(),
        Arc::new(FakeSecrets::default()),
        approver.clone(),
        CatalogUpdater::new(CatalogStore::new(dir.join("catalog"))),
        Arc::new(molecp_data::remote::Remote::new(dir.join("remote"), "test")),
    ));
    let path = common::socket_path("cfgr");
    let _server = ControlServer::start(&path, handler).unwrap();
    let (text, error) = call(&path, "read_config", &json!({"area": "connections", "name": "db1"}));
    assert!(
        !error && !text.contains("secret_note") && !text.contains("new-columns"),
        "{text}"
    );
    let rev = revision(&text);
    let propose = |module: &str, extra: &str| {
        let yaml = format!(
            "id: 33333333-3333-4333-8333-333333333333\nname: db1\ngroup: reports\nhost: db1.shop.example.com\nmodules:\n  \
             - type: database\n    name: {module}\n    engine: mysql\n    local-port: 33238\n    \
             target: 127.0.0.1:3306\n{extra}"
        );
        call(
            &path,
            "propose_config_change",
            &json!({"area": "connections", "action": "change", "yaml": yaml, "revision": rev}),
        )
    };
    let (text, error) = propose("other", "");
    assert!(error && text.contains("main"), "renaming drops the rules: {text}");
    let (text, error) = propose("main", "    exclude:\n      - shop.x\n");
    assert!(error, "{text}");
    assert!(approver.shown.lock().unwrap().is_empty(), "refused without a dialog");
    approver
        .answers
        .lock()
        .unwrap()
        .push_back(answer(ProposalDecision::Apply, None, false));
    let (text, error) = propose("main", "");
    assert!(!error && text.starts_with("Applied"), "{text}");
    let saved = molecp_core::connections::render(&app.servers().file);
    assert!(
        saved.contains("group: reports") && saved.contains("secret_note") && saved.contains("new-columns: review"),
        "{saved}"
    );
}
