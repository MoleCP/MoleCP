//! Browser and device logins waiting for the user, so "Cancel" in Your settings → Login can end them (user,
//! 2026-12-22: the login server showed “Invalid parameter: `redirect_uri`”, never called back, and the login spun for
//! the full five minutes). The command that starts a login registers it by module key on its own thread ([`start`]);
//! [`cancel`] sets the flag, and the waits – [`crate::remote::wait_for_code`], the device code polling – look at it
//! between short sleeps ([`sleep`]). A thread without a registered login is never cancelled (its limits still apply).

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The error text of a cancelled login.
pub const CANCELLED: &str = "Login cancelled";

static WAITING: Mutex<Vec<(String, Arc<AtomicBool>)>> = Mutex::new(Vec::new());

thread_local! {
    static CURRENT: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

fn waiting() -> MutexGuard<'static, Vec<(String, Arc<AtomicBool>)>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A login registered on this thread; dropping it ends the registration.
#[derive(Debug)]
pub struct Waiting {
    flag: Arc<AtomicBool>,
}

/// Registers the login this thread runs now for `key` (the module key the UI knows).
#[must_use]
pub fn start(key: &str) -> Waiting {
    let flag = Arc::new(AtomicBool::new(false));
    waiting().push((key.to_owned(), Arc::clone(&flag)));
    CURRENT.with(|c| *c.borrow_mut() = Some(Arc::clone(&flag)));
    Waiting { flag }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        waiting().retain(|(_, f)| !Arc::ptr_eq(f, &self.flag));
        CURRENT.with(|c| *c.borrow_mut() = None);
    }
}

/// Cancels every waiting login of `key`; `false` = none was waiting.
pub fn cancel(key: &str) -> bool {
    let list = waiting();
    let mut any = false;
    for (_, flag) in list.iter().filter(|(k, _)| k == key) {
        flag.store(true, Ordering::SeqCst);
        any = true;
    }
    any
}

/// The login this thread runs was cancelled.
#[must_use]
pub fn cancelled() -> bool {
    CURRENT.with(|c| c.borrow().as_ref().is_some_and(|f| f.load(Ordering::SeqCst)))
}

/// Sleeps `duration` in short steps; `Err(CANCELLED)` as soon as the login was cancelled.
pub fn sleep(duration: Duration) -> Result<(), String> {
    let until = Instant::now() + duration;
    loop {
        if cancelled() {
            return Err(CANCELLED.into());
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(Duration::from_millis(200)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_reaches_only_the_registered_thread() {
        assert!(!cancelled());
        assert!(!cancel("t/none"));
        let w = start("t/a");
        assert!(!cancelled());
        let other = std::thread::spawn(|| {
            let _w = start("t/b");
            sleep(Duration::from_secs(5))
        });
        assert!(cancel("t/a"));
        assert!(cancelled());
        assert_eq!(sleep(Duration::from_secs(5)), Err(CANCELLED.to_owned()));
        while !cancel("t/b") {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(other.join().ok(), Some(Err(CANCELLED.to_owned())));
        drop(w);
        assert!(!cancelled());
        assert!(!cancel("t/a"));
    }
}
