# 0033 Connections with modules replace servers.yaml
**Status:** accepted (2026-11-24, with the user; supersedes parts of 0010, 0011 (file name, departments), 0021 (the
Servers tab), 0031 (database detection by name))
**Context:** The Servers tab edited one record per server with special fields (`forwards`, an `sftp:` block with its
own host, `mcp: explicit`, database type guessed from forward names, department `JumpProxy` as jump host marker).
The app is meant for a broader audience: users add their own things (web UIs, remote MCP servers), work in several
teams and share files with colleagues. The app is not published yet – a format break is fine.
**Decision:**
- **Model:** a *connection* says how to reach something (SSH host, optionally `via` a jump host, or a direct URL),
  *modules* say what to do there: `terminal`, `files` (browser over the SSH login), `mount` (sshfs endpoint),
  `database` (explicit `engine`, `data-tab`, `ai: auto|named|off`), `forward` (any port, optional `open` URL),
  `mcp` (remote MCP server – ADR 0034). One button per module in Connect and the panel.
- **Jump host = flag** (`jump-host: yes`, offered as `via`), not a type: jump hosts show up in Connect and may carry
  every module. Tunnels never use or become a ControlMaster (`ControlMaster=no`, `ControlPath=none` – jump hosts have
  `control:` settings); orphan matching accepts the former tunnel argv too.
- **File:** `connections.yaml` in the data folder (`format: molecp-connections`, `version: 1`, `scope`, `team`),
  own YAML subset as before. The app keeps its own store; there is no external servers file any more (`serversPath`
  removed) – data comes in and goes out only by import / export. Stable `id` per connection (UUID); settings stay
  keyed by name (renames migrate them as before).
- **Team / personal:** `scope` on the connection, inherited by modules, switchable team → personal per module; a
  personal connection cannot contain team modules. Editing a team connection is a team change. Teams are tags
  (`teams:`); "department" became "group" (display only). Device settings (identity, ports, Connect selection,
  database logins, MCP write access) are never exported; secrets never go into any file.
- **Sharing:** export of selected connections as Personal / Team / Complete (`connections_<scope>[_<suffix>].yaml`;
  parents of personal modules and used jump hosts travel along). Import: "My file – import" or "Foreign file –
  review" (actions, changes, risks per connection, YAML blocks editable before importing; missing parent → Skip /
  Take over as personal copy). Rust re-parses every block in both paths. Pure logic: `molecp_core::sharing`.
- **Forward URLs** from files may only be http/https and are opened by Rust from the loaded connection, never from a
  URL the web view sends. Shared files never start commands.
- **Conversion:** the former servers.yaml format is still read on import (converted, `connections::from_servers`):
  every server gets terminal + files modules, an `sftp:` block becomes a mount module – with an own host as the
  mount's **endpoint** (host, port, via, user, key, auth, hostkey; empty = like the connection). Decided with the user
  on 2026-11-24 after trying the first variant (an own connection `<server>-sftp` per SFTP host): two rows for one
  thing in Connect was confusing; one connection with terminal + mount on another host is how the team thinks of it.
  *(Update 2026-11-28: the servers.yaml import and the converter `from_servers` were removed; test fixtures use
  `connections::servers_of`.)*
  A connection with only files/mount ("SFTP account") is still possible and is shown as one row in Connect.
- **Favorites** point to a connection or a part of it (`<id>`, `<id>:tunnel`, `<id>:mount`, one module tunnel
  `<id>+<module>`); the ☆ sits on the row it connects. Addendum 2026-11-29 (user: every ☆ on its own, per module):
  the UI writes one entry per ☆ – `<id>+<module>` for a forward / module row, `<id>:mount` for an SFTP row – and
  never merges them into `<id>` / `<id>:tunnel`; such older entries still count for the ☆ they cover, and un-ticking
  one of those ☆ splits them into the remaining ☆. "n/m connected" counts entries, i.e. ☆.
- **One tunnel per forward module** (decided with the user 2026-11-24, variant "own tunnel" of three: own tunnel per
  module / forwards over the ControlMaster with `-O forward` / one tunnel restarted per change): every database or
  forward module has its own `ssh -N` with the host alias `<server>+<module>` in `connections.conf`, so e.g. a BI server's
  admin UI and postgres connect independently. Cost: one login (one security-key touch) per module. Rows with several
  forwards show one sub-row per module in Connect and the panel.
**Consequences:** The runtime still works on `ServerEntry`, now a projection of a connection
(`Connection::server`) – the generated ssh configs are byte-identical to the former ones (golden files unchanged).
Colleagues re-import their connections once (the app does not read servers.yaml from disk any more).
**Rejected:** keeping servers.yaml with more special fields (does not scale to new module types); fixed connection
types ("jump host only", "SFTP only") instead of modules; a converter that silently rewrites files on disk.

**Update 2026-11-28:** the former servers.yaml format is no longer read on import or by the CLI – only one team ever
used it and all of it was converted. Its compact reader stays as the format of inline test fixtures (jump hosts there
carry `jump-host: yes`; the group name `JumpProxy` has no meaning any more).

**Addendum 2026-12-07 (connection map, plan `2026-12-connection-map.md`):** `via` chains must end at this computer.
`ConnectionsFile::problem` refused a connection that is its own jump host, but not a loop over several connections
(`a via b`, `b via a`) – ssh's `ProxyJump` would go round. `molecp_core::topology::chain_problem` now refuses every
loop ("Jump host chain loops: a → b → a") on import, save and in the CLI; the same module builds the connection map
(a tree: every login has exactly one route). Self-test cases in `core/src/self_test.rs`.
