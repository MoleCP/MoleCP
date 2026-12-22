//! Timeout lock for remembered secrets (ADR 0007): N minutes after passphrase/PIN were first
//! used (from the store or typed in) the app forgets them; afterwards saved values need the OS owner authentication
//! (Touch ID / Mac password) – exactly one prompt per unlock. Active connections are not affected.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Settings the engine passes in (Settings → Logins & Keychain) with their defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthSettings {
    /// "Use passwords, passphrase and PIN saved in the Keychain without asking" (default on). A PIN is still tried
    /// automatically at most once.
    pub auto_fill: bool,
    /// Timeout lock (default on)
    pub lock_enabled: bool,
    /// Minutes until the lock (default 5, at least 1)
    pub lock_minutes: u32,
    /// "Keychain or password" (ADR 0059): after the lock, ask the unlock password instead of Touch ID (default off).
    pub lock_with_password: bool,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            auto_fill: true,
            lock_enabled: true,
            lock_minutes: 5,
            lock_with_password: false,
        }
    }
}

impl AuthSettings {
    fn timeout(self) -> Duration {
        Duration::from_secs(u64::from(self.lock_minutes.max(1)) * 60)
    }
}

#[derive(Debug, Default)]
pub(crate) struct SecretLock {
    unlocked_until: Mutex<Option<Instant>>,
    /// Locked by the user ("Lock"): holds with the timeout lock off too, until the next unlock.
    by_user: AtomicBool,
}

impl SecretLock {
    fn until(&self) -> Option<Instant> {
        *self.unlocked_until.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn is_unlocked(&self, settings: AuthSettings, now: Instant) -> bool {
        if settings.lock_enabled {
            self.until().is_some_and(|until| until > now)
        } else {
            !self.by_user.load(Ordering::SeqCst)
        }
    }

    /// The user locked: like [`Self::clear`], and it also holds while the timeout lock is off.
    pub(crate) fn lock_by_user(&self) {
        self.by_user.store(true, Ordering::SeqCst);
        self.clear();
    }

    /// Starts the countdown (only if not already running).
    pub(crate) fn unlock(&self, settings: AuthSettings, now: Instant) {
        self.by_user.store(false, Ordering::SeqCst);
        if !settings.lock_enabled {
            return;
        }
        let mut until = self.unlocked_until.lock().unwrap_or_else(PoisonError::into_inner);
        if until.is_none_or(|u| u <= now) {
            *until = Some(now + settings.timeout());
        }
    }

    /// Ends the unlocked period (the caller forgets the cached values).
    pub(crate) fn clear(&self) {
        *self.unlocked_until.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub(crate) fn is_expired(&self, settings: AuthSettings, now: Instant) -> bool {
        settings.lock_enabled && self.until().is_some_and(|until| until <= now)
    }

    /// Time left until the lock (for the countdown), None while locked or disabled.
    pub(crate) fn remaining(&self, settings: AuthSettings, now: Instant) -> Option<Duration> {
        if !settings.lock_enabled {
            return None;
        }
        self.until()
            .and_then(|until| until.checked_duration_since(now))
            .filter(|d| !d.is_zero())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn countdown() {
        let settings = AuthSettings::default();
        let lock = SecretLock::default();
        let now = Instant::now();
        assert!(!lock.is_unlocked(settings, now) && !lock.is_expired(settings, now));
        lock.unlock(settings, now);
        assert!(lock.is_unlocked(settings, now + Duration::from_secs(299)));
        lock.unlock(settings, now + Duration::from_secs(100));
        assert_eq!(
            lock.remaining(settings, now + Duration::from_secs(100)),
            Some(Duration::from_secs(200)),
            "an unlock while running does not extend it"
        );
        assert!(lock.is_expired(settings, now + Duration::from_secs(300)));
        lock.clear();
        assert!(!lock.is_expired(settings, now + Duration::from_secs(300)));
        let off = AuthSettings {
            lock_enabled: false,
            ..settings
        };
        assert!(lock.is_unlocked(off, now) && lock.remaining(off, now).is_none());
        lock.lock_by_user();
        assert!(
            !lock.is_unlocked(off, now),
            "the user's lock holds without the timeout lock"
        );
        assert!(!lock.is_unlocked(settings, now) && !lock.is_expired(off, now));
        lock.unlock(off, now);
        assert!(lock.is_unlocked(off, now) && lock.remaining(off, now).is_none());
        let zero = AuthSettings {
            lock_minutes: 0,
            ..settings
        };
        lock.unlock(zero, now);
        assert!(
            lock.is_unlocked(zero, now + Duration::from_secs(59)),
            "at least one minute"
        );
    }
}
