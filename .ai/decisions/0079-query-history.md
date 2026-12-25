# 0079 Query history of the Data page's Query tab
**Status:** accepted (2026-12-24). Extends 0027 (Data tab); storage rules like 0040 (MCP activity log).

**Context:** A statement that was overwritten in the editor or run in a temporary tab was gone. The user accepted the
proposal (2026-12-24, translated): "query history: searchable, per database, only local; queries may hold customer data,
therefore with a switch and an expiry".

**Decision:**
- **What is kept:** statements the user ran in the Query tab and that reached the database: the user's own text (layout,
  comments, the `SET @…` statements used), chosen database, time, shown rows, duration, or that it failed. **Never** rows
  or the server's error text (it repeats values). Not kept: statements the read-only check refused, runs without tunnel or
  login, table browsing, Explain (0080), anything AI assistants run (they have the activity log).
- **Every source with a Query tab** (SQL databases, MongoDB requests, MCP servers with a query tool): they run through the
  same `data_query_run`. Redis has no Query tab.
- **Default on, 30 days without another run** (choices 1 / 7 / 30 / 90 / 365, Settings → General → Query history), 200 per
  database, 64 KB per statement, 8 MB in total. A repeated statement (same text, same database) keeps only its last run.
- **Switching off removes what is stored** – the setting asks once, inline, and says so.
- **Own file** `query-history.json` (0600) in the data folder, not `settings.json`: that one is written on every small
  change. Plain text like the saved query tabs. Never in exports, diagnostics or MCP answers – no code but
  `molecp_data::query_history` reads it. "Clear Cache & Config" removes it with the data folder and closes the store first;
  "Clear Cache" leaves it (the app cannot rebuild it).
- **An unreadable or newer file is never overwritten:** the popover shows it, only "Clear all…" removes it.
- **A click never runs anything and never replaces text:** an empty tab takes the statement, otherwise a new temporary tab.
- A renamed connection keeps its history (`history::rename`).

**Consequences:** Statements with personal data stay on the disk up to the chosen time, readable by the user's own
processes – like saved query tabs. Sealing the file with the master key (0043) was rejected: every run would need the
unlocked secret store and could cause a prompt.
