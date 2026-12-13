//! Pure logic of log modules (ADR 0062) – no I/O, no processes.
//! Modules: `time` (time layouts → Unix ms), `parse` (lines → flat records), `query` (conditions, the `grep -F`
//! prefilter of the reduced mode), `eval` (rows / groups over a line stream, the shared `Outcome`), `jq` (the fixed
//! program of the full mode and its `$p` argument), `catalog` (structure for the Data Catalog, never values), `mask`
//! (IP masking of AI answers), `live` (the Data tab's live view: read positions, lines → rows in a ring buffer), `presets` (data that fills the generic settings, detection), `tools` (MCP tool definitions, arguments → requests, answer
//! texts with the log's text marked as untrusted). Running commands on the
//! server is `molecp_data::logs`.

pub mod catalog;
pub mod eval;
pub mod jq;
pub mod live;
pub mod mask;
pub mod parse;
pub mod presets;
pub mod query;
pub mod self_test;
pub mod time;
pub mod tools;
