//! Test support for `tests/end_to_end.rs` (copied there as an executable named `ssh`): forks the given program
//! like ssh forks its askpass helper, waits and exits with its status. The askpass peer check (ADR 0022) requires
//! the helper's parent to be an executable named `ssh`; copies of Apple's platform binaries (bash) are killed by
//! macOS, so the tests bring their own.

use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(program) = args.next() else {
        return ExitCode::from(2);
    };
    match Command::new(program).args(args).status() {
        Ok(status) => ExitCode::from(status.code().and_then(|c| u8::try_from(c).ok()).unwrap_or(1)),
        Err(_) => ExitCode::from(1),
    }
}
