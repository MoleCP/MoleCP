//! Unsafe OS calls of the auth port: socket peer pid, the per-user temp folder and LocalAuthentication (process
//! lookups and signals come from `procs.rs`). Each function returns safe types; callers live in `peer.rs` / `localauth.rs`.
#![allow(unsafe_code)]

/// Process id of the other end of a connected unix socket (`LOCAL_PEERPID` / `SO_PEERCRED`).
#[cfg(target_os = "macos")]
pub fn peer_pid(fd: std::os::fd::RawFd) -> Option<i32> {
    let mut pid: libc::pid_t = 0;
    let mut length = libc::socklen_t::try_from(std::mem::size_of::<libc::pid_t>()).ok()?;
    // SAFETY: `pid` is a valid, writable pid_t and `length` holds its size; getsockopt writes at most `length` bytes.
    let status = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &raw mut length,
        )
    };
    (status == 0 && pid > 0).then_some(pid)
}

/// Process id of the other end of a connected unix socket (`LOCAL_PEERPID` / `SO_PEERCRED`).
#[cfg(target_os = "linux")]
pub fn peer_pid(fd: std::os::fd::RawFd) -> Option<i32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut length = libc::socklen_t::try_from(std::mem::size_of::<libc::ucred>()).ok()?;
    // SAFETY: `cred` is a valid, writable ucred and `length` holds its size; getsockopt writes at most `length`
    // bytes.
    let status = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut length,
        )
    };
    (status == 0 && cred.pid > 0).then_some(cred.pid)
}

/// User id of the other end of a connected unix socket (`getpeereid`).
#[cfg(target_os = "macos")]
pub fn peer_uid(fd: std::os::fd::RawFd) -> Option<u32> {
    let mut uid: libc::uid_t = libc::uid_t::MAX;
    let mut gid: libc::gid_t = libc::gid_t::MAX;
    // SAFETY: `uid` and `gid` are valid, writable out-parameters; getpeereid only writes them.
    let status = unsafe { libc::getpeereid(fd, &raw mut uid, &raw mut gid) };
    (status == 0 && uid != libc::uid_t::MAX).then_some(uid)
}

/// User id of the other end of a connected unix socket (`SO_PEERCRED`).
#[cfg(target_os = "linux")]
pub fn peer_uid(fd: std::os::fd::RawFd) -> Option<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: libc::uid_t::MAX,
        gid: libc::gid_t::MAX,
    };
    let mut length = libc::socklen_t::try_from(std::mem::size_of::<libc::ucred>()).ok()?;
    // SAFETY: `cred` is a valid, writable ucred and `length` holds its size; getsockopt writes at most `length`
    // bytes.
    let status = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut length,
        )
    };
    (status == 0 && cred.uid != libc::uid_t::MAX).then_some(cred.uid)
}

/// `NSTemporaryDirectory()` – the per-user temp folder (`confstr(_CS_DARWIN_USER_TEMP_DIR)`), independent of
/// `$TMPDIR`, so the app and its helpers agree on the askpass socket path.
#[cfg(target_os = "macos")]
pub fn user_temp_dir() -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut buffer = vec![0u8; 1024];
    // SAFETY: the buffer is writable for its length; confstr writes a NUL-terminated string of at most that length
    // and returns the needed size (incl. NUL), 0 on error.
    let needed = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, buffer.as_mut_ptr().cast(), buffer.len()) };
    if needed == 0 || needed > buffer.len() {
        return None;
    }
    buffer.truncate(needed - 1);
    Some(std::ffi::OsString::from_vec(buffer).into())
}

/// Outcome of the Touch ID / Mac password prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerAuthentication {
    Authenticated,
    /// Cancelled, failed or the policy cannot be evaluated (`canEvaluatePolicy` false → not unlocked)
    Failed,
}

/// `LAContext.evaluatePolicy(.deviceOwnerAuthentication)` – blocks the calling thread until the user answered.
/// The reply arrives on a private queue, so blocking (also the main thread) does not deadlock.
#[cfg(target_os = "macos")]
pub fn authenticate_device_owner(reason: &str) -> OwnerAuthentication {
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};
    use std::sync::mpsc;

    // SAFETY: LAContext.new has no preconditions.
    let context = unsafe { LAContext::new() };
    // SAFETY: a valid policy constant on a live context.
    if unsafe { context.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication) }.is_err() {
        return OwnerAuthentication::Failed;
    }
    let (sender, receiver) = mpsc::channel::<bool>();
    let sender = std::sync::Mutex::new(sender);
    let reply = block2::RcBlock::new(move |ok: Bool, _error: *mut NSError| {
        if let Ok(sender) = sender.lock() {
            let _ = sender.send(ok.as_bool()); // receiver gone = caller stopped waiting
        }
    });
    let text = NSString::from_str(reason);
    // SAFETY: the reply block only sends on a Mutex-protected channel (sendable, as the API requires); context and
    // reason stay alive for the call, the block is retained by the framework until it ran.
    unsafe { context.evaluatePolicy_localizedReason_reply(LAPolicy::DeviceOwnerAuthentication, &text, &reply) };
    match receiver.recv() {
        Ok(true) => OwnerAuthentication::Authenticated,
        _ => OwnerAuthentication::Failed,
    }
}
