//! Stopping a running AI assistant call from the Activity page (user, 2026-12-15: log runs took minutes and the
//! assistant's MCP process – one message at a time – waited for them).
//!
//! A control request that carries an activity log call id runs on a worker thread ([`Calls::run`]); the socket
//! thread waits for the first of two answers: the worker's, or the one [`Calls::cancel`] sends. The assistant gets
//! [`CANCELLED`] at once. The worker is told through a flag it can read on its own thread ([`requested`]): log runs
//! end their remote command, database clients are killed, API / remote MCP calls are not sent any more. Work that
//! cannot look at the flag (a curl already sent) ends by its own limits; its answer is dropped.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};

use serde_json::{Value, json};

/// The answer the assistant gets for a stopped call.
pub const CANCELLED: &str = "Cancelled by the user in MoleCP.";

thread_local! {
    static CURRENT: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The stop flag of the call this thread works on (`None` outside a stoppable call – Data tab, catalog updates).
pub fn flag() -> Option<Arc<AtomicBool>> {
    CURRENT.with(|c| c.borrow().clone())
}

/// The user stopped the call this thread works on.
pub fn requested() -> bool {
    CURRENT.with(|c| c.borrow().as_ref().is_some_and(|f| f.load(Ordering::SeqCst)))
}

struct Running {
    flag: Arc<AtomicBool>,
    answer: mpsc::Sender<Value>,
}

/// Calls that can be stopped, by activity log call id.
#[derive(Default)]
pub struct Calls {
    map: Mutex<HashMap<String, Running>>,
}

impl std::fmt::Debug for Calls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Calls")
            .field("running", &locked(&self.map).len())
            .finish()
    }
}

impl Calls {
    /// Runs `work` on its own thread and returns its answer – or [`CANCELLED`] as an error answer
    /// (`{"ok":false,"error":…}`, which every tool of the MCP process reports as a failed call) once
    /// [`Self::cancel`] was called for `id`.
    pub fn run(&self, id: &str, work: impl FnOnce() -> Value + Send + 'static) -> Value {
        let flag = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        locked(&self.map).insert(
            id.to_owned(),
            Running {
                flag: Arc::clone(&flag),
                answer: tx.clone(),
            },
        );
        let spawned = std::thread::Builder::new().name("mcp-call".to_owned()).spawn(move || {
            CURRENT.with(|c| *c.borrow_mut() = Some(flag));
            let _ = tx.send(work());
        });
        let answer = match spawned {
            Ok(_) => rx
                .recv()
                .unwrap_or_else(|_| json!({"ok": false, "error": "The call ended without an answer"})),
            Err(e) => json!({"ok": false, "error": format!("The call could not start: {e}")}),
        };
        locked(&self.map).remove(id);
        answer
    }

    /// Stops a running call; `false` = no such call (finished already, or not one that can be stopped).
    pub fn cancel(&self, id: &str) -> bool {
        let map = locked(&self.map);
        let Some(running) = map.get(id) else {
            return false;
        };
        running.flag.store(true, Ordering::SeqCst);
        let _ = running.answer.send(json!({"ok": false, "error": CANCELLED}));
        true
    }

    /// The call runs and can be stopped.
    pub fn is_running(&self, id: &str) -> bool {
        locked(&self.map).contains_key(id)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn answer_or_cancel() {
        let calls = Arc::new(Calls::default());
        assert_eq!(calls.run("1", || json!({"ok": true})), json!({"ok": true}));
        assert!(!calls.is_running("1"));
        assert!(!calls.cancel("1"));

        // a worker that only ends when it sees the flag
        let (seen_tx, seen_rx) = mpsc::channel();
        let runner = Arc::clone(&calls);
        let waiting = std::thread::spawn(move || {
            runner.run("2", move || {
                while !requested() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let _ = seen_tx.send(());
                json!({"ok": true, "late": true})
            })
        });
        while !calls.is_running("2") {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(calls.cancel("2"));
        assert_eq!(waiting.join().unwrap(), json!({"ok": false, "error": CANCELLED}));
        seen_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!requested(), "the flag belongs to the worker thread only");
    }
}
