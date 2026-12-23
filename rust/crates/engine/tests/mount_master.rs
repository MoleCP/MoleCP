//! A mount releases the session master it logged in when it ends (unmount, eject, failure): the master is ended
//! unless a terminal (or a file browser / AI file session) still uses it – like the file browser's `session_release`.
//! Fake `ssh` (master start = create the control socket file, `-O check/exit/stop` on that file, every control
//! command logged) and a fake `sshfs` that fails before anything is mounted – no FUSE needed, so this runs on Linux
//! in Docker as well. A real unmount needs FUSE and is not covered here.
#![cfg(unix)] // fake ssh / sshfs shell scripts
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::{script, settings, temp_dir, wait_for};
use molecp_engine::config::{EngineConfig, SessionStrategy};
use molecp_engine::hooks::NoAuth;
use molecp_engine::mounts::MountStatus;
use molecp_engine::sessions::SessionStatus;

const T: Duration = Duration::from_secs(10);

const YAML: &str = "- name: s1\n  group: test\n  host: h1.example\n  modules:\n    - type: terminal\n    - type: mount\n\
                    \x20     path: /srv/files\n      mount: m1\n";

fn fake_ssh(dir: &Path) -> std::path::PathBuf {
    let log = dir.join("control.log");
    script(
        dir,
        "ssh",
        &format!(
            "cp=''\nfor a in \"$@\"; do case \"$a\" in ControlPath=*) cp=\"${{a#ControlPath=}}\" ;; esac; done\n\
             case \" $* \" in\n\
             *' -O exit '*|*' -O stop '*) echo \"$*\" >> '{log}'; rm -f \"$cp\"; exit 0 ;;\n\
             *' -O check '*) [ -f \"$cp\" ]; exit $? ;;\n\
             *ControlMaster=yes*) touch \"$cp\"; echo 'Authenticated to h1.example ([192.0.2.1]:22).' >&2; exit 0 ;;\n\
             esac\nexit 0",
            log = log.display()
        ),
    )
}

fn engine(dir: &Path) -> Arc<molecp_engine::Engine> {
    let sshfs = script(dir, "sshfs", "echo 'remote host has disconnected' >&2\nexit 1");
    let mut s = settings("me");
    s.sshfs_path = sshfs.to_string_lossy().into_owned();
    s.mount_base = dir.join("mnt").to_string_lossy().into_owned();
    common::engine(
        EngineConfig::for_tests(dir, fake_ssh(dir)),
        s,
        YAML,
        Arc::new(NoAuth::default()),
    )
}

fn session(e: &molecp_engine::Engine, alias: &str) -> SessionStatus {
    e.snapshot()
        .sessions
        .into_iter()
        .find(|s| s.alias == alias)
        .map_or(SessionStatus::Idle, |s| s.status)
}

fn control_log(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("control.log")).unwrap_or_default()
}

#[test]
fn failed_mount_ends_the_master_it_logged_in() {
    let dir = temp_dir("mm-end");
    let e = engine(&dir);
    e.mount("s1");
    assert!(
        wait_for(T, || matches!(e.mount_state("s1"), MountStatus::Failed { .. })),
        "{:?}",
        e.mount_state("s1")
    );
    assert!(
        wait_for(T, || control_log(&dir).contains("-O exit")),
        "the master was not ended: {}",
        control_log(&dir)
    );
    assert!(wait_for(T, || session(&e, "s1") == SessionStatus::Idle));
    assert!(!dir.join("cm-s1").exists(), "control socket still there");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn master_of_a_terminal_stays_after_the_mount() {
    let dir = temp_dir("mm-keep");
    // a master from an earlier run: taken as a terminal's (unknown use – kept)
    std::fs::write(dir.join("cm-s1"), "").unwrap();
    let e = engine(&dir);
    assert_eq!(session(&e, "s1"), SessionStatus::Ready);
    e.mount("s1");
    assert!(
        wait_for(T, || matches!(e.mount_state("s1"), MountStatus::Failed { .. })),
        "{:?}",
        e.mount_state("s1")
    );
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(control_log(&dir), "", "the terminal's master must stay");
    assert_eq!(session(&e, "s1"), SessionStatus::Ready);
    assert!(dir.join("cm-s1").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Without a master (`SessionStrategy::Direct`, Windows): an own ssh and sshfs in slave mode talk over two pipes, and
/// the end of one ends the other – no login stays behind without a mount.
#[test]
fn without_a_master_sshfs_runs_over_its_own_ssh() {
    let dir = temp_dir("mm-pair");
    let ssh = script(
        &dir,
        "ssh",
        &format!(
            "echo \"$$ $*\" >> '{0}/ssh.log'\necho 'from ssh'\nread -r line\necho \"$line\" >> '{0}/ssh.log'\nexec sleep 30",
            dir.display()
        ),
    );
    let sshfs = script(
        &dir,
        "sshfs",
        "read -r line\necho \"got: $line\" >&2\necho 'from sshfs'\nsleep 1\nexit 1",
    );
    let mut s = settings("me");
    s.sshfs_path = sshfs.to_string_lossy().into_owned();
    s.mount_base = dir.join("mnt").to_string_lossy().into_owned();
    s.sshfs_options = "reconnect,idmap=user".into();
    let mut cfg = EngineConfig::for_tests(&dir, ssh);
    cfg.strategy = SessionStrategy::Direct;
    let e = common::engine(cfg, s, YAML, Arc::new(NoAuth::default()));
    e.mount("s1");
    assert!(
        wait_for(T, || matches!(e.mount_state("s1"), MountStatus::Failed { .. })),
        "{:?}",
        e.mount_state("s1")
    );
    let state = e.mount_state("s1");
    assert!(
        matches!(&state, MountStatus::Failed { message, .. } if message == "got: from ssh"),
        "{state:?}"
    );
    let log = std::fs::read_to_string(dir.join("ssh.log")).unwrap();
    assert!(
        log.contains("ClearAllForwardings=yes -s s1-sftp sftp\nfrom sshfs\n"),
        "{log}"
    );
    let pid: i32 = log.split(' ').next().unwrap().parse().unwrap();
    assert!(!molecp_platform::procs::alive(pid), "ssh still runs");
    std::fs::remove_dir_all(&dir).unwrap();
}
