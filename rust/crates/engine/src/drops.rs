//! Dropped tunnels (notification and automatic reconnect, ADR 0020): drops within a few seconds become one
//! notification, a click reconnects; logins without a security key reconnect on their own – at most 3 times per 10
//! minutes.
//!
//! Tunnels that end together are named by what they share – the jump host, the server – and by what is *known* about
//! the cause (ADR 0020 addendum 3). This is presentation only: nothing here decides about a reconnect.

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

/// A drop within this time after a network change is told together with it. The keepalive needs 45 s (15 × 3) to
/// notice a dead connection. Wording only.
pub const NETWORK_CHANGE_NEARBY: Duration = Duration::from_secs(60);
/// Later drops with the same jump host / server (or after the same network change) join a message that is not older than this. Presentation only.
pub const JOIN_WITHIN: Duration = Duration::from_secs(120);
/// So many tunnel names stand in a message, the rest is counted.
const NAMES_SHOWN: usize = 4;

/// One tunnel that ended on its own, with what its end showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drop {
    /// Tunnel key `<server>+<module>` (ADR 0033).
    pub key: String,
    /// Alias of the jump host the tunnel ran through.
    pub via: Option<String>,
    /// ssh's last lines name the shared connection to the jump host (`ssh_output::is_jump_master_error`).
    pub jump_connection_broke: bool,
}

impl Drop {
    fn server(&self) -> &str {
        molecp_core::models::server_of(&self.key)
    }

    /// The same jump host – or the same server.
    fn related(&self, other: &Self) -> bool {
        (self.via.is_some() && self.via == other.via) || self.server() == other.server()
    }
}

/// Drops collected during the delay; the first one starts the timer.
#[derive(Debug, Default)]
pub struct PendingDrops {
    drops: Vec<Drop>,
}

impl PendingDrops {
    /// Adds a drop; true when it is the first of a new batch (the caller starts the delay).
    pub fn add(&mut self, drop: Drop) -> bool {
        if self.drops.iter().any(|d| d.key == drop.key) {
            return false;
        }
        self.drops.push(drop);
        self.drops.len() == 1
    }

    pub fn take(&mut self) -> Vec<Drop> {
        std::mem::take(&mut self.drops)
    }
}

/// What all tunnels of one message share.
#[derive(Debug, PartialEq, Eq)]
enum Shared<'a> {
    Jump(&'a str),
    Server(&'a str),
    Nothing,
}

fn shared(drops: &[Drop]) -> Shared<'_> {
    let Some(first) = drops.first() else {
        return Shared::Nothing;
    };
    let one_server = drops.iter().all(|d| d.server() == first.server());
    match first.via.as_deref() {
        // tunnels of one server only: the server is as likely the cause – unless ssh named the jump connection
        Some(jump)
            if drops.iter().all(|d| d.via == first.via)
                && (!one_server || drops.iter().any(|d| d.jump_connection_broke)) =>
        {
            Shared::Jump(jump)
        }
        _ if one_server => Shared::Server(first.server()),
        _ => Shared::Nothing,
    }
}

/// What is known about the cause of several drops; says so when it is not known.
fn cause(drops: &[Drop], network_changed: bool) -> String {
    if network_changed {
        return "The network changed shortly before.".to_owned();
    }
    match shared(drops) {
        Shared::Jump(_) if drops.iter().any(|d| d.jump_connection_broke) => {
            "The shared connection to the jump host ended.".to_owned()
        }
        Shared::Jump(_) => "Cause unclear: jump host or network.".to_owned(),
        Shared::Server(_) => match drops.first().and_then(|d| d.via.as_deref()) {
            Some(jump) => format!("Cause unclear: the server, the jump host {jump} or the network."),
            None => "Cause unclear: the server or the network.".to_owned(),
        },
        Shared::Nothing => {
            let mut jumps: BTreeMap<&str, usize> = BTreeMap::new();
            for jump in drops.iter().filter_map(|d| d.via.as_deref()) {
                *jumps.entry(jump).or_default() += 1;
            }
            if jumps.is_empty() {
                return "Cause unclear: they ended within a few seconds – maybe the network.".to_owned();
            }
            let jumps: Vec<String> = jumps.iter().map(|(j, n)| format!("{n} through {j}")).collect();
            format!("Cause unclear – {}.", jumps.join(", "))
        }
    }
}

/// Added to ssh's message in the row of each tunnel, which does not show the others. `None`: the row says enough.
pub fn row_hint(drops: &[Drop], network_changed: bool) -> Option<String> {
    if drops.len() < 2 {
        return None;
    }
    if network_changed {
        return Some("the network changed shortly before".to_owned());
    }
    match shared(drops) {
        Shared::Jump(jump) => Some(format!("lost together with other tunnels through {jump}")),
        _ => None,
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
    /// The title without the count, for rows that count on their own.
    pub headline: String,
    /// Why they ended, as far as it is known.
    pub cause: String,
    pub body: String,
}

impl DropNotice {
    /// `reason`: ssh's message of a single drop (several get what they share instead). `None` for an empty list.
    /// Tunnels are shown as "server · module".
    pub fn new(drops: &[Drop], reason: &str, network_changed: bool) -> Option<Self> {
        let show = |key: &str| key.replacen(molecp_core::models::TUNNEL_SEPARATOR, " · ", 1);
        let count = drops.len();
        let (title, headline, cause, body) = match drops {
            [] => return None,
            [one] => (
                format!("{} disconnected", show(&one.key)),
                format!("{} disconnected", show(&one.key)),
                reason.to_owned(),
                format!("{reason}\nClick to reconnect."),
            ),
            many => {
                let headline = match shared(many) {
                    Shared::Jump(jump) => Some(format!("Connection through {jump} lost")),
                    Shared::Server(server) => Some(format!("Connection to {server} lost")),
                    Shared::Nothing => None,
                };
                let title = headline.as_ref().map_or_else(
                    || format!("{count} tunnels disconnected"),
                    |h| format!("{h} – {count} tunnels ended"),
                );
                let headline = headline.unwrap_or_else(|| "Several connections lost".to_owned());
                let cause = cause(many, network_changed);
                let mut names = many
                    .iter()
                    .take(NAMES_SHOWN)
                    .map(|d| show(&d.key))
                    .collect::<Vec<_>>()
                    .join(", ");
                if count > NAMES_SHOWN {
                    names = format!("{names} and {} more", count - NAMES_SHOWN);
                }
                let body = format!("{cause}\n{names}\nClick to reconnect all.");
                (title, headline, cause, body)
            }
        };
        let servers: Vec<String> = drops.iter().map(|d| d.key.clone()).collect();
        let mut sorted = servers.clone();
        sorted.sort();
        Some(Self {
            tag: format!("drop-{}", sorted.join(",")),
            servers,
            title,
            headline,
            cause,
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

/// A notice on screen with what it was made of – a later drop with the same jump host or server joins it.
#[derive(Debug)]
pub(crate) struct Shown {
    pub notice: DropNotice,
    drops: Vec<Drop>,
    at: Instant,
    network_changed: bool,
}

/// The notices on screen (UI), newest last.
#[derive(Debug, Default)]
pub(crate) struct Notices {
    pub shown: Vec<Shown>,
}

impl Notices {
    /// Adds a notice for `drops`. Recent notices with the same jump host or server are replaced by one that names
    /// their tunnels too, as long as those are `still_down` (a trickle of drops stays one message). Returns the new
    /// notice, all its drops and the tunnels of the replaced ones.
    pub fn add(
        &mut self,
        drops: Vec<Drop>,
        reason: &str,
        network_changed: bool,
        now: Instant,
        still_down: impl Fn(&str) -> bool,
    ) -> Option<Added> {
        let mut all: Vec<Drop> = Vec::new();
        let mut replaced = Vec::new();
        let mut any_network_change = network_changed;
        self.shown.retain(|old| {
            let joins = now.saturating_duration_since(old.at) <= JOIN_WITHIN
                && !drops.is_empty()
                && ((network_changed && old.network_changed)
                    || old.drops.iter().any(|o| drops.iter().any(|d| d.related(o))));
            if joins {
                replaced.extend(old.notice.servers.iter().cloned());
                all.extend(
                    old.drops
                        .iter()
                        .filter(|o| still_down(&o.key) && !drops.iter().any(|d| d.key == o.key))
                        .cloned(),
                );
                any_network_change |= old.network_changed;
            }
            !joins
        });
        all.extend(drops);
        let network_changed = any_network_change;
        let notice = DropNotice::new(&all, reason, network_changed)?;
        self.shown.retain(|n| n.notice.tag != notice.tag);
        self.shown.push(Shown {
            notice: notice.clone(),
            drops: all.clone(),
            at: now,
            network_changed,
        });
        Some(Added {
            notice,
            row_hint: row_hint(&all, network_changed),
            replaced,
        })
    }
}

/// Result of [`Notices::add`].
#[derive(Debug)]
pub(crate) struct Added {
    pub notice: DropNotice,
    pub row_hint: Option<String>,
    pub replaced: Vec<String>,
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

    fn drop(key: &str, via: Option<&str>) -> Drop {
        Drop {
            key: key.into(),
            via: via.map(Into::into),
            jump_connection_broke: false,
        }
    }

    #[test]
    fn pending_drops_batch() {
        let mut p = PendingDrops::default();
        assert!(p.add(drop("a", None)));
        assert!(!p.add(drop("a", None)));
        assert!(!p.add(drop("b", None)));
        assert_eq!(p.take(), vec![drop("a", None), drop("b", None)]);
        assert!(p.add(drop("c", None)));
    }

    #[test]
    fn one_drop_keeps_the_message_of_ssh() {
        assert!(DropNotice::new(&[], "", false).is_none());
        let one = DropNotice::new(&[drop("s1+db", Some("Jump"))], "Connection reset", false).unwrap();
        assert_eq!(one.title, "s1 · db disconnected");
        assert_eq!(one.body, "Connection reset\nClick to reconnect.");
        assert_eq!(row_hint(&[drop("s1+db", Some("Jump"))], true), None);
    }

    #[test]
    fn several_servers_behind_one_jump_host() {
        let j = Some("FinanceJump");
        let mut drops: Vec<Drop> = ["b+x", "a+x", "c+x", "d+x", "e+x"].iter().map(|k| drop(k, j)).collect();
        let n = DropNotice::new(&drops, "", false).unwrap();
        assert_eq!(n.title, "Connection through FinanceJump lost – 5 tunnels ended");
        assert_eq!(
            n.body,
            "Cause unclear: jump host or network.\nb · x, a · x, c · x, d · x and 1 more\nClick to reconnect all."
        );
        assert_eq!(n.tag, "drop-a+x,b+x,c+x,d+x,e+x");
        assert_eq!(
            row_hint(&drops, false).as_deref(),
            Some("lost together with other tunnels through FinanceJump")
        );
        assert_eq!(cause(&drops, true), "The network changed shortly before.");
        drops[1].jump_connection_broke = true;
        assert_eq!(cause(&drops, false), "The shared connection to the jump host ended.");
    }

    /// Several modules of one server: the jump host is not blamed without a sign of it.
    #[test]
    fn one_server_with_several_tunnels() {
        let mut drops = vec![drop("s1+db", Some("J")), drop("s1+web", Some("J"))];
        let n = DropNotice::new(&drops, "", false).unwrap();
        assert_eq!(n.title, "Connection to s1 lost – 2 tunnels ended");
        assert_eq!(n.cause, "Cause unclear: the server, the jump host J or the network.");
        assert_eq!(row_hint(&drops, false), None);
        drops[0].jump_connection_broke = true;
        let n = DropNotice::new(&drops, "", false).unwrap();
        assert_eq!(n.title, "Connection through J lost – 2 tunnels ended");
        let direct = [drop("s1+db", None), drop("s1+web", None)];
        assert_eq!(cause(&direct, false), "Cause unclear: the server or the network.");
    }

    #[test]
    fn nothing_in_common() {
        let direct = [drop("a+x", None), drop("b+x", None)];
        let n = DropNotice::new(&direct, "", false).unwrap();
        assert_eq!(n.title, "2 tunnels disconnected");
        assert!(n.cause.starts_with("Cause unclear"), "{}", n.cause);
        assert_eq!(
            DropNotice::new(&direct, "", true).unwrap().cause,
            "The network changed shortly before."
        );
        let mixed = [
            drop("a+x", Some("J1")),
            drop("b+x", Some("J2")),
            drop("c+x", Some("J1")),
            drop("d+x", None),
        ];
        assert_eq!(cause(&mixed, false), "Cause unclear – 2 through J1, 1 through J2.");
    }

    #[test]
    fn a_late_drop_joins_the_message() {
        let t0 = Instant::now();
        let mut notices = Notices::default();
        let j = Some("J");
        notices
            .add(vec![drop("a+x", j), drop("b+x", j)], "", false, t0, |_| true)
            .unwrap();
        // unrelated: an own notice
        let other = notices
            .add(vec![drop("z+x", None)], "reset", false, t0, |_| true)
            .unwrap();
        assert!(other.replaced.is_empty());
        assert_eq!(notices.shown.len(), 2);
        // b is up again in the meantime
        let later = t0 + Duration::from_secs(30);
        let added = notices
            .add(vec![drop("c+x", j)], "reset", false, later, |k| k != "b+x")
            .unwrap();
        assert_eq!(added.notice.servers, vec!["a+x", "c+x"]);
        assert_eq!(added.notice.title, "Connection through J lost – 2 tunnels ended");
        assert_eq!(added.replaced, vec!["a+x", "b+x"]);
        assert_eq!(notices.shown.len(), 2);
        // much later: a new event
        let new = notices
            .add(vec![drop("d+x", j)], "reset", false, later + JOIN_WITHIN * 2, |_| true)
            .unwrap();
        assert_eq!(new.notice.title, "d · x disconnected");
        assert_eq!(notices.shown.len(), 3);
    }
}
