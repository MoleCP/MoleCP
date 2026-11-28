//! Unix socket that answers the askpass helper (ADR 0004, ADR 0022).
//!
//! Protocol (one request per connection):
//!   helper → app:  `<kind> <ssh pid> <base64 prompt>\n`
//!   app → helper:  `OK [<base64 value>]\n` or `CANCEL\n`
//! For `notice` the app shows the touch notice until the helper disconnects (ssh kills it once the key was touched).
//!
//! - Another process answering on the socket is never taken over (a second instance once broke the running app's
//!   askpass); a broken socket file is. `stop()` only unlinks the file this server created.
//! - Every connection is peer-checked: only the bundled helper whose parent is the claimed ssh; secrets for ssh not
//!   started by this app run only via dialog without saved values.

use crate::Auth;
use molecp_platform::peer::{self, BindError, LocalListener, LocalStream, ProcessState, SocketIdentity};
use molecp_ssh::askpass::{self, Answer, AskpassPeer, Kind, ProcessLookup, Request};
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Longest accepted request line (64 KiB).
const MAX_LINE: usize = 65_536;
/// A client must send its request line within this time (a stuck local client must not pin threads forever).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// While a touch notice is open, check this often whether the asking ssh still exists.
const NOTICE_POLL: Duration = Duration::from_secs(1);

/// The OS process table for `check_peer`.
struct SystemProcesses;

impl ProcessLookup for SystemProcesses {
    fn executable_path(&self, pid: i32) -> Option<String> {
        peer::executable_path(pid).map(|p| p.to_string_lossy().into_owned())
    }
    fn parent(&self, pid: i32) -> Option<i32> {
        peer::parent_pid(pid)
    }
}

/// A running askpass server; stops (and unlinks its own socket) when dropped.
#[derive(Debug)]
pub struct AskpassServer {
    path: PathBuf,
    identity: SocketIdentity,
    stopping: Arc<AtomicBool>,
    stopped: bool,
}

impl AskpassServer {
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.stopping.store(true, Ordering::SeqCst);
        // wake the accept loop – only if the file is still ours (never poke another instance)
        if peer::socket_identity(&self.path) == Some(self.identity) {
            let _ = LocalStream::connect(&self.path);
        }
        peer::remove_own_socket(&self.path, self.identity);
    }
}

impl Drop for AskpassServer {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Auth {
    /// Starts listening on the socket path (0600). `Err(BindError::AlreadyServed)`: another app instance answers –
    /// it is not taken over.
    pub fn start_server(self: &Arc<Self>) -> Result<AskpassServer, BindError> {
        let (listener, identity) = peer::bind_private(&self.socket_path)?;
        let stopping = Arc::new(AtomicBool::new(false));
        let auth = Arc::clone(self);
        let flag = Arc::clone(&stopping);
        std::thread::Builder::new()
            .name("askpass-accept".to_owned())
            .spawn(move || accept_loop(&auth, &listener, &flag))
            .map_err(|e| BindError::Io(self.socket_path.clone(), e))?;
        Ok(AskpassServer {
            path: self.socket_path.clone(),
            identity,
            stopping,
            stopped: false,
        })
    }

    /// One connection (own thread).
    fn handle(&self, mut stream: LocalStream) {
        let _ = stream.set_read_timeout(Some(REQUEST_TIMEOUT));
        let Some(line) = read_line(&mut stream) else {
            return;
        };
        let Some(request) = Request::parse(&line) else {
            return;
        };
        let own_pid = i32::try_from(std::process::id()).unwrap_or(0);
        let checked = askpass::check_peer(
            peer::peer_pid(&stream),
            request.pid,
            own_pid,
            &self.helper_text,
            &SystemProcesses,
        );
        if checked == AskpassPeer::Rejected {
            eprintln!("MoleCP: askpass request refused – not the app's helper started by ssh");
            write_answer(&mut stream, &Answer::Cancel);
            return;
        }
        if request.kind == Kind::Notice {
            self.serve_notice(stream, &request);
            return;
        }
        let trusted = checked == AskpassPeer::Trusted;
        let answer = self
            .coordinator
            .run(&self.cache, request.kind, request.pid, &request.prompt, || {
                self.respond(request.kind, &request.prompt, request.pid, trusted)
            });
        write_answer(&mut stream, &answer);
    }

    /// Touch notice: shown until the helper disconnects (ssh kills it after the touch), the user cancels (socket
    /// shut down) or the asking ssh is gone.
    fn serve_notice(&self, mut stream: LocalStream, request: &Request) {
        let pid = request.pid;
        let headline = self.headline(pid);
        let notices = self
            .coordinator
            .touch_started(pid, headline, &request.prompt, stream.try_clone().ok());
        self.presenter.touch_notice_changed(&notices);
        let _ = stream.set_read_timeout(Some(NOTICE_POLL));
        let mut byte = [0u8; 1];
        loop {
            match stream.read(&mut byte) {
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if peer::process_state(pid) == ProcessState::Ended {
                        break;
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                _ => break, // EOF (helper ended), unexpected data, or socket shut down by "Cancel"
            }
        }
        if let Some(notices) = self.coordinator.touch_ended(pid) {
            self.presenter.touch_notice_changed(&notices);
        }
    }
}

fn accept_loop(auth: &Arc<Auth>, listener: &LocalListener, stopping: &AtomicBool) {
    for connection in listener.incoming() {
        if stopping.load(Ordering::SeqCst) {
            break;
        }
        match connection {
            Ok(stream) => {
                let auth = Arc::clone(auth);
                let spawned = std::thread::Builder::new()
                    .name("askpass-request".to_owned())
                    .spawn(move || auth.handle(stream));
                if spawned.is_err() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            // e.g. EMFILE – don't spin
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Reads one line (without the newline); None on EOF/timeout/oversize/invalid UTF-8.
fn read_line(stream: &mut LocalStream) -> Option<String> {
    let mut data = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(1) => {
                if byte[0] == b'\n' {
                    return String::from_utf8(data).ok();
                }
                data.push(byte[0]);
                if data.len() > MAX_LINE {
                    return None;
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            _ => return None,
        }
    }
}

/// Writes the answer; a vanished helper (EPIPE – SIGPIPE is ignored by Rust binaries) is not an error here.
fn write_answer(stream: &mut LocalStream, answer: &Answer) {
    let mut bytes = askpass::encode_answer(answer).into_bytes();
    let _ = stream.write_all(&bytes);
    bytes.fill(0); // the line carries the secret (base64)
    std::hint::black_box(&bytes);
}
