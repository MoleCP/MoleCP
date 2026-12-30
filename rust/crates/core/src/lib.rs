//! Pure logic of MoleCP – no I/O, no processes, no OS APIs (see `.ai/rules/25-rust.md`).
//! Behavior is pinned by the golden files (`tests/golden/`) and the self-test.

pub mod api_rule;
pub mod check;
pub mod config;
pub mod connections;
pub mod data_rule;
pub mod log_format;
pub mod merge;
pub mod models;
pub mod monitor;
pub mod order;
pub mod proposal;
pub mod reset;
pub mod search;
pub mod self_test;
pub mod sharing;
pub mod ssh_config;
pub mod ssh_import;
pub mod text;
pub mod topology;
pub mod update;
pub mod versions;
pub mod yaml;
