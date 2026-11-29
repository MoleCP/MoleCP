# Backlog

Ideas and known gaps – not implemented. Move an item into its own plan file when it gets picked up.

## Distribution
- Developer ID signing + notarization (needs an Apple developer account) → no Gatekeeper warning, stable
  Keychain access across updates (fewer macOS password prompts).
- GitHub (prepared 2026-11-28: CI, templates, SECURITY/CONTRIBUTING): license MIT (2026-11-28); open – public or private, release
  builds as GitHub release assets (ZIP, deb, AppImage, user guide PDF) instead of files in the repo, a release
  workflow.

## Connections redesign
- Done (phases 1–5, 2026-11-24): `2026-11-connections.md` – open from it: remote tools in the find_data ranking,
  direct database connections without SSH (decided: later). Data tab tool browser + MCP servers as Data tab sources:
  done 2026-11-25 (ADR 0036).
- MCP servers in the Data tab (ADR 0036), possible next steps: let `find_data` see their table lists (today only the
  gateway tools are matched), a schema overview from the list tool's columns, binary columns (HEX) when the dialect
  is known, an optional `engine:` on the `mcp` module instead of guessing the SQL dialect from tool texts.
- Files for AI assistants (ADR 0037, built 2026-11-27) – possible next steps: text from PDF/Office files (needs a
  tool, Requirements), content search over the files already read (today: names, paths, summaries), a file browser
  button "Share with AI" for one folder, an idle timeout for file access / MCP sessions (today they stay until "End
  access" / "Disconnect" / quit), HTTP DELETE of the MCP session on Disconnect.

## App
- Cascading submenus (popover) for groups in the menu bar panel, if the hover accordion is not enough.
- Fewer touches: mounts now share the session master (ADR 0020), tunnels still log in on their own – a tunnel on
  the master would need `ssh -O cancel` on disconnect (forwards stay in the master); worth it only if colleagues still
  complain about touches.
- PostgreSQL: test against a real production server (e.g. a BI server's repository); maybe `--csv` output for values with tabs/newlines.
- Silent network loss is not detected (seen 2026-11-12): LAN adapter `en7` vanished at 14:28:33 without user action,
  VPN `utun4` carries the jump host, `NWPathMonitor` only listed `en0` – `NetworkWatcher` did not fire, all tunnels
  via the shared jump master dropped together 43 s later (ServerAlive 15 × 3) with "closed by remote host", no
  automatic reconnect (security key → notification). Ideas: find out what the path monitor reports in that case
  (watch it while unplugging LAN with VPN up), and show a clearer drop message ("Connection lost – network change
  or jump host connection ended", name the jump host when several tunnels behind it drop at once). Not an MCP
  issue: tunnels belong to the app and stay open when the MCP process ends.
- SFTP file browser: done (`2026-11-sftp-browser.md`); open: row upload on the own SFTP client.
- Embedded terminal instead of opening Terminal/iTerm.
- Validate the team's `connections.yaml` against the host lists of its sources automatically (hostname check).
- MCP on the Data tab's building blocks (ADR 0027): tool `browse_table(server, table, filter, order, limit)` via
  `TableQuery`, keys and foreign keys in `describe_table` via `TableStructure` (live; maybe also in the catalog).
- Mounts: end the shared master after unmount unless a terminal uses it (same as the file browser, `release`).
- MCP `query`: accept `SET @var = …;` scripts via `molecp_sql::variables::prepare` (substitute, then the read-only
  check).
- Data tab export of a locally sorted query result: `ExportRequest` has no sort → "shown/selected" rows export
  unsorted / wrong indexes. Add the sort to the contract (or send row indexes in engine order).
- "Open at login" is applied only when toggled (not at first start) – apply the default (on) at first start.
- MCP control server cannot be started at runtime (enabling MCP needs an app restart) – add start/stop to `AppCore`.
- Data tab: function help for user-defined functions / the server's own list (`information_schema.ROUTINES`);
  remember open Data windows across restarts.
- Data tab: binary columns in free queries (detect by result type – the clients print no types); PHP-serialized values in the viewer
  (`a:2:{…}` → tree); export straight to .xlsx; query history; column widths remembered per table; completion of functions
  and of columns in subqueries' own FROM.
- MCP: let Claude propose glossary entries (e.g. a `suggest_glossary_entry` tool the user confirms in the app).
- MCP data catalog for servers never connected: a colleague could share theirs – but access differs per user.
- SSH identity for jump hosts: the Connections tab's personal settings only exist for Connect servers – a jump host
  uses its connections.yaml login or the default identity (ADR 0030).
- Security hardening left from the security check 2026-11-05 (hardened runtime and askpass peer check are done
  2026-11-17, ADR 0022): tunnels listen on 127.0.0.1 TCP – other local users of the Mac could use them (MySQL `auth_socket`
  as the tunnel owner). Only relevant on shared Macs.

- Tunnels on logins without port forwarding (`restrict`, `no-port-forwarding`, `AllowTcpForwarding no`) look
  connected while every connection fails with `open failed: administratively prohibited` (checked 2026-11-24, see
  troubleshooting) – detect the line in the tunnel output and show "Port forwarding not allowed for this login".

## Platforms (ADR 0028)
- Master key rotation ("New master key": seal with a new key, keep the old one until the file reads back; a
  password manager source must be updated by the user first) – ADR 0042 left it out.
- Windows build (plan: `2026-11-windows.md`, on hold; prepared, not built): `platform/windows` (Credential Manager, named pipe IPC, `GetNamedPipeClientProcessId`), no shared
  connections (`SessionStrategy::Direct`), mounts via SSHFS-Win/WinFsp, FIDO via Windows Hello (Windows asks the PIN).
- Linux: Flatpak/Snap only if ssh/sshfs can run on the host (`flatpak-spawn --host`) – not planned.
- Control socket (`molecp-data::control`): check the peer's uid (`getpeereid` / `SO_PEERCRED`) instead of relying
  on the 0600 socket in the user's runtime/temp folder only.
- Test environment (`testenv/`): one-time code host (PAM + OTP) for the `code` askpass kind. (MySQL `auth_socket`:
  done 2026-11-24 – `db-mysql-authsocket` behind `dev-multidb-password`.)
- Drag from the file browser to Finder: only as a native file promise (`NSFilePromiseProvider`, download starts on
  drop – engine `browser_deliver` / `Job::Promise` exist for it). Never download on drag start (decided 2026-11-22).

## Known limitations
- macOS: Rust sets `CLOEXEC` on sockets in a second call – a child process spawned at that moment by another thread
  inherits the listening socket and keeps it "served" for a short time (seen in `peer::socket_peer_and_ownership`
  under parallel tests; the test waits). Harmless for the app (it binds before spawning), noted in case a socket
  stays busy after quitting.
- Security keys requiring a PIN *and* touch need one touch per login – inherent to FIDO.
- Mount reconnects after the app quit cannot ask for passphrase/PIN (no askpass server); after the app was restarted
  they ask by dialog without saved values (ADR 0022) until the mount is remounted.
- Saving in the Connections tab drops free comments in connections.yaml (only `# <group>` lines are written).
- Terminal apps other than Terminal/iTerm may not execute the `.command` start script.
- MCP data catalog: a server is only searchable after it was connected once (per user).
- Tunnel failure message, pipe held open: when another process keeps ssh's stderr open after ssh ended (a jump
  master started by the ProxyJump child), the engine waits at most 500 ms for the remaining output
  (`OUTPUT_GRACE` in `molecp_engine::tunnels`) – in that case the failure can, in theory, still read "ssh exited
  with code …" without its hint. Without such a process the end of the output is awaited (fixed 2026-11-27).
- Engine test `transitions.rs` `waits_for_the_security_key` failed once in the Linux Docker run (2026-11-27, not
  reproduced, cause open; the fake scripts are written by a child process since then, and the assertion prints the
  tunnel status now).

## Decided against (don't propose again)
- Distributing the team's connections file centrally (URL / repo) with an "update available" hint – the file stays sent around
  (2026-11-17).
- Auto-selecting all servers on the first import (2026-11-17).
- Upload progress / cancel button – files are usually small (2026-11-17) – applies to the row upload only; the SFTP browser
  gets progress + cancel (user, 2026-11-20).
