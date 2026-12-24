//! Fakes of the traits the app implements (engine, secret layer, approval dialog) for the integration tests.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::field_reassign_with_default,
    clippy::type_complexity
)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use molecp_catalog::ai_access::{AccessAnswer, AccessDialog, Decision};
use molecp_data::access::{Secret, StoredSecret};
use molecp_data::{Approver, SecretAccess, TunnelInfo, TunnelStatus};
use molecp_engine::servers::{Catalog, View};
use molecp_engine::settings::Settings;

pub const SERVERS: &str = "\
- name: J
  group: Jump hosts
  host: j.example
  jump-host: yes
  modules:
    - type: terminal
    - type: files
- name: dbsrv dbalias
  group: sales
  host: db.example
  modules:
    - type: terminal
    - type: database
      name: mysql
      engine: mysql
      local-port: 3399
      target: /var/run/mysqld/mysqld.sock
    - type: files
- name: pgsrv
  group: sales
  host: pg.example
  modules:
    - type: terminal
    - type: database
      name: postgres
      engine: postgresql
      local-port: 48202
      target: 127.0.0.1:5432
      ai: named
    - type: files
- name: plain
  group: sales
  host: plain.example
  modules:
    - type: terminal
    - type: files
";

pub struct FakeApp {
    pub catalog: Arc<Catalog>,
    pub settings: Mutex<Settings>,
    pub states: Mutex<HashMap<String, TunnelStatus>>,
    pub connects: Mutex<Vec<String>>,
    pub disconnects: Mutex<Vec<String>>,
    /// File sessions (`SQLite` modules, ADR 0052) – none by default.
    #[allow(dead_code)] // only the SQLite test sets it
    pub files: Mutex<Option<Arc<dyn molecp_data::access::RemoteFiles>>>,
}

impl std::fmt::Debug for FakeApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeApp")
            .field("catalog", &self.catalog)
            .finish_non_exhaustive()
    }
}

impl FakeApp {
    pub fn new(servers_yaml: &str) -> Arc<Self> {
        let servers = molecp_core::connections::servers_of(servers_yaml).unwrap();
        let catalog = Catalog {
            servers,
            ..Catalog::default()
        };
        let mut settings = Settings::with_default_login("tester", "");
        settings.connect_servers.insert("dbsrv".into());
        Arc::new(Self {
            catalog: Arc::new(catalog),
            settings: Mutex::new(settings),
            states: Mutex::new(HashMap::new()),
            connects: Mutex::new(Vec::new()),
            disconnects: Mutex::new(Vec::new()),
            files: Mutex::new(None),
        })
    }

    /// From a connections file (ADR 0033) – remote MCP modules need it.
    #[allow(dead_code)] // used by remote_e2e only
    pub fn with_connections(text: &str) -> Arc<Self> {
        let mut catalog = Catalog::default();
        catalog.set_file(molecp_core::connections::load(text).unwrap());
        let mut settings = Settings::default();
        settings.mcp_enabled = true;
        Arc::new(Self {
            catalog: Arc::new(catalog),
            settings: Mutex::new(settings),
            states: Mutex::new(HashMap::new()),
            connects: Mutex::new(Vec::new()),
            disconnects: Mutex::new(Vec::new()),
            files: Mutex::new(None),
        })
    }

    pub fn set_state(&self, id: &str, state: TunnelStatus) {
        self.states.lock().unwrap().insert(id.into(), state);
    }
}

impl TunnelInfo for FakeApp {
    fn servers(&self) -> Arc<Catalog> {
        Arc::clone(&self.catalog)
    }
    fn files(&self) -> Option<Arc<dyn molecp_data::access::RemoteFiles>> {
        self.files.lock().unwrap().clone()
    }
    fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }
    fn update_settings(&self, change: &mut dyn FnMut(&mut Settings)) {
        change(&mut self.settings.lock().unwrap());
    }
    /// A module tunnel `<server>+<module>` falls back to the state set for its server (tests set server states).
    fn tunnel_state(&self, id: &str) -> TunnelStatus {
        let states = self.states.lock().unwrap();
        states
            .get(id)
            .or_else(|| states.get(molecp_core::models::server_of(id)))
            .cloned()
            .unwrap_or(TunnelStatus::Disconnected)
    }
    fn is_active(&self, id: &str) -> bool {
        matches!(
            self.tunnel_state(id),
            TunnelStatus::Connected | TunnelStatus::Connecting(_)
        )
    }
    fn forward_port(&self, id: &str, index: usize) -> Option<u16> {
        let settings = self.settings();
        let server = self.catalog.server(id)?;
        View::new(&self.catalog, &settings)
            .forward_port(server, index)
            .and_then(|p| u16::try_from(p).ok())
    }
    fn connect(&self, id: &str) {
        self.connects.lock().unwrap().push(id.into());
        self.set_state(id, TunnelStatus::Connected);
    }
    fn disconnect(&self, id: &str) {
        self.disconnects.lock().unwrap().push(id.into());
        self.set_state(id, TunnelStatus::Disconnected);
    }
    fn connection_blocker(&self) -> Option<String> {
        None
    }
}

#[derive(Debug, Default)]
pub struct FakeSecrets {
    pub values: Mutex<HashMap<String, String>>,
}

impl SecretAccess for FakeSecrets {
    fn stored_secret(&self, account: &str, _interactive: bool) -> StoredSecret {
        match self.values.lock().unwrap().get(account) {
            Some(v) => StoredSecret::Found(Secret::new(v.clone())),
            None => StoredSecret::NotSaved,
        }
    }
    fn save(&self, account: &str, value: &Secret) {
        self.values
            .lock()
            .unwrap()
            .insert(account.into(), value.expose().into());
    }
    fn delete(&self, account: &str) {
        self.values.lock().unwrap().remove(account);
    }
}

#[derive(Debug)]
pub struct FakeApprover {
    pub answer: bool,
    pub asked: Mutex<Vec<(String, Option<String>, Option<String>)>>,
}

impl FakeApprover {
    pub fn new(answer: bool) -> Arc<Self> {
        Arc::new(Self {
            answer,
            asked: Mutex::new(Vec::new()),
        })
    }
}

impl Approver for FakeApprover {
    fn ask_access(&self, _: u64, dialog: &AccessDialog) -> AccessAnswer {
        let items = dialog.items.iter().map(|i| {
            self.asked.lock().unwrap().push((
                i.title.clone(),
                dialog.requester.clone(),
                i.warning.clone().or_else(|| i.note.clone()),
            ));
            Decision {
                id: i.id,
                allow: self.answer,
                refusal: None,
            }
        });
        AccessAnswer {
            mode: None,
            items: Some(items.collect()),
        }
    }
}

/// Short socket path in /tmp (≤ 103 bytes), on Windows a pipe of its own (ADR 0064) – never the app's real
/// `molecp-control-<uid>.sock`.
#[cfg(windows)]
pub fn socket_path(tag: &str) -> std::path::PathBuf {
    molecp_platform::peer::socket_path(&format!("test-{tag}-{}", std::process::id()))
}

#[cfg(not(windows))]
pub fn socket_path(tag: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("/tmp/molecp-{tag}-{}.sock", std::process::id()))
}

pub fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("molecp-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
