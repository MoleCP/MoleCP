# 0076 Access requests of AI assistants: one dialog, block, asking per task
**Status:** accepted (2026-12-23, with the user – mockups shown first, plan `2026-12-ai-connect-requests.md`). Extends
0015, 0025, 0034, 0037, 0060, 0062 and 0066; replaces their separate approval dialogs for access.

**Context:** Connect requests of an assistant came up one window after another, "Don't Allow" held only a minute, and
once a tunnel was up every assistant could use it. The user wanted (translated) one prompt for requests that come
together, single ones switched off or blocked for good, and optionally access "only for the current Claude task".

**Decision:**
- **One dialog per assistant session** (`accessRequests`) for databases, logs, files, APIs and remote MCP servers. Requests
  are collected for 150 ms and join the open dialog; "Allow" pauses for a second then. The answer carries exactly
  the ids that were shown – anything newer stays open. A closed window refuses what it showed. A connection not selected in
  Connect starts switched off. Write actions, logins and configuration changes keep their own dialogs.
- **`connect_server { servers }`** (up to 20) and the instructions ask for everything a task needs in one call.
- **Refusals:** once (60 s without a new dialog, or until the user's next message where the
  hook reports it – also in *Ask once*; a repeated request is a new try, user 2026-12-23), for the session, never. "Never" is the device setting `aiBlocked`
  (connection id → time), never in connections.yaml or an export; it is checked before everything else, also with the
  tunnel up, and covers every module of the connection.
- **`aiAskMode`:** `once` (default, the former behavior), `task` (asks again for every task, also for open tunnels),
  `close` (and closes what the assistant opened). The dialog may choose another mode for its connections; changing the
  setting drops those choices. A stricter mode applies to existing access from the end of the running task.
  Local answers (list_servers, find_data, catalog, glossary) never ask.
- **What gets closed:** only what the assistant's own request opened, once no other grant uses it. A tunnel the
  user had open, starts again, or uses in the Data tab is the user's (`AiRequests::claim`) and stays.
- **End of a task** comes from Claude Code: hooks of type `mcp_tool` on `UserPromptSubmit` and `Stop` call the tool
  `task_boundary` on the session's MCP connection. It is not in the tool list, takes only the event – never a message –
  and can only end access. An interrupted answer fires no `Stop`; the next message ends the access then.
- **Other clients:** access ends 30 minutes after it was allowed, and the dialog says so. This is a fixed expiry, not a
  guess about the task (rule 15: no time heuristics).
- **The hook belongs to the Claude Code setup:** the copied command registers the server and runs
  `molecp-cli --agent-hook claude-code add`, which edits `~/.claude/settings.json` (backup, through links, only our own entries;
  an unknown form is left alone). A setup without the hook counts as outdated. Reset removes both. MoleCP itself runs nothing.
- The rules are pure (`molecp_catalog::ai_access`, `Ledger`) with self-test cases `ai access: …`; `molecp_data::ai_requests`
  adds the dialog and the threads. Grants live in memory only.

**Consequences:** Every assistant call that reaches a connection passes `Asker` – a new tool that does must use it too.
The hook fires for a background report as well, so access may end a little early; the next call asks again. Writing
`~/.claude/settings.json` sorts its keys (serde_json without `preserve_order`), like the config files of the other clients.

**Rejected:** guessing the task from pauses, reading Claude's transcript files (the user's chat), a task id passed by the
model (it could reuse the old one), a dropdown in the panel (three icons with the current mode as text – user).

**Addendum 2026-12-23 – hooks for the other coding agents** (user, translated: "now do the thing with the hooks for other
coding agents too"):
- **A command instead of an MCP call:** Codex, GitHub Copilot (one file for VS Code and the CLI), Grok Build (Cursor),
  Antigravity, Gemini CLI, Windsurf run `molecp-cli --agent-hook <agent> prompt|stop`; OpenCode has plugins, so it gets a
  small one that runs the same command. Codex also knows `mcp_tool`, but an older version might refuse a file with it.
  The one table of files, events and forms is `molecp_data::task_hooks::Agent`.
- **Which session:** the app compares the processes above the hook with those above each session's relay. The nearest
  common one is the agent if only launchers and its own helper processes lie between – two agents in one terminal, or an
  agent in an editor's terminal, stay apart. An editor runs all chats in one program: all its sessions are meant (asks
  once more at worst). A report before the session exists is remembered for it. No session id is used: the agents do
  not tell MCP servers theirs in a common way.
- **Only the user's task counts:** Codex runs the hooks for subagents too (`agent_id` in the input), OpenCode's subagents are
  sessions with a parent, Antigravity's `PreInvocation` runs before each model call (only `invocationNum` 0 counts) and
  its `Stop` may come with `fullyIdle: false`. The input is read for this only and never passed on.
- **Never in the way:** exit code 0 whatever happens (2 blocks the message in most agents), at most a few seconds, silent
  while MoleCP is off. A model can run the command in its shell: it ends its own access, clears refusals that were
  "not this time" and counts as reporting – it never gets access without the dialog.
- **Setup:** part of the same click / command; a client without the hooks counts as outdated. Files are edited like Claude
  Code's (own entries only, backup, no JSONC). Codex runs a hook only after the user trusted it there.
- **Tested** with the real programs and a local model stub: Codex 0.180, Copilot CLI 1.0.129, Gemini CLI 0.74.1, OpenCode
  1.19.6. **From the documentation only:** VS Code, Grok Build (Cursor), Antigravity, Windsurf, and all agents on Windows.
