# Data browser (Data tab)
Status: done (2026-11-20). Code: `molecp-sql` (pure building blocks), `molecp-data` (database runs), UI in
`rust/ui/src/components/data`.

## Goal
"A data manager for servers that have a database … schema, tables and columns … also the existing keys. Select
and filter data (e.g. `id IN (10, 20, 33, 45)`) … later also with MCP. Take HeidiSQL as the model … 100 sample rows
per table, limit adjustable." (2026-11-20, translated)

## Decisions
- New main tab **Data** (⌘3; Servers ⌘4, MCP ⌘5) – independent of the MCP setting. HeidiSQL-like: left the server
  picker (Connect servers with a MySQL/PostgreSQL forward) + database/table tree with search; right **Structure**
  (columns with type, null, default, key, extra, comment; indexes/keys; foreign keys) and **Data** (grid).
- Tree from the data catalog (already collected on connect); "Refresh" re-collects it. Structure and data are read
  **live** through the tunnel (needs a connected tunnel – button "Connect" otherwise, never automatic).
- Data: `SELECT * FROM <table> [WHERE <filter>] [ORDER BY <col>] LIMIT <n> OFFSET <m>`; filter = raw WHERE text like
  HeidiSQL, limit default 100 (remembered, adjustable), paging, click on a column header sorts on the server, "Count".
  Statement goes through `read_only::check` + the read-only transaction of the database connection (same protection
  as the MCP `query`). The generated SQL is shown (copy).
- Pure building blocks (`TableQuery`, identifier quoting per engine, `TabularResult` parser,
  structure queries/parsers) – reusable by a later MCP tool (e.g. `browse_table` / keys in `describe_table`).
- Grid with dynamic columns (copy, context menu "Filter: column = value", NULL shown grey).
- Values are never stored (only shown); nothing written to disk.

## Steps
- [x] Building blocks: TableQuery (MySQL/PostgreSQL), quoting, TSV parser (MySQL escapes, NULL), structure SQL + parse
- [x] Data browser model (server, table, filter, limit, offset, order, results, structure, errors)
- [x] Data view + `ResultGrid.vue`; tab + shortcuts; Requirements text
- [x] Self-test `data:` checks (SQL building, quoting, rejection of `;`, parser)
- [x] E2E against a local mysqld (structure incl. keys/FKs, filter IN, order, limit, offset, count, NULL, escapes,
      write attempt rejected)
- [x] Docs: CHANGELOG, README, rules/00 layout, ADR 0027, backlog (MCP follow-up)

## Verification
Regression + self-tests; E2E with Homebrew mysqld; screenshot via TEMP-TEST hook. **PostgreSQL untested end to end**
(no server on the dev Mac). Real servers (tunnel + database login) – user tests.

## Iteration 2 (2026-11-20, user feedback)
- [x] Catalog refreshed on every tunnel connect (dropped tables were still listed), "unknown table" refreshes it
- [x] Type colors in grid / Structure / SQL; hidden columns (header menu, per table / query tab)
- [x] Query pane: SELECT only (`read_only::check_select`), named tabs saved per server, editor with colors,
      ⌘↩ = selection or statement under the cursor
- [x] Self-tests `query:` (11), E2E against local mysqld (21 checks), screenshots
- Found while testing: the statement range ended at the last token and dropped a closing `)` – now trimmed by
  whitespace only.
- [x] Autocompletion of tables/columns in the Query editor and WHERE filter (`molecp_sql::completion`, own popup),
      self-tests `complete:` (10), UI test with simulated typing (17 checks), screenshots
- [x] Value viewer (double-click; JSON/XML/hex), F9, export (CSV/TSV/JSON/SQL/Markdown, all rows) – self-tests
      `value:`/`export:` (9), E2E against local mysqld (10 checks incl. Python csv read-back), screenshots
- [x] Several Data windows (`DataStore` in `molecp-data` shared by all windows), key symbols in the Data headers, column search in Structure,
      SQL function help (strip + completion) – self-tests (6), E2E with real windows against local mysqld (13 checks)

## Open points
- MCP: tool `browse_table(server, table, filter, order, limit)` on `TableQuery`; keys in `describe_table`.
- MySQL `--batch` prints NULL and the string 'NULL' the same way.
- Found while testing: MySQL needs the table's schema as default database, otherwise subqueries in the filter fail
  (`ERROR 1046 No database selected`) – `TableRef::connection_database`.
