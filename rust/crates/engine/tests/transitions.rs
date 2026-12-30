//! Tunnel status transitions with fake ssh processes (`sh` scripts with `sleep 30 & wait` and a TERM trap, so
//! the sleep ends with the fake), drops, reconnect limits and the network-change generation.
#![cfg(unix)] // fake ssh shell scripts
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fmt::Write as _;
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::{engine, free_port, script, settings, temp_dir, wait_for};
use molecp_engine::config::EngineConfig;
use molecp_engine::hooks::NoAuth;
use molecp_engine::tunnels::{RUN_MARKER, TunnelStatus};

const T: Duration = Duration::from_secs(10);

fn yaml(ports: &[u16]) -> String {
    let mut text = String::new();
    for (i, port) in ports.iter().enumerate() {
        let n = i + 1;
        let _ = write!(
            text,
            "- name: s{n}\n  group: test\n  host: h{n}.example\n  modules:\n    - type: terminal\n    - type: database\n\
             \x20     name: mysql\n      engine: mysql\n      local-port: {port}\n      target: 127.0.0.1:3306\n    - type: files\n"
        );
    }
    text
}

fn runs(dir: &Path, id: &str) -> usize {
    std::fs::read_to_string(dir.join("log").join(format!("tunnel-{id}.log")))
        .unwrap_or_default()
        .matches(RUN_MARKER)
        .count()
}

fn connecting(s: &TunnelStatus) -> bool {
    matches!(s, TunnelStatus::Connecting { .. })
}

#[test]
fn failure_gets_the_vpn_hint() {
    let dir = temp_dir("tr-fail");
    let ssh = script(
        &dir,
        "ssh",
        "echo 'ssh: connect to host h1.example port 22: Network is unreachable' >&2\nexit 255",
    );
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings("me"),
        &yaml(&[free_port()]),
        Arc::new(NoAuth::default()),
    );
    e.connect("s1");
    assert!(wait_for(T, || matches!(
        e.tunnel_state("s1"),
        TunnelStatus::Failed { .. }
    )));
    let TunnelStatus::Failed { message, hint } = e.tunnel_state("s1") else {
        unreachable!()
    };
    assert_eq!(
        message,
        "ssh: connect to host h1.example port 22: Network is unreachable"
    );
    assert_eq!(
        hint.as_deref(),
        Some("the server is not reachable. Check your network connection (VPN?).")
    );
    assert_eq!(runs(&dir, "s1+mysql"), 1);
    let config = std::fs::read_to_string(dir.join("connections.conf")).unwrap();
    assert!(config.contains("Host s1") && config.contains("ServerAliveInterval 15"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Something else keeps ssh's stderr open after ssh ended (in the app: a jump master started by the ProxyJump
/// child): the failure must not wait for the end of that process, and it still carries ssh's message.
#[test]
fn failure_does_not_wait_for_a_process_holding_the_output() {
    let dir = temp_dir("tr-held");
    let ssh = script(
        &dir,
        "ssh",
        "echo 'ssh: connect to host h1.example port 22: Network is unreachable' >&2\nsleep 20 &\nexit 255",
    );
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings("me"),
        &yaml(&[free_port()]),
        Arc::new(NoAuth::default()),
    );
    e.connect("s1");
    assert!(
        wait_for(T, || matches!(e.tunnel_state("s1"), TunnelStatus::Failed { .. })),
        "the failure waited for the process that holds the pipe"
    );
    let TunnelStatus::Failed { message, .. } = e.tunnel_state("s1") else {
        unreachable!()
    };
    assert_eq!(
        message,
        "ssh: connect to host h1.example port 22: Network is unreachable"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn queue_connect_and_disconnect() {
    let dir = temp_dir("tr-queue");
    let ssh = script(
        &dir,
        "ssh",
        "echo 'debug1: Connecting to h.example [1.2.3.4] port 22.' >&2\ntrap 'kill $!; exit 143' TERM\nsleep 30 & wait",
    );
    let (p1, p2) = (free_port(), free_port());
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings("me"),
        &yaml(&[p1, p2]),
        Arc::new(NoAuth::default()),
    );
    e.connect("s1");
    assert!(wait_for(T, || e.tunnel_state("s1")
        == TunnelStatus::Connecting {
            phase: "Connecting to h.example…".into()
        }));
    e.connect("s2");
    assert_eq!(e.tunnel_state("s2"), TunnelStatus::Queued, "one login at a time");
    assert!(e.is_active("s2"));
    assert_eq!(e.forward_port("s2", 0), Some(p2));
    // the fake "ssh" holds the local port → connected, the queued one starts
    let listener = TcpListener::bind(("127.0.0.1", p1)).unwrap();
    assert!(wait_for(T, || e.tunnel_state("s1") == TunnelStatus::Connected));
    assert!(wait_for(T, || connecting(&e.tunnel_state("s2"))));
    let snapshot = e.snapshot();
    assert_eq!(snapshot.active_tunnels, 2);
    assert!(
        serde_json::to_string(&snapshot)
            .unwrap()
            .contains("\"state\":\"connected\"")
    );
    e.disconnect("s1");
    e.disconnect("s2");
    assert!(wait_for(T, || e.tunnel_state("s1") == TunnelStatus::Idle
        && e.tunnel_state("s2") == TunnelStatus::Idle));
    assert!(!e.is_active("s1") && !e.is_active("s2"));
    let log = std::fs::read_to_string(dir.join("log").join("tunnel-s1+mysql.log")).unwrap();
    assert!(log.contains("disconnected in the app"), "{log}");
    drop(listener);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn waits_for_the_security_key() {
    let dir = temp_dir("tr-key");
    let ssh = script(&dir, "ssh", "trap 'kill $!; exit 143' TERM\nsleep 30 & wait");
    let mut cfg = EngineConfig::for_tests(&dir, ssh);
    cfg.is_security_key = Arc::new(|_| true);
    let s = molecp_engine::settings::Settings::with_default_login("me", "~/.ssh/id_test_sk");
    let e = engine(cfg, s, &yaml(&[free_port()]), Arc::new(NoAuth::default()));
    e.set_key_present(false);
    e.connect("s1");
    assert_eq!(e.tunnel_state("s1"), TunnelStatus::WaitingForKey);
    e.security_key_plugged();
    assert!(
        wait_for(T, || connecting(&e.tunnel_state("s1"))),
        "{:?}",
        e.tunnel_state("s1")
    );
    e.disconnect("s1");
    assert!(wait_for(T, || e.tunnel_state("s1") == TunnelStatus::Idle));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A fake ssh that stays until `<dir>/stop` exists, then reports a closed connection.
fn droppable(dir: &Path) -> std::path::PathBuf {
    let stop = dir.join("stop");
    script(
        dir,
        "ssh",
        &format!(
            "echo 'debug1: Connecting to h1.example [1.2.3.4] port 22.' >&2\nwhile [ ! -f '{}' ]; do sleep 0.1; done\n\
             echo 'Connection to h1.example closed by remote host.' >&2\nexit 255",
            stop.display()
        ),
    )
}

fn connect_then_drop(dir: &Path, e: &molecp_engine::Engine, port: u16) {
    e.connect("s1");
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    assert!(wait_for(T, || e.tunnel_state("s1") == TunnelStatus::Connected));
    drop(listener);
    std::fs::write(dir.join("stop"), "").unwrap();
    assert!(wait_for(T, || matches!(
        e.tunnel_state("s1"),
        TunnelStatus::Failed { .. }
    )));
}

/// A login without port forwarding: ssh stays up and holds the port, the refusal only shows when a connection
/// goes through. The tunnel is ended with a clear failure – no drop, no automatic reconnect.
#[test]
fn refused_forward_ends_the_tunnel_with_a_clear_failure() {
    let dir = temp_dir("tr-refused");
    let refuse = dir.join("refuse");
    let ssh = script(
        &dir,
        "ssh",
        &format!(
            "trap 'exit 143' TERM\nwhile [ ! -f '{}' ]; do sleep 0.1; done\n\
             echo 'channel 2: open failed: administratively prohibited: open failed' >&2\n\
             while :; do sleep 0.1; done",
            refuse.display()
        ),
    );
    let port = free_port();
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings("me"),
        &yaml(&[port]),
        Arc::new(NoAuth::default()),
    );
    e.connect("s1");
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    assert!(wait_for(T, || e.tunnel_state("s1") == TunnelStatus::Connected));
    std::fs::write(&refuse, "").unwrap();
    assert!(
        wait_for(T, || matches!(e.tunnel_state("s1"), TunnelStatus::Failed { .. })),
        "{:?}",
        e.tunnel_state("s1")
    );
    let TunnelStatus::Failed { message, hint } = e.tunnel_state("s1") else {
        unreachable!()
    };
    assert_eq!(message, "Port forwarding not allowed for this login");
    assert!(hint.is_some_and(|h| h.contains("AllowTcpForwarding no")));
    assert!(!e.is_active("s1"));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(runs(&dir, "s1+mysql"), 1, "a refused forward is no drop – no reconnect");
    assert!(e.snapshot().drop_notices.is_empty());
    let log = std::fs::read_to_string(dir.join("log").join("tunnel-s1+mysql.log")).unwrap();
    assert!(log.contains("the server refused port forwarding"), "{log}");
    drop(listener);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn dropped_tunnel_reconnects_automatically_when_unlocked() {
    let dir = temp_dir("tr-drop");
    let port = free_port();
    let e = engine(
        EngineConfig::for_tests(&dir, droppable(&dir)),
        settings("me"),
        &yaml(&[port]),
        Arc::new(NoAuth::default()),
    );
    connect_then_drop(&dir, &e, port);
    // after the drop delay: a second attempt (it fails at once – the stop file is still there)
    assert!(wait_for(T, || runs(&dir, "s1+mysql") == 2));
    assert!(e.snapshot().drop_notices.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn dropped_tunnel_is_notified_when_secrets_are_locked() {
    let dir = temp_dir("tr-notify");
    let port = free_port();
    let e = engine(
        EngineConfig::for_tests(&dir, droppable(&dir)),
        settings("me"),
        &yaml(&[port]),
        Arc::new(NoAuth { locked: true }),
    );
    connect_then_drop(&dir, &e, port);
    assert!(wait_for(T, || !e.snapshot().drop_notices.is_empty()));
    let notice = &e.snapshot().drop_notices[0];
    assert_eq!(notice.servers, vec!["s1+mysql".to_owned()]);
    assert_eq!(notice.title, "s1 · mysql disconnected");
    assert!(
        notice
            .body
            .starts_with("Connection to h1.example closed by remote host."),
        "{}",
        notice.body
    );
    assert_eq!(runs(&dir, "s1+mysql"), 1, "no automatic reconnect while locked");
    assert_eq!(e.snapshot().waiting_for_unlock, vec!["s1+mysql".to_owned()]);
    e.reconnect(&["s1+mysql".to_owned()]);
    assert!(
        e.snapshot().waiting_for_unlock.is_empty(),
        "a new attempt waits for nothing"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Records what reaches the notification service.
#[derive(Default)]
struct Notified {
    titles: std::sync::Mutex<Vec<String>>,
    clicks: std::sync::Mutex<Vec<(Vec<String>, molecp_engine::drops::ReconnectHandler)>>,
}

impl molecp_engine::drops::DropNotify for Notified {
    fn show(&self, notice: &molecp_engine::drops::DropNotice, on_click: molecp_engine::drops::ReconnectHandler) {
        self.titles.lock().unwrap().push(notice.title.clone());
        self.clicks.lock().unwrap().push((notice.servers.clone(), on_click));
    }
    fn clear(&self, _server: &str) {}
}

/// `yaml` with every server behind one jump host.
fn behind_jump(ports: &[u16]) -> String {
    let servers = yaml(ports).replace("  modules:", "  via: Jump\n  modules:");
    format!("- name: Jump\n  host: jump.example\n  jump-host: yes\n  modules:\n    - type: terminal\n{servers}")
}

/// A fake ssh per server that stays until `<dir>/stop-<alias>` exists.
fn droppable_each(dir: &Path) -> std::path::PathBuf {
    script(
        dir,
        "ssh",
        &format!(
            "for a; do :; done\ntrap 'exit 143' TERM\nwhile [ ! -f '{}/stop-'\"$a\" ]; do sleep 0.1; done\n\
             echo \"Connection to $a closed by remote host.\" >&2\nexit 255",
            dir.display()
        ),
    )
}

fn connect_all(e: &molecp_engine::Engine, ports: &[u16]) {
    let ids: Vec<String> = (1..=ports.len()).map(|n| format!("s{n}")).collect();
    for id in &ids {
        e.connect(id);
    }
    for (id, port) in ids.iter().zip(ports) {
        assert!(wait_for(T, || connecting(&e.tunnel_state(id))));
        let listener = TcpListener::bind(("127.0.0.1", *port)).unwrap();
        assert!(wait_for(T, || e.tunnel_state(id) == TunnelStatus::Connected));
        drop(listener);
    }
}

/// One notice for `count` tunnels is on screen. Under load the drops may fall into two batches – the second joins.
fn noticed(e: &molecp_engine::Engine, count: usize) -> bool {
    wait_for(T, || {
        let notices = e.snapshot().drop_notices;
        notices.len() == 1 && notices[0].servers.len() == count
    })
}

/// Tunnels behind one jump host that end together: one message naming it; a later one joins; a click reconnects all.
#[test]
fn drops_behind_one_jump_host_are_one_message() {
    let dir = temp_dir("tr-jump");
    let ports = [free_port(), free_port(), free_port()];
    let e = engine(
        EngineConfig::for_tests(&dir, droppable_each(&dir)),
        settings("me"),
        &behind_jump(&ports),
        Arc::new(NoAuth { locked: true }),
    );
    let notified = Arc::new(Notified::default());
    e.set_drop_notifier(notified.clone());
    connect_all(&e, &ports);
    std::fs::write(dir.join("stop-s1+mysql"), "").unwrap();
    std::fs::write(dir.join("stop-s2+mysql"), "").unwrap();
    assert!(noticed(&e, 2));
    let first = e.snapshot().drop_notices;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].title, "Connection through Jump lost – 2 tunnels ended");
    assert!(first[0].cause.starts_with("Cause unclear"), "{}", first[0].cause);
    let TunnelStatus::Failed { message, hint } = e.tunnel_state("s1") else {
        unreachable!()
    };
    assert_eq!(message, "Connection to s1+mysql closed by remote host.");
    assert_eq!(hint.as_deref(), Some("lost together with other tunnels through Jump"));
    assert_eq!(
        e.snapshot().waiting_for_unlock.len(),
        2,
        "the hint does not end the wait for the unlock"
    );
    // a drop after the message was shown
    std::fs::write(dir.join("stop-s3+mysql"), "").unwrap();
    assert!(noticed(&e, 3));
    assert!(wait_for(T, || notified
        .titles
        .lock()
        .unwrap()
        .last()
        .is_some_and(|t| t.contains("3 tunnels"))));
    let joined = e.snapshot().drop_notices;
    assert_eq!(joined.len(), 1);
    assert_eq!(joined[0].title, "Connection through Jump lost – 3 tunnels ended");
    let (servers, click) = notified.clicks.lock().unwrap().pop().unwrap();
    assert_eq!(servers.len(), 3);
    click(servers);
    for id in ["s1+mysql", "s2+mysql", "s3+mysql"] {
        assert!(wait_for(T, || runs(&dir, id) == 2), "{id} was not connected again");
    }
    assert!(e.snapshot().drop_notices.is_empty());
    e.disconnect_all();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// "Reconnect on network change" off: nothing reconnects, but the message names the change.
#[test]
fn a_drop_after_a_network_change_names_it() {
    let dir = temp_dir("tr-netdrop");
    let ports = [free_port(), free_port()];
    let mut s = settings("me");
    s.reconnect_on_network_change = false;
    let e = engine(
        EngineConfig::for_tests(&dir, droppable_each(&dir)),
        s,
        &yaml(&ports),
        Arc::new(NoAuth { locked: true }),
    );
    connect_all(&e, &ports);
    e.network_changed();
    std::fs::write(dir.join("stop-s1+mysql"), "").unwrap();
    std::fs::write(dir.join("stop-s2+mysql"), "").unwrap();
    assert!(noticed(&e, 2));
    let notice = &e.snapshot().drop_notices[0];
    assert_eq!(notice.title, "2 tunnels disconnected");
    assert_eq!(notice.cause, "The network changed shortly before.");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// "Lock and Disconnect": ends tunnels whatever they log in with, and nothing comes back – neither a pending drop
/// nor a tunnel that waited for the unlock.
/// A connection that is merged into another one (ADR 0086) ends before it goes; the others stay connected.
#[test]
fn end_connection_ends_only_that_one() {
    let dir = temp_dir("tr-end-one");
    let ports = [free_port(), free_port()];
    let ssh = script(&dir, "ssh", "trap 'kill $!; exit 143' TERM\nsleep 30 & wait");
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings("me"),
        &yaml(&ports),
        Arc::new(NoAuth::default()),
    );
    connect_all(&e, &ports);
    assert_eq!(e.open_parts("s1").tunnels, 1);
    assert!(e.end_connection("s1", "Merged"));
    assert_eq!(e.open_parts("s1"), molecp_engine::OpenParts::default());
    assert_eq!(e.tunnel_state("s2"), TunnelStatus::Connected);
    assert!(e.end_connection("unknown", "Merged"));
    e.disconnect_everything();
    assert!(wait_for(T, || e.tunnel_state("s2") == TunnelStatus::Idle));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn disconnect_everything_leaves_nothing_to_come_back() {
    let dir = temp_dir("tr-all");
    let ssh = script(&dir, "ssh", "trap 'kill $!; exit 143' TERM\nsleep 30 & wait");
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings("me"),
        &yaml(&[free_port(), free_port()]),
        Arc::new(NoAuth::default()),
    );
    e.connect("s1");
    e.connect("s2");
    assert!(wait_for(T, || connecting(&e.tunnel_state("s1"))));
    e.disconnect_everything();
    assert!(wait_for(T, || ["s1", "s2"]
        .iter()
        .all(|s| e.tunnel_state(s) == TunnelStatus::Idle)));
    std::fs::remove_dir_all(&dir).unwrap();

    let dir = temp_dir("tr-all-drop");
    let port = free_port();
    let e = engine(
        EngineConfig::for_tests(&dir, droppable(&dir)),
        settings("me"),
        &yaml(&[port]),
        Arc::new(NoAuth { locked: true }),
    );
    connect_then_drop(&dir, &e, port);
    assert!(wait_for(T, || !e.snapshot().waiting_for_unlock.is_empty()));
    e.disconnect_everything();
    assert!(e.snapshot().waiting_for_unlock.is_empty());
    assert_eq!(runs(&dir, "s1+mysql"), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn network_change_wins_over_a_pending_drop() {
    let dir = temp_dir("tr-gen");
    let port = free_port();
    let e = engine(
        EngineConfig::for_tests(&dir, droppable(&dir)),
        settings("me"),
        &yaml(&[port]),
        Arc::new(NoAuth { locked: true }),
    );
    connect_then_drop(&dir, &e, port);
    e.network_changed(); // newer generation: the drop handler stays out
    std::thread::sleep(Duration::from_millis(1200));
    assert!(e.snapshot().drop_notices.is_empty());
    assert_eq!(runs(&dir, "s1+mysql"), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn network_change_rebuilds_active_tunnels() {
    let dir = temp_dir("tr-net");
    let ssh = script(
        &dir,
        "ssh",
        "echo 'debug1: Connecting to h1.example [1.2.3.4] port 22.' >&2\ntrap 'kill $!; exit 143' TERM\nsleep 30 & wait",
    );
    let port = free_port();
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings("me"),
        &yaml(&[port]),
        Arc::new(NoAuth::default()),
    );
    e.connect("s1");
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    assert!(wait_for(T, || e.tunnel_state("s1") == TunnelStatus::Connected));
    drop(listener);
    e.network_changed();
    assert!(wait_for(T, || runs(&dir, "s1+mysql") == 2 && connecting(&e.tunnel_state("s1"))));
    e.disconnect("s1");
    assert!(wait_for(T, || e.tunnel_state("s1") == TunnelStatus::Idle));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The user is optional (ADR 0030: no `User` line, ssh uses the local name) – only a user with spaces blocks.
#[test]
fn blocked_only_by_an_invalid_user() {
    let dir = temp_dir("tr-block");
    let ssh = script(&dir, "ssh", "exit 0");
    let without = engine(
        EngineConfig::for_tests(&dir, ssh.clone()),
        settings(""),
        &yaml(&[free_port()]),
        Arc::new(NoAuth::default()),
    );
    assert_eq!(without.connection_blocker(), None);
    drop(without);
    let e = engine(
        EngineConfig::for_tests(&dir, ssh),
        settings("a b"),
        &yaml(&[free_port()]),
        Arc::new(NoAuth::default()),
    );
    assert_eq!(e.connection_blocker().as_deref(), Some("User: Spaces are not allowed"));
    e.connect("s1");
    assert_eq!(e.tunnel_state("s1"), TunnelStatus::Idle);
    std::fs::remove_dir_all(&dir).unwrap();
}
