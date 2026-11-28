//! The only module of the CLI that writes stdout/stderr. A closed pipe (e.g. `| head`) is "peer gone", not a panic:
//! Rust ignores SIGPIPE, so `print!` would panic on EPIPE.
#![allow(clippy::print_stdout)]

use std::io::Write as _;

/// Writes `text` unchanged to stdout (no extra newline).
pub fn out(text: &str) {
    let mut stdout = std::io::stdout().lock();
    if stdout.write_all(text.as_bytes()).and_then(|()| stdout.flush()).is_err() {
        // BrokenPipe or similar: nobody reads any more – nothing sensible left to do.
    }
}

/// Writes one line to stderr.
pub fn err(message: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{message}");
}

/// Stdout for a line protocol (`--mcp`): the caller writes and flushes each message (behind its own lock – the MCP
/// server writes from a second thread too, so this is `Stdout`, not a thread-bound `StdoutLock`); a closed pipe
/// shows up as a write error, never a panic.
pub fn protocol_writer() -> std::io::Stdout {
    std::io::stdout()
}
