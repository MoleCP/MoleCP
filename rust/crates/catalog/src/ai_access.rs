//! Who may use what: requests and grants of AI assistants, pure (ADR 0076). An assistant session asks for **targets**
//! (a database, a log, a file source, an API, a remote MCP server); the user allows or refuses each one, and the
//! general [`AskMode`] decides how long an answer holds. The ledger only decides – dialogs, tunnels and clocks belong
//! to `molecp-data` (`ai_requests`).
//!
//! Rules that must stay true (self-test `ai access:`):
//! - A grant belongs to one session and one target; nothing outside [`Ledger::allow`] / [`Ledger::note_use`] creates one.
//! - A report about the end of a task can only end grants.
//! - Only what an assistant opened is ever closed, and only while nobody else uses it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The tool Claude Code's hooks call when a task starts and ends. Not in `tools/list` – the model never needs it.
pub const TASK_TOOL: &str = "task_boundary";

/// How long an allowed access lasts for an assistant that does not report the end of a task.
pub const TIMED_SECONDS: i64 = 30 * 60;

/// "Not this time": the same target is refused without a dialog for this long (a client may retry in a loop) – or until
/// the user's next message, where the client reports it ([`Ledger::note_reporting`]).
pub const DENIED_SECONDS: i64 = 60;

/// How often AI assistants ask (general setting, `aiAskMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AskMode {
    /// An open tunnel is used without a question – until it is disconnected.
    #[default]
    Once,
    /// Every task asks again, also for open tunnels; tunnels stay open.
    Task,
    /// Like `Task`, and what the assistant opened is closed when the task ends.
    Close,
}

impl AskMode {
    pub const ALL: [Self; 3] = [Self::Once, Self::Task, Self::Close];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Task => "task",
            Self::Close => "close",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.as_str() == text)
    }

    /// The menu text (tray, dialog, Access page).
    pub fn title(self) -> &'static str {
        match self {
            Self::Once => "Ask once",
            Self::Task => "Ask for every task",
            Self::Close => "Ask for every task, then disconnect",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TargetKind {
    Database,
    Logs,
    Files,
    Api,
    Mcp,
}

/// What stands between an assistant and a target right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// A tunnel or session has to be opened first.
    Closed,
    /// The tunnel or session is up.
    Open,
    /// Nothing to open (a server reached by its URL): "Ask once" never asked for it.
    Direct,
    /// Nothing to open, but the user has to know (a `SQLite` file of a connection not selected in Connect): asked
    /// once per session.
    Unselected,
}

/// What is opened for a target, and closed again.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Resource {
    /// A module tunnel (`<server>+<module>`).
    Tunnel(String),
    /// A file source's session.
    Files(String),
    /// A log source's session.
    Logs(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Unique per target, e.g. `database:shop-db1`.
    pub key: String,
    /// Connection name.
    pub connection: String,
    pub kind: TargetKind,
    pub title: String,
    /// Second line of the dialog row.
    pub detail: String,
    pub reach: Reach,
    pub resource: Option<Resource>,
    /// Shown as a warning; the row starts switched off (not selected in Connect – ADR 0025).
    pub warning: Option<String>,
    pub note: Option<String>,
}

/// "Don't Allow": how long it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    Once,
    Session,
    /// Blocks the connection for every assistant on this computer (a setting, lifted by the user).
    Never,
}

/// Why a target may not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denied {
    /// The user just said no.
    Now,
    /// The user said no less than [`DENIED_SECONDS`] ago – no dialog was shown.
    Recently,
    Session,
    Blocked,
}

impl Denied {
    /// The answer for the assistant.
    pub fn text(self, title: &str) -> String {
        match self {
            Self::Now => format!(
                "The user did not allow access to {title} (dialog of MoleCP). Do not ask again unless the user \
                 requests it."
            ),
            Self::Recently => format!(
                "The user refused access to {title} less than a minute ago, so no dialog was shown this time. Tell \
                 the user and do not retry on your own. When they ask for it in a new message, try again right away \
                 (without a report of new messages the dialog comes back after a minute)."
            ),
            Self::Session => {
                format!("The user refused {title} for this session. Do not ask again; continue without it.")
            }
            Self::Blocked => {
                format!("{title} is blocked by the user for AI assistants. Do not ask again; continue without it.")
            }
        }
    }
}

/// How long an allowed access lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    pub mode: AskMode,
    /// The assistant does not report the end of a task: [`TIMED_SECONDS`].
    pub timed: bool,
}

impl Scope {
    /// Added to the assistant's answer (empty for "Ask once").
    pub fn text(self) -> &'static str {
        match (self.mode, self.timed) {
            (AskMode::Once, _) => "",
            (AskMode::Task, false) => " Allowed for this task.",
            (AskMode::Close, false) => " Allowed for this task; what was opened for it is closed afterwards.",
            (AskMode::Task, true) => " Allowed for 30 minutes.",
            (AskMode::Close, true) => " Allowed for 30 minutes; what was opened for it is closed afterwards.",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Allowed(Scope),
    Ask,
    Denied(Denied),
}

/// One session's access to one target.
#[derive(Debug, Clone)]
struct Grant {
    session: u64,
    client: Option<String>,
    target: Target,
    since: i64,
    /// The assistant's request opened the resource.
    opened: bool,
    /// Its task is over. Kept only where "Ask once" still counts it; a stricter mode drops it.
    past: bool,
}

/// A mode chosen in the dialog for one target of one session.
#[derive(Debug, Clone)]
struct Override {
    mode: AskMode,
    resource: Option<Resource>,
    seen_open: bool,
}

#[derive(Debug, Clone)]
struct Refused {
    connection: String,
    /// `None` = for the whole session, else until that time.
    until: Option<i64>,
}

/// An access for the UI (never for "Ask once" – nothing ends there).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantView {
    pub client: Option<String>,
    pub connection: String,
    pub key: String,
    pub title: String,
    pub resource: Option<Resource>,
    /// The tunnel / session is closed with it.
    pub closes: bool,
    /// Unix seconds, for assistants that do not report the end of a task.
    pub until: Option<i64>,
}

/// Every session's grants and refusals (one per app run – nothing is stored).
#[derive(Debug, Default)]
pub struct Ledger {
    general: AskMode,
    grants: Vec<Grant>,
    overrides: BTreeMap<(u64, String), Override>,
    refused: BTreeMap<(u64, String), Refused>,
    /// Connections whose access the user ended: an open tunnel alone no longer counts there, every session asks again
    /// (ADR 0087 – with "Ask once" ending the access had no effect while the tunnel was up).
    ended: BTreeSet<String>,
    /// Sessions whose client reported a task.
    reporting: BTreeSet<u64>,
}

impl Ledger {
    /// The general setting. A change also replaces the choices made in dialogs (the latest decision counts); access
    /// of a running task stays until that task ends, that of earlier tasks is gone (nothing is closed for it).
    pub fn set_general(&mut self, mode: AskMode) {
        if self.general == mode {
            return;
        }
        self.general = mode;
        self.overrides.clear();
        if mode != AskMode::Once {
            self.grants.retain(|g| !g.past);
        }
    }

    pub fn mode(&self, session: u64, key: &str) -> AskMode {
        self.overrides
            .get(&(session, key.to_owned()))
            .map_or(self.general, |o| o.mode)
    }

    pub fn reports(&self, session: u64) -> bool {
        self.reporting.contains(&session)
    }

    fn scope(&self, session: u64, key: &str) -> Scope {
        Scope {
            mode: self.mode(session, key),
            timed: !self.reports(session),
        }
    }

    /// The session's grant still counts: its task runs, and the half hour of an assistant that does not report tasks
    /// is not over (the ticker removes it then and closes what it opened).
    fn granted(&self, session: u64, key: &str, now: i64) -> bool {
        let scope = self.scope(session, key);
        self.grants
            .iter()
            .filter(|g| g.session == session && g.target.key == key)
            .any(|g| scope.mode == AskMode::Once || !(g.past || (scope.timed && now >= g.since + TIMED_SECONDS)))
    }

    /// May the session use the target now? `blocked`: the user blocked the connection for AI assistants.
    pub fn check(&mut self, session: u64, target: &Target, blocked: bool, now: i64) -> Check {
        if blocked {
            return Check::Denied(Denied::Blocked);
        }
        let id = (session, target.key.clone());
        let refused = self.refused.get(&id).map(|r| r.until);
        if refused == Some(None) {
            return Check::Denied(Denied::Session);
        }
        let allowed = match (target.reach, self.mode(session, &target.key)) {
            // also during a task: a tunnel the user just disconnected must not come back without a question
            (Reach::Closed, _) => false,
            (Reach::Open | Reach::Direct, AskMode::Once) if !self.ended.contains(&target.connection) => true,
            _ => self.granted(session, &target.key, now),
        };
        if allowed {
            return Check::Allowed(self.scope(session, &target.key));
        }
        if let Some(Some(until)) = refused {
            if now < until {
                return Check::Denied(Denied::Recently);
            }
            self.refused.remove(&id);
        }
        Check::Ask
    }

    /// The user allowed the target. `mode` = the dialog's "From now on".
    pub fn allow(&mut self, session: u64, client: Option<&str>, target: &Target, mode: AskMode, now: i64) -> Scope {
        let id = (session, target.key.clone());
        self.refused.remove(&id);
        if mode == self.general {
            self.overrides.remove(&id);
        } else {
            self.overrides.insert(
                id,
                Override {
                    mode,
                    resource: target.resource.clone(),
                    seen_open: false,
                },
            );
        }
        self.put(session, client, target, now, true);
        self.scope(session, &target.key)
    }

    /// The session used the target without a question ("Ask once"): noted, so that a switch to a stricter mode lets
    /// the running task finish.
    pub fn note_use(&mut self, session: u64, client: Option<&str>, target: &Target, now: i64) {
        let renew = self.mode(session, &target.key) == AskMode::Once;
        self.put(session, client, target, now, renew);
    }

    fn put(&mut self, session: u64, client: Option<&str>, target: &Target, now: i64, renew: bool) {
        if let Some(g) = self
            .grants
            .iter_mut()
            .find(|g| g.session == session && g.target.key == target.key)
        {
            g.past = false;
            if renew {
                g.since = now;
            }
            return;
        }
        self.grants.push(Grant {
            session,
            client: client.map(str::to_owned),
            target: target.clone(),
            since: now,
            opened: false,
            past: false,
        });
    }

    /// The assistant's request opened the target's resource.
    pub fn opened(&mut self, session: u64, key: &str) {
        for g in &mut self.grants {
            if g.session == session && g.target.key == key {
                g.opened = true;
            }
        }
    }

    /// The user uses the resource too (Connect, Data tab, a favorite): no assistant closes it any more.
    /// `true` = something changed.
    pub fn claim(&mut self, resource: &Resource) -> bool {
        let mut changed = false;
        for g in &mut self.grants {
            if g.opened && g.target.resource.as_ref() == Some(resource) {
                g.opened = false;
                changed = true;
            }
        }
        changed
    }

    pub fn refuse(&mut self, session: u64, target: &Target, refusal: Refusal, now: i64) {
        let until = match refusal {
            Refusal::Once => Some(now + DENIED_SECONDS),
            // "never" is a setting; the session's refusal keeps a request that is already waiting from asking again
            Refusal::Session => None,
            Refusal::Never => return,
        };
        self.refused.insert(
            (session, target.key.clone()),
            Refused {
                connection: target.connection.clone(),
                until,
            },
        );
    }

    /// The target is refused for the whole session.
    pub fn refused_for_session(&self, session: u64, key: &str) -> bool {
        self.refused
            .get(&(session, key.to_owned()))
            .is_some_and(|r| r.until.is_none())
    }

    /// "Let It Ask Again": the refusals of a connection are forgotten – the next request shows the dialog.
    pub fn forget_refusals(&mut self, connection: &str) {
        self.refused.retain(|_, r| r.connection != connection);
    }

    /// The client reports task boundaries (its hook ran – only counts when it was no call of the model). "Not this time"
    /// was about the task that is over: a new message of the user may ask again at once (user, 2026-12-23).
    pub fn note_reporting(&mut self, session: u64) {
        self.reporting.insert(session);
        self.refused.retain(|(s, _), r| *s != session || r.until.is_none());
    }

    /// The task of a session ended (or a new message arrived). Returns what has to be closed.
    pub fn task_end(&mut self, session: u64) -> Vec<Resource> {
        self.finish(|g| g.session == session)
    }

    /// The session is gone.
    pub fn session_end(&mut self, session: u64) -> Vec<Resource> {
        let close = self.remove(|g| g.session == session);
        self.overrides.retain(|(s, _), _| *s != session);
        self.refused.retain(|(s, _), _| *s != session);
        self.reporting.remove(&session);
        close
    }

    /// Now and then: ends timed access, and forgets an "Ask once" chosen in a dialog once its tunnel was closed
    /// ("until it is disconnected"). `is_open`: the resource is up or coming up.
    pub fn tick(&mut self, now: i64, is_open: &dyn Fn(&Resource) -> bool) -> Vec<Resource> {
        self.overrides.retain(|_, o| {
            let Some(resource) = o.resource.as_ref().filter(|_| o.mode == AskMode::Once) else {
                return true;
            };
            let open = is_open(resource);
            let keep = open || !o.seen_open;
            o.seen_open |= open;
            keep
        });
        let reporting = self.reporting.clone();
        self.finish(move |g| !reporting.contains(&g.session) && now >= g.since + TIMED_SECONDS)
    }

    /// The user ends the access of every assistant to a connection: the next request asks, also with "Ask once" and an
    /// open tunnel. Returns what has to be closed.
    pub fn end_connection(&mut self, connection: &str) -> Vec<Resource> {
        self.ended.insert(connection.to_owned());
        let keys: BTreeSet<String> = self
            .grants
            .iter()
            .filter(|g| g.target.connection == connection)
            .map(|g| g.target.key.clone())
            .collect();
        let close = self.remove(|g| g.target.connection == connection);
        self.overrides.retain(|(_, key), _| !keys.contains(key));
        close
    }

    /// Ends grants whose task is over; "Ask once" keeps them as past ones.
    fn finish(&mut self, ends: impl Fn(&Grant) -> bool) -> Vec<Resource> {
        let modes: Vec<AskMode> = self
            .grants
            .iter()
            .map(|g| self.mode(g.session, &g.target.key))
            .collect();
        for (g, mode) in self.grants.iter_mut().zip(modes) {
            if mode == AskMode::Once && ends(g) {
                g.past = true;
            }
        }
        self.remove(|g| !g.past && ends(g))
    }

    /// Removes grants; what they opened is closed with "then disconnect", unless another grant uses it – that one
    /// takes it over.
    fn remove(&mut self, gone: impl Fn(&Grant) -> bool) -> Vec<Resource> {
        let modes: Vec<AskMode> = self
            .grants
            .iter()
            .map(|g| self.mode(g.session, &g.target.key))
            .collect();
        let mut close = Vec::new();
        let mut kept = Vec::new();
        for (g, mode) in std::mem::take(&mut self.grants).into_iter().zip(modes) {
            if !gone(&g) {
                kept.push(g);
            } else if g.opened
                && mode == AskMode::Close
                && let Some(resource) = g.target.resource
            {
                close.push(resource);
            }
        }
        self.grants = kept;
        close.sort();
        close.dedup();
        close.retain(|resource| {
            match self
                .grants
                .iter_mut()
                .find(|g| !g.past && g.target.resource.as_ref() == Some(resource))
            {
                Some(other) => {
                    other.opened = true;
                    false
                }
                None => true,
            }
        });
        close
    }

    pub fn views(&self) -> Vec<GrantView> {
        self.grants
            .iter()
            .filter_map(|g| {
                let mode = self.mode(g.session, &g.target.key);
                (mode != AskMode::Once && !g.past).then(|| GrantView {
                    client: g.client.clone(),
                    connection: g.target.connection.clone(),
                    key: g.target.key.clone(),
                    title: g.target.title.clone(),
                    resource: g.target.resource.clone(),
                    closes: g.opened && mode == AskMode::Close,
                    until: (!self.reports(g.session)).then_some(g.since + TIMED_SECONDS),
                })
            })
            .collect()
    }
}

/// One row of the dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DialogItem {
    pub id: u64,
    pub kind: TargetKind,
    pub title: String,
    pub detail: String,
    /// Already connected – stays connected.
    pub open: bool,
    pub warning: Option<String>,
    pub note: Option<String>,
    /// Arrived while the dialog was open.
    pub fresh: bool,
}

/// The dialog of one session with every request waiting for an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessDialog {
    pub requester: Option<String>,
    pub mode: AskMode,
    /// The assistant does not report the end of a task – the dialog names the half hour instead.
    pub timed: bool,
    pub items: Vec<DialogItem>,
}

/// The user's answer to one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub id: u64,
    pub allow: bool,
    /// How long a refusal holds.
    pub refusal: Option<Refusal>,
}

/// The answer to the dialog: only the rows the user saw. `None` in [`AccessAnswer::items`] = the window was closed –
/// nothing is allowed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AccessAnswer {
    pub mode: Option<AskMode>,
    pub items: Option<Vec<Decision>>,
}
