//! Unlock prompt after the timeout lock (ADR 0007): macOS `LocalAuthentication` (Touch ID / Mac password,
//! `LAPolicyDeviceOwnerAuthentication`). Linux has no system API for "prove it's the user" – [`Unlock::Unsupported`]
//! makes the auth layer fall back to its own dialog (the Secret Service unlock prompt already counts when the
//! store read prompted).

/// Outcome of [`authenticate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unlock {
    Authenticated,
    /// Cancelled or failed (macOS: also when the policy cannot be evaluated)
    Failed,
    /// No system unlock prompt on this OS
    Unsupported,
}

/// Shows the system's owner authentication and blocks until it is answered. `reason` completes the sentence
/// "… is trying to <reason>." on macOS.
pub fn authenticate(reason: &str) -> Unlock {
    #[cfg(target_os = "macos")]
    {
        match crate::ffi::auth::authenticate_device_owner(reason) {
            crate::ffi::auth::OwnerAuthentication::Authenticated => Unlock::Authenticated,
            crate::ffi::auth::OwnerAuthentication::Failed => Unlock::Failed,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = reason;
        Unlock::Unsupported
    }
}
