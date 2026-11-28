//! Dropped tunnels (notification and automatic reconnect, ADR 0020): drops within a few seconds become one
//! notification, a click reconnects; logins without a security key reconnect on their own – at most 3 times per 10
//! minutes.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use molecp_platform::notify::{Notification, Notifier};
use serde::Serialize;

use crate::process::lock;

/// At most this many automatic reconnects per server …
pub const MAX_AUTO_RECONNECTS: u32 = 3;
/// … within this window (a server that keeps dropping is reported instead).
pub const AUTO_RECONNECT_WINDOW: Duration = Duration::from_secs(600);

/// Counts automatic reconnects per server.
#[derive(Debug, Default)]
pub struct ReconnectLimiter {
    entries: HashMap<String, (u32, Instant)>,
}

impl ReconnectLimiter {
    /// Another automatic reconnect of `id` is allowed now – and counts it.
    pub fn allow(&mut self, id: &str, now: Instant) -> bool {
        let entry = self.entries.entry(id.to_owned()).or_insert((0, now));
        if now.duration_since(entry.1) > AUTO_RECONNECT_WINDOW {
            *entry = (0, now);
        }
        if entry.0 >= MAX_AUTO_RECONNECTS {
            return false;
        }
        entry.0 += 1;
        true
    }
}

/// Drops collected during the delay; the first one starts the timer.
#[derive(Debug, Default)]
pub struct PendingDrops {
    ids: Vec<String>,
}

impl PendingDrops {
    /// Adds `id`; true when it is the first of a new batch (the caller starts the delay).
    pub fn add(&mut self, id: &str) -> bool {
        if self.ids.iter().any(|i| i == id) {
            return false;
        }
        self.ids.push(id.to_owned());
        self.ids.len() == 1
    }

    pub fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.ids)
    }
}

/// One notification about dropped tunnels (also shown in the UI, where clicking it reconnects – the macOS
/// osascript fallback has no click callback).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropNotice {
    /// One notification per server set – a newer drop of the same tunnels replaces the old one.
    pub tag: String,
    pub servers: Vec<String>,
    pub title: String,
    pub body: String,
}

impl DropNotice {
    /// `reasons`: tunnel key (`<server>+<module>`, ADR 0033) → why it ended. `None` for an empty list. Shown as
    /// "server · module".
    pub fn new(reasons: &[(String, String)]) -> Option<Self> {
        let show = |key: &str| key.replacen(molecp_core::models::TUNNEL_SEPARATOR, " · ", 1);
        let (title, body) = match reasons {
            [] => return None,
            [(id, reason)] => (
                format!("{} disconnected", show(id)),
                format!("{reason}\nClick to reconnect."),
            ),
            many => (
                format!("{} tunnels disconnected", many.len()),
                format!(
                    "{}\nClick to reconnect all.",
                    many.iter().map(|(i, _)| show(i)).collect::<Vec<_>>().join(", ")
                ),
            ),
        };
        let servers: Vec<String> = reasons.iter().map(|(i, _)| i.clone()).collect();
        let mut sorted = servers.clone();
        sorted.sort();
        Some(Self {
            tag: format!("drop-{}", sorted.join(",")),
            servers,
            title,
            body,
        })
    }

    pub fn notification(&self) -> Notification {
        Notification {
            tag: self.tag.clone(),
            title: self.title.clone(),
            body: self.body.clone(),
            action: Some("Reconnect".to_owned()),
        }
    }
}

/// Click on a notification: reconnect these servers.
pub type ReconnectHandler = Arc<dyn Fn(Vec<String>) + Send + Sync>;

/// Shows drop notifications (the app may replace the platform notifier with Tauri's).
pub trait DropNotify: Send + Sync {
    fn show(&self, notice: &DropNotice, on_click: ReconnectHandler);
    /// The tunnel is up again: notifications naming it are outdated.
    fn clear(&self, server: &str);
}

/// [`DropNotify`] over `molecp_platform::notify::Notifier`.
pub struct PlatformDropNotify {
    notifier: Notifier,
    shown: Mutex<BTreeMap<String, Vec<String>>>,
}

impl std::fmt::Debug for PlatformDropNotify {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformDropNotify").finish_non_exhaustive()
    }
}

impl PlatformDropNotify {
    pub fn new() -> Option<Self> {
        Notifier::new("MoleCP").ok().map(|notifier| Self {
            notifier,
            shown: Mutex::new(BTreeMap::new()),
        })
    }
}

impl DropNotify for PlatformDropNotify {
    fn show(&self, notice: &DropNotice, on_click: ReconnectHandler) {
        let servers = notice.servers.clone();
        let click: molecp_platform::notify::ClickHandler = Arc::new(move || on_click(servers.clone()));
        if self.notifier.show(&notice.notification(), Some(click)).is_ok() {
            lock(&self.shown).insert(notice.tag.clone(), notice.servers.clone());
        }
    }

    fn clear(&self, server: &str) {
        let tags: Vec<String> = {
            let mut shown = lock(&self.shown);
            let tags: Vec<String> = shown
                .iter()
                .filter(|(_, ids)| ids.iter().any(|i| i == server))
                .map(|(t, _)| t.clone())
                .collect();
            for t in &tags {
                shown.remove(t);
            }
            tags
        };
        for tag in tags {
            let _ = self.notifier.close(&tag);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn at_most_three_per_ten_minutes() {
        let mut limiter = ReconnectLimiter::default();
        let t0 = Instant::now();
        assert!(limiter.allow("a", t0));
        assert!(limiter.allow("a", t0 + Duration::from_secs(10)));
        assert!(limiter.allow("a", t0 + Duration::from_secs(20)));
        assert!(!limiter.allow("a", t0 + Duration::from_secs(30)));
        assert!(limiter.allow("b", t0 + Duration::from_secs(30)), "per server");
        assert!(limiter.allow("a", t0 + Duration::from_secs(601)), "window restarts");
    }

    #[test]
    fn pending_drops_batch() {
        let mut p = PendingDrops::default();
        assert!(p.add("a"));
        assert!(!p.add("a"));
        assert!(!p.add("b"));
        assert_eq!(p.take(), vec!["a", "b"]);
        assert!(p.add("c"));
    }

    #[test]
    fn notice_texts() {
        assert!(DropNotice::new(&[]).is_none());
        let one = DropNotice::new(&[("s1".into(), "Connection reset".into())]).unwrap();
        assert_eq!(one.title, "s1 disconnected");
        assert_eq!(one.body, "Connection reset\nClick to reconnect.");
        let two = DropNotice::new(&[("b".into(), "x".into()), ("a".into(), "y".into())]).unwrap();
        assert_eq!(two.title, "2 tunnels disconnected");
        assert_eq!(two.body, "b, a\nClick to reconnect all.");
        assert_eq!(two.tag, "drop-a,b");
    }
}
