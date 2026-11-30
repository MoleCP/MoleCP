# 0044 Several glossary files, each optionally dedicated to a connection or database
**Status:** accepted (2026-11-30) – supersedes in part 0042 ("Rejected: several glossary files", "no file header")

**Context:** ADR 0042 scoped single terms; a glossary stayed one file per user. The user (translated): "with
databases I would like a complete glossary to be dedicated to one database, not only a few tables. When tables are
moved, then mostly inside one server." A database maintained by another team gets its own glossary; scoping every
term by hand is error-prone, and a table that moved to another database of the same server should still be found
there first.

**Decision:**
- **Several files.** The main glossary stays (own copy or `glossaryPath`); further files are listed in the setting
  `glossaryExtraPaths` (only the MCP tab's glossary commands change it – files picked in a native panel; a plain
  settings patch is refused). The MCP tools read every file (`glossary_store::all_paths`, the control socket's
  `servers` answer carries `glossaries`; `glossary` stays the main file for `--mcp` processes of a former build).
  An unreadable file never hides the others – its error is shown with the answers. The editor edits one file at a
  time (switch only without unsaved changes) and polls it as before.
- **File scope.** A file may start with `scope:` (one value or a list, the names of ADR 0042) and keep its terms under
  `terms:`; without `scope` the file is the plain list it always was (byte-identical rendering, older files load
  unchanged). Every term without an own `scope` gets the file's scope (`GlossaryFile::effective_entries`) – the
  search code of 0042 is unchanged. A term's own scope must lie inside the file's (`SourceScope::covers`: `reports1`
  covers `reports1/mysql`); anything else is refused on load and a problem in the editor. Received files that are
  imported into another glossary keep their meaning: imported terms carry the received file's scope.
- **Same server first.** Tables mostly move inside one server. Lookup order for a bound table and for the tables of a
  scoped term: the bound/scoped database, then other databases of the same connection, then the rest. A bound table
  missing on its source but found on the same connection says "moved within the server?" and names that database
  first. `describe_table` keeps a scoped term when the table is on another database of the term's connection.

**Consequences:** The `scope` + `terms` form is read by older app versions as "not a list" – they refuse the file
(beta, acceptable; plain files stay compatible). Duplicate terms across files are allowed (each file checks its own
duplicates) – the same word may mean different things on two databases. Settings → MCP shows the term count of all
files.

**Rejected:** a file scope as a default inside the single file (global terms next to dedicated ones in one file, and
no way to hand one database's glossary to its own maintainers); scope per topic (topics are display groups, renaming
one would change meaning).
