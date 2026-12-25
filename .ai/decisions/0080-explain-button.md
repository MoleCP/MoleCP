# 0080 "Explain" in the Query tab
**Status:** accepted (2026-12-24). Extends 0027 (read-only) and 0067 (index hints, which stay static).

**Context:** The index hints (0067) are a static look at the text; what the database really plans needs `EXPLAIN`. 0067
left it out because it is a further statement kind next to the read-only check and must not run on every keystroke.

**Decision:**
- A button next to **Run**, on click only: MySQL, MariaDB, PostgreSQL, SQLite, ClickHouse. Disabled with the reason for
  MongoDB and MCP servers (their query tool takes SELECT only).
- **One function builds the statement** (`molecp_sql::explain::statement`), in this order: `check_select` on the user's
  text → a fixed prefix per engine → `read_only::check` on the whole, which must return it unchanged. So the rule "the
  check is the last step, nothing is transformed after it" (0027) still holds: the prefix is a constant, put on between
  two checks, and nothing touches the text after the second one.
- **Never `ANALYZE`** (it runs the statement): the prefix has no such word, and the user's text cannot add one – options
  stand directly behind `EXPLAIN`, and `check_select` guarantees that SELECT or WITH stands there (a text starting with
  `ANALYZE`, `(`, `FORMAT=…`, `VERBOSE` or `EXPLAIN` is refused). Self-test cases `explain: …` cover every engine.
- Prefixes: `EXPLAIN FORMAT=TRADITIONAL` (MySQL 8.0.32+ may be configured to another default format), `EXPLAIN`,
  `EXPLAIN QUERY PLAN`, `EXPLAIN indexes = 1` (ClickHouse: parts and granules read).
- The read-only transaction / `readonly=2` / `-readonly -safe` stays as for a run. It matters here too: MySQL may evaluate
  parts of a statement while planning, ClickHouse evaluates scalar subqueries.
- **Shown:** MySQL / MariaDB as the grid (their plan is a table), the others as text. On top only what the plan itself
  says: full table scans and full index scans with the estimate and what it means (MySQL: rows to read; PostgreSQL: rows
  *after* the filter; ClickHouse: all granules). No advice, no cost rating; the tooltip says that a full scan of a small
  table is normal and a LIMIT can end it early.
- No entry in the query history (0079).

**Notes:** The sqlite3 shell draws `EXPLAIN QUERY PLAN` as its own ASCII tree in every output mode (3.45, also
`.mode ascii`) – it arrives as the "header" of an empty result (`explain::sqlite_tree`).

**Rejected:** `EXPLAIN ANALYZE` with a confirmation (it runs a slow query a second time; PostgreSQL also runs functions with
side effects); JSON plans with a drawn tree (four formats, more to maintain than the text gives).
