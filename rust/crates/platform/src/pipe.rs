//! Windows IPC (ADR 0064): named pipes `\\.\pipe\molecp-<name>-<SID>` in place of the unix sockets.
//!
//! Phase 0 of the plan `2026-12-windows.md`: the types the auth and data crates use exist, but no pipe is served
//! yet – binding and connecting answer `Unsupported`, so the app runs without askpass / MCP control on Windows
//! instead of pretending to. Phase 1 brings the server (`CreateNamedPipeW` with a DACL for this user only,
//! `PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE`) and the peer check
//! (`GetNamedPipeClientProcessId`, the client token's SID).

use crate::peer::{BindError, SocketIdentity};
use std::io;
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// No value of this type exists: a stream or listener is never created until the pipe server is built, so every
/// method below is unreachable by construction (no fake behavior).
#[derive(Debug)]
enum Never {}

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "named pipes are not available yet in this Windows build",
    )
}

/// Listening pipe endpoint.
#[derive(Debug)]
pub struct LocalListener(Never);

impl LocalListener {
    /// Connections as they arrive.
    pub fn incoming(&self) -> impl Iterator<Item = io::Result<LocalStream>> + '_ {
        match self.0 {}
        #[allow(unreachable_code)]
        std::iter::empty()
    }

    /// The next connection.
    pub fn accept(&self) -> io::Result<(LocalStream, ())> {
        match self.0 {}
    }
}

/// Connected pipe stream.
#[derive(Debug)]
pub struct LocalStream(Never);

impl LocalStream {
    /// Connects to the pipe at `path`.
    pub fn connect(_path: &Path) -> io::Result<Self> {
        Err(unsupported())
    }

    pub fn set_read_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        match self.0 {}
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        match self.0 {}
    }

    pub fn shutdown(&self, _how: Shutdown) -> io::Result<()> {
        match self.0 {}
    }
}

impl io::Read for LocalStream {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        match self.0 {}
    }
}

impl io::Write for LocalStream {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        match self.0 {}
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.0 {}
    }
}

/// `\\.\pipe\molecp-<name>-<SID>` – the pipe namespace is shared by all users and sessions of the machine, the SID
/// keeps one user's app from answering another's helpers (the DACL is the real guard, phase 1).
pub fn pipe_path(name: &str) -> PathBuf {
    let user = crate::ffi::windows::user_sid().unwrap_or_else(|| "unknown".into());
    PathBuf::from(format!(r"\\.\pipe\molecp-{name}-{user}"))
}

/// Pipes have no file identity; `remove_own_socket` has nothing to remove.
pub fn socket_identity(_path: &Path) -> Option<SocketIdentity> {
    None
}

pub fn connect_own(path: &Path) -> io::Result<LocalStream> {
    LocalStream::connect(path)
}

pub fn is_served(path: &Path) -> bool {
    LocalStream::connect(path).is_ok()
}

pub fn bind_private(path: &Path) -> Result<(LocalListener, SocketIdentity), BindError> {
    Err(BindError::Io(path.to_owned(), unsupported()))
}

/// A pipe disappears with its last handle – nothing to remove.
pub fn remove_own_socket(_path: &Path, _identity: SocketIdentity) {}

pub fn peer_pid(stream: &LocalStream) -> Option<i32> {
    match stream.0 {}
}

/// Unknown until the SID comparison exists – counts as another user (refused).
pub fn peer_uid(stream: &LocalStream) -> Option<u32> {
    match stream.0 {}
}

pub fn is_same_user(stream: &LocalStream) -> bool {
    match stream.0 {}
}
