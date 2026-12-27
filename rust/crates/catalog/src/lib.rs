//! Pure logic of the MCP data features of MoleCP (ADR 0016, 0021, 0025) – no I/O, no processes.
//! Modules: `glossary` (glossary.yaml), `catalog` (per-user data catalog), `search` (`find_data` / `describe_table`),
//! `mcp` (scope and tool answer texts), `remote` / `remote_data` (remote MCP gateway, MCP servers in the Data tab),
//! `favorites` / `favorite_run` (favorite groups and their start, ADR 0074), `files` (file catalog, paths, summaries and the file tools of ADR 0037), `mcp_log`
//! (MCP activity log entries and day files, ADR 0040), `parallel` (parallel calls of assistants, ADR 0068),
//! `tool_finder` (tools added after an assistant listed them, ADR 0069), `ai_access` (requests and grants of AI
//! assistants, ADR 0076), `gaps` (words no glossary term explains, ADR 0084).
//! Reading/writing files, running the catalog queries and the stdio server are engine work: the functions here take
//! the loaded data (and "now", formatters, loaders) as parameters.

pub mod ai_access;
pub mod catalog;
pub mod favorite_run;
pub mod favorites;
pub mod files;
pub mod gaps;
pub mod glossary;
pub mod mcp;
pub mod mcp_log;
pub mod parallel;
pub mod remote;
pub mod remote_data;
pub mod search;
pub mod self_test;
pub mod text;
pub mod tool_finder;
