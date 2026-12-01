//! Rule tests of the responder with a scripted presenter and an in-memory store (no socket, no OS prompts).
//! End-to-end tests with the real helper binary live in `crates/askpass/tests/`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::presenter::{Presenter, SecretAnswer, SecretPrompt, TouchNotice};
use crate::{Auth, AuthOptions, AuthSettings, UnlockMethod};
use molecp_core::models::ServerEntry;
use molecp_platform::secrets::{MemoryStore, SecretStore, StoreError, StoreRead};
use molecp_ssh::askpass::{
    Answer, Kind, NOTE_FOREIGN_PEER, PIN_REJECTED, PIN_SUSPICIOUS, SAVED_PASSWORD_REJECTED, WRONG_PASSWORD,
};
use molecp_ssh::secrets::{Secret, StoredSecret};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};

const PIN: &str = "Enter PIN for ED25519-SK key /Users/u/.ssh/id_ed25519_sk: ";
const PIN_ACCOUNT: &str = PIN;
const WRONG_PIN_LINE: &str = "sign_and_send_pubkey: signing failed for ED25519-SK \"/Users/u/.ssh/id_ed25519_sk\": incorrect passphrase supplied";

#[derive(Debug)]
pub(crate) struct Shared(pub Arc<MemoryStore>);

impl SecretStore for Shared {
    fn read(&self) -> Result<StoreRead, StoreError> {
        self.0.read()
    }
    fn write(&self, data: &[u8]) -> Result<(), StoreError> {
        self.0.write(data)
    }
    fn delete_all(&self) -> Result<(), StoreError> {
        self.0.delete_all()
    }
    fn delete_item(&self) -> Result<(), StoreError> {
        self.0.delete_item()
    }
    fn exists(&self) -> bool {
        self.0.exists()
    }
}

#[derive(Default)]
struct Script {
    answers: Mutex<VecDeque<SecretAnswer>>,
    asked: Mutex<Vec<SecretPrompt>>,
    host_keys: Mutex<Vec<String>>,
    unlocks: Mutex<usize>,
    unlock_answer: bool,
}

impl Script {
    fn answer(&self, answer: SecretAnswer) {
        self.answers.lock().unwrap().push_back(answer);
    }
    fn enter(&self, value: &str, remember: bool) {
        self.answer(SecretAnswer::Entered {
            value: Secret::new(value.to_owned()),
            remember,
        });
    }
    fn asked(&self) -> Vec<SecretPrompt> {
        self.asked.lock().unwrap().clone()
    }
    fn unlocks(&self) -> usize {
        *self.unlocks.lock().unwrap()
    }
}

impl Presenter for Script {
    fn ask_secret(&self, prompt: &SecretPrompt) -> SecretAnswer {
        self.asked.lock().unwrap().push(prompt.clone());
        self.answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(SecretAnswer::Cancelled)
    }
    fn confirm(&self, _text: &str) -> bool {
        true
    }
    fn confirm_host_key(&self, text: &str) -> bool {
        self.host_keys.lock().unwrap().push(text.to_owned());
        true
    }
    fn host_key_mismatch(&self, text: &str) {
        self.host_keys.lock().unwrap().push(format!("MISMATCH {text}"));
    }
    fn touch_notice_changed(&self, _notices: &[TouchNotice]) {}
    fn ask_unlock(&self, _reason: &str) -> bool {
        *self.unlocks.lock().unwrap() += 1;
        self.unlock_answer
    }
}

fn setup(data: Option<&str>) -> (Arc<Auth>, Arc<Script>, Arc<MemoryStore>) {
    let store = Arc::new(data.map_or_else(MemoryStore::default, MemoryStore::with_data));
    let script = Arc::new(Script {
        unlock_answer: true,
        ..Script::default()
    });
    let auth = Auth::new(
        AuthOptions {
            helper: PathBuf::from("/nonexistent/molecp-askpass"),
            socket_path: PathBuf::from("/nonexistent/sock"),
            ssh_keygen: PathBuf::from("/nonexistent/ssh-keygen"),
            settings: AuthSettings::default(),
            unlock: UnlockMethod::PresenterOnly,
        },
        Box::new(Shared(store.clone())),
        script.clone(),
    );
    (auth, script, store)
}

/// A live process standing in for the asking ssh (the PIN rules check whether it still exists).
fn ssh() -> (Child, i32) {
    let child = Command::new("sleep").arg("30").spawn().unwrap();
    let pid = i32::try_from(child.id()).unwrap();
    (child, pid)
}

fn value(answer: &Answer) -> Option<&str> {
    match answer {
        Answer::Ok(Some(v)) => Some(v.expose()),
        _ => None,
    }
}

fn stop(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn pin_asked_once_and_remembered() {
    let (auth, script, store) = setup(None);
    let (first, a) = ssh();
    let (second, b) = ssh();
    script.enter("1234", true);
    let answer = auth.respond(Kind::Passphrase, PIN, a, true);
    assert_eq!(value(&answer), Some("1234"));
    let prompt = &script.asked()[0];
    assert!(prompt.is_pin && prompt.remember == Some(true) && prompt.title == "Security key PIN");
    assert!(store.data().unwrap().contains("1234"), "remembered in the store");
    // next login: the saved PIN is tried automatically (one attempt), no dialog
    let answer = auth.respond(Kind::Passphrase, PIN, b, true);
    assert_eq!(value(&answer), Some("1234"));
    assert_eq!(script.asked().len(), 1);
    auth.note_output(
        "debug1: x\nAuthenticated to host ([1.2.3.4]:22) using \"publickey\".",
        Some(b),
    );
    let answer = auth.respond(Kind::Passphrase, PIN, b, true);
    assert_eq!(value(&answer), Some("1234"));
    assert_eq!(script.asked().len(), 1, "proven PIN answered from the session");
    stop(first);
    stop(second);
}

#[test]
fn rejected_pin_is_removed_and_asked_with_note() {
    let data = format!(r#"{{"{PIN_ACCOUNT}":"1111"}}"#);
    let (auth, script, store) = setup(Some(&data));
    let (first, a) = ssh();
    let answer = auth.respond(Kind::Passphrase, PIN, a, true);
    assert_eq!(value(&answer), Some("1111"), "automatic attempt");
    assert_eq!(script.unlocks(), 1, "one unlock prompt");
    auth.note_output(WRONG_PIN_LINE, Some(a));
    assert!(store.data().is_none(), "rejected value removed from the store");
    script.enter("2222", false);
    let answer = auth.respond(Kind::Passphrase, PIN, a, true);
    assert_eq!(value(&answer), Some("2222"));
    let prompt = script.asked().pop().unwrap();
    assert_eq!(prompt.note, Some(PIN_REJECTED));
    assert!(!prompt.prefilled, "rejected PIN is not pre-filled");
    stop(first);
}

#[test]
fn proven_pin_is_kept_when_rejected() {
    let data = format!(r#"{{"{PIN_ACCOUNT}":"1111"}}"#);
    let (auth, script, store) = setup(Some(&data));
    let (first, a) = ssh();
    auth.respond(Kind::Passphrase, PIN, a, true);
    auth.note_output("Authenticated to h", Some(a));
    auth.note_output(WRONG_PIN_LINE, Some(a));
    assert!(
        store.data().unwrap().contains("1111"),
        "a proven PIN stays saved (ADR 0014)"
    );
    script.answer(SecretAnswer::KeepPrefilled { remember: true });
    let answer = auth.respond(Kind::Passphrase, PIN, a, true);
    assert_eq!(value(&answer), Some("1111"), "confirming the pre-filled value");
    let prompt = script.asked().pop().unwrap();
    assert_eq!(prompt.note, Some(PIN_SUSPICIOUS));
    assert!(prompt.prefilled);
    stop(first);
}

#[test]
fn cancelled_dialog_keeps_the_pin() {
    let data = format!(r#"{{"{PIN_ACCOUNT}":"1111"}}"#);
    let (auth, script, store) = setup(Some(&data));
    let (first, a) = ssh();
    // automatic attempt is open for `a`; its next request needs a dialog, which the user cancels
    assert_eq!(value(&auth.respond(Kind::Passphrase, PIN, a, true)), Some("1111"));
    let answer = auth.coordinator.run(&auth.cache, Kind::Passphrase, a, PIN, || {
        auth.respond(Kind::Passphrase, PIN, a, true)
    });
    assert_eq!(answer, Answer::Cancel);
    assert_eq!(script.asked().len(), 1);
    assert!(auth.login_was_cancelled(a));
    // ssh then tries an empty PIN → "incorrect passphrase" – not a wrong PIN
    auth.note_output(WRONG_PIN_LINE, Some(a));
    assert!(
        store.data().unwrap().contains("1111"),
        "PIN kept after a cancelled dialog"
    );
    stop(first);
}

#[test]
fn password_sent_at_most_once_per_process() {
    let (auth, script, store) = setup(Some(r#"{"password u@h":"old"}"#));
    let (first, a) = ssh();
    let (second, b) = ssh();
    let prompt = "u@h's password: ";
    assert_eq!(value(&auth.respond(Kind::Password, prompt, a, true)), Some("old"));
    assert!(script.asked().is_empty(), "saved password sent without dialog");
    // the same ssh asks again → rejected: removed, asked with a note
    script.enter("new", true);
    assert_eq!(value(&auth.respond(Kind::Password, prompt, a, true)), Some("new"));
    let asked = script.asked().pop().unwrap();
    assert_eq!(asked.note, Some(SAVED_PASSWORD_REJECTED));
    assert!(!asked.prefilled);
    assert_eq!(store.data().unwrap(), r#"{"password u@h":"new"}"#);
    // another ssh process gets the new value once
    assert_eq!(
        value(&auth.respond(Kind::Password, "(u@h) Password: ", b, true)),
        Some("new")
    );
    script.enter("x", false);
    auth.respond(Kind::Password, prompt, b, true);
    assert_eq!(script.asked().pop().unwrap().note, Some(SAVED_PASSWORD_REJECTED));
    assert!(
        store.data().is_none(),
        "rejected saved value removed, 'x' not remembered"
    );
    script.enter("y", false);
    auth.respond(Kind::Password, prompt, b, true);
    assert_eq!(
        script.asked().pop().unwrap().note,
        Some(WRONG_PASSWORD),
        "typed value rejected"
    );
    stop(first);
    stop(second);
}

#[test]
fn one_time_codes_are_never_saved() {
    let (auth, script, store) = setup(None);
    let (first, a) = ssh();
    script.enter(" 123456 ", true);
    let answer = auth.respond(Kind::Code, "(u@h) Verification code: ", a, true);
    assert_eq!(value(&answer), Some("123456"));
    let prompt = script.asked().pop().unwrap();
    assert_eq!((prompt.kind, prompt.remember), (Kind::Code, None));
    assert!(prompt.message().ends_with("One-time codes are never saved."));
    assert_eq!(store.writes(), 0);
    assert!(auth.session_accounts().is_empty());
    script.enter("654321", false);
    auth.respond(Kind::Code, "(u@h) Verification code: ", a, true);
    assert_eq!(script.asked().len(), 2, "asked every time");
    stop(first);
}

/// ADR 0046: a server's keyboard-interactive prompt that imitates ssh's PIN prompt never gets the saved PIN – even
/// when it arrives as a passphrase request – and is asked like a one-time code (nothing cached or saved).
#[test]
fn server_prompt_never_gets_a_saved_pin() {
    let (auth, script, store) = setup(Some(&format!(r#"{{"{PIN_ACCOUNT}":"1111"}}"#)));
    let (first, a) = ssh();
    let spoofed = format!("(u@evil.example.com) {PIN}");
    let answer = auth.respond(Kind::Passphrase, &spoofed, a, true);
    assert_eq!(value(&answer), None, "nothing sent without the user");
    let prompt = script.asked().pop().unwrap();
    assert_eq!(
        (prompt.kind, prompt.remember, prompt.prefilled),
        (Kind::Code, None, false)
    );
    // the real prompt still gets the saved PIN automatically
    assert_eq!(value(&auth.respond(Kind::Passphrase, PIN, a, true)), Some("1111"));
    assert_eq!(store.writes(), 0);
    stop(first);
}

#[test]
fn foreign_peer_gets_dialog_without_saved_values() {
    let (auth, script, store) = setup(Some(r#"{"password u@h":"old"}"#));
    let (first, a) = ssh();
    script.enter("typed", true);
    let answer = auth.respond(Kind::Password, "u@h's password: ", a, false);
    assert_eq!(value(&answer), Some("typed"));
    let prompt = script.asked().pop().unwrap();
    assert_eq!(
        (prompt.note, prompt.remember, prompt.prefilled),
        (Some(NOTE_FOREIGN_PEER), None, false)
    );
    assert_eq!((store.reads(), store.writes()), (0, 0), "store untouched");
    assert!(auth.session_accounts().is_empty(), "nothing cached");
    stop(first);
}

#[test]
fn host_keys_pinned_and_unpinned() {
    let (auth, script, _) = setup(None);
    let server = ServerEntry {
        id: "s".to_owned(),
        names: vec!["s".to_owned()],
        host: "pinned.example".to_owned(),
        host_keys: vec!["SHA256:abc".to_owned()],
        ..ServerEntry::default()
    };
    auth.update_servers(&[server]);
    let prompt = |host: &str, fp: &str| {
        format!(
            "The authenticity of host '{host} (1.2.3.4)' can't be established.\nED25519 key fingerprint is {fp}.\n\
             Are you sure you want to continue connecting (yes/no/[fingerprint])? "
        )
    };
    assert_eq!(
        value(&auth.respond(Kind::HostKey, &prompt("pinned.example", "SHA256:abc"), 1, true)),
        Some("yes")
    );
    assert!(script.host_keys.lock().unwrap().is_empty(), "match: no dialog");
    assert_eq!(
        value(&auth.respond(Kind::HostKey, &prompt("pinned.example", "SHA256:evil"), 1, true)),
        Some("no")
    );
    assert_eq!(
        value(&auth.respond(Kind::HostKey, &prompt("other.example", "SHA256:x"), 1, true)),
        Some("yes")
    );
    let shown = script.host_keys.lock().unwrap().clone();
    assert!(shown[0].starts_with("MISMATCH The host key of pinned.example"));
    assert!(!shown[1].contains("(yes/no/[fingerprint])"));
}

#[test]
fn timeout_lock_and_stored_secret() {
    let (auth, script, _) = setup(Some(r#"{"database A":"dbpw","password u@h":"pw"}"#));
    assert_eq!(
        auth.stored_secret("database A", false),
        StoredSecret::Locked,
        "never prompts on its own"
    );
    assert_eq!(script.unlocks(), 0);
    assert_eq!(
        auth.stored_secret("database A", true),
        StoredSecret::Found(Secret::new("dbpw".to_owned()))
    );
    assert_eq!(script.unlocks(), 1);
    assert_eq!(auth.stored_secret("database B", true), StoredSecret::NotSaved);
    assert_eq!(script.unlocks(), 1, "one prompt per unlock");
    let (first, a) = ssh();
    assert_eq!(
        value(&auth.respond(Kind::Password, "u@h's password: ", a, true)),
        Some("pw")
    );
    assert_eq!(script.unlocks(), 1);
    auth.lock_now();
    assert!(!auth.is_unlocked() && auth.session_accounts().is_empty());
    assert_eq!(auth.stored_secret("database A", false), StoredSecret::Locked);
    let (second, b) = ssh();
    auth.respond(Kind::Password, "u@h's password: ", b, true);
    assert_eq!(script.unlocks(), 2, "after the lock the unlock prompt comes again");
    stop(first);
    stop(second);
}

#[test]
fn unlock_refused_means_dialog() {
    let store = Arc::new(MemoryStore::with_data(r#"{"password u@h":"pw"}"#));
    let script = Arc::new(Script::default()); // unlock_answer false
    let auth = Auth::new(
        AuthOptions {
            helper: PathBuf::from("/x"),
            socket_path: PathBuf::from("/x"),
            ssh_keygen: PathBuf::from("/x"),
            settings: AuthSettings::default(),
            unlock: UnlockMethod::PresenterOnly,
        },
        Box::new(Shared(store.clone())),
        script.clone(),
    );
    let (first, a) = ssh();
    script.enter("typed", false);
    assert_eq!(
        value(&auth.respond(Kind::Password, "u@h's password: ", a, true)),
        Some("typed")
    );
    let prompt = script.asked().pop().unwrap();
    assert!(!prompt.prefilled, "locked values are not offered");
    assert_eq!(
        store.data().unwrap(),
        r#"{"password u@h":"pw"}"#,
        "saved value untouched (it was never unlocked)"
    );
    stop(first);
}

#[test]
fn child_environment() {
    let (auth, _, _) = setup(None);
    let env = auth.child_env();
    let names: Vec<&str> = env.set.iter().map(|(n, _)| *n).collect();
    assert_eq!(
        names,
        [
            "SSH_ASKPASS",
            "SSH_ASKPASS_REQUIRE",
            "MOLECP_ASKPASS",
            "MOLECP_ASKPASS_SOCKET"
        ]
    );
    assert_eq!(env.remove, ["MOLECP_ASKPASS_VALUE"]);
}
