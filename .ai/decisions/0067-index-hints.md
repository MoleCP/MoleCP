# 0067 Index hints in the Data tab's filter and Query editor
**Status:** accepted (2026-12-15). Extends 0027 (Data tab, read-only); uses the live structure of the Structure pane.

**Context:** The user (2026-12-15, translated): "Data tab – a warning / marker in queries and filters when no index
is used for a column. Mark it in color with a hint." A WHERE filter on a column without an index reads the whole table
– on a big production table that is slow and loads the server, and nothing in the Data tab said so.

**Decision:**
- **Static check against the live structure, no `EXPLAIN`.** `molecp_sql::index_use` reads the text with the SQL
  lexer and looks at column references in conditions only: the whole WHERE filter, `WHERE` and `JOIN … ON` of a query
  (subqueries included; the SELECT list, `GROUP BY`, `ORDER BY`, `HAVING` are no conditions). A column is marked when
  - no plain index (primary key, unique, index – not FULLTEXT / SPATIAL) has it as its first column (`NoIndex`),
  - it is only a later column of a multi-column index and the columns before it have no condition (`LaterIndexColumn`),
  - it has a usable index but sits inside a function call (`DATE(created_at)`, `LOWER(email)` – not reported when the
    table has an expression index) (`Function`), or is compared with `LIKE` / `ILIKE '%…'` (`LeadingWildcard`).
  `EXPLAIN` would be exact, but it is a further statement kind next to the read-only check (0027) and runs on the
  server for every keystroke; the hint is a reading aid, not a plan.
- **Wording stays honest:** "cannot use an index – unless another condition narrows the rows with an index, the
  database reads the whole table (≈ n rows)". The planner may decide otherwise (small tables, statistics).
- **Columns are resolved, never guessed:** a qualifier names an alias or table of the statement; an unqualified name
  counts only when exactly one of the tables has it. In a query, a table whose structure is unknown suppresses all
  hints of that statement (its columns could be taken for another table's).
- **Engines:** MySQL, MariaDB, PostgreSQL, SQLite. ClickHouse (sparse sorting key), MongoDB, Redis: none.
- **No database round trip while typing:** `data_index_hints` uses the structures this app run already read (the
  Data pane reads its table's structure for the header marks). After a query ran, the Query pane asks once with
  `load` – the backend reads the missing structures of the statement's tables (at most 8, not for MCP servers).
- **UI:** a wavy underline in the warning color with the message on hover (CodeMirror hover tooltip), and a chip next
  to the field ("No index: note" / "3 index warnings", tooltip lists every message). The answer belongs to the text it
  was asked for; edits map the marks until a fresh answer arrives (400 ms after typing stops).

**Consequences:**
- Users see slow filters before they run them; nothing is blocked or changed – the statement is sent as typed.
- False positives are possible where the planner uses an index the check does not know (e.g. a PostgreSQL GIN index
  for `LIKE '%…'` with `pg_trgm`); false negatives where the planner skips an index anyway.

**Rejected:**
- `EXPLAIN` per keystroke or per run – a new statement kind past the read-only check, server load while typing.
- Marking in the frontend from `columnMarks` – the Query editor needs the lexer and table resolution; one
  implementation in Rust serves both.
