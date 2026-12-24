//! A real mount on Windows (SSHFS-Win + `WinFsp`, ADR 0064 addendum 2026-12-23) against `testenv`'s `sftp-only` host:
//! files both ways, a lost connection (the app mounts again), unmount. Skipped unless `MOLECP_TEST_MOUNT_KEY` names a
//! key file without passphrase of that account; the host key must already be in `~/.ssh/known_hosts` (no dialogs
//! here). `MOLECP_TEST_MOUNT_PORT` (default 42125).
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{settings, temp_dir, wait_for};
use molecp_engine::config::{EngineConfig, SessionStrategy, Tools};
use molecp_engine::hooks::NoAuth;
use molecp_engine::mounts::MountStatus;
use molecp_platform::procs;

const T: Duration = Duration::from_secs(20);

/// The processes of this test's mount (`sshfs` or `ssh` with the test folder / alias in their arguments).
fn processes(program: &str, argument: &str) -> Vec<i32> {
    procs::list_processes()
        .unwrap()
        .iter()
        .filter(|e| e.program_name() == Some(program) && e.argv.iter().any(|a| a.contains(argument)))
        .map(|e| e.pid)
        .collect()
}

#[test]
fn mount_lost_connection_and_unmount() {
    let Ok(key) = std::env::var("MOLECP_TEST_MOUNT_KEY") else {
        eprintln!("skipped: MOLECP_TEST_MOUNT_KEY not set");
        return;
    };
    let port = std::env::var("MOLECP_TEST_MOUNT_PORT").unwrap_or_else(|_| "42125".into());
    let alias = format!("mnt{}", std::process::id());
    let dir = temp_dir("mount");
    let mut s = settings("upload");
    s.mount_base = dir.join("mnt").to_string_lossy().into_owned();
    s.remount_pause_seconds = 1;
    let mut cfg = EngineConfig::for_tests(&dir, Tools::detect().ssh);
    cfg.strategy = SessionStrategy::Direct;
    let log = cfg.paths.mount_log(&alias);
    let yaml = format!(
        "- name: {alias}\n  group: test\n  host: 127.0.0.1\n  port: {port}\n  user: upload\n  key: '{key}'\n  \
         modules:\n    - type: mount\n      path: /upload\n      mount: m1\n"
    );
    let e = common::engine(cfg, s, &yaml, Arc::new(NoAuth::default()));
    let mounted = || e.mount_state(&alias) == MountStatus::Mounted;
    e.mount(&alias);
    assert!(
        wait_for(T, mounted),
        "{:?}\n{:?}",
        e.mount_state(&alias),
        std::fs::read_to_string(&log)
    );

    let root = dir.join("mnt").join("m1");
    let name = format!("Straße {alias}.bin");
    let content: Vec<u8> = (0..5_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(root.join(&name), &content).unwrap();
    assert!(
        std::fs::read_dir(&root)
            .unwrap()
            .any(|f| f.unwrap().file_name() == name.as_str())
    );
    assert!(std::fs::read(root.join(&name)).unwrap() == content, "content differs");

    // the connection dies: sshfs must not stay behind, and the app mounts again by itself
    let before = processes("ssh", &alias);
    assert_eq!(before.len(), 1, "{before:?}");
    procs::terminate(&before.iter().copied().collect(), Duration::from_secs(1));
    assert!(wait_for(T, || !mounted()), "the lost connection was not noticed");
    assert!(
        wait_for(T, mounted),
        "{:?}\n{:?}",
        e.mount_state(&alias),
        std::fs::read_to_string(&log)
    );
    assert_ne!(processes("ssh", &alias), before);
    assert_eq!(processes("sshfs", &alias).len(), 1);
    std::fs::remove_file(root.join(&name)).unwrap();

    e.unmount(&alias);
    assert!(
        wait_for(T, || e.mount_state(&alias) == MountStatus::Unmounted),
        "{:?}",
        e.mount_state(&alias)
    );
    assert!(wait_for(T, || processes("ssh", &alias).is_empty()
        && processes("sshfs", &alias).is_empty()));
    assert!(!root.exists(), "the mount point is still there");
    std::fs::remove_dir_all(&dir).unwrap();
}
