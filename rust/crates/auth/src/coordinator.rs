//! Serializes askpass requests (ADR 0004):
//! - only one dialog at a time (no stacked dialogs – several reconnects once froze the screen),
//! - only one ssh process at a time gets passphrase/PIN answers, until its security-key touch is done. A FIDO key
//!   handles one operation at a time; parallel or aborted requests (several reconnects after a network change) can
//!   leave it unresponsive until it is re-plugged,
//! - PINs additionally wait while another process' automatic PIN attempt is open (ADR 0006),
//! - requests of ssh processes that ended are answered with CANCEL instead of waiting for a dialog nobody needs.
//!
//! Every request runs on its own server thread and waits on a condvar.

use crate::presenter::TouchNotice;
use molecp_platform::peer::{self, LocalStream, ProcessState};
use molecp_ssh::askpass::{Answer, Kind, is_pin_prompt};
use molecp_ssh::secrets::SecretCache;
use std::collections::BTreeMap;
use std::net::Shutdown;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How often waiting requests re-check owner deadlines and ended processes.
const RECHECK: Duration = Duration::from_millis(250);
/// The owner keeps the key this long after its passphrase/PIN answer without a touch notice (key without user
/// presence), and 60 s while its touch notice is open.
const OWNER_WITHOUT_TOUCH: Duration = Duration::from_secs(10);
const OWNER_DURING_TOUCH: Duration = Duration::from_secs(60);
/// Short pause after a touch so the key settles before the next process uses it.
const KEY_SETTLE: Duration = Duration::from_millis(700);
/// Cancelled logins are remembered this long (memory bound only – never a security decision).
const CANCELLED_KEPT: Duration = Duration::from_secs(600);

#[derive(Debug)]
struct Waiting {
    id: u64,
    kind: Kind,
    pid: i32,
    is_pin: bool,
}

#[derive(Debug)]
struct Notice {
    headline: String,
    prompt: String,
    /// The helper's connection: "Cancel" shuts it down so the blocking read returns and the helper exits.
    connection: Option<LocalStream>,
}

#[derive(Debug)]
struct Cancelled {
    pid: i32,
    parent: Option<i32>,
    at: Instant,
}

#[derive(Debug)]
struct State {
    queue: Vec<Waiting>,
    showing_dialog: bool,
    /// ssh process that currently may use the key
    owner: Option<i32>,
    owner_deadline: Instant,
    notices: BTreeMap<i32, Notice>,
    cancelled: Vec<Cancelled>,
    next_id: u64,
}

#[derive(Debug)]
pub(crate) struct Coordinator {
    state: Mutex<State>,
    changed: Condvar,
}

impl Default for Coordinator {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                queue: Vec::new(),
                showing_dialog: false,
                owner: None,
                owner_deadline: Instant::now(),
                notices: BTreeMap::new(),
                cancelled: Vec::new(),
                next_id: 0,
            }),
            changed: Condvar::new(),
        }
    }
}

fn alive(pid: i32) -> bool {
    peer::process_state(pid) == ProcessState::Alive
}

fn ended(pid: i32) -> bool {
    peer::process_state(pid) == ProcessState::Ended
}

/// Resets `showing_dialog` even if the responder panicked (the coordinator would block forever otherwise).
struct DialogGuard<'a>(&'a Coordinator);

impl Drop for DialogGuard<'_> {
    fn drop(&mut self) {
        self.0.lock().showing_dialog = false;
        self.0.changed.notify_all();
    }
}

impl Coordinator {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for this request's turn, then runs `respond` (which may show a dialog) exclusively.
    /// Lock order: coordinator state → secret cache (never the other way round).
    pub(crate) fn run(
        &self,
        cache: &Mutex<SecretCache>,
        kind: Kind,
        pid: i32,
        prompt: &str,
        respond: impl FnOnce() -> Answer,
    ) -> Answer {
        let mut state = self.lock();
        let id = state.next_id;
        state.next_id += 1;
        state.queue.push(Waiting {
            id,
            kind,
            pid,
            is_pin: kind == Kind::Passphrase && is_pin_prompt(prompt),
        });
        loop {
            // requests of ended ssh processes (e.g. sshfs ended after a network change)
            state.queue.retain(|w| !ended(w.pid));
            if !state.queue.iter().any(|w| w.id == id) {
                drop(state);
                self.changed.notify_all();
                return Answer::Cancel;
            }
            Self::release_owner_if_done(&mut state);
            if !state.showing_dialog {
                let now = Instant::now();
                let first = {
                    let State { queue, owner, .. } = &*state;
                    queue
                        .iter()
                        .find(|w| Self::may_answer(w, *owner, cache, now))
                        .map(|w| w.id)
                };
                if first == Some(id) {
                    break;
                }
            }
            state = self
                .changed
                .wait_timeout(state, RECHECK)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        state.queue.retain(|w| w.id != id);
        if kind == Kind::Passphrase {
            state.owner = Some(pid);
            // without a touch notice (key without user presence) the key is free again soon
            state.owner_deadline = state.owner_deadline.max(Instant::now() + OWNER_WITHOUT_TOUCH);
        }
        state.showing_dialog = true;
        drop(state);
        let guard = DialogGuard(self);
        let answer = respond();
        if answer == Answer::Cancel {
            if kind == Kind::Passphrase {
                self.note_cancelled(pid);
            } else if kind.ends_login_on_cancel() {
                // before the helper answers: ssh would send an empty password and ask again (up to 3× per method)
                self.note_cancelled(pid);
                peer::terminate(pid);
            }
        }
        drop(guard);
        answer
    }

    /// Host key and confirm prompts don't touch the key; passphrase/PIN only for the current owner. PINs
    /// additionally wait until an automatic PIN attempt of another process succeeded or failed.
    fn may_answer(request: &Waiting, owner: Option<i32>, cache: &Mutex<SecretCache>, now: Instant) -> bool {
        if request.kind != Kind::Passphrase {
            return true;
        }
        if request.is_pin
            && cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .must_wait_for_pin(request.pid, now, alive)
        {
            return false;
        }
        owner.is_none_or(|o| o == request.pid)
    }

    fn release_owner_if_done(state: &mut State) {
        let Some(pid) = state.owner else {
            return;
        };
        let is_alive = alive(pid);
        // (!alive || now > deadline) && (no touch notice || !alive)
        if !is_alive || (Instant::now() > state.owner_deadline && !state.notices.contains_key(&pid)) {
            state.owner = None;
        }
    }

    fn snapshot(state: &State) -> Vec<TouchNotice> {
        state
            .notices
            .iter()
            .map(|(pid, n)| TouchNotice {
                pid: *pid,
                headline: n.headline.clone(),
                prompt: n.prompt.clone(),
            })
            .collect()
    }

    /// ssh asks the user to touch the key (`SSH_ASKPASS_PROMPT=none`). Returns the new notice list.
    pub(crate) fn touch_started(
        &self,
        pid: i32,
        headline: Option<String>,
        prompt: &str,
        connection: Option<LocalStream>,
    ) -> Vec<TouchNotice> {
        let mut state = self.lock();
        if state.owner.is_none() {
            state.owner = Some(pid);
        }
        if state.owner == Some(pid) {
            state.owner_deadline = Instant::now() + OWNER_DURING_TOUCH;
        }
        state.notices.insert(
            pid,
            Notice {
                headline: headline.unwrap_or_else(|| "Touch your security key".to_owned()),
                prompt: prompt.to_owned(),
                connection,
            },
        );
        Self::snapshot(&state)
    }

    /// The touch is done (ssh ended the helper) or the ssh process is gone. None if nothing changed.
    pub(crate) fn touch_ended(&self, pid: i32) -> Option<Vec<TouchNotice>> {
        let mut state = self.lock();
        let removed = state.notices.remove(&pid).is_some();
        if state.owner == Some(pid) {
            state.owner_deadline = Instant::now() + KEY_SETTLE;
        }
        let snapshot = removed.then(|| Self::snapshot(&state));
        drop(state);
        self.changed.notify_all();
        snapshot
    }

    /// "Cancel" in the touch notice: abort this login – ends the waiting ssh (the key stops waiting, too) and shuts
    /// down the helper's socket. Counts as a cancelled login, so the failure is not taken for a wrong PIN.
    pub(crate) fn cancel_touch(&self, pid: i32) -> Option<Vec<TouchNotice>> {
        self.note_cancelled(pid);
        let connection = self.lock().notices.get_mut(&pid).and_then(|n| n.connection.take());
        peer::terminate(pid);
        if let Some(connection) = connection {
            let _ = connection.shutdown(Shutdown::Both);
        }
        self.touch_ended(pid)
    }

    pub(crate) fn notices(&self) -> Vec<TouchNotice> {
        Self::snapshot(&self.lock())
    }

    /// ssh processes whose passphrase/PIN dialog was cancelled, with their parent (our tunnel/session/sshfs process
    /// when the asking ssh is a `ProxyJump` child or started by sshfs).
    pub(crate) fn note_cancelled(&self, pid: i32) {
        let parent = peer::parent_pid(pid);
        let now = Instant::now();
        let mut state = self.lock();
        state
            .cancelled
            .retain(|c| now.saturating_duration_since(c.at) <= CANCELLED_KEPT);
        state.cancelled.push(Cancelled { pid, parent, at: now });
    }

    /// The login of the process started by the app (`root`) failed because a dialog was cancelled – then ssh tries
    /// an empty PIN and reports "incorrect passphrase", which must not count as a wrong PIN.
    pub(crate) fn login_was_cancelled(&self, root: i32) -> bool {
        self.lock()
            .cancelled
            .iter()
            .any(|c| c.pid == root || c.parent == Some(root))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::process::{Child, Command};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn sleeper() -> (Child, i32) {
        // a process that stays alive for the test (Windows has no `sleep`; `ping` waits a second per echo)
        let child = if cfg!(windows) {
            Command::new("ping")
                .args(["-n", "30", "127.0.0.1"])
                .stdout(std::process::Stdio::null())
                .spawn()
        } else {
            Command::new("sleep").arg("30").spawn()
        }
        .unwrap();
        let pid = i32::try_from(child.id()).unwrap();
        (child, pid)
    }

    #[test]
    fn one_dialog_at_a_time() {
        let coordinator = Arc::new(Coordinator::default());
        let cache = Arc::new(Mutex::new(SecretCache::default()));
        let open = Arc::new(AtomicUsize::new(0));
        let max = Arc::new(AtomicUsize::new(0));
        let me = i32::try_from(std::process::id()).unwrap();
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let (coordinator, cache, open, max) = (coordinator.clone(), cache.clone(), open.clone(), max.clone());
                std::thread::spawn(move || {
                    coordinator.run(&cache, Kind::HostKey, me, "continue connecting", || {
                        let now = open.fetch_add(1, Ordering::SeqCst) + 1;
                        max.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(30));
                        open.fetch_sub(1, Ordering::SeqCst);
                        Answer::Ok(None)
                    })
                })
            })
            .collect();
        for thread in threads {
            assert_eq!(thread.join().unwrap(), Answer::Ok(None));
        }
        assert_eq!(max.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn key_owner_and_cancelled_logins() {
        let coordinator = Arc::new(Coordinator::default());
        let cache = Arc::new(Mutex::new(SecretCache::default()));
        let (mut first, a) = sleeper();
        let (mut second, b) = sleeper();
        assert_eq!(
            coordinator.run(&cache, Kind::Passphrase, a, "Enter PIN for ED25519-SK key /k: ", || {
                Answer::Cancel
            }),
            Answer::Cancel
        );
        assert!(coordinator.login_was_cancelled(a));
        assert!(
            coordinator.login_was_cancelled(i32::try_from(std::process::id()).unwrap()),
            "parent of the cancelled ssh"
        );
        coordinator.touch_started(a, None, "touch", None);
        // b must wait while a owns the key (touch open)
        let started = Instant::now();
        let waiter = {
            let (coordinator, cache) = (coordinator.clone(), cache.clone());
            std::thread::spawn(move || {
                coordinator.run(&cache, Kind::Passphrase, b, "Enter passphrase for key '/k': ", || {
                    Answer::Ok(None)
                })
            })
        };
        std::thread::sleep(Duration::from_millis(400));
        assert!(!waiter.is_finished(), "another ssh waits for the key");
        let notices = coordinator.touch_ended(a).unwrap();
        assert!(notices.is_empty());
        assert_eq!(waiter.join().unwrap(), Answer::Ok(None));
        assert!(
            started.elapsed() >= Duration::from_millis(400 + 600),
            "key settle pause"
        );
        // requests of ended processes are cancelled
        first.kill().unwrap();
        first.wait().unwrap();
        assert_eq!(
            coordinator.run(&cache, Kind::Passphrase, a, "x", || Answer::Ok(None)),
            Answer::Cancel
        );
        second.kill().unwrap();
        second.wait().unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn cancelled_password_ends_the_asking_ssh() {
        use std::os::unix::process::ExitStatusExt;
        let coordinator = Coordinator::default();
        let cache = Mutex::new(SecretCache::default());
        let (mut ssh, pid) = sleeper();
        let answer = coordinator.run(&cache, Kind::Password, pid, "user@host's password: ", || Answer::Cancel);
        assert_eq!(answer, Answer::Cancel);
        assert!(coordinator.login_was_cancelled(pid));
        assert_eq!(
            ssh.wait().unwrap().signal(),
            Some(15),
            "SIGTERM before the empty answer reaches ssh"
        );

        // a passphrase dialog cancel keeps the process (ssh stops by itself after an empty passphrase)
        let (mut other, pid) = sleeper();
        let answer = coordinator.run(&cache, Kind::Passphrase, pid, "Enter passphrase for key '/k': ", || {
            Answer::Cancel
        });
        assert_eq!(answer, Answer::Cancel);
        assert!(alive(pid));
        other.kill().unwrap();
        other.wait().unwrap();
    }
}
