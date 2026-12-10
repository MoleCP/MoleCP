//! What the app's UI must implement for the askpass server. All calls block the calling server thread until the
//! user answered; the coordinator guarantees at most one secret/host-key/confirm dialog at a time (ADR 0004).
//!
//! Dialogs that pop up unasked: on all Spaces / over full-screen apps, and **no Return/Escape shortcut on
//! decisions** (the user is typing elsewhere; Escape interrupts Claude Code) – see `30-ssh-security-keys.md`.

use molecp_ssh::askpass::{CODES_NEVER_SAVED, Kind};
use molecp_ssh::secrets::Secret;

/// A passphrase / PIN / password / one-time code dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretPrompt {
    /// `Passphrase` (key passphrase or security-key PIN), `Password` or `Code` (visible input, never saved).
    pub kind: Kind,
    /// Passphrase request of a security key ("Enter PIN for ED25519-SK key …").
    pub is_pin: bool,
    /// Dialog title ("Security key PIN", "Key passphrase", "Password", "One-time code").
    pub title: &'static str,
    /// Which login asks ("1/2 Jump host X – then Y", "2/2 server (via jump host X)") – ssh's prompts never say.
    pub headline: Option<String>,
    /// Why the dialog is shown (rejected/suspicious PIN, wrong passphrase, saved values not used, …).
    pub note: Option<&'static str>,
    /// ssh's prompt text.
    pub prompt: String,
    /// `Some(default)`: show "Remember in Keychain" (pre-checked); None: no checkbox (codes, foreign logins).
    pub remember: Option<bool>,
    /// A value from this session / the secret store is pre-filled. The UI shows it as "saved" (dots) and answers
    /// [`SecretAnswer::KeepPrefilled`] if the user confirms it unchanged – saved values never go to the UI.
    pub prefilled: bool,
}

impl SecretPrompt {
    /// The dialog text: headline, note, prompt (+ the one-time code hint).
    pub fn message(&self) -> String {
        let mut text = String::new();
        if let Some(headline) = &self.headline {
            text.push_str(headline);
            text.push_str("\n\n");
        }
        if let Some(note) = self.note {
            text.push_str(note);
            text.push_str("\n\n");
        }
        text.push_str(&self.prompt);
        if self.kind == Kind::Code {
            text.push_str("\n\n");
            text.push_str(CODES_NEVER_SAVED);
        }
        text
    }
}

/// Answer of a [`SecretPrompt`] dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretAnswer {
    Entered {
        value: Secret,
        /// "Remember in Keychain" (ignored when the prompt had no checkbox)
        remember: bool,
    },
    /// The pre-filled (saved) value was confirmed unchanged.
    KeepPrefilled {
        remember: bool,
    },
    Cancelled,
}

/// The unlock password dialog (ADR 0059): the saved values are locked with the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockPrompt {
    /// What needs the saved values ("2/2 shop-db (via shop-jump)", "Show your saved entries") – None if unknown.
    pub context: Option<String>,
    /// The previous password did not open the file.
    pub wrong: bool,
    /// "Use Keychain instead" is offered (mode "Keychain or password").
    pub keychain: bool,
    /// After the timeout lock / owner confirmation: the password only proves it's the user (nothing is opened).
    pub confirm_only: bool,
}

/// Answer of an [`UnlockPrompt`] dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnlockAnswer {
    Password(Secret),
    /// Ask the OS store again (Keychain prompt).
    UseKeychain,
    /// Go on without saved values: no unlock dialog opens by itself again in this app run.
    ContinueWithout,
    Cancelled,
}

/// An open "Touch your security key" request (banner in the window, tray attention icon). The UI's "Cancel"
/// calls `Auth::cancel_touch(pid)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TouchNotice {
    /// The asking ssh
    pub pid: i32,
    /// Which login ("1/2 Jump host …") or "Touch your security key"
    pub headline: String,
    /// ssh's text ("Confirm user presence for key ED25519-SK …")
    pub prompt: String,
}

pub trait Presenter: Send + Sync {
    /// Passphrase / PIN / password / one-time code. Codes: visible text field.
    fn ask_secret(&self, prompt: &SecretPrompt) -> SecretAnswer;
    /// `SSH_ASKPASS_PROMPT=confirm` (Yes / No).
    fn confirm(&self, text: &str) -> bool;
    /// "Unknown host key" (warning, Accept / Reject) – only for hosts without a pin.
    fn confirm_host_key(&self, text: &str) -> bool;
    /// Critical "Host key does not match" alert with the only button "Reject".
    fn host_key_mismatch(&self, text: &str);
    /// The open touch requests changed (oldest = smallest pid first).
    fn touch_notice_changed(&self, notices: &[TouchNotice]);
    /// Unlock fallback when the OS has no owner authentication (Linux) – true = unlock the saved values.
    fn ask_unlock(&self, reason: &str) -> bool;
    /// The unlock password (ADR 0059). Default: cancelled (presenters without the dialog never unlock by password).
    fn ask_unlock_password(&self, _prompt: &UnlockPrompt) -> UnlockAnswer {
        UnlockAnswer::Cancelled
    }
    /// Runs an OS prompt the app does not draw itself (owner authentication). The app keeps its window state around
    /// it: macOS hands the focus to the *next* app when a system prompt closes, so an open window ended up behind
    /// the browser and looked closed (seen 2026-11-26). Default: just run it (tests, headless).
    fn system_prompt(&self, run: &mut dyn FnMut()) {
        run();
    }
}
