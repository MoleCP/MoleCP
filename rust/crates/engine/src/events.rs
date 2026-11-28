//! Events the engine sends to the UI shell (Tauri forwards them to the web view, the Linux tray rebuilds its menu).
//! Payloads are small; the UI fetches full state with commands. Never put secrets into an event.

use serde::Serialize;

/// Something changed that the UI should show.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    /// Servers, settings or derived data changed – reload the overview.
    StateChanged,
    /// Status of a tunnel / mount / terminal session / browser changed.
    Status { server: String },
    /// New log lines for a server (`tunnel`, `session`, `mount`, `browse`).
    Log { server: String, channel: String },
    /// A touch notice started or ended ("Touch your security key – 1/2 jump host …").
    Touch { active: bool, text: String },
    /// A user-visible alert (e.g. a failed login with a hint).
    Alert { title: String, message: String },
    /// An askpass / approval dialog must be shown (the UI answers with the dialog command).
    Dialog { id: u64 },
    /// Progress of a transfer or query (throttled by the sender).
    Progress { id: String, done: u64, total: u64 },
}

/// Receiver of engine events (implemented by the app shell; tests collect them).
pub trait EventSink: Send + Sync {
    fn emit(&self, event: Event);
}

/// Sink that drops everything (CLI, tests).
#[derive(Debug, Default)]
pub struct NoEvents;

impl EventSink for NoEvents {
    fn emit(&self, _event: Event) {}
}
