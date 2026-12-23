//! Dialog windows for the askpass server (`molecp_auth::Presenter`) and other engine questions (MCP approval).
//! A request opens a small window at `#/dialog/<id>`, the server thread blocks until the UI answers via
//! `dialog_answer` (or the window is closed = cancel). Saved secrets never go to the web view: a pre-filled value is
//! only announced (`prefilled`), the UI answers `keep` (25-rust.md → Tauri rules).
//! Dialogs that pop up unasked: on all Spaces, always on top, no Return/Escape on decisions (handled in the view).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError, Weak};

use molecp_auth::Auth;
use molecp_auth::{Presenter, SecretAnswer, SecretPrompt, TouchNotice, UnlockAnswer, UnlockPrompt};
use molecp_catalog::ai_access::{AskMode, Decision};
use molecp_engine::events::Event;
use molecp_ssh::askpass::Kind;
use molecp_ssh::secrets::Secret;
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter as _, Manager as _, WebviewUrl, WebviewWindowBuilder};

/// Answer from the web view (`DialogAnswer` in ui/src/lib/api.ts).
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Answer {
    Secret {
        value: String,
        remember: bool,
    },
    Keep {
        remember: bool,
    },
    Code {
        value: String,
    },
    Accept,
    Reject,
    Cancel,
    Allow,
    Deny,
    /// SFTP "replace?" question: replace / skip / replaceAll / cancel
    Overwrite {
        decision: String,
    },
    /// One of several choices (file summaries: `always` / `session` / `never`, ADR 0037).
    Choice {
        value: String,
    },
    /// A configuration change proposed by an AI assistant (ADR 0065): `apply` / `decline` / `declineAll` / `editor`,
    /// the optional note for the assistant and the dialog's checkbox.
    Proposal {
        decision: String,
        note: Option<String>,
        option: bool,
    },
    /// Requests of an AI assistant (ADR 0076): one decision per row the dialog showed, and "From now on".
    Access {
        mode: Option<AskMode>,
        items: Vec<Decision>,
    },
    Ok,
}

struct Pending {
    dialog: Value,
    reply: Sender<Answer>,
}

/// The request dialog of an assistant session.
#[derive(Debug, Default)]
struct AccessSlot {
    id: Option<u64>,
    early: Option<Value>,
}

/// Every request of `dialog` is in `early` too – not one left over from an earlier dialog.
fn holds_all(early: &Value, dialog: &Value) -> bool {
    let ids = |d: &Value| -> Vec<Value> {
        d["items"]
            .as_array()
            .map(|list| list.iter().map(|i| i["id"].clone()).collect())
            .unwrap_or_default()
    };
    let early = ids(early);
    ids(dialog).iter().all(|id| early.contains(id))
}

fn rows(dialog: &Value) -> usize {
    dialog["items"].as_array().map_or(0, Vec::len)
}

/// Open dialogs by id.
pub struct Dialogs {
    app: AppHandle,
    next: AtomicU64,
    pending: Mutex<HashMap<u64, Pending>>,
    /// Open request dialogs: assistant session → dialog id (ADR 0076).
    access: Mutex<HashMap<u64, AccessSlot>>,
    /// The touch notice window currently shown (id, ssh pid).
    touch: Mutex<Option<(u64, i32)>>,
    /// Set after `Auth` is created (it needs the presenter first) – for "Cancel" in the touch notice.
    auth: OnceLock<Weak<Auth>>,
    /// A connection an AI assistant proposed and the user chose to open in the editor (ADR 0065) – taken once by
    /// the Connections page (`connections_proposal_take`). Only the newest one is kept.
    proposal_draft: Mutex<Option<String>>,
}

impl std::fmt::Debug for Dialogs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dialogs").finish_non_exhaustive()
    }
}

impl Dialogs {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            next: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            access: Mutex::new(HashMap::new()),
            touch: Mutex::new(None),
            auth: OnceLock::new(),
            proposal_draft: Mutex::new(None),
        }
    }

    pub fn set_auth(&self, auth: Weak<Auth>) {
        let _ = self.auth.set(auth);
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Pending>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Registers a dialog, opens its window and returns the channel the answer arrives on.
    fn open(&self, dialog: Value, focus: bool) -> (u64, Receiver<Answer>) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        (id, self.open_as(id, dialog, focus))
    }

    fn open_as(&self, id: u64, mut dialog: Value, focus: bool) -> Receiver<Answer> {
        dialog["id"] = json!(id);
        // a proposed configuration change shows a diff – wider than the questions (DialogView's WIDTH per kind)
        let width = match dialog["kind"].as_str() {
            Some("configChange") => 560.0,
            Some("accessRequests") => 500.0,
            _ => 440.0,
        };
        let (reply, answer) = channel();
        self.pending().insert(id, Pending { dialog, reply });
        let label = format!("dialog-{id}");
        let url = WebviewUrl::App(format!("index.html#/dialog/{id}").into());
        let built = WebviewWindowBuilder::new(&self.app, &label, url)
            .title("MoleCP")
            .inner_size(width, 230.0)
            .resizable(false)
            .minimizable(false)
            .maximizable(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .focused(focus)
            .center()
            .build();
        if let Err(e) = built {
            eprintln!("dialog window could not open: {e}");
            self.finish(id, Answer::Cancel);
        }
        let _ = self.app.emit("engine", Event::Dialog { id });
        answer
    }

    /// Blocks the calling (server) thread until answered; a closed window counts as cancel.
    fn ask(&self, dialog: Value) -> Answer {
        let (_, answer) = self.open(dialog, true);
        answer.recv().unwrap_or(Answer::Cancel)
    }

    /// The requests of one assistant session; [`Self::update_access`] adds to it while it is open.
    pub fn ask_access(&self, session: u64, mut dialog: Value) -> Answer {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        {
            let mut access = self.access();
            let slot = access.entry(session).or_default();
            // a request that joined before the window was registered – building it takes a moment
            if let Some(early) = slot.early.take()
                && holds_all(&early, &dialog)
            {
                dialog = early;
            }
            slot.id = Some(id);
        }
        let answer = self.open_as(id, dialog, true).recv().unwrap_or(Answer::Cancel);
        self.access().remove(&session);
        answer
    }

    fn access(&self) -> std::sync::MutexGuard<'_, HashMap<u64, AccessSlot>> {
        self.access.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// More requests joined the open dialog: the window asks for it again (`dialog_get`).
    pub fn update_access(&self, session: u64, mut dialog: Value) {
        let id = {
            let mut access = self.access();
            let slot = access.entry(session).or_default();
            let registered = slot.id.filter(|id| self.pending().contains_key(id));
            let Some(id) = registered else {
                slot.early = Some(dialog);
                return;
            };
            id
        };
        dialog["id"] = json!(id);
        if let Some(p) = self.pending().get_mut(&id)
            && rows(&dialog) >= rows(&p.dialog)
        {
            p.dialog = dialog;
        }
        let _ = self.app.emit("engine", json!({ "kind": "dialogChanged", "id": id }));
    }

    /// The assistant is gone.
    pub fn withdraw_access(&self, session: u64) {
        let id = self.access().get(&session).and_then(|slot| slot.id);
        if let Some(id) = id {
            self.finish(id, Answer::Cancel);
        }
    }

    /// `ask` with a deadline: `None` = not answered in time – the window closes (proposals expire after 10 minutes,
    /// ADR 0065).
    pub fn ask_until(&self, dialog: Value, timeout: std::time::Duration) -> Option<Answer> {
        let (id, answer) = self.open(dialog, true);
        match answer.recv_timeout(timeout) {
            Ok(answer) => Some(answer),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                self.finish(id, Answer::Cancel);
                None
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Some(Answer::Cancel),
        }
    }

    /// "Open in Editor…" of a proposed connection: kept for the Connections page, the main window opens on it.
    pub fn open_proposal_in_editor(&self, block: &str) {
        *self.proposal_draft.lock().unwrap_or_else(PoisonError::into_inner) = Some(block.to_owned());
        crate::commands::open_main(&self.app, Some("connections"), None);
        let _ = self.app.emit("engine", json!({ "kind": "connectionsProposal" }));
    }

    /// The proposed connection waiting for the editor (taken once).
    pub fn take_proposal_draft(&self) -> Option<String> {
        self.proposal_draft
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// `dialog_get`: the dialog for the window, `None` = answered/expired (the window closes itself).
    pub fn get(&self, id: u64) -> Option<Value> {
        self.pending().get(&id).map(|p| p.dialog.clone())
    }

    /// `dialog_answer` (and window closed → cancel).
    pub fn finish(&self, id: u64, answer: Answer) {
        let touch = *self.touch.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((touch_id, pid)) = touch
            && touch_id == id
        {
            if matches!(answer, Answer::Cancel)
                && let Some(auth) = self.auth.get().and_then(Weak::upgrade)
            {
                auth.cancel_touch(pid);
            }
            *self.touch.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        if let Some(p) = self.pending().remove(&id) {
            let _ = p.reply.send(answer);
        }
        if let Some(w) = self.app.get_webview_window(&format!("dialog-{id}")) {
            let _ = w.close();
        }
    }

    /// Confirm-style dialog for the engine (MCP approval etc.): true = allowed.
    /// Opens a URL in the system browser (OAuth login of a remote MCP server asked for by an AI assistant).
    pub fn open_url(&self, url: &str) -> Result<(), String> {
        use tauri_plugin_opener::OpenerExt as _;
        self.app
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|e| format!("Could not open the browser: {e}"))
    }

    pub fn ask_value(&self, dialog: Value) -> bool {
        matches!(self.ask(dialog), Answer::Allow | Answer::Accept | Answer::Ok)
    }

    /// A dialog with several choices: the chosen value, `None` = closed / cancelled / "Not now".
    pub fn ask_choice(&self, dialog: Value) -> Option<String> {
        match self.ask(dialog) {
            Answer::Choice { value } => Some(value),
            Answer::Allow => Some("allow".into()),
            _ => None,
        }
    }
}

impl Presenter for Dialogs {
    fn ask_secret(&self, prompt: &SecretPrompt) -> SecretAnswer {
        let headline = prompt.headline.clone();
        let dialog = if prompt.kind == Kind::Code {
            json!({ "kind": "code", "title": prompt.title, "headline": headline, "message": prompt.message() })
        } else {
            let secret_kind = match (prompt.kind, prompt.is_pin) {
                (Kind::Password, _) => "password",
                (_, true) => "pin",
                _ => "passphrase",
            };
            // The headline is shown separately; the message without it.
            let mut message = String::new();
            if let Some(note) = prompt.note {
                message.push_str(note);
                message.push_str("\n\n");
            }
            message.push_str(&prompt.prompt);
            json!({
                "kind": "secret", "secretKind": secret_kind, "title": prompt.title, "headline": headline,
                "message": message, "canRemember": prompt.remember.is_some(), "prefilled": prompt.prefilled,
            })
        };
        match (prompt.kind, self.ask(dialog)) {
            // one-time codes are never saved (ADR 0024)
            (Kind::Code, Answer::Code { value } | Answer::Secret { value, .. }) => SecretAnswer::Entered {
                value: Secret::new(value),
                remember: false,
            },
            (_, Answer::Secret { value, remember }) => SecretAnswer::Entered {
                value: Secret::new(value),
                remember: remember && prompt.remember.is_some(),
            },
            (_, Answer::Keep { remember }) if prompt.prefilled => SecretAnswer::KeepPrefilled {
                remember: remember && prompt.remember.is_some(),
            },
            _ => SecretAnswer::Cancelled,
        }
    }

    fn confirm(&self, text: &str) -> bool {
        matches!(
            self.ask(json!({ "kind": "confirm", "message": text })),
            Answer::Accept | Answer::Allow | Answer::Ok
        )
    }

    fn confirm_host_key(&self, text: &str) -> bool {
        let fingerprint = molecp_ssh::host_keys::first_fingerprint(text);
        let host = molecp_ssh::host_keys::host_in_prompt(text).unwrap_or_default();
        matches!(
            self.ask(json!({ "kind": "hostKey", "host": host, "message": text, "fingerprint": fingerprint })),
            Answer::Accept
        )
    }

    fn host_key_mismatch(&self, text: &str) {
        let fingerprint = molecp_ssh::host_keys::first_fingerprint(text);
        let host = molecp_ssh::host_keys::host_in_prompt(text).unwrap_or_default();
        let _ = self.ask(json!({
            "kind": "hostKeyMismatch", "host": host, "fingerprint": fingerprint, "expected": Vec::<String>::new(),
            "message": text,
        }));
    }

    fn touch_notice_changed(&self, notices: &[TouchNotice]) {
        let current = notices.first().cloned();
        let text = current.as_ref().map(|n| n.headline.clone()).unwrap_or_default();
        let _ = self.app.emit(
            "engine",
            Event::Touch {
                active: current.is_some(),
                text,
            },
        );
        let shown = *self.touch.lock().unwrap_or_else(PoisonError::into_inner);
        match (shown, current) {
            (Some((_, pid)), Some(n)) if pid == n.pid => {}
            (shown, next) => {
                if let Some((id, _)) = shown {
                    // ended by ssh (touched or gone) – not a cancel
                    *self.touch.lock().unwrap_or_else(PoisonError::into_inner) = None;
                    self.finish(id, Answer::Ok);
                }
                if let Some(n) = next {
                    let (id, _answer) = self.open(
                        json!({ "kind": "touch", "headline": n.headline, "text": n.prompt }),
                        false, // the user touches the key, no typing – don't steal focus
                    );
                    *self.touch.lock().unwrap_or_else(PoisonError::into_inner) = Some((id, n.pid));
                }
            }
        }
    }

    /// Linux has no Touch ID: one question built from the reason ("unlock the saved SSH passwords, …" → "Unlock the
    /// saved SSH passwords, …?") – the reason under a fixed question said the same thing twice.
    fn ask_unlock(&self, reason: &str) -> bool {
        let mut chars = reason.trim().chars();
        let question = chars.next().map_or_else(
            || "Unlock your saved passwords, passphrases and PINs?".to_owned(),
            |first| {
                format!(
                    "{}{}?",
                    first.to_uppercase(),
                    chars.as_str().trim_end_matches(['.', '?'])
                )
            },
        );
        matches!(
            self.ask(json!({ "kind": "confirm", "message": question, "icon": "app" })),
            Answer::Accept | Answer::Allow | Answer::Ok
        )
    }

    /// The unlock password (ADR 0059): a read-only account field + password field, so password managers can fill
    /// it in. The typed value goes to Rust once and never back.
    fn ask_unlock_password(&self, prompt: &UnlockPrompt) -> UnlockAnswer {
        let dialog = json!({
            "kind": "unlockPassword", "context": prompt.context, "wrong": prompt.wrong,
            "keychain": prompt.keychain, "confirmOnly": prompt.confirm_only,
        });
        match self.ask(dialog) {
            Answer::Secret { value, .. } if !value.is_empty() => UnlockAnswer::Password(Secret::new(value)),
            Answer::Choice { value } if value == "keychain" && prompt.keychain => UnlockAnswer::UseKeychain,
            Answer::Choice { value } if value == "without" => UnlockAnswer::ContinueWithout,
            _ => UnlockAnswer::Cancelled,
        }
    }

    /// Touch ID / Mac password: the window that had the focus gets it back afterwards (focus.rs).
    fn system_prompt(&self, run: &mut dyn FnMut()) {
        crate::focus::keep(&self.app, run);
    }
}

impl molecp_engine::browser::OverwritePrompt for Dialogs {
    fn ask(&self, name: &str, location: &str) -> molecp_engine::browser::OverwriteDecision {
        use molecp_engine::browser::OverwriteDecision as D;
        match Dialogs::ask(self, json!({ "kind": "overwrite", "name": name, "location": location })) {
            Answer::Overwrite { decision } => match decision.as_str() {
                "replace" => D::Replace,
                "replaceAll" => D::ReplaceAll,
                "skip" => D::Skip,
                _ => D::Cancel,
            },
            _ => D::Cancel,
        }
    }
}
