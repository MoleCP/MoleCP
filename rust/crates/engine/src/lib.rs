//! Orchestration layer of MoleCP (connection managers and app state). Talks to the OS only
//! through `molecp-platform`; knows nothing about Tauri – the app shell subscribes to `events::Event`s.

pub mod browser;
pub mod config;
pub mod connection_store;
pub mod drops;
mod engine;
pub mod events;
pub mod failures;
pub mod files;
pub mod hooks;
mod hub;
pub mod login_test;
pub mod logs;
pub mod mounts;
pub mod process;
pub mod servers;
pub mod sessions;
pub mod settings;
pub mod sftp_client;
pub mod ssh_state;
pub mod tunnels;
pub mod uploads;

pub use engine::{
    Engine, FailureNotes, ForwardInfo, LogAvailability, NetworkRunView, OpenParts, ServerStatus, SessionInfo, Snapshot,
};
