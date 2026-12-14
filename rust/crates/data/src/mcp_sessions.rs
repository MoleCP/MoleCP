//! MCP processes of a former build (seen 2026-11-30): an AI client starts `molecp-cli --mcp` once per session and
//! keeps it across an app update. Such a process still runs the former code – its calls were missing from MCP →
//! Activity and it lacks newer tools. The MCP process sends [`BUILD`] with every control request (`"build"`,
//! `control::send`); the app remembers each `--mcp` peer whose build differs (processes from before this field
//! send none) and AI Assistants → Access offers to end them, so the client starts the current one.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use molecp_platform::procs::{self, Pid};
use serde::Serialize;

/// Identity of this build: package version + build time (`MOLECP_BUILD_TIME`, set by `rust/build.sh`). The app and
/// `molecp-cli` of one bundle are built together and carry the same value.
pub const BUILD: &str = concat!(env!("CARGO_PKG_VERSION"), " ", env!("MOLECP_BUILD_TIME"));

/// How long an MCP process may take to end after SIGTERM before it gets SIGKILL.
const END_GRACE: Duration = Duration::from_secs(2);

type Hook = Box<dyn Fn() + Send + Sync>;

/// An MCP process of another build – shown in MCP → Activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutdatedSession {
    pub pid: Pid,
    /// The program that started it ("Claude Code", "Claude", …), if known.
    pub client: Option<String>,
    /// The build it reported (`None`: a build from before this check).
    pub build: Option<String>,
}

/// Whether a peer's reported build is another one than the app's.
pub fn is_outdated(own: &str, reported: Option<&str>) -> bool {
    reported != Some(own)
}

/// Whether argv belongs to an MCP process of MoleCP (`molecp-cli --mcp`, `molecp.AppImage --mcp`).
pub fn is_mcp_process(argv: &[String]) -> bool {
    argv.iter().skip(1).any(|a| a == "--mcp")
}

/// The `--mcp` processes of another build that talked to the control socket (pid → session).
pub struct McpSessions {
    own: String,
    outdated: Mutex<BTreeMap<Pid, OutdatedSession>>,
    on_change: Mutex<Option<Hook>>,
}

impl std::fmt::Debug for McpSessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpSessions")
            .field("own", &self.own)
            .finish_non_exhaustive()
    }
}

impl Default for McpSessions {
    fn default() -> Self {
        Self::new(BUILD)
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl McpSessions {
    /// `own` = the app's build (tests pass their own).
    pub fn new(own: &str) -> Self {
        Self {
            own: own.to_owned(),
            outdated: Mutex::new(BTreeMap::new()),
            on_change: Mutex::new(None),
        }
    }

    /// Called (outside the lock) when the list of outdated sessions changed – the app sends `mcp-sessions`.
    pub fn set_on_change(&self, hook: Hook) {
        *locked(&self.on_change) = Some(hook);
    }

    fn notify(&self) {
        if let Some(hook) = locked(&self.on_change).as_ref() {
            hook();
        }
    }

    /// A control request of `pid` reporting `build`. Only `--mcp` processes count (other local tools may use the
    /// socket); the argv is read once per new pid.
    pub fn seen(&self, pid: Pid, client: Option<&str>, build: Option<&str>) {
        if pid <= 1 {
            return;
        }
        let outdated = is_outdated(&self.own, build);
        let changed = {
            let mut list = locked(&self.outdated);
            match (outdated, list.contains_key(&pid)) {
                // the pid was reused by a current MCP process
                (false, true) => list.remove(&pid).is_some(),
                (true, false) => {
                    if procs::arguments(pid).is_some_and(|argv| is_mcp_process(&argv)) {
                        list.insert(
                            pid,
                            OutdatedSession {
                                pid,
                                client: client.map(str::to_owned),
                                build: build.map(str::to_owned),
                            },
                        );
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            }
        };
        if changed {
            self.notify();
        }
    }

    /// The outdated sessions still running, by pid (ended ones are dropped).
    pub fn outdated(&self) -> Vec<OutdatedSession> {
        let (list, changed) = {
            let mut list = locked(&self.outdated);
            let before = list.len();
            list.retain(|pid, _| procs::alive(*pid));
            (list.values().cloned().collect::<Vec<_>>(), list.len() != before)
        };
        if changed {
            self.notify();
        }
        list
    }

    /// "End Old Sessions": SIGTERM (then SIGKILL) to every outdated session that is still an `--mcp` process – a
    /// reused pid is never signalled. Returns how many were ended. Blocking (up to [`END_GRACE`]).
    pub fn end_outdated(&self) -> usize {
        let pids: BTreeSet<Pid> = locked(&self.outdated)
            .keys()
            .copied()
            .filter(|&pid| procs::arguments(pid).is_some_and(|argv| is_mcp_process(&argv)))
            .collect();
        procs::terminate(&pids, END_GRACE);
        let ended = pids.iter().filter(|&&pid| !procs::alive(pid)).count();
        let _ = self.outdated();
        self.notify();
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn builds_compare_exactly() {
        assert!(!is_outdated("0.10.0 2026-11-30 12:00", Some("0.10.0 2026-11-30 12:00")));
        assert!(is_outdated("0.10.0 2026-11-30 12:00", Some("0.10.0 2026-11-29 08:00")));
        assert!(
            is_outdated("0.10.0 2026-11-30 12:00", None),
            "a build from before the check sends nothing"
        );
        assert!(BUILD.starts_with(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn only_mcp_processes_count() {
        assert!(is_mcp_process(&argv(&[
            "/Applications/MoleCP.app/Contents/MacOS/molecp-cli",
            "--mcp"
        ])));
        assert!(is_mcp_process(&argv(&["/home/max/MoleCP.AppImage", "--mcp"])));
        assert!(
            !is_mcp_process(&argv(&["--mcp"])),
            "argv[0] is the program, not an option"
        );
        assert!(!is_mcp_process(&argv(&[
            "/usr/bin/nc",
            "-U",
            "/tmp/molecp-control-501.sock"
        ])));
        assert!(!is_mcp_process(&[]));
    }

    #[test]
    fn current_and_foreign_peers_are_not_listed() {
        let sessions = McpSessions::new("own");
        // this test process is no `--mcp` process: never listed, also with another build
        sessions.seen(std::process::id().cast_signed(), Some("Claude Code"), Some("old"));
        sessions.seen(std::process::id().cast_signed(), None, Some("own"));
        sessions.seen(1, None, None);
        assert!(sessions.outdated().is_empty());
        assert_eq!(sessions.end_outdated(), 0);
    }

    #[cfg(unix)] // reads a /bin/bash child's argv – Windows argv (PEB) comes in phase 1 of ADR 0064
    #[test]
    #[allow(clippy::unwrap_used, clippy::expect_used)]
    fn an_old_mcp_process_is_listed_and_ended() {
        // `bash -c <script> <name> --mcp`: "--mcp" is in the shell's argv; "; :" keeps bash from exec'ing sleep.
        // Not `/bin/sh`: on macOS it is a trampoline that execs the selected shell – the loop below saw "--mcp" in
        // the trampoline, and a later argv read fell into that exec (macOS CI 2026-11-30: `end_outdated` 0, not 1).
        let mut child = std::process::Command::new("/bin/bash")
            .args(["-c", "sleep 30; :", "molecp-cli", "--mcp"])
            .spawn()
            .unwrap();
        let pid = Pid::try_from(child.id()).unwrap();
        // right after spawn the child may not have exec'd yet – its argv is still this test's (no "--mcp"); seen
        // on Linux CI 2026-11-30 ("left: 0, right: 1")
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !procs::arguments(pid).is_some_and(|argv| is_mcp_process(&argv)) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let sessions = McpSessions::new("own");
        let changes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = changes.clone();
        sessions.set_on_change(Box::new(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));

        sessions.seen(pid, Some("Claude Code"), None);
        sessions.seen(pid, Some("Claude Code"), None);
        let listed = sessions.outdated();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].client.as_deref(), Some("Claude Code"));
        assert_eq!(changes.load(std::sync::atomic::Ordering::SeqCst), 1, "reported once");

        // the same pid with the current build (pid reused by a new MCP process) leaves the list
        sessions.seen(pid, None, Some("own"));
        assert!(sessions.outdated().is_empty());

        sessions.seen(pid, None, Some("former"));
        assert_eq!(sessions.end_outdated(), 1);
        let _ = child.wait();
        assert!(sessions.outdated().is_empty());
    }
}
