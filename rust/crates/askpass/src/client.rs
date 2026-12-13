//! Helper → app: one request per connection over the askpass socket (Windows: the app's named pipe, ADR 0064).

use molecp_ssh::askpass::{self, Answer, Kind, Request};
use std::path::Path;

/// Longest answer line accepted from the app.
const MAX_LINE: usize = 65_536;

#[derive(Debug)]
pub enum Asked {
    Answer(Answer),
    /// Touch notice: the app took the request and later closed the connection (user cancelled, ssh gone).
    NoticeEnded,
    /// No app on the socket (quit, killed, stale file) or it answered garbage / dropped a non-notice request.
    Unreachable,
}

/// The asking ssh: our parent (ssh forks the askpass program) – lets the app give one ssh at a time access to the
/// key; the app's peer check compares it with the real parent. Windows: from the process list (std has no parent
/// pid there) – ADR 0064.
pub fn ssh_pid() -> i32 {
    #[cfg(unix)]
    {
        i32::try_from(std::os::unix::process::parent_id()).unwrap_or(0)
    }
    #[cfg(windows)]
    {
        use molecp_platform::procs;
        procs::parent_pid(procs::current_pid()).unwrap_or(0)
    }
    #[cfg(not(any(unix, windows)))]
    {
        0
    }
}

/// The socket file and its folder belong to this user (the folder may also be root's), and nobody else can replace
/// the file there – the folder is not writable by group/others or is sticky like `/tmp`: another local user could
/// otherwise serve the socket in a `/tmp/molecp-<uid>/` they created first and answer host key questions
/// (audit 2026-11-30, ADR 0046; same rule as `molecp_platform::peer::trusted_dir`). This helper is std only, so "this user" is the owner of `/proc/self` – where there
/// is no `/proc` (macOS) the socket lies in the per-user temp folder (0700) and the check is not needed.
#[cfg(unix)]
fn own_socket(socket: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(me) = std::fs::metadata("/proc/self").map(|m| m.uid()) else {
        return true;
    };
    let file_ok = std::fs::symlink_metadata(socket).is_ok_and(|m| m.uid() == me);
    let trusted = |m: &std::fs::Metadata| m.uid() == me || m.uid() == 0;
    // a linked folder (macOS `/tmp` → `/private/tmp`) counts when the link and its target are trusted
    let dir_ok = socket.parent().is_some_and(|d| {
        std::fs::symlink_metadata(d).is_ok_and(|l| !l.file_type().is_symlink() || trusted(&l))
            && std::fs::metadata(d)
                .is_ok_and(|m| m.is_dir() && trusted(&m) && (m.mode() & 0o022 == 0 || m.mode() & 0o1000 != 0))
    });
    file_ok && dir_ok
}

#[cfg(unix)]
pub fn ask(socket: &Path, kind: Kind, prompt: &str) -> Asked {
    if !own_socket(socket) {
        return Asked::Unreachable; // own dialog instead – never send a prompt to another user's socket
    }
    let Ok(stream) = std::os::unix::net::UnixStream::connect(socket) else {
        return Asked::Unreachable;
    };
    exchange(stream, kind, prompt)
}

/// One request, one answer line (a touch notice: none – the app closes the connection when it ends).
#[cfg(any(unix, windows))]
fn exchange(mut stream: impl std::io::Read + std::io::Write, kind: Kind, prompt: &str) -> Asked {
    use std::io::ErrorKind;
    let request = Request {
        kind,
        pid: ssh_pid(),
        prompt: prompt.to_owned(),
    };
    if stream.write_all(request.encode().as_bytes()).is_err() {
        return Asked::Unreachable;
    }
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    let complete = loop {
        match stream.read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => break true,
            Ok(1) => {
                line.push(byte[0]);
                if line.len() > MAX_LINE {
                    break false;
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            _ => break false,
        }
    };
    let answer = if complete {
        std::str::from_utf8(&line).ok().and_then(askpass::parse_answer)
    } else {
        None
    };
    line.fill(0); // may carry the secret (base64)
    match answer {
        Some(answer) => Asked::Answer(answer),
        None if kind == Kind::Notice && !complete => Asked::NoticeEnded,
        None => Asked::Unreachable,
    }
}

/// Windows: the app's named pipe, only when its server runs as this user (`connect_own` – the pipe name is
/// predictable, another user could serve it first; ADR 0064).
#[cfg(windows)]
pub fn ask(socket: &Path, kind: Kind, prompt: &str) -> Asked {
    let Ok(stream) = molecp_platform::peer::connect_own(socket) else {
        return Asked::Unreachable;
    };
    exchange(stream, kind, prompt)
}

#[cfg(not(any(unix, windows)))]
pub fn ask(_socket: &Path, _kind: Kind, _prompt: &str) -> Asked {
    Asked::Unreachable
}
