//! Database and MCP parts of MoleCP (database clients, catalog and glossary files, Data tab backend and state,
//! control socket and the MCP stdio loop). The pure logic lives in `molecp-sql` and `molecp-catalog`; this crate
//! starts the clients, reads/writes the files and serves the sockets. No async runtime – std threads (ADR 0028).
//!
//! The app shell wires three traits ([`access`]): [`TunnelInfo`] (servers, settings, tunnel states on top of the
//! engine), [`SecretAccess`] (database login passwords from the secret store / askpass layer) and [`Approver`] (the
//! approval dialog before an MCP client may open a tunnel, ADR 0015).
//!
//! Safety rules carried over: passwords reach the clients only via environment (`MYSQL_PWD` / `PGPASSWORD`), never
//! argv; every statement from user or MCP text passes `read_only::check` / `check_select` as the last step before the
//! client, which runs it inside a read-only transaction (ADR 0015, 0019, 0027).

pub mod access;
pub mod ai_requests;
pub mod api;
pub mod app_update;
pub mod browser;
pub mod cancel;
pub mod catalog_store;
pub mod client_cert;
pub mod config_undo;
pub mod control;
pub mod data_rules;
pub mod db;
pub mod files;
pub mod glossary_gaps;
pub mod glossary_store;
pub mod http_login;
pub mod log_live;
pub mod login_wait;
pub mod logins;
pub mod logs;
pub mod mcp_data;
pub mod mcp_log;
pub mod mcp_relay;
pub mod mcp_stdio;
pub mod mongo_session;
pub mod monitor;
pub mod nosql;
pub mod proposals;
pub mod query_history;
pub mod redis_client;
pub mod registration;
pub mod remote;
pub mod reset;
pub mod sqlite;
pub mod store;
pub mod task_hooks;
pub mod updater;

mod ids;

pub use access::{Approver, RemoteFiles, SecretAccess, SummaryAnswer, TunnelInfo, TunnelStatus};
pub use db::{DatabaseConnection, DatabaseError};
