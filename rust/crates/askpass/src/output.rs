//! The only stdout writer of the helper (protocol output for ssh). Rust ignores SIGPIPE, so a closed pipe is an
//! error here, never a crash.

use std::io::Write;

/// Prints the answer line for ssh. False if ssh is gone (`BrokenPipe`) or writing failed.
pub fn print_value(value: &[u8]) -> bool {
    let mut out = std::io::stdout().lock();
    out.write_all(value)
        .and_then(|()| writeln!(out))
        .and_then(|()| out.flush())
        .is_ok()
}
