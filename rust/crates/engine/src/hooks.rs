//! What the connection managers need from the askpass/secret layer (`molecp-auth`): the askpass environment,
//! marking PINs verified, noting authentication in ssh output, cancelled logins, the secret lock, touch notices and
//! host key pins of a test login. The app wires `molecp-auth` to this trait so the engine does not depend on
//! it (and tests run without an askpass server).

use molecp_core::models::ServerEntry;

/// Hooks into the askpass/secret layer. All methods are called from engine threads (never while an engine lock is
/// held), so implementations may block briefly but must not call back into the engine synchronously.
pub trait AuthHooks: Send + Sync {
    /// Environment for every ssh/sftp/sshfs child: `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE=force`, the askpass marker
    /// and socket variables (ADR 0004). Secrets never go here – the askpass helper fetches them over the socket.
    fn child_env(&self) -> Vec<(String, String)>;

    /// A login succeeded (`Authenticated to`, tunnel ports up, master ready, mount visible): the PIN entered for it
    /// is proven and may be answered automatically from now on.
    fn mark_pins_verified(&self);

    /// ssh `-v` output (a chunk or a whole log) of a login whose process (or a parent of it) is `root_pid`:
    /// marks PINs verified on `Authenticated to `, rejects a wrong PIN unless the login was cancelled
    /// (`ssh_output::note_authentication`, ADR 0006/0014).
    fn note_output(&self, text: &str, root_pid: u32);

    /// The askpass dialog of this process (or of its ProxyJump child / sshfs' ssh) was cancelled – a following
    /// "incorrect passphrase" is "Login cancelled", not a wrong PIN.
    fn login_was_cancelled(&self, root_pid: u32) -> bool;

    /// Saved secrets can be used without a prompt (timeout lock not engaged). Automatic reconnects only happen then
    /// (no unexpected Touch ID / Mac password prompt).
    fn secrets_unlocked(&self) -> bool;

    /// Forget in-memory secrets now (security key removed with `keyRemovalLock`).
    fn lock_now(&self);

    /// Texts of the touch notices that are open right now ("Touch your security key – 1/2 Jump host …").
    fn touch_notices(&self) -> Vec<String>;

    /// Host key pins of unsaved drafts count while a Test Login runs (`HostKeyPins::set_testing`); `None` ends it.
    fn set_testing_servers(&self, servers: Option<&[ServerEntry]>) {
        let _ = servers;
    }
}

/// No askpass at all: ssh asks nobody (tests, headless checks). `unlocked` decides `secrets_unlocked`.
#[derive(Debug, Default)]
pub struct NoAuth {
    pub locked: bool,
}

impl AuthHooks for NoAuth {
    fn child_env(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    fn mark_pins_verified(&self) {}

    fn note_output(&self, _text: &str, _root_pid: u32) {}

    fn login_was_cancelled(&self, _root_pid: u32) -> bool {
        false
    }

    fn secrets_unlocked(&self) -> bool {
        !self.locked
    }

    fn lock_now(&self) {}

    fn touch_notices(&self) -> Vec<String> {
        Vec::new()
    }
}
