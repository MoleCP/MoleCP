# 0015 Built-in read-only MCP server; tunnels only after approval
**Status:** accepted
**Context:** The user wants Claude (Claude Code) to answer questions like "which databases are on the data hub server?"
without setting up one MySQL MCP per server, and without Claude opening connections behind their back
(security concept: every login needs the user – security key PIN and touch).
**Decision:** The bundled CLI is an MCP server (`molecp-cli --mcp`, stdio, registered with
`claude mcp add --scope user molecp`). It never starts ssh itself: it asks the running app over a control socket
(`$TMPDIR/molecp-control-<uid>.sock`, `ControlServer`) for servers/status, and `connect_server` only *requests* a
tunnel – the app shows an approval dialog (no Return shortcut, it may pop up while typing; a denial blocks the same
server for 60 s), then connects through the normal path (queue, askpass, status). Queries run with the Homebrew
`mysql` client (`--no-defaults --binary-mode`, statement via stdin, auth_socket = SSH user) inside
`START TRANSACTION READ ONLY`; `ReadOnlySQL` allows one SELECT/SHOW/DESCRIBE/EXPLAIN/WITH statement, rejects
`/*! */`, backslash commands, INTO OUTFILE and locking reads. Setting "Settings → MCP → Access" (default on) turns it off.
**Consequences:** Needs `mysql-client` from Homebrew on the colleague's Mac. Results are TSV, capped at 80 000 chars and
`sql_select_limit` (default 1000). The read-only transaction is the real protection; the statement filter gives clear
errors and keeps client commands out.
**Rejected:** a CLI/URL scheme that connects without a dialog (bypasses the user); an own MySQL protocol client
(more code and risk than shelling out to `mysql`); Claude running ssh itself (bypasses queue/askpass, key conflicts).
**Addendum (2026-11-03):** Cursor is supported too: Cursor has no CLI to add MCP servers, so the app offers Cursor's
install link (`cursor://anysphere.cursor-deeplink/mcp/install?name=…&config=<base64 {command,args}>`, Cursor asks
to confirm and writes `~/.cursor/mcp.json`). Registration status is read from `~/.claude.json` / `~/.cursor/mcp.json`
(command must equal the current binary, otherwise "outdated" – e.g. app moved).
**Addendum 2 (2026-11-03):** Claude Desktop (the chat app) has neither a CLI nor an install link for local MCP
servers, so "Add to Claude Desktop" edits `~/Library/Application Support/Claude/claude_desktop_config.json` itself:
parse, set `mcpServers.molecp = {command, args}`, keep all other keys, write atomically with 0600, backup
`….bak-molecp`; an unparsable file is never overwritten. The user clicks the button (consent) and must
restart Claude. Not available in the browser chat (claude.ai cannot start local programs).
**Addendum 3 (2026-11-03):** Claude Desktop rewrites `claude_desktop_config.json` from memory while it runs (its
`~/Library/Logs/Claude/main.log` shows "Config file written" before quitting) – an entry written meanwhile is lost.
So the app writes only while Claude is not running (running applications, bundle id `com.anthropic.claudefordesktop`);
if it runs, the click is remembered and the entry is written as soon as Claude has quit (polled). The app never quits Claude
itself (Claude Code sessions run inside it).
**Addendum (2026-11-27), server name:** the entry is registered as `MoleCP` (the product name, as the clients list
it; user's wish) instead of `molecp`. The clients treat the two as different entries and would list the app twice,
so an entry under the former name counts as "outdated": the Claude Code command removes it
(`claude mcp remove --scope user molecp`), "Add to Claude Desktop" drops it from the file. Cursor's file is still
not edited by the app (Cursor writes it through the install link) – the app shows a note to remove the former entry
there. The backup extension stays `bak-molecp`.
**Update (2026-11-28):** the handling of the former name was removed again (all users are on newer builds): only
the `MoleCP` entry is read and written; a leftover `molecp` entry is no longer detected.

**Update (2026-11-29), Linux AppImage:** the registered command is the AppImage itself (`$APPIMAGE --mcp`) – the
bundled `molecp-cli` lives in the AppImage's mount (`/tmp/.mount_…`), whose path changes with every start, so a
registration broke at the next app restart. The app binary hands `--mcp` to its `molecp-cli` (`exec`) before
anything of the app starts. App bundle and `.deb` keep registering `molecp-cli` directly. An entry is the app's
(status, reset) when it starts the current command, a `molecp-cli` or a `molecp*.AppImage`
(`registration::is_our_command`). The MCP process finds the app's sockets without `XDG_RUNTIME_DIR` too
(`peer::runtime_dir` – Claude Desktop starts MCP servers with an almost empty environment).

**Update (2026-11-29), `refresh_catalog`:** a sixth tool lets the assistant collect the data catalog of a connected
database again (`{"op":"refreshCatalog","wait":true}` – synchronous, waits for a running update first, may unlock a
saved database password like a query). Before, only the automatic update on connect (never interactive, so it stayed
empty while the password was locked) and the update after "table doesn't exist" existed. It needs a connected tunnel
and reads metadata only.

**Addendum (2026-12-01), OpenCode:** OpenCode is offered like Claude Desktop (Settings → MCP, Requirements, Reset)
when it is found (`~/.opencode/bin`, Homebrew, npm/bun paths, the `OpenCode.app`, or its config folder). Its
`opencode mcp add` is interactive, so the app writes the global config itself on the user's click:
`$XDG_CONFIG_HOME/opencode` or `~/.config/opencode` (also on macOS), the first existing of `opencode.jsonc`,
`opencode.json`, `config.json` (OpenCode's own order), else a new `opencode.json` with `$schema`; entry
`mcp.MoleCP = {"type": "local", "command": [binary, "--mcp"], "enabled": true}` (`registration::ConfigFormat`, format
read from OpenCode 1.19's config schema). OpenCode allows comments and trailing commas: such a file is read leniently
for the status (`jsonc_to_json`) but never rewritten – the comments would be lost; the UI shows the entry to paste.
OpenCode can use any model provider, so setting it up shows a general note that MoleCP's answers go to the provider
chosen there (the user, 2026-12-01, translated: "MoleCP is a general tool, not only for business – a general note
while setting up is fine"). Rejected: running `opencode mcp add` (interactive), following `OPENCODE_CONFIG` (only
the user's shell has it).
