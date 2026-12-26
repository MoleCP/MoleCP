//! Pure logic of API modules (ADR 0060) – no I/O, no processes.
//! Modules: `yaml` (descriptions as JSON values, YAML through `saphyr-parser` with limits), `spec` (`OpenAPI` 3.0 /
//! 3.1 and Swagger 2.0 → `ApiSpec`), `rules` (team rules, review, what the AI may use), `request` (building a request
//! from the assistant's arguments and the final excluded check), `tools` (the MCP tool definitions and answer texts),
//! `client_cert` (client certificate files for every HTTP login – ADR 0070).
//! Fetching descriptions, logins and curl are `molecp_data::api`.

pub mod client_cert;
pub mod fields;
pub mod request;
pub mod rules;
pub mod self_test;
pub mod spec;
pub mod tools;
pub mod yaml;
