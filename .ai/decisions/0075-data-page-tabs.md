# 0075 Data page: tabs with a connection each, MCP tools in the sidebar
**Status:** accepted (2026-12-23, with the user – three mockup rounds). Supersedes the rejection of "tabs inside the Data
tab" in 0027; changes the Tools pane of 0036. Several Data windows (0027) stay.

**Context (translated):** "Data: tabs, make several connections in one window possible. Several windows must stay
possible." – "Could we move the drop-down for choosing the server into the tab? A click on the arrow opens the choice,
otherwise it activates the tab." – "Show also MCP servers that have no tool for getting tables."

**Decision:**
- **Outer tabs** in every Data window (`stores/dataTabs.ts`, one store per window). A tab = an own `useDataBrowser` with
  its own connection, table, query and results; the sidebar follows the active tab. The Query pane keeps its row of query
  tabs (tabs in tabs): those belong to the database and are shared by all windows, an outer tab does not own them.
- **The engine knows only windows.** A tab passes the window's id (`host`) to every command; only the active tab
  reports its state (title, `data_set_window_state`). One tab's id equals the window's, the others are `<window>-t<n>`.
- **The connection is chosen in the tab** (arrow, shown in the active tab and on hover). Nothing is loaded after a
  change: "Choose a table", with a button for the previous table when this connection has it too.
- **Two tabs side by side** instead of a second window for comparing; "Move to New Window" hands the tab's state over in
  memory (`TabStart`: query, tool, arguments, filter, order).
- **Over a restart** only the main window keeps its tabs (`ui.dataTabs`): connection, table, pane, query tab, tool –
  names only. Filters, arguments and results may hold personal data and are never stored. A restored tab starts when it
  is shown first and never asks to connect.
- **MCP tools live in the sidebar**, grouped by the review: Tools / Waiting for your review / Write tools / Excluded. A
  server whose known tools list no tables shows only them (no error, no Data / Structure pane). An unreviewed tool is
  decided in its form – the same decision as in Sources (0034).
- **Roles can be chosen** (`mcpRemote.<key>.roles`, `remote_data::DataRoles`): Use as Table List / Query Tool / none, on
  this device, only among tools confirmed for read. A table list is called once first; an answer that is no list is
  shown and changes nothing. A chosen tool that is gone or needs other arguments falls back to the recognition by name.
- **Recent arguments** (`commands/data/recent.rs`): the last 10 per tool in the app's memory, for all windows, gone at
  quit, `Debug` without values. Choosing one only fills the form.
- **From a value to another tool** (`lib/toolJump.ts`): suggested by names (`id` of `search_tickets` → `ticket_id` of
  `get_ticket`), the last choice per tool and column first (`ui.dataToolJumps`, names only). It opens a tab with the
  argument filled in.
- **Tools run only by Run** – never from a jump, Recent, a restored or a reopened tab.

**Rejected:** one row for connections and queries together (query tabs are shared and saved, connection tabs are not –
closing one would mean two things); dragging tabs between windows (a web view cannot hand over its state); storing the
recent arguments (personal data on disk).

**Consequences:** the result cache holds 96 results instead of 48. ⌘W closes a tab while there are several, the last one
leaves it to the window. Activity → "Open in Query / Data" uses a tab on that connection or opens one; the extra window
while the main window shows another database (0027 addendum, user 2026-12-01) is unchanged.
