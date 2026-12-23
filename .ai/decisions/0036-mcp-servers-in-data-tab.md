# 0036 Remote MCP servers as Data tab sources, tool browser
**Status:** accepted (2026-11-25, with the user; extends 0027 and 0034)
**Context:** Teams expose databases through MCP servers (often the only way in: no SSH login, no database user). The
user wanted to work with them in the Data tab like with a database – "we may not get all information, but a good
part" – plus a browser for any tool of the server.
**Decision:**
- Every `mcp` module is a Data tab source with the id `mcp:<connection>/<module>` (badge MCP), listed after the
  databases: connections ticked for Connect or with an active tunnel, and servers reached directly.
- The Data tab uses three **roles**, recognized among the tools by name and input schema
  (`molecp_catalog::remote_data::data_tools`): *list tables* (no required argument), *describe* (one table argument,
  optionally a separate schema argument) and *query* (one SQL argument). Table list → sidebar (stored like a catalog
  file but left out of the catalog summary and `find_data` – AI assistants reach these servers through the gateway),
  describe → Structure pane and catalog columns (first 60 tables), query → Data pane pages, COUNT, the Query tab and
  "export all rows". No schema overview (needs `information_schema` access the tools may not give).
- Answers are parsed best effort into rows: JSON lists of objects, `{columns, rows}`, objects holding one list,
  `structuredContent`, tab separated text (`NULL`, backslash escapes), Markdown and CSV tables; anything else shows as
  JSON or text. The SQL dialect comes from the tools' texts (PostgreSQL / MySQL), else MySQL is assumed and shown.
- **Only tools the user confirmed for read** are called (the same review as for the gateway, ADR 0034 – one decision
  for AI assistants and the Data tab; the review and the OAuth login can also be done in the Tools pane). Write tools
  are never called from the Data tab. Statements still pass `read_only::check` / `check_select` as the last step: the
  remote server's own guarantees are unknown.
- **Tools pane**: every tool with a form from its input schema (text, multi-line for SQL-like names, integer, number,
  boolean, enum, JSON for arrays/objects); arguments are checked in Rust against the schema
  (`remote_data::arguments`) before the call. The answer shows as grid (exportable), JSON or text.
**Consequences:** How much works depends on the server: without a recognized list tool the sidebar stays empty (the
Tools pane still works); servers whose tables have no schema qualifier are not listed (the Data tab qualifies every
table). Binary columns are not converted (no full column list / dialect guarantee) and paging relies on the server
honoring `LIMIT/OFFSET`; a server-side row cap shows as "more rows". Tested end to end with
`data/tests/remote_e2e.rs::data_tab_through_mcp` against `testenv/mcp/server.py`.
**Rejected:** a separate "MCP" tab per server (the Data tab already has grid, export, query tabs); calling write tools
with an approval from the Data tab (not needed for browsing data, keeps the Data tab read-only); trusting
`readOnlyHint` for the Data tab.

**Addendum 2026-11-26:** the Query tab's database reaches the query tool – as its optional database argument
(`schema`/`database`/`db`, recognized like describe's), else as the prefix of the tables of that database after
FROM/JOIN (`molecp_sql::qualify::tables`, MySQL only, before `check_select`; strings, CTEs, subqueries and EXTRACT
stay). Without it MySQL answered "No database selected". The MCP tab's Data Catalog shows these table lists (read
from their files); the summary and `find_data` still leave them out.

**Addendum 2026-11-27 – connected means an open session:** a server reached by its URL counted as "connected", so its
dot was green all the time (user: "must be activated, not permanently green"). Now the Data tab's state of an MCP
source (`mcp_data::connection_state`) is: a tunnel that is coming up / failed shows its own state, then the progress
or failure of a Connect (`remote::Progress`), then **connected only while a session is open** (`Remote::session_open`,
the `Mcp-Session-Id` map; "" for servers without sessions). Connect (sidebar link, "Connect to …?" dialog → command
`data_connect_tunnel`) runs on its own thread: tunnel through the normal path, wait for it, `tools/list` (opens the
session), on `NeedsLogin` of an OAuth server the browser login (the user clicked – ADR 0034) and `tools/list` again.
`data_disconnect` forgets the session (the tunnel stays, it belongs to the Connect tab). The Data tab calls nothing
without a connection (`DataError::McpDisconnected` → the UI asks to connect). A request that does not get through
(curl error), a tunnel that is down or a lost login ends the session, so the dot turns grey again. `Remote` calls a
change hook on every session / progress change; the app relays it as `data-tunnel-status`.
Consequences: an AI assistant's gateway call also opens a session (the gateway is not gated by the Data tab), so the
Data tab may show a server as connected after an assistant used it – that is the truth, not a bug. No idle timeout
(the server's own session expiry is handled by the 404 → new session path); no HTTP DELETE of the session on
Disconnect (optional in the spec, would need token + tunnel at that moment).
**Addendum 2026-12-23 (ADR 0075):** the tool list moved from the Tools pane into the sidebar, a server without a table list
shows only its tools, and the tools for the table list / the queries can be chosen by the user instead of by name only.
