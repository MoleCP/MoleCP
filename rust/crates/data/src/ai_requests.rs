//! Requests of AI assistants for connections (ADR 0076): every call that reaches a database, log, file source, API or
//! remote MCP server passes [`Asker::authorize`]. What needs the user is **collected** per assistant session: the first
//! waiting call opens the dialog, calls that arrive while it is open join it. The answer counts only for the rows it
//! names – a request that arrived after the click stays open and is asked next. The rules are in
//! [`molecp_catalog::ai_access`]; this file adds threads, the dialog and the clock.

use std::collections::BTreeSet;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use molecp_catalog::ai_access::{
    AccessAnswer, AccessDialog, AskMode, Check, Denied, DialogItem, GrantView, Ledger, Reach, Refusal, Resource, Scope,
    Target,
};

use crate::access::{Approver, TunnelInfo};

/// How long the first request waits for others before the dialog opens – parallel calls of an assistant arrive within
/// milliseconds, and a row that is there from the start is not marked as new.
const COLLECT: Duration = Duration::from_millis(150);

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Which assistant asks: the name for the dialog and its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caller<'a> {
    pub client: Option<&'a str>,
    /// One MCP connection (ADR 0069); a single request over the socket counts per process ([`Caller::process`]).
    pub session: u64,
}

impl<'a> Caller<'a> {
    pub fn session(client: Option<&'a str>, session: u64) -> Self {
        Self { client, session }
    }

    /// A request without an MCP session: the sending process (never the number of a session).
    pub fn process(client: Option<&'a str>, pid: Option<i32>) -> Self {
        let pid = pid.and_then(|p| u64::try_from(p).ok()).unwrap_or_default();
        Self {
            client,
            session: pid | (1 << 63),
        }
    }
}

impl<'a> From<Option<&'a str>> for Caller<'a> {
    fn from(client: Option<&'a str>) -> Self {
        Self::process(client, None)
    }
}

type Outcome = Result<Scope, Denied>;

/// A request waiting for the user.
#[derive(Debug)]
struct Item {
    id: u64,
    session: u64,
    client: Option<String>,
    target: Target,
    /// The dialog shows it.
    shown: bool,
    /// It joined an open dialog.
    fresh: bool,
    outcome: Option<Outcome>,
    waiting: usize,
}

#[derive(Debug, Default)]
struct Queue {
    next: u64,
    items: Vec<Item>,
    /// Sessions with a thread that shows (or is about to show) their dialog.
    presenting: BTreeSet<u64>,
    /// Sessions whose dialog is on screen.
    open: BTreeSet<u64>,
}

type ChangeHook = Box<dyn Fn() + Send + Sync>;

/// Grants and waiting requests of every assistant session (one per app run).
#[derive(Default)]
pub struct AiRequests {
    ledger: Mutex<Ledger>,
    queue: Mutex<Queue>,
    decided: Condvar,
    on_change: Mutex<Option<ChangeHook>>,
}

impl std::fmt::Debug for AiRequests {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiRequests").finish_non_exhaustive()
    }
}

impl AiRequests {
    /// Called when a grant starts or ends (Connect and the menu bar show it).
    pub fn set_on_change(&self, hook: ChangeHook) {
        *locked(&self.on_change) = Some(hook);
    }

    fn changed(&self) {
        if let Some(hook) = locked(&self.on_change).as_ref() {
            hook();
        }
    }

    /// The general setting (read before every decision, and right after the user changed it).
    pub fn sync(&self, mode: AskMode) {
        locked(&self.ledger).set_general(mode);
    }

    pub fn grants(&self) -> Vec<GrantView> {
        locked(&self.ledger).views()
    }

    /// A client's hook reported a task boundary. `reports`: it was no call of the model (that could only end its own
    /// access). Returns what has to be closed.
    pub fn task_end(&self, session: u64, reports: bool) -> Vec<Resource> {
        let close = {
            let mut ledger = locked(&self.ledger);
            if reports {
                ledger.note_reporting(session);
            }
            ledger.task_end(session)
        };
        self.changed();
        close
    }

    /// The assistant is gone: its waiting requests are withdrawn, its access ends.
    pub fn session_end(&self, session: u64, approver: &dyn Approver) -> Vec<Resource> {
        let open = {
            let mut queue = locked(&self.queue);
            for item in queue.items.iter_mut().filter(|i| i.session == session) {
                item.outcome.get_or_insert(Err(Denied::Now));
            }
            queue.open.contains(&session)
        };
        self.decided.notify_all();
        if open {
            approver.withdraw_access(session);
        }
        let close = locked(&self.ledger).session_end(session);
        self.changed();
        close
    }

    /// Ends timed access (every few seconds). Returns what has to be closed.
    pub fn tick(&self, now: i64, app: &dyn TunnelInfo) -> Vec<Resource> {
        let before = self.grants();
        let close = locked(&self.ledger).tick(now, &|resource| match resource {
            Resource::Tunnel(key) => app.is_active(key),
            Resource::Files(_) | Resource::Logs(_) => true,
        });
        if self.grants() != before {
            self.changed();
        }
        close
    }

    /// The user uses the resource too: no assistant closes it any more.
    pub fn claim(&self, resource: &Resource) {
        if locked(&self.ledger).claim(resource) {
            self.changed();
        }
    }

    /// "Let It Ask Again": the user's refusals of a connection are forgotten.
    pub fn forget_refusals(&self, connection: &str) {
        locked(&self.ledger).forget_refusals(connection);
    }

    /// "End AI Access" of a connection, or it was blocked. Returns what has to be closed.
    pub fn end_connection(&self, connection: &str) -> Vec<Resource> {
        let close = locked(&self.ledger).end_connection(connection);
        self.changed();
        close
    }
}

impl AiRequests {
    /// The user uses these tunnels / sources themselves (Connect, a favorite, the Data tab).
    pub fn claim_tunnel(&self, key: &str) {
        self.claim(&Resource::Tunnel(key.to_owned()));
    }
}

/// One call's way to the user: the assistant, the dialogs and the grants.
pub struct Asker<'a> {
    pub app: &'a dyn TunnelInfo,
    pub approver: &'a dyn Approver,
    /// One dialog at a time (also for write actions, logins and proposals).
    pub dialog: &'a Mutex<()>,
    pub requests: &'a AiRequests,
    pub caller: Caller<'a>,
    /// Why this call was refused, for the activity log ([`Self::refusal`]).
    pub refused: Mutex<Option<&'static str>>,
}

impl std::fmt::Debug for Asker<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asker")
            .field("caller", &self.caller)
            .finish_non_exhaustive()
    }
}

impl Asker<'_> {
    /// One target; `Err` = the answer for the assistant.
    pub fn allow(&self, target: &Target) -> Result<Scope, String> {
        match self.authorize(std::slice::from_ref(target)).pop() {
            Some(Ok(scope)) => Ok(scope),
            Some(Err(denied)) => Err(denied.text(&target.title)),
            None => Err("No answer".into()),
        }
    }

    /// The user's refusal this call ran into: `once`, `session` or `blocked`.
    pub fn refusal(&self) -> Option<&'static str> {
        *locked(&self.refused)
    }

    /// What this call opened after [`Self::allow`] (closed with "then disconnect").
    pub fn opened(&self, target: &Target) {
        locked(&self.requests.ledger).opened(self.caller.session, &target.key);
        self.requests.changed();
    }

    /// Allowed without asking the user (a request nobody waits for – it must not open a dialog).
    pub fn allowed_now(&self, target: &Target) -> bool {
        matches!(self.check(target), Check::Allowed(_))
    }

    fn check(&self, target: &Target) -> Check {
        let settings = self.app.settings();
        let blocked = settings
            .ai_blocked
            .contains_key(&self.app.servers().connection_id(&target.connection));
        let now = molecp_platform::time::unix_now();
        let mut ledger = locked(&self.requests.ledger);
        ledger.set_general(settings.ai_ask_mode);
        let check = ledger.check(self.caller.session, target, blocked, now);
        if matches!(check, Check::Allowed(_)) {
            ledger.note_use(self.caller.session, self.caller.client, target, now);
        }
        check
    }

    /// Asks for every target that needs the user – in one dialog – and waits for the answers (same order).
    pub fn authorize(&self, targets: &[Target]) -> Vec<Outcome> {
        let mut results: Vec<Result<Outcome, u64>> = Vec::with_capacity(targets.len());
        let mut joined = false;
        for target in targets {
            results.push(match self.check(target) {
                Check::Allowed(scope) => Ok(Ok(scope)),
                Check::Denied(denied) => Ok(Err(denied)),
                Check::Ask => {
                    let (id, open) = self.enqueue(target);
                    joined |= open;
                    Err(id)
                }
            });
        }
        if joined {
            self.approver.update_access(self.caller.session, &self.dialog_view());
        }
        let outcomes: Vec<Outcome> = results
            .into_iter()
            .map(|r| match r {
                Ok(outcome) => outcome,
                Err(id) => self.wait(id),
            })
            .collect();
        for (target, outcome) in targets.iter().zip(&outcomes) {
            if let Err(denied) = outcome {
                let for_session = locked(&self.requests.ledger).refused_for_session(self.caller.session, &target.key);
                *locked(&self.refused) = Some(match denied {
                    Denied::Blocked => "blocked",
                    _ if for_session => "session",
                    Denied::Now | Denied::Recently | Denied::Session => "once",
                });
            }
        }
        outcomes
    }

    /// Adds the request (or joins the same one of a parallel call). `true` = the session's dialog is open.
    fn enqueue(&self, target: &Target) -> (u64, bool) {
        let session = self.caller.session;
        let mut queue = locked(&self.requests.queue);
        let open = queue.open.contains(&session);
        if let Some(item) = queue
            .items
            .iter_mut()
            .find(|i| i.session == session && i.target.key == target.key && i.outcome.is_none())
        {
            item.waiting += 1;
            return (item.id, false);
        }
        queue.next += 1;
        let id = queue.next;
        queue.items.push(Item {
            id,
            session,
            client: self.caller.client.map(str::to_owned),
            target: target.clone(),
            shown: false,
            fresh: open,
            outcome: None,
            waiting: 1,
        });
        (id, open)
    }

    fn wait(&self, id: u64) -> Outcome {
        let session = self.caller.session;
        let mut queue = locked(&self.requests.queue);
        loop {
            let Some(index) = queue.items.iter().position(|i| i.id == id) else {
                return Err(Denied::Now);
            };
            let stopped = crate::cancel::requested(); // "Stop" on the Activity page
            if stopped || queue.items[index].outcome.is_some() {
                let outcome = queue.items[index].outcome.unwrap_or(Err(Denied::Now));
                queue.items[index].waiting -= 1;
                if queue.items[index].waiting == 0 {
                    queue.items.remove(index);
                }
                return outcome;
            }
            if queue.presenting.insert(session) {
                drop(queue);
                self.present();
                queue = locked(&self.requests.queue);
                queue.presenting.remove(&session);
                self.requests.decided.notify_all();
                continue;
            }
            queue = self
                .requests
                .decided
                .wait_timeout(queue, Duration::from_millis(500))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Every open request of the session as the dialog shows it; marks them as shown.
    fn dialog_view(&self) -> AccessDialog {
        let session = self.caller.session;
        let (mode, timed) = {
            let ledger = locked(&self.requests.ledger);
            (self.app.settings().ai_ask_mode, !ledger.reports(session))
        };
        // before Claude Code's first report the installed hook says that one will come
        let timed = timed
            && !(self.caller.client == Some("Claude Code")
                && crate::task_hooks::installed(crate::task_hooks::Agent::ClaudeCode, ""));
        let mut queue = locked(&self.requests.queue);
        let items = queue
            .items
            .iter_mut()
            .filter(|i| i.session == session && i.outcome.is_none())
            .map(|i| {
                i.shown = true;
                DialogItem {
                    id: i.id,
                    kind: i.target.kind,
                    title: i.target.title.clone(),
                    detail: i.target.detail.clone(),
                    open: i.target.reach == Reach::Open,
                    warning: i.target.warning.clone(),
                    note: i.target.note.clone(),
                    fresh: i.fresh,
                }
            })
            .collect();
        AccessDialog {
            requester: self.caller.client.map(str::to_owned),
            mode,
            timed,
            items,
        }
    }

    /// Shows one dialog with the session's open requests and applies the answer.
    fn present(&self) {
        let session = self.caller.session;
        std::thread::sleep(COLLECT);
        let _dialog = locked(self.dialog);
        // another assistant's dialog was open meanwhile: its tunnel may be up, or the user blocked the connection
        self.settle();
        // open first: from here on every new request either is in this view or updates the dialog
        locked(&self.requests.queue).open.insert(session);
        let view = self.dialog_view();
        let answer = (!view.items.is_empty()).then(|| self.approver.ask_access(session, &view));
        locked(&self.requests.queue).open.remove(&session);
        let Some(answer) = answer else { return };
        self.apply(&answer);
    }

    /// Decides what no longer needs the user.
    fn settle(&self) {
        let open: Vec<(u64, Target)> = locked(&self.requests.queue)
            .items
            .iter()
            .filter(|i| i.session == self.caller.session && i.outcome.is_none())
            .map(|i| (i.id, i.target.clone()))
            .collect();
        for (id, mut target) in open {
            if let Some(Resource::Tunnel(key)) = &target.resource {
                target.reach = if self.app.is_active(key) {
                    Reach::Open
                } else {
                    Reach::Closed
                };
            }
            let outcome = match self.check(&target) {
                Check::Allowed(scope) => Some(Ok(scope)),
                Check::Denied(denied) => Some(Err(denied)),
                Check::Ask => None,
            };
            let mut queue = locked(&self.requests.queue);
            if let Some(item) = queue.items.iter_mut().find(|i| i.id == id) {
                item.outcome = item.outcome.or(outcome);
                item.target = target;
            }
        }
    }

    /// The answer counts for the rows it names; without rows (window closed) everything that was shown is refused.
    fn apply(&self, answer: &AccessAnswer) {
        let session = self.caller.session;
        let now = molecp_platform::time::unix_now();
        let general = self.app.settings().ai_ask_mode;
        let mode = answer.mode.unwrap_or(general);
        let mut blocked = Vec::new();
        {
            let mut queue = locked(&self.requests.queue);
            let mut ledger = locked(&self.requests.ledger);
            for item in queue
                .items
                .iter_mut()
                .filter(|i| i.session == session && i.shown && i.outcome.is_none())
            {
                let refusal = match &answer.items {
                    None => Some(Refusal::Once),
                    Some(list) => match list.iter().find(|d| d.id == item.id) {
                        None => continue, // arrived after the click
                        Some(d) if d.allow => None,
                        Some(d) => Some(d.refusal.unwrap_or(Refusal::Once)),
                    },
                };
                item.outcome = Some(match refusal {
                    None => Ok(ledger.allow(session, item.client.as_deref(), &item.target, mode, now)),
                    Some(Refusal::Never) => {
                        blocked.push(item.target.connection.clone());
                        Err(Denied::Blocked)
                    }
                    Some(refusal) => {
                        ledger.refuse(session, &item.target, refusal, now);
                        Err(if refusal == Refusal::Session {
                            Denied::Session
                        } else {
                            Denied::Now
                        })
                    }
                });
            }
        }
        if !blocked.is_empty() {
            block(self.app, &blocked, now);
        }
        self.requests.decided.notify_all();
        self.requests.changed();
    }
}

/// Blocks connections (names) for every AI assistant on this computer.
pub fn block(app: &dyn TunnelInfo, connections: &[String], now: i64) {
    let catalog = app.servers();
    app.update_settings(&mut |s| {
        for name in connections {
            s.ai_blocked.entry(catalog.connection_id(name)).or_insert(now);
        }
    });
}
