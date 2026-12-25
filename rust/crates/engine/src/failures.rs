//! Failed tunnels, mounts and terminal logins that stay on screen (user, 2026-12-18): a failure stayed red – and kept
//! the tray's "⚠︎" – until the next connect, also hours after the user had read it.
//!
//! - **Dismiss** (✕ on a row, "Clear Errors" in Connect): the failure goes back to "not connected"; the log stays.
//! - **Fade**: once a failure was on screen (the UI reports Connect / the panel visible), it turns into a grey note
//!   ("Last attempt failed at 14:32: …") after [`FADE_AFTER`] – no longer a failure for the tray, the map or the
//!   row's dot. A failure nobody has seen stays red. This is a display rule only – nothing about logins or secrets
//!   depends on the time (`15-coding.md`).
//!
//! Any later status change of the same tunnel / mount / login drops its marks and note (`Marks::changed` in the
//! managers' `set`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use molecp_platform::time;

use crate::Engine;
use crate::mounts::MountStatus;
use crate::process::spawn_thread;
use crate::sessions::SessionStatus;
use crate::tunnels::TunnelStatus;

/// How long a failure stays red after it was first on screen.
pub const FADE_AFTER: Duration = Duration::from_secs(10 * 60);

/// Marks of one manager's failures, keyed like its statuses (tunnel key, server id, host alias).
#[derive(Debug, Default)]
pub(crate) struct Marks {
    /// When the failure happened (unix seconds) – the time in its note.
    failed_at: HashMap<String, i64>,
    /// When the UI first showed it.
    seen: HashMap<String, Instant>,
    /// Faded failures: the grey note shown instead.
    notes: HashMap<String, String>,
}

impl Marks {
    /// The status of `id` changed: the former one's marks and note go; a new failure records its time.
    pub fn changed(&mut self, id: &str, failed: bool) {
        self.seen.remove(id);
        self.notes.remove(id);
        if failed {
            self.failed_at.insert(id.to_owned(), time::unix_now());
        } else {
            self.failed_at.remove(id);
        }
    }

    pub fn note(&self, id: &str) -> Option<String> {
        self.notes.get(id).cloned()
    }

    pub fn has_note(&self, id: &str) -> bool {
        self.notes.contains_key(id)
    }

    pub fn forget_note(&mut self, id: &str) -> bool {
        self.notes.remove(id).is_some()
    }

    /// Marks a failure as seen now unless it was seen before; `true` = newly seen.
    fn see(&mut self, id: &str, now: Instant) -> bool {
        if self.seen.contains_key(id) {
            return false;
        }
        self.seen.insert(id.to_owned(), now);
        true
    }

    fn due(&self, id: &str, now: Instant) -> bool {
        self.seen
            .get(id)
            .is_some_and(|seen| now.saturating_duration_since(*seen) >= FADE_AFTER)
    }

    /// The note of a failure that fades now (call before the status changes – that drops `failed_at`).
    fn fade_note(&self, id: &str, message: &str) -> String {
        note_text(self.failed_at.get(id).copied(), time::unix_now(), message)
    }

    fn set_note(&mut self, id: &str, note: String) {
        self.notes.insert(id.to_owned(), note);
    }
}

/// "Last attempt failed at 14:32: …" – with the date when it was not today.
fn note_text(failed_at: Option<i64>, now: i64, message: &str) -> String {
    let Some(at) = failed_at else {
        return format!("Last attempt failed: {message}");
    };
    let stamp = time::local_timestamp(at);
    let today = time::local_date(now);
    let when = match (stamp.get(..10), stamp.get(11..16)) {
        (Some(day), Some(clock)) if day == today => clock.to_owned(),
        (Some(day), Some(clock)) => format!("{day} {clock}"),
        _ => stamp,
    };
    format!("Last attempt failed at {when}: {message}")
}

/// "message – hint", like the rows show a failure.
pub fn failure_text(message: &str, hint: Option<&String>) -> String {
    match hint {
        Some(h) if !h.is_empty() => format!("{message} – {h}"),
        _ => message.to_owned(),
    }
}

/// Which failures a call is about: one server's (tunnels of all its modules, mount, terminal login) or all.
#[derive(Debug, Clone, Copy)]
pub enum Scope<'a> {
    All,
    Server(&'a str),
}

impl Scope<'_> {
    fn tunnel(&self, key: &str) -> bool {
        match self {
            Self::All => true,
            Self::Server(id) => molecp_core::models::server_of(key) == *id,
        }
    }

    fn server(&self, id: &str) -> bool {
        match self {
            Self::All => true,
            Self::Server(s) => *s == id,
        }
    }
}

impl Engine {
    /// The UI showed the failures (Connect or the panel visible): each starts its time to fade. Cheap to repeat – a
    /// failure counts as seen once.
    pub fn failures_seen(&self) {
        let now = Instant::now();
        let fresh = self.update(|st, _| {
            let mut fresh = false;
            for id in st.tunnels.failed_ids() {
                fresh |= st.tunnels.marks.see(&id, now);
            }
            for id in st.mounts.failed_ids() {
                fresh |= st.mounts.marks.see(&id, now);
            }
            for id in st.sessions.failed_ids() {
                fresh |= st.sessions.marks.see(&id, now);
            }
            fresh
        });
        if fresh {
            let weak = self.weak();
            spawn_thread("molecp-failure-fade", move || {
                std::thread::sleep(FADE_AFTER + Duration::from_secs(1));
                if let Some(engine) = weak.upgrade() {
                    engine.failures_fade();
                }
            });
        }
    }

    /// Failures seen [`FADE_AFTER`] ago become grey notes.
    fn failures_fade(&self) {
        let now = Instant::now();
        self.update(|st, fx| {
            for (id, message) in st.tunnels.failures() {
                if st.tunnels.marks.due(&id, now) {
                    let note = st.tunnels.marks.fade_note(&id, &message);
                    st.tunnels.set(fx, &id, TunnelStatus::Idle);
                    st.tunnels.marks.set_note(&id, note);
                }
            }
            for (id, message) in st.mounts.failures() {
                if st.mounts.marks.due(&id, now) {
                    let note = st.mounts.marks.fade_note(&id, &message);
                    st.mounts.set(fx, &id, MountStatus::Unmounted);
                    st.mounts.marks.set_note(&id, note);
                }
            }
            for (id, message) in st.sessions.failures() {
                if st.sessions.marks.due(&id, now) {
                    let note = st.sessions.marks.fade_note(&id, &message);
                    st.sessions.set(fx, &id, SessionStatus::Idle);
                    st.sessions.marks.set_note(&id, note);
                }
            }
        });
    }

    /// ✕ on a row / "Clear Errors": failures and grey notes go; the tunnels', mount's and login's logs stay. A drop
    /// notice of the same servers goes with them.
    pub fn failures_dismiss(&self, scope: Scope<'_>) {
        self.update(|st, fx| {
            for id in st.tunnels.failed_ids() {
                if scope.tunnel(&id) {
                    st.tunnels.set(fx, &id, TunnelStatus::Idle);
                }
            }
            for id in st.tunnels.noted_ids() {
                if scope.tunnel(&id) && st.tunnels.marks.forget_note(&id) {
                    fx.status(&id);
                }
            }
            for id in st.mounts.failed_ids() {
                if scope.server(&id) {
                    st.mounts.set(fx, &id, MountStatus::Unmounted);
                }
            }
            for id in st.mounts.noted_ids() {
                if scope.server(&id) && st.mounts.marks.forget_note(&id) {
                    fx.status(&id);
                }
            }
            for id in st.sessions.failed_ids() {
                if scope.server(&id) {
                    st.sessions.set(fx, &id, SessionStatus::Idle);
                }
            }
            for id in st.sessions.noted_ids() {
                if scope.server(&id) && st.sessions.marks.forget_note(&id) {
                    fx.status(&id);
                }
            }
            st.sessions.forget_failed_terminals(|alias| scope.server(alias));
        });
        match scope {
            Scope::All => {
                let all: Vec<String> = self
                    .lock()
                    .drops
                    .notices
                    .shown
                    .iter()
                    .flat_map(|n| n.notice.servers.clone())
                    .collect();
                self.dismiss_drop_notices(&all);
            }
            Scope::Server(id) => self.dismiss_drop_notices(&[id.to_owned()]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_change_drops_the_marks() {
        let mut marks = Marks::default();
        marks.changed("db", true);
        let now = Instant::now();
        assert!(marks.see("db", now));
        assert!(!marks.see("db", now), "seen once");
        marks.set_note("db", "Last attempt failed".into());
        marks.changed("db", false);
        assert!(marks.note("db").is_none());
        assert!(marks.see("db", now), "a new failure is new on screen");
    }

    #[test]
    fn fades_only_after_it_was_seen_long_enough() {
        let mut marks = Marks::default();
        let start = Instant::now();
        assert!(!marks.due("db", start + FADE_AFTER), "never seen = never due");
        marks.see("db", start);
        assert!(!marks.due("db", start + FADE_AFTER.saturating_sub(Duration::from_secs(1))));
        assert!(marks.due("db", start + FADE_AFTER));
    }

    #[test]
    fn the_note_names_the_time_of_the_failure() {
        let now = time::unix_now();
        let today = note_text(Some(now), now, "Connection refused");
        assert!(today.starts_with("Last attempt failed at "), "{today}");
        assert!(today.ends_with(": Connection refused"));
        assert_eq!(
            today.len(),
            "Last attempt failed at 14:32: Connection refused".len(),
            "{today}"
        );
        let earlier = note_text(Some(now - 3 * 86_400), now, "x");
        assert!(earlier.contains('-'), "another day carries the date: {earlier}");
        assert_eq!(note_text(None, now, "x"), "Last attempt failed: x");
    }
}
