//! Pure SQL building blocks of MoleCP (Data tab and MCP): statements for one table,
//! identifier/literal quoting per engine, result parsers, structure queries, the SQL lexer, the read-only check,
//! autocompletion, index hints, `SET @var` substitution, value formats and export rendering. No I/O, no processes (ADR 0027).
//!
//! Everything the Data tab or MCP sends still goes through `read_only::check` (or `check_select`) and the read-only
//! transaction of the database client – this crate only builds and checks text.
//!
//! Positions (tokens, cursor, selection) are UTF-16 code units – the unit JavaScript strings (CodeMirror) use, so
//! the frontend can pass its offsets through unchanged.

pub mod binary;
pub mod catalog;
pub mod client;
pub mod completion;
pub mod data_rules;
pub mod doc_rules;
pub mod elastic;
pub mod elastic_rules;
pub mod explain;
pub mod export;
pub mod format;
pub mod functions;
pub mod grid;
pub mod history;
pub mod index_use;
pub mod key_rules;
pub mod kind;
pub mod lexer;
pub mod mongo;
pub mod overview;
pub mod pretty;
pub mod qualify;
pub mod quote;
pub mod read_only;
pub mod redis;
pub mod resp;
pub mod saved;
pub mod self_test;
pub mod source;
pub mod sqlite;
pub mod structure;
pub mod structure_state;
pub mod table;
pub mod tabular;
pub mod text;
pub mod variables;
mod xml;

pub use lexer::Utf16Range;
pub use read_only::Rejection;
