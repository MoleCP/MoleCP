# Connection requests of AI assistants: one dialog, block, "Only for this task"
Status: planned (mockup `mockups/ai-connect-requests.html`, waiting for the user's decision)
## Goal
User (2026-12-23, translated): "One connect request after another comes up when Claude wants to connect … those directly
after each other I would like collected as one prompt. It should be possible to switch off single ones and to object
to the right for the server … Also, if possible, allow a connection only for the current Claude task. With the next
chat message Claude has to ask again. But that should be optional."
## Findings
- Today `ControlHandler::dialog` lets one approval dialog open at a time, so parallel requests queue up as windows.
  A refusal holds 60 s (`DENIED_PAUSE`); an active tunnel is open to every assistant without a question.
- `connect_server` takes one server and waits for its tunnel: an assistant that goes one by one cannot be collected.
- MCP itself does not tell a server when a chat message starts or ends. Claude Code hooks do: `UserPromptSubmit`,
  `Stop`, `Interrupt`, and a hook of type `mcp_tool` calls a tool of a connected MCP server
  (code.claude.com/docs/en/hooks, read 2026-12-23).
## Decisions (proposed)
- **One dialog per assistant session**, a switch per connection. Requests that arrive while it is open join the list.
  The answer carries the ids that were shown; anything newer stays open, never silently allowed. Database, log and
  file access are collected; write actions, logins and configuration changes keep their own dialogs.
- **`connect_server { servers: [...] }`** plus instructions to name everything needed in one call – this solves the
  one-after-another case; collecting alone only helps with parallel calls.
- **Refusal**: not this time / not in this session / never. "Never" is a device setting per connection (not in
  connections.yaml, not exported), is refused without a dialog and also applies while the tunnel is up.
- **Only for this task** (off by default): the grant belongs to one assistant session and ends at `Stop`,
  `Interrupt`, the next `UserPromptSubmit` or the end of the session. Tunnels opened for it are closed unless the user
  or another grant uses them; then only the assistant's access ends.
- The hook's tool can only end grants, never give one – a model calling it itself does no harm.
- The option shows only when the session's client reports the end of a task. Others get a fixed "Only for 30
  minutes" – an expiry the user chose, not a guess about the task.
- The hook is written to `~/.claude/settings.json` only on a click (ADR 0055), removed by Reset (ADR 0039).
## Steps
- [ ] Prototype the hook: does an `mcp_tool` hook reach the same MCP session, and must the tool be in `tools/list`?
- [ ] Pure request list + grants in `molecp-catalog` with self-test cases
- [ ] `control.rs`, `files.rs`, `logs.rs`: queue instead of the dialog lock; grant check on every call, not only on connect
- [ ] `connect_server` with several servers; answers per server
- [ ] Dialog, Access page, Connect chip and menu; mocks, guide, changelog, ADR
## Verification
Self-test for grants and late requests; mock UI; a real Claude Code session with parallel and serial requests.
## Open points
- `UserPromptSubmit` also fires when a background subagent reports back or a scheduled prompt runs, and `Stop` can fire
  while background tasks still run: the access then ends early and Claude asks again (safe, but one more dialog).
- With a security key every new task costs a touch per connection. Alternative: keep the tunnel up and end only the
  assistant's access.
- Does an app-wide default "Only for this task" make sense, or per connection (e.g. only production)?
