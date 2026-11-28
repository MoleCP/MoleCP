//! Helpers of the engine integration tests. Everything lives in a temp dir; nothing touches the user's real
//! the app's runtime / log folders, sockets or running app, and only processes started here are ended.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use molecp_engine::Engine;
use molecp_engine::config::EngineConfig;
use molecp_engine::events::{Event, EventSink};
use molecp_engine::hooks::AuthHooks;
use molecp_engine::servers::Catalog;
use molecp_engine::settings::Settings;

#[derive(Default)]
pub struct Collect(pub Mutex<Vec<Event>>);

impl EventSink for Collect {
    fn emit(&self, event: Event) {
        self.0.lock().unwrap().push(event);
    }
}

/// Fresh, short temp dir (control socket paths ≤ 103 bytes).
pub fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("molecp-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Executable shell script (test fakes – their text is fixed, never built from untrusted input). Written by a child
/// process: a file this process writes can still be open for writing in a child that another test thread forks at
/// that moment, and starting the script then fails with "Text file busy" (Linux; seen 2026-11-27 with the fake ssh
/// of the askpass end-to-end tests).
pub fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::io::Write as _;
    let path = dir.join(name);
    let mut writer = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(&path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let text = format!("#!/bin/sh\n{body}\n");
    // the pipe closes at the end of the statement – `cat` sees the end of the text
    writer.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    assert!(writer.wait().unwrap().success(), "could not write {}", path.display());
    path
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

pub fn wait_for(timeout: Duration, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    f()
}

pub fn settings(user: &str) -> Settings {
    Settings::with_default_login(user, "")
}

pub fn engine(cfg: EngineConfig, settings: Settings, yaml: &str, hooks: Arc<dyn AuthHooks>) -> Arc<Engine> {
    let catalog = Catalog {
        servers: molecp_core::connections::servers_of(yaml).unwrap(),
        ..Catalog::default()
    };
    Engine::new(cfg, settings, catalog, hooks, Arc::new(Collect::default()))
}
