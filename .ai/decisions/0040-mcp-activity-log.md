# 0040 MCP activity log: requests only, opt-in, day files with retention, live view
**Status:** accepted (2026-11-28, with the user) – plan `../plan/2026-11-mcp-log.md`.

**Context:** The user wants to see what AI assistants do through MoleCP's MCP server: which tools they call, what they
read, which requests go to which server – live while the assistant works, and as a data flow picture ("like a solar
system feeding a house", translated). Responses must not be logged. The log is optional and has a retention.

The MCP server is a separate process per AI client session (`molecp-cli --mcp`). It answers `list_servers`,
`find_data` and `describe_table` itself from the catalog files; tunnels, queries, file tools and remote MCP tools are
requests to the app over the control socket. The app alone therefore does not see every call.

**Decision:**
- **The app is the only writer.** For every `tools/call` the MCP process sends `{"op":"logStart","tool","arguments",
  "session":<its pid>}`; the app answers with a call id when the log is on (`null` otherwise – one local round trip per
  call, no state in the MCP process) and the process sends `{"op":"logEnd","call","error","ms","size"}` when the call
  is answered. Control requests made during the call carry `"call"`, so the app attaches what it executed itself: the
  statement actually sent after the read-only check, the database, the approval result, size and SHA-256 of a file
  read, the remote server and whether a write was allowed. The client name ("Claude Code", "Cursor") comes from the
  app's peer lookup (`requester_name`), not from the client.
- **Requests and outcome, never response content:** tool, target, request text (SQL, search words, path, remote
  arguments), status (`ok` / `error` / `denied` / `rejected` / `unfinished`), duration, the size of the answer in
  bytes (the serialized JSON-RPC result the client received) and, for a failed call, its error text (without the team
  rules block, ≤ 2 000 characters – *update 2026-11-29, the user wants errors in the log; the first version left them
  out because a database error may quote the statement, which the request field holds anyway*). Request texts are
  capped (8 000 characters, marked as truncated). The pure part (what is extracted per tool, line format, retention) lives in
  `molecp_catalog::mcp_log` with self-test cases.
- **Opt-in:** `mcpLogEnabled` (default off) – SQL literals and search words may contain personal data. Off = nothing
  recorded, not even in memory. Local only, never in diagnostics or exports.
- **Storage:** JSON Lines, one file per local day `<log folder>/mcp-YYYY-MM-DD.jsonl` (ADR 0041) (0600), one line per
  finished call. Retention `mcpLogDays` (default 7, 1–365): files whose date is older are deleted at launch, at the
  first call of a new day and when the setting changes – by the date in the name, not the mtime. A day file stops at
  20 MB with one marker line (an assistant in a loop must not fill the disk). The log janitor of the ssh logs ignores
  these files (it only touches `*.log`).
- **Live:** running calls exist in memory only; the app keeps the last 500 entries and sends changed entries as event
  `mcp-log`, coalesced (≤ 10 per second). A call without `logEnd` (MCP process killed) is written as `unfinished`
  after 15 minutes.
- **UI:** the **Activity** main tab next to MCP (only while MCP access and the log are on; its icon shows running
  calls and the number of new ones – *update 2026-11-29, the user wanted it more prominent*) and its own window
  (`#/activity`, `activity_window_open`): settings (on/off, retention), a data flow view (AI clients → MoleCP → databases,
  file sources, remote MCP servers; moving dots while a call runs, a coloured pulse when it ends, edge width = calls
  of the last minute; plain SVG + CSS, `prefers-reduced-motion` respected, animation only while visible and active)
  and the list with filters, day picker, Delete Log and Open Log Folder.

**Consequences:** the control socket gains `logStart` / `logEnd` and an optional `call` field; an old MCP process
without them simply does not appear in the log. Log lines come from processes of the same user (socket 0600) – they
are data: length-capped, stored as JSON strings, never rendered as HTML. Clear Cache of the planned reset
(`2026-11-reset.md`) deletes the MCP log too.

**Rejected:** logging responses (data would leave the database into a second place); the MCP process writing the file
itself (several processes, no live events, no rotation owner); a log in the settings file or the catalog folder (it is
diagnostics, it belongs to the logs); row counts per query (the MCP answer is text – the size is neutral for all
tools).

**Addendum 2026-11-29 – tray badge (user: "show MCP activity in the tray, bottom left"):** while the log is on, the
tray shows that an assistant's call runs – `molecp_catalog::mcp_log::busy`: a running call or one that ended less than
`BUSY_LINGER_MS` (2 s) ago, so short calls do not just flash and bursts do not flicker. The app's log relay sends
`mcp-busy` only when that state changes (and looks again every 500 ms while it is on, the linger has no event of its
own); both trays rebuild on it like on engine events. Linux: a violet badge with the app's MCP sparkle bottom left –
the connection badge keeps the bottom right, both show at once. macOS: template variants `tray/{idle,active}-mcp.png`
with the sparkle cut into the free bottom left corner – same size, so the menu bar items next to it never move;
colored badges do not fit template images, a title text ("✦ 2") would change its width with every call. A waiting
touch keeps the hand icon on macOS. No animation (every frame would be an icon swap over D-Bus / the status item) and
no "failed" badge that stays (the Activity tab shows that) – the badge is a "something is reading now" light.

**Addendum 2026-11-30 (superseded by ADR 0069 – the MCP server now runs inside the app) – MCP processes of a former build (translated user report: "the activity of what ran through
MoleCP was not shown"):** the entries come from the `--mcp` process, and a client keeps that process across an app
update – it still ran the former `molecp-cli` and nothing reached the log, while a fresh process logged at once.
`control::send` adds `"build"` (`molecp_data::mcp_sessions::BUILD` = package version + `MOLECP_BUILD_TIME`, the same
in app and CLI of one bundle) to every request; the control socket remembers each peer whose argv contains `--mcp` and
whose build differs or is missing (`McpSessions`, dropped when the pid ends), sends `mcp-sessions` on changes, and
MCP → Activity shows a notice with **End Old Sessions** (SIGTERM, then SIGKILL after 2 s; the argv is checked again
right before, so a reused pid is never signalled). Rejected: re-exec'ing the new binary inside the old process (the
MCP session state – initialize, listed tools – would be lost mid-session, and the old code does not know how);
comparing start times with the bundle's file times (`ditto` keeps the build's mtime; a time heuristic); dev builds
without `MOLECP_BUILD_TIME` all look the same – only `rust/build.sh` builds are told apart. Heartbeat (same day,
translated user report: "pressed End, the old version kept running"): the list only knew processes that had made a
request since the update – an idle assistant's process was missed. The MCP process now sends `{"op":"hello"}` at
start and every 30 s, so after the next update every older process is listed within 30 s. Processes of builds
before the heartbeat are still found only when they make a request.

**Addendum 2026-11-30 – always live, log files optional (ADR 0045; translated user wish: "always show how the data
moves; the config decides whether log files are written and how long they are kept"):** the live view no longer
needs the log. `logStart` answers a call id whenever MCP access is on; `McpLog::start(files, …)` keeps every call in
memory (last 500, live event, tray badge, flow view) and appends finished calls to the day files only while "Write
log files" (`mcpLogEnabled`, default still off) is on. Retention keeps deleting old day files while files are off.
The Activity tab shows whenever MCP is on; its header shows "Live", whether log files are written and a link to
Settings → MCP – the on/off switch and the retention moved there. The day picker, Open Log Folder and the size of
Delete Log appear only when day files exist. Requests stay in the app's memory only while files are off – the same
data the MCP process already holds; nothing reaches disk.

**Addendum 2026-12-01 – "Open in Query" target (translated user report: "it opens in the wrong server – connection a
stays open, I expected b"; wish: "otherwise we shift the scope of connection a in the main window"):** the log keeps
the `server` argument as the assistant passed it – any alias, any letter case (`mcp::find_server`). `data_query_open`
resolves it to the source id first (`db::find_source_by_name`, same rule as the MCP tools); before, the main window's
browser did not know the name and silently stayed on its server. A database the Data tab does not list is refused
with a message. Where it opens: the main window's Data tab when it shows that database or is not open; otherwise an
extra Data window on that database and the new tab (`DataWindowState::query`, engine-side only) – switching the main
window would drop its table, results and selection of the other database.

**Addendum 2026-12-03:** default retention 1 day (today only) instead of 7, choices 1 / 3 / 7 / 14 / 30 days in
Settings → MCP and the setup wizard (user: "default 1 day, still off, adjustable by dropdown"). A value stored by an
earlier build stays as it is (also one outside the choices – the dropdown then shows it as an extra entry).

**Addendum 2026-12-15 – stopping a call (translated user wish: "it would be good to be able to cancel activities
that run long"):** a running call has
a **Stop** button on the Activity page (`mcp_log_cancel`). The MCP process handles one message at a time, so a
log run of minutes blocked the assistant. A control request tagged with a call id runs on a worker thread
(`molecp_data::cancel::Calls`, `ControlHandler::handle_call`); the socket thread answers with whatever comes first –
the worker's answer or `{"ok":false,"error":"Cancelled by the user in MoleCP."}` from the Stop. The worker sees a
flag on its own thread (`cancel::requested`): log runs end their remote command (the stream's watchdog polls the
flag – a jq evaluation prints nothing until it is done), database clients are killed, file reads stop, API and remote
MCP calls are not sent once stopped (a confirmation answered after the Stop must not send what the assistant was
told is cancelled). A curl already sent ends by its own limits; its answer is dropped. Not stoppable: `connect` and
`config` – they wait for a dialog the user answers, and a proposal applied after "cancelled" would contradict the
answer. The entry gets the detail `cancelled` before the answer goes out and ends as status `cancelled` (rank like
denied; not counted as a problem in the badge).

