//! Pure SSH logic of MoleCP – no I/O, no processes, no OS APIs (see `.ai/rules/25-rust.md`).
//! `ssh -v` output parsing, login context, host key pins, the askpass decision logic, secret state and the SFTP v3
//! codec. Classifications, texts and bytes are pinned by the self-test (safety critical, see
//! `.ai/rules/30-ssh-security-keys.md`).

pub mod askpass;
pub mod host_keys;
pub mod log_cmd;
pub mod login_context;
pub mod remote_cmd;
pub mod sealed;
pub mod secrets;
pub mod self_test;
pub mod sftp;
mod sha1;
pub mod ssh_output;
pub mod text;
