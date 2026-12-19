//! Secret values, Keychain entry names and the in-memory PIN / passphrase / password state. Reading and writing the
//! secret store, the timeout lock and Touch ID live in the engine / platform crates.

use std::cmp::Ordering;
use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::BuildHasher;
use std::time::{Duration, Instant};

/// A passphrase, PIN, password or one-time code: never printed (`Debug` shows `***`), zeroed on drop (best effort).
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// The value – only to hand it to ssh (stdout of the helper, environment of a child) or the secret store.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
}

/// Result of looking up a secret the app saved itself – "not saved" must not be confused with "locked".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredSecret {
    Found(Secret),
    /// Nothing saved for this account (e.g. a database login without password).
    NotSaved,
    /// Saved values are locked and were not unlocked (automatic update, or Touch ID / Mac password cancelled).
    Locked,
    /// The Keychain item could not be read (macOS access denied or cancelled).
    Unreadable,
}

// MARK: Keychain item and entry names

/// All saved secrets live in ONE generic password item (service / account below, JSON `{account: value}`), so macOS
/// asks at most once per app session for access. Read once, then kept in memory; written only when a value actually
/// changes; never written while unread (saving on top of an unread item would drop all other saved values).
pub const KEYCHAIN_SERVICE: &str = "MoleCP";
pub const KEYCHAIN_ACCOUNT: &str = "secrets";
/// Label of the item when it is created.
pub const KEYCHAIN_ITEM_LABEL: &str = "MoleCP – SSH key passphrases";
/// Entry prefix of server passwords ("password user@host").
pub const PASSWORD_PREFIX: &str = "password ";
/// Entry prefix of database login passwords ("database <uuid>", `DatabaseLogin.accountPrefix`).
pub const DATABASE_PREFIX: &str = "database ";

/// `SSHPaths.expandTilde`: "~/x" → "<home>/x".
pub fn expand_tilde(path: &str, home: &str) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => format!("{home}/{rest}"),
        None => path.to_owned(),
    }
}

/// Path for display: trailing slashes are dropped, then EVERY occurrence of the home folder becomes "~" (not only a
/// leading one – kept as is, the result is only shown).
pub fn tilde_path(path: &str, home: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    let path = if trimmed.is_empty() && !path.is_empty() {
        "/"
    } else {
        trimmed
    };
    if home.is_empty() {
        path.to_owned()
    } else {
        path.replace(home, "~")
    }
}

/// Readable name of an entry: key file passphrase, security-key PIN, server password or database login.
/// `database_title(id)`: title of the database login with that id (the text after "database "; compare UUIDs
/// case-insensitively – stored ids may be upper case), None if it was deleted.
pub fn label(account: &str, home: &str, database_title: impl Fn(&str) -> Option<String>) -> String {
    if let Some(rest) = account.strip_prefix(PASSWORD_PREFIX) {
        return format!("Password – {rest}");
    }
    if let Some(id) = account.strip_prefix(DATABASE_PREFIX) {
        return format!(
            "Database login – {}",
            database_title(id).unwrap_or_else(|| "deleted login".to_owned())
        );
    }
    if let Some(sha) = account.strip_prefix("client-cert ") {
        // a kept Keychain copy of a client certificate (ADR 0070)
        return format!("Client certificate copy – {}", sha.get(..16).unwrap_or(sha));
    }
    if account.contains("PIN") {
        // "Enter PIN for ED25519-SK key /path/id_ed25519_sk: "
        if let Some(index) = account.find(" key ") {
            let path = account[index + " key ".len()..].trim_matches([':', ' ']);
            return format!("Security key PIN – {}", tilde_path(path, home));
        }
        return "Security key PIN".to_owned();
    }
    if account.starts_with('/') || account.starts_with('~') {
        format!("Passphrase – {}", tilde_path(&expand_tilde(account, home), home))
    } else {
        account.to_owned()
    }
}

/// Order of the saved entries in Settings → Logins & Keychain (`localizedStandardCompare` of the labels, approximated:
/// case-insensitive, digit runs compared by value).
pub fn standard_compare(lhs: &str, rhs: &str) -> Ordering {
    let (lhs, rhs) = (lhs.to_lowercase(), rhs.to_lowercase());
    let (mut left, mut right) = (lhs.chars().peekable(), rhs.chars().peekable());
    let digits = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
        let mut run = String::new();
        while let Some(digit) = it.peek().copied().filter(char::is_ascii_digit) {
            run.push(digit);
            it.next();
        }
        run
    };
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(l), Some(r)) if l.is_ascii_digit() && r.is_ascii_digit() => {
                let (left_run, right_run) = (digits(&mut left), digits(&mut right));
                let (left_run, right_run) = (left_run.trim_start_matches('0'), right_run.trim_start_matches('0'));
                let order = left_run
                    .len()
                    .cmp(&right_run.len())
                    .then_with(|| left_run.cmp(right_run));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(l), Some(r)) => {
                if l != r {
                    return l.cmp(&r);
                }
                left.next();
                right.next();
            }
        }
    }
}

// MARK: session cache and PIN rules

/// A value entered or loaded in this app session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub value: Secret,
    /// Passphrase checked against the key file, or PIN that led to a successful connection
    pub verified: bool,
    pub is_pin: bool,
}

#[derive(Debug, Clone)]
struct PendingPin {
    value: Secret,
    account: String,
    pid: i32,
    died_at: Option<Instant>,
}

/// How long a dead process' automatic PIN attempt stays open – its last output may still be on the way.
pub const PENDING_PIN_GRACE: Duration = Duration::from_secs(5);

/// Passphrases and PINs entered in this app session, kept in memory until "Lock" or quit (`PassphraseCache`).
/// Not thread-safe by itself: the engine keeps it behind a mutex.
///
/// PIN rules (ADR 0006, ADR 0014): a saved PIN is sent automatically only while no other automatic attempt is open;
/// success is `Authenticated to …`, failure only a non-debug wrong-PIN line. A rejected value is never sent again
/// and removed from the Keychain ([`SecretCache::forget_pins`] returns it); unclear outcomes stop automatic
/// attempts. A PIN that already logged in in this app run is kept when rejected (key stuck after a drop is far more
/// likely) – automatic attempts stop and the next dialog shows a re-plug hint. No time-based heuristics decide
/// about a rejection.
#[derive(Debug)]
pub struct SecretCache {
    storage: HashMap<String, Entry>,
    /// Hashes (per-process random seed) – values are not kept for these sets.
    hasher: RandomState,
    /// PIN values that led to a successful login in this app run. Survives the timeout lock, so after unlocking via
    /// Touch ID the same PIN from the keychain is sent without another confirmation.
    proven_pins: HashSet<u64>,
    /// Automatic attempt whose outcome is not known yet – no other process gets the PIN meanwhile.
    pending_auto: Option<PendingPin>,
    /// PIN values that failed in this app run – never sent automatically again.
    rejected_pins: HashSet<u64>,
    /// Outcome of an automatic attempt unclear (process ended without success/failure): ask instead.
    auto_blocked: bool,
    rejected_notice: bool,
    suspicious_notice: bool,
    /// Password last sent per account, with the ssh process that got it.
    passwords_sent: HashMap<String, (i32, Secret)>,
}

impl Default for SecretCache {
    fn default() -> Self {
        Self {
            storage: HashMap::new(),
            hasher: RandomState::new(),
            proven_pins: HashSet::new(),
            pending_auto: None,
            rejected_pins: HashSet::new(),
            auto_blocked: false,
            rejected_notice: false,
            suspicious_notice: false,
            passwords_sent: HashMap::new(),
        }
    }
}

/// A PIN value the PIN rules rejected: remove it from the Keychain if the saved value for `account` is still it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedPin {
    pub account: String,
    pub value: Secret,
}

impl SecretCache {
    fn hash(&self, value: &Secret) -> u64 {
        self.hasher.hash_one(value.expose())
    }

    pub fn entry(&self, account: &str) -> Option<&Entry> {
        self.storage.get(account)
    }

    /// Accounts with a cached value for the settings ("PIN" for every PIN entry), sorted.
    pub fn accounts(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .storage
            .keys()
            .map(|k| if k.contains("PIN") { "PIN".to_owned() } else { k.clone() })
            .collect();
        keys.sort();
        keys
    }

    pub fn remember(&mut self, value: Secret, account: &str, verified: bool) {
        self.storage.insert(
            account.to_owned(),
            Entry {
                value,
                verified,
                is_pin: account.contains("PIN"),
            },
        );
    }

    pub fn is_proven_pin(&self, value: &Secret) -> bool {
        self.proven_pins.contains(&self.hash(value))
    }

    /// A PIN that worked before was rejected – shown once in the next PIN dialog.
    pub fn take_suspicious_notice(&mut self) -> bool {
        std::mem::take(&mut self.suspicious_notice)
    }

    /// The saved PIN was rejected and removed – shown once in the next PIN dialog.
    pub fn take_pin_rejected_notice(&mut self) -> bool {
        std::mem::take(&mut self.rejected_notice)
    }

    pub fn may_auto_try_pin(&self, value: &Secret) -> bool {
        self.pending_auto.is_none() && !self.auto_blocked && !self.rejected_pins.contains(&self.hash(value))
    }

    pub fn begin_auto_pin(&mut self, value: Secret, account: &str, pid: i32) {
        self.storage.insert(
            account.to_owned(),
            Entry {
                value: value.clone(),
                verified: false,
                is_pin: true,
            },
        );
        self.pending_auto = Some(PendingPin {
            value,
            account: account.to_owned(),
            pid,
            died_at: None,
        });
    }

    /// A PIN request of `pid` has to wait while another process' automatic attempt is still open. `is_alive(pid)`:
    /// does the process of the open attempt still exist (`kill(pid, 0)`). When it ended, its last output gets
    /// [`PENDING_PIN_GRACE`] to arrive, then the outcome counts as unclear (automatic attempts stop) – this is not a
    /// rejection heuristic: nothing is deleted.
    pub fn must_wait_for_pin(&mut self, pid: i32, now: Instant, is_alive: impl Fn(i32) -> bool) -> bool {
        let Some(pending) = self.pending_auto.as_mut() else {
            return false;
        };
        if pending.pid == pid {
            return false;
        }
        if !is_alive(pending.pid) {
            let died_at = *pending.died_at.get_or_insert(now);
            if now.saturating_duration_since(died_at) > PENDING_PIN_GRACE {
                self.pending_auto = None;
                self.auto_blocked = true;
                return false;
            }
        }
        true
    }

    /// A login succeeded: the PINs used for it are correct.
    pub fn mark_pins_verified(&mut self) {
        let mut proven = Vec::new();
        for entry in self.storage.values_mut().filter(|e| e.is_pin) {
            entry.verified = true;
            proven.push(entry.value.clone());
        }
        if let Some(pending) = self.pending_auto.take() {
            proven.push(pending.value);
        }
        for value in proven {
            let hash = self.hash(&value);
            self.proven_pins.insert(hash);
        }
        self.auto_blocked = false;
    }

    /// A login failed with a PIN error: the unconfirmed PIN is wrong. It is never sent automatically again and
    /// must be removed from the keychain (returned – delete each only if the saved value for its account is still
    /// the same), so it is not tried again after an app restart either.
    pub fn forget_pins(&mut self) -> Vec<RejectedPin> {
        let mut rejected: Vec<RejectedPin> = Vec::new();
        if let Some(pending) = &self.pending_auto {
            rejected.push(RejectedPin {
                account: pending.account.clone(),
                value: pending.value.clone(),
            });
        }
        for (key, entry) in &self.storage {
            if entry.is_pin && !entry.verified {
                rejected.push(RejectedPin {
                    account: key.clone(),
                    value: entry.value.clone(),
                });
            }
        }
        // A PIN that already logged in successfully in this app run is very unlikely to be wrong now (more likely:
        // key blocked/stuck after a connection drop). Keep it in the Keychain, but stop automatic attempts and ask.
        let suspicious = rejected.iter().any(|r| self.is_proven_pin(&r.value));
        rejected.retain(|r| !self.is_proven_pin(&r.value));
        if suspicious || self.storage.values().any(|e| e.is_pin && e.verified) {
            self.auto_blocked = true;
            self.suspicious_notice = true;
        }
        self.storage.retain(|_, e| !e.is_pin);
        self.pending_auto = None;
        self.proven_pins.clear();
        for item in &rejected {
            let hash = self.hash(&item.value);
            self.rejected_pins.insert(hash);
        }
        if !rejected.is_empty() {
            self.rejected_notice = true;
        }
        rejected
    }

    /// "Lock" / timeout: forget all values (proven/rejected PIN hashes stay).
    pub fn forget_all(&mut self) {
        self.storage.clear();
        self.passwords_sent.clear();
    }

    pub fn forget(&mut self, account: &str) {
        self.storage.remove(account);
    }

    /// Server passwords are sent at most once per ssh process: the value this process already got for the account –
    /// asking again means the server rejected it.
    pub fn password_sent(&self, account: &str, pid: i32) -> Option<&Secret> {
        self.passwords_sent
            .get(account)
            .filter(|(p, _)| *p == pid)
            .map(|(_, v)| v)
    }

    pub fn note_password_sent(&mut self, value: Secret, account: &str, pid: i32) {
        self.passwords_sent.insert(account.to_owned(), (pid, value));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const PIN_ACCOUNT: &str = "Enter PIN for ED25519-SK key /Users/u/.ssh/id_ed25519_sk: ";

    fn s(v: &str) -> Secret {
        Secret::new(v.to_owned())
    }

    #[test]
    fn labels() {
        let home = "/Users/u";
        let title = |id: &str| (id == "A-1").then(|| "Shop".to_owned());
        assert_eq!(
            label(PIN_ACCOUNT, home, title),
            "Security key PIN – ~/.ssh/id_ed25519_sk"
        );
        assert_eq!(label("Enter PIN for 'OTP token': ", home, title), "Security key PIN");
        assert_eq!(label("password u@h", home, title), "Password – u@h");
        assert_eq!(label("database A-1", home, title), "Database login – Shop");
        assert_eq!(label("database B-2", home, title), "Database login – deleted login");
        assert_eq!(
            label("~/.ssh/id_ed25519", home, title),
            "Passphrase – ~/.ssh/id_ed25519"
        );
        assert_eq!(label("/Users/u/.ssh/id/", home, title), "Passphrase – ~/.ssh/id");
        assert_eq!(label("Enter passphrase:", home, title), "Enter passphrase:");
        assert_eq!(format!("{:?}", s("1234")), "***");
        assert_eq!(standard_compare("Key 9", "key 10"), Ordering::Less);
        assert_eq!(standard_compare("b", "A"), Ordering::Greater);
    }

    #[test]
    fn one_failed_automatic_attempt_per_value() {
        let mut cache = SecretCache::default();
        let pin = s("1234");
        assert!(cache.may_auto_try_pin(&pin));
        cache.begin_auto_pin(pin.clone(), PIN_ACCOUNT, 10);
        assert!(!cache.may_auto_try_pin(&pin), "one automatic attempt at a time");
        let now = Instant::now();
        assert!(cache.must_wait_for_pin(11, now, |_| true));
        assert!(!cache.must_wait_for_pin(10, now, |_| true), "the asking process itself");
        let rejected = cache.forget_pins();
        // pending attempt + its cache entry: the same value twice (deleting twice is harmless)
        let expected = RejectedPin {
            account: PIN_ACCOUNT.to_owned(),
            value: pin.clone(),
        };
        assert!(!rejected.is_empty() && rejected.iter().all(|r| *r == expected));
        assert!(cache.take_pin_rejected_notice() && !cache.take_pin_rejected_notice());
        assert!(
            !cache.may_auto_try_pin(&pin),
            "a rejected value is never sent automatically again"
        );
        assert!(cache.may_auto_try_pin(&s("5678")));
        assert!(cache.entry(PIN_ACCOUNT).is_none());
    }

    #[test]
    fn proven_pin_is_kept() {
        let mut cache = SecretCache::default();
        let pin = s("1234");
        cache.begin_auto_pin(pin.clone(), PIN_ACCOUNT, 10);
        cache.mark_pins_verified();
        assert!(cache.is_proven_pin(&pin) && cache.entry(PIN_ACCOUNT).is_some_and(|e| e.verified));
        assert!(cache.forget_pins().is_empty(), "a proven PIN stays in the Keychain");
        assert!(cache.take_suspicious_notice() && !cache.take_pin_rejected_notice());
        assert!(!cache.may_auto_try_pin(&pin), "automatic attempts stop");
        cache.mark_pins_verified();
        assert!(cache.may_auto_try_pin(&pin));
    }

    #[test]
    fn dead_attempt_becomes_unclear() {
        let mut cache = SecretCache::default();
        cache.begin_auto_pin(s("1"), PIN_ACCOUNT, 10);
        let start = Instant::now();
        assert!(
            cache.must_wait_for_pin(11, start, |_| false),
            "grace period for the last output"
        );
        assert!(cache.must_wait_for_pin(11, start + Duration::from_secs(5), |_| false));
        assert!(!cache.must_wait_for_pin(11, start + Duration::from_secs(6), |_| false));
        assert!(
            !cache.may_auto_try_pin(&s("2")),
            "unclear outcome: no further automatic attempts"
        );
    }

    #[test]
    fn passwords_once_per_process() {
        let mut cache = SecretCache::default();
        cache.note_password_sent(s("pw"), "password u@h", 10);
        assert_eq!(cache.password_sent("password u@h", 10), Some(&s("pw")));
        assert_eq!(cache.password_sent("password u@h", 11), None);
        cache.remember(s("pw"), "password u@h", false);
        cache.remember(s("1"), PIN_ACCOUNT, false);
        assert_eq!(cache.accounts(), vec!["PIN", "password u@h"]);
        cache.forget_all();
        assert_eq!(cache.password_sent("password u@h", 10), None);
        assert!(cache.accounts().is_empty());
    }
}
