//! Keeps the app's window state around system prompts the app does not draw itself (Keychain access via
//! `SecurityAgent`, Touch ID / Mac password, Secret Service unlock).
//!
//! When such a prompt closes, macOS does not give the focus back to the app that asked: `WindowServer` brings the
//! *next* app to the front (`BringNextToFront` → the browser). An open MoleCP window then sat behind the browser and
//! looked minimized/closed after connecting in the Data tab (Keychain read + write = two prompts, seen 2026-11-26).
//! Rule (user's wish): a prompt changes nothing – the window that had the focus gets it back, a window that was not
//! open stays closed, and nothing is brought forward when the app was not in front before the prompt.
//!
//! The focus is tracked from window events (`note`) instead of asking the windows: the secret store runs on worker
//! threads that may hold the vault lock, and a getter would wait for the main thread (deadlock risk).

use std::sync::{Mutex, MutexGuard, PoisonError};

use molecp_platform::secrets::{SecretStore, StoreError, StoreRead};
use tauri::{AppHandle, Manager as _};

#[derive(Debug, Default)]
struct FocusState {
    /// The window that has the focus now (`None` = another app is in front)
    focused: Option<String>,
    /// The window that had the focus last – the one to give it back to
    last: Option<String>,
    /// A restore is scheduled on the main thread (two prompts in a row: the second starts before it ran)
    restoring: bool,
}

static STATE: Mutex<FocusState> = Mutex::new(FocusState {
    focused: None,
    last: None,
    restoring: false,
});

fn state() -> MutexGuard<'static, FocusState> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `WindowEvent::Focused` of any window (main.rs).
pub fn note(label: &str, focused: bool) {
    let mut s = state();
    if focused {
        s.focused = Some(label.to_owned());
        s.last = Some(label.to_owned());
    } else if s.focused.as_deref() == Some(label) {
        s.focused = None;
    }
}

/// Runs `run` (which may show a system prompt) and gives the focus back to the app's window afterwards – only if
/// the app was in front when it started and lost the focus during it.
pub fn keep<R>(app: &AppHandle, run: impl FnOnce() -> R) -> R {
    let app_in_front = {
        let s = state();
        s.focused.is_some() || s.restoring
    };
    let result = run();
    if app_in_front {
        let mut s = state();
        if s.focused.is_none() && !s.restoring {
            s.restoring = true;
            drop(s);
            let handle = app.clone();
            let scheduled = app.run_on_main_thread(move || restore(&handle));
            if scheduled.is_err() {
                state().restoring = false;
            }
        }
    }
    result
}

/// Main thread: focus the window that had it last, if it is still open – never shows, unminimizes or opens one.
fn restore(app: &AppHandle) {
    let target = {
        let mut s = state();
        s.restoring = false;
        if s.focused.is_some() {
            return; // the user (or macOS) already chose a window
        }
        s.last.clone()
    };
    // The panel hides when it loses the focus – it stays hidden.
    let Some(label) = target.filter(|l| l != "panel") else {
        return;
    };
    if let Some(window) = app.get_webview_window(&label)
        && window.is_visible().unwrap_or(false)
        && !window.is_minimized().unwrap_or(true)
    {
        let _ = window.set_focus();
    }
}

/// The system secret store with [`keep`] around every access that may prompt.
pub struct FocusKeepingStore {
    app: AppHandle,
    inner: Box<dyn SecretStore>,
}

impl FocusKeepingStore {
    pub fn new(app: AppHandle, inner: Box<dyn SecretStore>) -> Self {
        Self { app, inner }
    }
}

impl std::fmt::Debug for FocusKeepingStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FocusKeepingStore")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

impl SecretStore for FocusKeepingStore {
    fn read(&self) -> Result<StoreRead, StoreError> {
        keep(&self.app, || self.inner.read())
    }
    fn write(&self, data: &[u8]) -> Result<(), StoreError> {
        keep(&self.app, || self.inner.write(data))
    }
    fn delete_all(&self) -> Result<(), StoreError> {
        keep(&self.app, || self.inner.delete_all())
    }
    fn delete_item(&self) -> Result<(), StoreError> {
        keep(&self.app, || self.inner.delete_item())
    }
    fn exists(&self) -> bool {
        self.inner.exists() // attributes only, never a prompt
    }
}
