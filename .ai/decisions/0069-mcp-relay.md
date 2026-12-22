# 0069 `molecp-cli --mcp` is a relay; the MCP server runs inside the app
**Status:** accepted (2026-12-15, with the user). Supersedes the addendum 2026-11-30 of 0040 (MCP processes of a
former build, "End Old Sessions", heartbeat). References 0015 (MCP server), 0046 (socket owners), 0068 (parallel
calls).

**Context:** An AI client starts `molecp-cli --mcp` once per session and keeps it for days. Until now that process
*was* the MCP server: tool list, instructions, the call routing, the activity log calls, the parallel gate. After an
app update it kept the former code – calls missing from Activity (2026-11-30), missing tools, a former `describe_table`
text (2026-11-29). The 0040 addendum named such processes and offered "End Old Sessions", but Claude Desktop does not
start an ended server again, so a restart of the assistant was needed anyway. The user (2026-12-15, translated):
"Could we rebuild the CLI job so that it holds no big logic, always switches to the new version and so needs no
restart? If yes, we could also remove the ending in the Activity tab."

**Decision:**
- **The MCP server runs inside the app.** `mcp_stdio::run` is unchanged in what it does, but its control requests go
  straight to the `ControlHandler` (`mcp_stdio::Link::App`, with the relay's client name and pid for approval dialogs
  and the activity log); `Link::Socket` stays for tests.
- **`--mcp` is a relay** (`molecp_data::mcp_relay`, kept small and stable): it opens one connection to the control
  socket with `{"op":"mcpSession","relay":1}`, the app answers `{"ok":true}` and serves the session on that
  connection (`control::mcp_session`); from then on JSON-RPC lines pass both ways unchanged. The relay reads only ids
  and method names, never logs anything.
- **App gone / restarted:** requests in flight are answered "call the tool again" (`mcp_relay::RESTARTED`), the
  relay tries to connect again every 2 s and, after it reached a new app run, sends `notifications/tools/list_changed`.
  While no app answers (not running, MCP access off – switching it off shuts every session down), the relay answers
  `initialize` and `tools/list` from what it saw last (else the built-in list), `ping`, and every call with
  `mcp::NOT_RUNNING`.
- **Versioning:** `control::RELAY_VERSION` (1) describes only the line protocol between relay and app. An app that
  gets another version refuses with a text that says to restart the assistant once; the relay then answers calls
  with that text. Change it only when the relay's protocol changes, never for MCP features.
- **Removed:** `mcp_sessions` (build id on every request, outdated peers, `mcp-sessions` event, `mcp_sessions_end`),
  the heartbeat, the Activity notice with "End Old Sessions" and the `MOLECP_BUILD_TIME` build script of
  `molecp-data` (the app keeps its own for the version display). `{"op":"hello"}` still answers for processes of
  older builds.

**Consequences:** After this update, every assistant must be restarted (or reconnect MoleCP) **once** – its running
`--mcp` process is still the former server. From then on an app update reaches running assistants at once; calls
that ran during the restart are answered with "call it again". Claude Desktop still ignores `tools/list_changed`, so
a tool that appears later (a feature switched on, a new remote MCP server) still needs a restart there – the
relay does not change that (ADR 0068 lists the parallel tools always for this reason). One MCP server per app means
one gate for all assistants: the limits of parallel calls now apply across assistants, not per assistant process.
Rejected: re-exec'ing the new binary inside the old process (0040 addendum) and a relay that also caches tool
definitions on disk (more logic in the part that must not change).

**Addendum 2026-12-22 (tools added while an assistant runs):** a newly set up MCP server was not found by a running
Claude. Two gaps: (1) an assistant started before the app gets the relay's built-in tool list, and the relay announced
`tools/list_changed` only from the *second* connection on; the app's watcher stays silent too, because its session
never saw a `tools/list`. Now the relay announces on every connection after it answered `tools/list` itself.
(2) Clients that ignore the notice (Claude Desktop). `find_tools { keywords? }` and `call_tool { tool, arguments }`
(`molecp_catalog::tool_finder`) are therefore listed always, like the parallel tools: one names every tool offered now
with its input schema plus the MCP servers that still wait for tools or the review, the other calls one.
`call_tool` is unwrapped before anything else, so review, write approval, tunnel dialog, limits and activity log see
the tool itself; a batch names tools directly and refuses `call_tool`. A client's own "always allow" for `call_tool`
covers all tools behind it – MoleCP's dialogs do not depend on it. The relay protocol is unchanged
(`RELAY_VERSION` 1), but both parts need one restart of the assistant: a relay already running keeps gap 1, a client
that never lists again does not know the two tools yet.
