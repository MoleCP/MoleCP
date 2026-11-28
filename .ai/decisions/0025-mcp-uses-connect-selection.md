# 0025 MCP searches only the servers selected for Connect; others only by name, with a note
**Status:** accepted (2026-11-18)
**Context:** `list_servers`, `find_data` and `connect_server` used every server of servers.yaml (`Servers::selectable`).
A server the user had connected once keeps its data catalog, so `find_data` kept proposing it after the user unticked
"Connect" – Claude asked to connect a server the user does not work with (and may have no access to).
**Decision:** The control socket's `servers` op returns only servers ticked for Connect (`connectServers`) or with an
active tunnel; `{"op":"servers","all":true}` returns all, each with `connect: true|false`. The MCP process asks for
all and uses the Connect subset for `list_servers` (plus "n more servers, only when named") and `find_data` /
`describe_table` without server. A server the user names (`connect_server`, `describe_table` with server, `query`)
is still found among all servers; the answer starts with a note that it is not selected for Connect and the user may
have no access, and the approval dialog says the same. The approval itself is unchanged (ADR 0015).
**Consequences:** MCP processes of older versions (still running Claude sessions) get the restricted list and cannot
use other servers until restarted. A newer MCP process talking to an older app sees no `connect` flag → all servers
count as selected (old behavior). Covered by `--self-test` (`mcp:` checks).
**Update (2026-11-28):** the fallback for older apps was removed – a server without `"connect": true` is not listed.
**Rejected:** refusing named servers outside the selection (the user may want a one-off query); keeping all servers
and only ranking Connect servers higher (Claude would still pick unselected ones).
