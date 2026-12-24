//! OS layer: everything that differs between macOS, Linux and Windows (ADR 0064) lives here behind small APIs/traits.
//! `cfg(target_os)` is allowed only in this crate (and minimal window tweaks in the app).

pub mod ffi;
pub mod fs;
pub mod ids;
pub mod instance;
pub mod memfile;
pub mod paths;
pub mod time;

// Secrets and askpass peer checks (owned by the auth port)
pub mod localauth;
pub mod peer;
#[cfg(windows)]
mod pipe;
pub mod secrets;

// Watchers and system integration (owned by the platform port)
pub mod autostart;
pub mod certstore;
pub mod command;
pub mod desktop;
pub mod fido;
pub mod mounts;
pub mod net;
pub mod notify;
pub mod procs;
pub mod terminal;
pub mod tools;
