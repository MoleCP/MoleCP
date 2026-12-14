//! Windows IPC (ADR 0064): named pipes `\\.\pipe\molecp-<name>-<SID>` in place of the unix sockets, behind the same
//! names the auth and data crates use (`LocalListener`, `LocalStream`, `bind_private`, `peer_pid`, …).
//!
//! - The pipe has a DACL for this user only and refuses remote clients; the first instance is created with
//!   `FILE_FLAG_FIRST_PIPE_INSTANCE`, so a name another process (or another user) serves already is never joined –
//!   `bind_private` answers `AlreadyServed` like a socket another instance answers on.
//! - Clients (`connect_own`) open with `SECURITY_IDENTIFICATION` and check that the server process runs as this user
//!   (the name is predictable – another user could create it first); servers check the client the same way
//!   (`is_same_user`) and take its pid for the askpass peer check (`peer_pid`).
//! - Read timeouts and `shutdown` from another thread work through overlapped I/O (`ffi/pipe.rs`).

use crate::ffi::pipe as ffi;
use crate::peer::{BindError, SocketIdentity};
use std::io;
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// The stream's state shared by its clones (`try_clone`): one handle, one timeout, one "shut down" flag – like the
/// one socket behind cloned unix streams.
#[derive(Debug)]
struct Shared {
    handle: ffi::Handle,
    /// Server side of the pipe (the app): `shutdown` disconnects the client.
    server: bool,
    closed: AtomicBool,
    read_timeout: Mutex<Option<Duration>>,
}

/// Connected pipe stream.
#[derive(Debug, Clone)]
pub struct LocalStream(Arc<Shared>);

impl LocalStream {
    fn new(handle: ffi::Handle, server: bool) -> Self {
        Self(Arc::new(Shared {
            handle,
            server,
            closed: AtomicBool::new(false),
            read_timeout: Mutex::new(None),
        }))
    }

    /// Connects to the pipe at `path` – without the server check of [`connect_own`] (the servers' own wake-up
    /// connection after `stop`).
    pub fn connect(path: &Path) -> io::Result<Self> {
        ffi::open(&path.to_string_lossy()).map(|h| Self::new(h, false))
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        if timeout == Some(Duration::ZERO) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "zero timeout"));
        }
        *self.0.read_timeout.lock().unwrap_or_else(PoisonError::into_inner) = timeout;
        Ok(())
    }

    /// Another handle on the same pipe (shares timeout and shutdown state).
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(self.clone())
    }

    /// Ends the connection for every clone: pending reads return the end of the stream, writes fail; the server
    /// side also disconnects the client (its reads end). Pipes have no half-close – any `how` closes both ways.
    pub fn shutdown(&self, _how: Shutdown) -> io::Result<()> {
        self.0.closed.store(true, Ordering::SeqCst);
        ffi::cancel(&self.0.handle);
        if self.0.server {
            ffi::disconnect(&self.0.handle);
        }
        Ok(())
    }

    fn timeout(&self) -> Option<Duration> {
        *self.0.read_timeout.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl io::Read for LocalStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.0.closed.load(Ordering::SeqCst) {
            return Ok(0);
        }
        let n = ffi::read(&self.0.handle, buf, self.timeout())?;
        if self.0.closed.load(Ordering::SeqCst) {
            return Ok(0); // shut down while the read waited
        }
        Ok(n)
    }
}

impl io::Write for LocalStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.0.closed.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the pipe was shut down"));
        }
        ffi::write(&self.0.handle, buf)
    }

    /// Writes complete when the data is in the pipe's buffer; nothing to flush.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Listening pipe endpoint: always one free server instance waiting, so a client never finds the name missing
/// between two connections.
#[derive(Debug)]
pub struct LocalListener {
    name: String,
    waiting: Mutex<Option<ffi::Handle>>,
}

impl LocalListener {
    /// Connections as they arrive.
    pub fn incoming(&self) -> impl Iterator<Item = io::Result<LocalStream>> + '_ {
        std::iter::from_fn(move || Some(self.accept().map(|(stream, ())| stream)))
    }

    /// The next connection.
    pub fn accept(&self) -> io::Result<(LocalStream, ())> {
        let handle = match self.waiting.lock().unwrap_or_else(PoisonError::into_inner).take() {
            Some(handle) => handle,
            None => ffi::create(&self.name, false)?,
        };
        ffi::accept(&handle)?;
        // the next instance before handing this one out – a failure here shows at the next accept
        if let Ok(next) = ffi::create(&self.name, false) {
            *self.waiting.lock().unwrap_or_else(PoisonError::into_inner) = Some(next);
        }
        Ok((LocalStream::new(handle, true), ()))
    }
}

/// `\\.\pipe\molecp-<name>-<SID>` – the pipe namespace is shared by all users and sessions of the machine, the SID
/// keeps one user's app from answering another's helpers (the DACL and the server check are the real guards).
pub fn pipe_path(name: &str) -> PathBuf {
    let user = crate::ffi::windows::user_sid().unwrap_or_else(|| "unknown".into());
    PathBuf::from(format!(r"\\.\pipe\molecp-{name}-{user}"))
}

/// Pipes have no file identity; `remove_own_socket` has nothing to remove.
pub fn socket_identity(_path: &Path) -> Option<SocketIdentity> {
    None
}

/// The process runs as this user (same SID). Unknown counts as another user.
fn runs_as_me(pid: Option<u32>) -> bool {
    let Some(me) = crate::ffi::windows::user_sid() else {
        return false;
    };
    pid.and_then(ffi::pid_user).is_some_and(|sid| sid == me)
}

/// Connects to one of the app's pipes and checks that the **server** runs as this user – a pipe of the same name
/// served by someone else is never talked to (ADR 0046, 0064).
pub fn connect_own(path: &Path) -> io::Result<LocalStream> {
    let stream = LocalStream::connect(path)?;
    if runs_as_me(ffi::server_pid(&stream.0.handle)) {
        Ok(stream)
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is served by another user", path.display()),
        ))
    }
}

/// Another process answers on this pipe.
pub fn is_served(path: &Path) -> bool {
    LocalStream::connect(path).is_ok()
}

/// Serves `path`: the first instance with `FILE_FLAG_FIRST_PIPE_INSTANCE` – a name served already (another app
/// instance, or a pipe someone else created first) is `AlreadyServed`, never joined.
pub fn bind_private(path: &Path) -> Result<(LocalListener, SocketIdentity), BindError> {
    let name = path.to_string_lossy().into_owned();
    let first = ffi::create(&name, true).map_err(|e| {
        if e.kind() == io::ErrorKind::PermissionDenied {
            BindError::AlreadyServed(path.to_owned())
        } else {
            BindError::Io(path.to_owned(), e)
        }
    })?;
    Ok((
        LocalListener {
            name,
            waiting: Mutex::new(Some(first)),
        },
        SocketIdentity::none(),
    ))
}

/// A pipe disappears with its last handle – nothing to remove.
pub fn remove_own_socket(_path: &Path, _identity: SocketIdentity) {}

/// Process id of the client.
pub fn peer_pid(stream: &LocalStream) -> Option<i32> {
    let pid = if stream.0.server {
        ffi::client_pid(&stream.0.handle)
    } else {
        ffi::server_pid(&stream.0.handle)
    };
    pid.and_then(|p| i32::try_from(p).ok())
}

/// Windows has no numeric user id – callers use [`is_same_user`].
pub fn peer_uid(_stream: &LocalStream) -> Option<u32> {
    None
}

/// The other side runs as this user (process token SID).
pub fn is_same_user(stream: &LocalStream) -> bool {
    let pid = if stream.0.server {
        ffi::client_pid(&stream.0.handle)
    } else {
        ffi::server_pid(&stream.0.handle)
    };
    runs_as_me(pid)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};

    fn test_pipe(name: &str) -> PathBuf {
        pipe_path(&format!("test-{name}-{}", std::process::id()))
    }

    #[test]
    fn round_trip_peer_and_second_bind() {
        let path = test_pipe("round");
        let (listener, _) = bind_private(&path).unwrap();
        assert!(matches!(bind_private(&path), Err(BindError::AlreadyServed(_))));
        let server = std::thread::spawn(move || {
            let mut stream = listener.incoming().next().unwrap().unwrap();
            assert!(is_same_user(&stream));
            assert_eq!(peer_pid(&stream), i32::try_from(std::process::id()).ok());
            let mut line = [0u8; 5];
            stream.read_exact(&mut line).unwrap();
            stream.write_all(b"pong\n").unwrap();
            line
        });
        let mut client = connect_own(&path).unwrap();
        client.write_all(b"ping\n").unwrap();
        let mut answer = String::new();
        client.read_to_string(&mut answer).unwrap(); // server instance dropped → end of stream
        assert_eq!(answer, "pong\n");
        assert_eq!(&server.join().unwrap(), b"ping\n");
    }

    #[test]
    fn read_timeout_and_shutdown_from_another_thread() {
        let path = test_pipe("timeout");
        let (listener, _) = bind_private(&path).unwrap();
        let client = std::thread::spawn(move || {
            let mut client = connect_own(&path).unwrap();
            let mut rest = Vec::new();
            client.read_to_end(&mut rest).unwrap(); // ends when the server shuts the pipe down
            rest
        });
        let mut stream = listener.accept().unwrap().0;
        stream.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let mut byte = [0u8; 1];
        let error = stream.read(&mut byte).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        let other = stream.try_clone().unwrap();
        stream.set_read_timeout(None).unwrap();
        let reader = std::thread::spawn(move || stream.read(&mut byte).unwrap());
        std::thread::sleep(Duration::from_millis(100));
        other.shutdown(Shutdown::Both).unwrap();
        assert_eq!(reader.join().unwrap(), 0);
        assert!(client.join().unwrap().is_empty());
    }
}
