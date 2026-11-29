# 0016 MCP finds servers via a per-user data catalog and a shared glossary
**Status:** accepted – in part superseded by 0042 (terms can be scoped to a connection/database, tables bound to
a database source; unbound references work as described here)
**Context:** Claude only found the right server when the user named it ("data hub … conversion for product X").
Descriptions per server in `servers.yaml` were rejected by the user: tables move between servers, and every change
would mean sending a new `servers.yaml` to everyone. Colleagues also have different access (one only to
the data hub, another only to a department server). A confidential server should only be used when named.
**Decision:** Two sources, both outside the app binary:
- **Data catalog** (per user, automatic): when a tunnel is up, the app reads `information_schema` (tables, columns,
  comments, row estimates – no contents) with the user's MySQL user and stores it per server
  (`Application Support/MoleCP/catalog/<id>.json`, at most once a day, forced by Settings → MCP → Update
  Now or by a query that fails with "table/database doesn't exist"). `ERROR 1045` is stored as "no access" – such
  servers are never suggested. The app collects, the MCP process only reads the files.
- **Glossary** (shared, maintained by the team): `glossary.yaml` with term, aliases, description, `schema.table`
  references (no server names – the catalog resolves them, so a move needs no glossary change), column meanings and
  example SQL. Edited in the MCP tab; the file can live in a shared folder / git repo (`glossaryPath`), the app
  polls it every 3 s and reloads (keeps unsaved edits, shows "changed by someone else").
- MCP tools `find_data` (glossary first, then catalog tables ranked with IDF-like weights: a keyword found in few
  tables counts more – a rare table-name word beats a common product code) and `describe_table`. `mcp: explicit` in `servers.yaml`
  excludes a server from the search; `list_servers` shows "explicit only".
- **Update 2026-11-05 (transparency, maintenance):** glossary and catalog live in one **MCP tab** that exists only while MCP
  is enabled (nothing is collected otherwise – superseded 2026-11-20: collected on every tunnel connect for the Data tab,
  ADR 0027); the catalog is shown per server (tables, columns, update, delete). The
  glossary keeps only what the catalog cannot know: a term found by name/alias also searches for its short codes
  (term and aliases of 3–5 chars, a product name → its short code), so product entries need no schema lists; tables are
  picked from the catalog, column notes and example are optional. Longer aliases are not added – rare words
  (parts of compound words) outweighed the question in the ranking.
- Glossary terms can carry `instructions` (prompt text): shown when the term matches; `always: yes` makes them
  team rules that are prepended to every tool answer (list_servers, find_data, describe_table, query) and appended
  to the MCP instructions – instructions alone are read only at session start, so the tool answers carry changes.
**Consequences:** A server appears only after it was connected once with this version (the result says which servers
have no catalog). Catalog ≈ 7 MB for all 25 servers; `find_data` decodes all files per call (≈0.5 s). Database
comments are almost unused (data hub: 2 of 286 tables) – meaning has to come from the glossary.
**Rejected:** `description:` per server in `servers.yaml` (outdated after moves, redistribution); relying on
`TABLE_COMMENT`/`COLUMN_COMMENT` (empty); the MCP process connecting servers to search (needs PIN/touch per server).
