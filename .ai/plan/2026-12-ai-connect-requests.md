# Connection requests of AI assistants: one dialog, block, three ask modes
Status: implemented 2026-12-23, ADR 0076 (mockup `mockups/ai-connect-requests.html`, modes decided by the user 2026-12-23)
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
- **Three modes** (user, 2026-12-23), one general setting: AI Assistants → Access, menu bar panel, tray right-click menu,
  setup wizard (step AI assistants, with explanations). The dialog starts with it and can change it for one request.
  1. *Ask once* (default, today's behavior): an open tunnel is used without a question.
  2. *Ask for every task*: asks after each chat message, **also for tunnels already open**; tunnels stay open.
  3. *Ask for every task, then disconnect*: same, and tunnels the assistant opened are closed when the task ends. A
     tunnel that was open before the request is never closed. One the assistant opened stays while the user (Data tab,
     Connect) or another grant uses it.
- In modes 2 and 3 the question covers everything an assistant reaches through a connection: databases, logs, files, APIs and
  remote MCP servers, with or without a tunnel (our reading of the user's "whether the tools may be used").
  Local answers (`list_servers`, `find_data`, catalog, glossary) never ask.
- A grant belongs to one assistant session and ends at `Stop`, `Interrupt`, the next `UserPromptSubmit` or the end of
  the session. Switching to a stricter mode applies to existing access from the end of the running task.
- The hook's tool can only end grants, never give one – a model calling it itself does no harm.
- Clients that do not report the end of a task (or a missing hook): access ends 30 minutes after it was allowed – a
  fixed expiry the dialog names, not a guess about the task.
- **Hook always part of the Claude Code setup** (user, 2026-12-23): the copied setup command registers the server and adds
  the hook to `~/.claude/settings.json`; removing the setup / Reset removes both. MoleCP ignores the reports in *Ask once*.
  Existing setups count as outdated until the command ran again.
- **Menu bar panel**: three icons with the current mode as text instead of a dropdown (user, 2026-12-23), tooltip after
  0.1 s; the native right-click menu keeps the texts.
## Why a hook (tested 2026-12-23, Claude Code 2.1.357, stub MCP server)
- Without it nothing marks a new message: a `tools/call` carries only `_meta.claudecode/toolUseId` and a progress
  token, no prompt or session id; the MCP connection stays the same over all messages.
- Rejected: reading Claude's transcript files (the user's chat), an id the model passes itself (it could reuse the old
  one), guessing from pauses between calls (rule 15: no time heuristics for security decisions).
- Works: `UserPromptSubmit` and `Stop` hooks of type `mcp_tool` arrive as `tools/call` **on the same MCP connection**,
  with `${session_id}` and `${prompt_id}` filled in, also when the tool is not in `tools/list` (so the model never sees
  it). Only these ids are passed, never the message.
- Never blocks: with the server missing or answering an error the prompt runs on; the hook only reports a non-blocking error.
  Therefore the relay answers the hook's call itself with success while the app is not running.
## Steps
- [x] Prototype the hook (see "Why a hook")
- [x] Setup command with the hook (`registration.rs`, `molecp-cli`), Reset; relay answers the hook while the app is off
- [x] Pure request list + grants in `molecp-catalog` with self-test cases
- [x] `control.rs`, `files.rs`, `logs.rs`: queue instead of the dialog lock; grant check on every call, not only on connect
- [x] `connect_server` with several servers; answers per server
- [x] Setting (three modes) in Access, panel, tray menu (Linux + native), setup wizard; three icons in `Icon.vue`
- [x] Hooks for the other coding agents (`task_hooks.rs`, ADR 0076 addendum) – tested with Codex, Copilot CLI, Gemini CLI, OpenCode
- [x] Dialog, blocked list, Connect chip and menu; mocks, guide, changelog, ADR
## Verification
Self-test for grants and late requests; mock UI; a real Claude Code session with parallel and serial requests.
## Open points
- Hooks of VS Code, Grok Build (Cursor), Antigravity and Windsurf follow their documentation, not tested with the programs.
- Windows: a hook path with a space is quoted for `cmd`; an agent that uses `PowerShell` cannot run it then.
- How the interactive terminal shows the non-blocking hook error when MoleCP is switched off for a project in Claude
  Code (tested in `-p` mode only); the desktop app's Code tab is untested as well.
- `UserPromptSubmit` also fires when a background subagent reports back or a scheduled prompt runs, and `Stop` can fire
  while background tasks still run: the access then ends early and Claude asks again (safe, but one more dialog).
- Mode 3 with a security key costs a touch per closed connection and task; mode 2 avoids it (the texts say so).
