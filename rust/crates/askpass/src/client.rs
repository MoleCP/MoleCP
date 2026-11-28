//! Helper → app: one request per connection over the askpass socket.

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
/// key; the app's peer check compares it with the real parent.
pub fn ssh_pid() -> i32 {
    #[cfg(unix)]
    {
        i32::try_from(std::os::unix::process::parent_id()).unwrap_or(0)
    }
    #[cfg(not(unix))]
    {
        0
    }
}

#[cfg(unix)]
pub fn ask(socket: &Path, kind: Kind, prompt: &str) -> Asked {
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream;

    let Ok(mut stream) = UnixStream::connect(socket) else {
        return Asked::Unreachable;
    };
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

/// Windows (later): named pipe – not built yet.
#[cfg(not(unix))]
pub fn ask(_socket: &Path, _kind: Kind, _prompt: &str) -> Asked {
    Asked::Unreachable
}
