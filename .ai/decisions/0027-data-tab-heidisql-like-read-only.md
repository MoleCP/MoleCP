# 0027 Data tab: HeidiSQL-like table browser, read-only, building blocks shared with MCP
**Status:** accepted (2026-11-20)
**Implementation:** pure building blocks in `molecp-sql` (`rust/crates/sql`), database runs in `molecp-data`, UI in
`rust/ui/src/components/data`.
**Context:** Users want to look at schemas, tables, columns, keys and sample data of the servers with a database
forward, filter rows (`id IN (10, 20, 33, 45)`), like HeidiSQL – and later let AI assistants do the same via MCP.
**Decision:** Main tab **Data** (⌘3, independent of the MCP setting): server picker (Connect servers with a
MySQL/PostgreSQL forward) + database/table tree from the data catalog (re-read live with "Reload", saved as the catalog
– metadata only); right side **Data** (grid, 100 rows by default, adjustable and remembered, paging, header click sorts
on the server, raw WHERE filter like HeidiSQL, quick filters from cell values, "Count") and **Structure** (columns with
PRI/UNI/MUL, null, default, extra, comment; keys incl. multi-column; foreign keys). Statements are built by pure types
in `molecp-sql` (`TableRef`, `TableQuery`, `SQLQuote`, `TabularResult`, `TableStructure`) and run with
`DatabaseConnection` (read-only transaction, statement timeout) after `read_only::check` – the same protection as the
MCP `query`. MySQL connects with the table's schema as default database (unqualified names in subqueries resolve, like
`USE`). Logins and tunnels as everywhere (database login per server, password may be unlocked – user action); a tunnel
is never started automatically ("Connect" button). Row data is shown only, never stored.
**Consequences:** Needs the mysql/psql client (Requirements: needed whenever such servers exist, not only with MCP).
MySQL `--batch` prints NULL and the text 'NULL' the same way; psql runs in a structured mode for the Data tab (see update). Grid with dynamic,
virtualized columns (`ResultGrid.vue`). PostgreSQL is untested end to end (no server on the dev Mac). Self-tests `data:`.
**Later (MCP):** a tool like `browse_table(server, table, filter, order, limit)` on `TableQuery`, keys/foreign keys in
`describe_table` via `TableStructure` – see backlog.
**Rejected:** a table component with fixed columns for the grid (columns differ per table); storing sample rows (privacy).

**Update 2026-11-20 (feedback on the first iteration):**
- **Catalog on every connect:** `Engine::on_tunnel_connected` triggers a forced catalog update (non-interactive – a
  locked password is never asked for) regardless of age and of the MCP setting – a daily catalog showed dropped tables. The
  Data tab reloads it on `CatalogUpdater::generation` and deselects a table that is gone; an "unknown table" error
  triggers a refresh. "Reload" goes through `CatalogUpdater` too (one update per server at a time). Supersedes the
  "once a day, only while MCP is enabled" part of ADR 0016.
- **Query pane** (supersedes "free SQL editor rejected"): named query tabs per server (`SavedQuery`, settings
  `ui.dataQueries`, selected tab `dataQueryTab`), SQL editor with token colors (`molecp_sql::lexer`). ⌘↩ runs the selection
  or the statement under the cursor (`lexer::statement`, `;` outside strings/comments). **SELECT only:**
  `read_only::check_select` = `check` + first keyword SELECT/WITH + no write word outside strings/quoted identifiers
  (insert, update, delete, merge, replace, truncate, drop, alter, create, grant, revoke, call, into, lock, handler) –
  catches data-modifying CTEs, MySQL `WITH … UPDATE`, `SELECT … INTO`; a word before `(` is a function (MySQL
  `REPLACE()`/`INSERT()` pass). Columns named like such a word must be quoted. The read-only transaction stays the
  actual protection. Rows: `limit + 1` are fetched, more rows → "more rows exist"; the result sorts locally.
- **Colors:** `ColumnKind` from the declared type (catalog / structure) or guessed from the values (query results);
  type colors (light/dark) for grid, Structure, editor and the SQL in the footer.
- **Hidden columns:** header menu / cell menu, per "server|table" or "server|query:<id>"
  (settings `ui.dataHiddenColumns`). Data still uses `SELECT *` (hiding is display only).
- **Autocompletion (later the same day):** own popup that never takes the focus from the editor (the platform's inline
  completion inserted the first match while typing). Opens while a name is typed (letters, digits, `_`, `.`), Esc/F5
  shows all. Pure logic `molecp_sql::completion` (catalog only, no database call): context = `alias.` / `table.` / `schema.`
  qualifier, tables of the statement under the cursor with aliases (`references`: FROM/JOIN, comma lists), FROM/JOIN →
  tables first; prefix before contains; names quoted when needed (PostgreSQL: not lower case); keywords only of a
  SELECT. The WHERE filter became a single-line `SqlEditor.vue` (colors + completion).
- **Value viewer, F9, export (later the same day):** double-click / "Show Value…" opens a window per value: Original,
  JSON formatted by re-indenting the text (`format::pretty_json` – a JSON parse + serialize would reorder keys
  and re-escape), XML pretty-printed, hex dump of the UTF-8 bytes. Binary columns are not byte-exact (the clients
  print text, invalid UTF-8 becomes U+FFFD) – the viewer says so and points to `HEX(col)`. F9 works in the grid and in
  the editors. Export (`molecp_sql::export`, `ExportSheet.vue`): CSV/TSV, JSON, SQL INSERT, Markdown; selected/shown/ all rows –
  "all" runs the statement again without LIMIT through the same read-only path (`TableQuery::unlimited`, Query:
  `check_select` of the sent statement), capped at 1,000,000 rows, in memory, client timeout 120 s. An export is the
  only way row data reaches the disk – only by the user's explicit Save.
- **Several Data windows, index markers, function help (later the same day):** the main window's Data tab is
  persistent (remembers server / query tab), extra Data windows have their own non-persistent state (own server,
  table, pane, filter, results, export). Rejected: tabs inside the Data tab – windows can be put side by side for
  comparing (and merged into macOS window tabs by the user). Query tabs and hidden columns live in the shared
  `DataStore` (`molecp-data` `store.rs`, one source for all windows, saved with a delay); a window whose chosen tab was closed elsewhere falls
  back to the first. The structure is now loaded with every table (3 small metadata queries) – the Data grid shows key
  symbols from `TableStructure::column_marks`. Function help: `molecp_sql::functions` (≈100 entries, per engine,
  aliases) and `functions::hint` (innermost known call, argument index by commas outside strings/comments).
- **Server picker icons:** status dot + data source badge (`SourceIcon`). `DataSourceKind` = engine of the forward (the same value
  that picks the client – no extra detection) plus `Mcp`, prepared for MCP servers as data sources (not used yet).
  No vendor logos (trademarks, unreadable at 16 pt) – letter badges.
- **PostgreSQL output (later the same day):** plain psql `-A` output split values with line breaks into extra rows
  (BI tool XML). The Data tab runs psql in a structured mode: records end
  with NUL (`--record-separator-zero`), fields separated by U+001F, NULL = U+001E (`-P null=`) → `TabularResult::parse_postgres`.
  MCP (`query`) keeps the readable tab format. Not tested against a real PostgreSQL server (none on the dev Mac).
- **Variables (later the same day):** `SET @name = value;` in the Query tab is not sent – `molecp_sql::variables::prepare`
  collects the SETs (selection, or every SET above the statement under the cursor), resolves variables used in
  later SETs, and puts the values into the query (`@name` tokens outside strings/comments, case-insensitive; a single
  literal as is, else in parentheses). Order: substitute → `read_only::check_select` (last step, nothing replaced
  after it) → server. Unknown variables, `SET` of anything but `@var`, unbalanced parentheses are refused; a `;`
  always ends the SET (lexer), so a value cannot add a statement. MySQL only (PostgreSQL has no `@vars`). Reusable for
  an MCP tool that accepts the same scripts. Rejected: sending the SETs to the server (two statements per run –
  the read-only path allows one; the MCP check would have to allow SET).
- **Sort, reset, Open in Query (later the same day):** `TableQuery::order: Vec<SortKey>` (several
  columns), `TableQuery::toggled` (click: ascending → descending → off; ⇧-click adds / flips / removes), header numbers when
  several columns sort; reset and first-page buttons. "Open in Query" = `TableQuery::script` (readable, visible columns
  explicit when some are hidden, applied filter, order, limit, offset) in a new query tab with the table's database;
  selected rows add `pk IN (…)` (single-column primary key only).
- **Sorting / Columns popovers, key colors (later the same day):** HeidiSQL-like "Sorting (n)" (column picker,
  ascending/descending, remove, add, reset – applied at once) and "Columns (shown/all)" (checkboxes, search, show/hide
  all) above the filter; header ⇧-click stays. Key colors follow HeidiSQL: primary gold, unique red, index green,
  FULLTEXT blue, SPATIAL purple (display kind from MySQL's index type).
- **Tooltips (later the same day):** native tooltips need ~1.5 s and show plain text. own styled tooltip (0.35 s,
  since 2026-12-23 0.1 s delay – user, follows from cell to cell without a new delay, hidden on click/key/scroll) for grid cells, headers and
  controls – the whole app uses it instead of native tooltips (UI: `v-tip`, `rust/ui/src/lib/tip.ts`).
- **Binary columns, cell copy (later the same day):** the mysql client prints raw bytes, decoded as UTF-8 they are
  garbage. The Data grid selects binary columns (`ColumnKind::Binary` from the catalog type) as `HEX(col) AS col`
  (`TableQuery::with_binary` – explicit column list) and shows them with `binary::display`: 16 bytes as
  UUID (MySQL `BIN_TO_UUID` order, no swap), others `0x…`; PostgreSQL bytea (`\x…`) is formatted the same.
  `binary::literal` turns a shown value back into `0x…` (quick filter, selected rows, SQL export). Free queries are
  not rewritten (use HEX/BIN_TO_UUID). Grid: a click focuses a cell (framed), ⌘C copies that value
  when one row is selected, ← → move the focus.
- **Filter history (later the same day):** per "server|table" the last 10 filters that ran without error
  (`DataStore`, settings `ui.dataFilterHistory`), menu "WHERE" left of the filter. The one-line filter editor must never scroll vertically – its text could scroll
  out of sight and the filter looked empty.

## Addendum 2026-11-29: MCP on the Data tab's building blocks
- **`browse_table`** (MCP tool, control op `browse`): rows of one table with filter (WHERE text), order, limit
  (default 100, 1–10 000) and offset, built by `TableQuery` exactly like a Data tab page – no SQL string of its own.
  The table is named like the catalog (`TableRef::from_name`: MySQL `schema.table`, PostgreSQL
  `database.schema.table` or `schema.table` + `database`); the order is parsed by `table::parse_order` into
  `SortKey`s (columns with ASC/DESC only – no expressions, quoting by `quote::identifier`). `TableQuery::checked`
  runs before the tunnel state is looked at and again with the connection's engine; the checked statement is the one
  sent (and logged, ADR 0040). Binary columns are not rewritten to HEX (the MCP path has no catalog types at hand –
  same as free queries).
- **Keys in `describe_table`:** read **live** (control op `structure`, the Data tab's three structure queries via
  `browser::read_structure`, `TableStructure::keys_text`) when the named server – or, without a name, the first
  connected server whose catalog has the table – is connected; otherwise the catalog answer stands alone. Never
  connects and never unlocks a saved password (the catalog answer is complete without keys). The catalog does **not**
  store keys: collecting them for every table on every connect costs two more metadata queries per server and grows
  every catalog file, while the assistant needs them only for the table it is about to join – and then the server is
  connected anyway. Rejected: keys in the catalog (cost above; stale after schema changes like the columns).
- **`SET @var` scripts in MCP `query`:** `variables::prepare_script` = the Query tab's `prepare` with the whole script
  selected (SETs + exactly one statement); a script without SET is passed unchanged. The read-only check
  (`read_only::check` – MCP also allows SHOW/DESCRIBE/EXPLAIN) runs on the result as the last step.

## Addendum 2026-12-16: connect on choosing a source, fresh table list after a Data tab connect

- **Connect question when a source is chosen** (user, translated: "I would like a Connect pop-up after all when I
  actively choose a connection in the drop-down that is not connected yet"): `chooseServer` in the browser store shows
  the existing connect dialog after a pick in the server pull-down when the source is disconnected (without a
  `blocker`, or a direct MCP server) or failed. Only that click – a source chosen for the user (start, removed source,
  MCP activity → Open in Query) never asks. Still nothing connects without the user's "Connect" (see above).
- **Fresh table list after a connect from the Data tab**: the automatic update on every tunnel connect stays
  unforced (reconnects after a network change would reload again and again), so a list younger than a day stayed.
  A connect started in the Data tab (sidebar link, error card, connect dialog, schema menu) marks the source; when
  its state turns "connected" the store forces `collectCatalog` – without fetching a new SQLite copy ("Fetch fresh"
  does that). The catalog is read per database source, so "Reload Tables" in the schema / table context menu reloads
  the whole list, not one schema.
- **Outdated list read again on facts (2026-12-17):** `molecp_sql::client::unknown_name` reads the table or column
  an "unknown …" error names (MySQL / MariaDB 1146 / 1054, PostgreSQL `relation` / `column … does not exist`,
  ClickHouse 60 / 47, SQLite `no such table / column`; last part of a qualified name). A Query tab run that fails on a
  **table** the stored list names collects the catalog (`Data::table_gone`); a table page that fails on a **column**
  the list gives that table does too (`column_gone` – the page names binary columns, the filter may name one). Columns
  in a free query do not count: an unknown column there may belong to another table of the list. A name the list
  does not know (a typo) never reads the list. The age of the list is shown below the filter field (orange after a
  day).
**Addendum 2026-12-23 – tabs after all (ADR 0075):** the Data page and every Data window have tabs, each with its own
connection; the rejection above ("windows can be put side by side") is superseded. Several windows stay possible.
