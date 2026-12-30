# Backlog

Ideas and known gaps – not implemented. Move an item into its own plan file when it gets picked up.

## Distribution
- Developer ID signing + notarization (needs an Apple developer account) → no Gatekeeper warning, stable
  Keychain access across updates (fewer macOS password prompts).
- GitHub (prepared 2026-11-28: CI, templates, SECURITY/CONTRIBUTING): license MIT (2026-11-28); open – public or private, release
  builds as GitHub release assets (ZIP, deb, AppImage; the user guide is Markdown in the repo) instead of files in the repo, a release
  workflow.
- Self-installing updates (postponed by the user 2026-12-08, ADR 0057 only suggests): for the Linux AppImage a
  download over curl, a signature check with `ssh-keygen -Y verify` against a public key built into the app (signing
  key as a GitHub secret in `release.yml`), atomic replace, restart only on click with "n tunnels will be
  disconnected". Not `tauri-plugin-updater` (own HTTP/TLS stack, ADR 0001). macOS only after notarization (Keychain
  prompts after every ad-hoc build), `.deb` needs root.

- AUR package `molecp-bin` (ADR 0038 addendum 2026-12-17): Arch users would install and update with `yay` / `paru`
  and get the dependencies (`webkit2gtk-4.1`, `openssh`, …) resolved. Needs an AUR account and a PKGBUILD updated
  per release (could be a release job with an AUR SSH key as secret). Until then `install-linux.sh`.

## Navigation (ADR 0061)
- Sources badge: fetching tools / loading an API description changes no settings, so the badge follows at the next
  state change or window focus – an own event would make it immediate.
- Remember the last Sources section per visit instead of globally (`ui.mcpSection`).
- Command palette: tables of remote MCP servers are not found (the index of the data catalogs leaves them out, ADR 0036).
- Proposals of 2026-12-19 not built yet (the Connect toolbar, To Review and the Connect rows were – ADR 0061 addenda): back / forward
  between pages (⌘[ / ⌘], a "← Back to …" chip after a jump, history in memory with page + section + selection);
  Connections detail in tabs (Overview · Modules · Your settings · AI &
  Logins, modules as compact rows); one page header for all pages (title, sections, actions, "?" popover instead of
  cut-off descriptions); ⌘F focuses the page
  filter; AI pages greyed instead of hidden while MCP is off; a badge click opens the page already filtered.

## Cloud access (ADR 0047 – AWS Session Manager and database TLS done 2026-12-01)
- **Azure Bastion**: `az network bastion tunnel` opens a local port (no stdio for a `ProxyCommand`) – would need a
  managed background process per connection (start, wait for the port, stop with the last user) plus `cloud:
  azure-bastion` (`name`, `resource-group`, `target-resource-id`). Until then: an Azure VM with SSH as jump host.
- **Database without SSH** (public RDS / Azure endpoint with an IP allow list): `database` in a connection without
  host, the client connects to the target directly – then with `tls: verify` as the only allowed mode.
- **Token logins** (RDS IAM auth, Entra ID for Azure Database): password = a short-lived token from
  `aws rds generate-db-auth-token` / `az account get-access-token --resource-type oss-rdbms`, fetched before each run
  as a fixed command per provider (never a free command), kept in memory only.
- **S3 / Blob through their APIs** (no SFTP gateway): a third file protocol beside SFTP/SCP, listing + reading with
  the providers' CLIs into the private temp folder like SCP – today Azure Blob's SFTP endpoint and AWS Transfer
  Family cover it as a plain `files` module.
- `tls: verify` for MySQL: the clients check only the name they connect to (127.0.0.1); possible only with a
  pinned CA file (`--ssl-ca` + `VERIFY_CA`, no name check).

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

## API modules (ADR 0060 – built 2026-12-10)
- Data tab: `GET` operations that return lists as tables (through `remote_data`'s JSON → rows), like MCP servers.
- Requirements: `ntlm`, `negotiate` and `aws-sigv4` need curl with that feature – read `curl -V` and say it in
  Settings → Requirements / the module card instead of failing at the first call.
- Test server: https with an own test CA (client certificates / `mtls`, own CA), dynamic client registration and
  two combined header keys are not in `testenv/api` yet (client certificates are covered by the local
  `crates/data/tests/client_cert_e2e.rs`, ADR 0070); NTLM / Kerberos need a domain – only the user can test them.
- Client certificates whose key can't leave the store (Secure Enclave, smart card / CryptoTokenKit, MDM profiles
  marked not exportable) on macOS, and Linux NSS databases / PKCS#11: need TLS inside MoleCP with the key signing in
  the store (a local bridge next to curl) – out of `2026-12-client-certificates.md` (user, 2026-12-19); own ADR.
- Client certificates (ADR 0070): "Copy Diagnostics" could name the kind of choice and its validity per module (never
  a path's content or a fingerprint list); browsers put certificates first whose CA the server names – only if lists
  get long. Windows: an "Import into Certificate Store…" button for a `.p12` / `.pfx` (today the user double-clicks
  the file – files themselves can't be used there, ADR 0070); it changes the user's store, so only on request.
- Open questions from planning (not decided by the user yet): uploaded descriptions in a team export, APIs without a
  description, GraphQL; the defaults 2 MB answer cap / 60 calls a minute are fixed values today.

## Log modules (ADR 0062 – built 2026-12-12)
- Export of Data tab log results (CSV / JSON) through the existing export sheet.
- Table logs (`format: table`) in the Data tab open their database module's table today; a log view with the time
  window over the table's time column would be the same pane with SQL behind it.
- A device-level AI access override for log modules (like `fileModuleSettings`).
- `testenv` for log modules, second cut: database log tables (MySQL `slow_log` / `general_log` with
  `log_output=TABLE`, a PostgreSQL audit table, MariaDB `server_audit`), hostile lines (control characters, a 1 MB
  line, prompt-injection user agents) with a check that nothing ran, one real nginx writing JSON lines, and a Cancel
  check (`ps` in the container after the run was stopped).

## App
- Index hints (ADR 0067), possible next steps: sorting (`ORDER BY`, the Data grid's header sort) by a column without
  index on big tables (the Explain button is done, ADR 0080);
  index hints for MCP `query` answers to the assistant.
- Monitor (ADR 0058, built 2026-12-08) – possible next steps: regex conditions, tray icon in the worst level's
  color, uptime history over days (day files like ADR 0040), custom headers from an allowlist, HTTPS through a tunnel
  keeping the host name (`connect-to` like the remote MCP gateway).
- Monitor folders (ADR 0058 addendum 2026-12-19): subfolders only if one level proves too flat.
- Search fields: `|` alternatives work everywhere (2026-12-08); a hint in the placeholder or a tooltip could make it
  discoverable.
- Versions of connections.yaml (ADR 0082), possible next steps: restore a single connection instead of the whole file;
  a "Delete all versions" button (they hold former hosts – today only Reset removes them); versions for glossary.yaml
  and monitors.yaml with the same store.
- Duplicates and merging (ADR 0086), possible next steps: change glossary scopes that name the former connection; open Data tabs
  follow a merge (today they show the former source as missing); compare an identity chosen in the wizard before the first save.
- Query history (ADR 0079): "keep" / star for single entries, a search over all databases. Saved query tabs
  (`dataQueries`) do not follow a renamed connection yet – the history does (`history::rename`).
- Frontend tests (ADR 0081): the same pages in Playwright's WebKit (closer to the app's web view than Chromium), more
  flows (favorites, import review, the access dialog), screenshots compared – only if layout bugs slip through.
- Connection map (`2026-12-connection-map.md`): collapse big groups that are not on an active path into one node
  ("legacy · 14 connections", click expands); export of the map (SVG / Mermaid) only with a "contains hostnames" note
  – both left out of the first version.
- Cascading submenus (popover) for groups in the menu bar panel, if the hover accordion is not enough.
- Fewer touches: mounts now share the session master (ADR 0020), tunnels still log in on their own – a tunnel on
  the master would need `ssh -O cancel` on disconnect (forwards stay in the master); worth it only if colleagues still
  complain about touches.
- PostgreSQL: test against a real production server; maybe `--csv` output for values with tabs/newlines.
- Silent network loss is not always detected: a LAN adapter can vanish while a VPN interface carries the jump host – then
  `NetworkWatcher` did not fire, and all tunnels via the shared jump master dropped together after the keepalive
  timeout (15 s × 3). The message is clear since 2026-12-24 (ADR 0020 addendum 3), the detection is open. To observe
  on macOS: unplug the LAN with a VPN up and note (1) whether `network_changed` runs, (2) interfaces and gateways
  before / after (`scutil --nwi`, `netstat -rn -f inet`), (3) whether the VPN interface keeps its address and route –
  then the signature in `platform/src/net.rs` cannot change and needs the VPN's underlying interface.
- Drop message (ADR 0020 addendum 3): name mounts lost with the same master; on macOS a joined drop shows a second
  notification (`osascript` cannot replace one).
- SFTP file browser: done (`2026-11-sftp-browser.md`); open: row upload on the own SFTP client.
- Embedded terminal instead of opening Terminal/iTerm.
- Data tab: function help for user-defined functions / the server's own list (`information_schema.ROUTINES`);
  remember open Data windows across restarts (the main window's tabs are remembered – ADR 0075); sort Data tabs by dragging;
  Activity → Open in Query as a new tab instead of an extra window.
- Data tab: binary columns in free queries (detect by result type – the clients print no types); PHP-serialized values in the viewer
  (`a:2:{…}` → tree); export straight to .xlsx; column widths remembered per table; completion of functions
  and of columns in subqueries' own FROM.
- Data tab sidebar for sources without tables (proposed 2026-12-16, user: "rather empty" for logs; mockup
  `mockups/data-sidebar.html`). Done 2026-12-17: proposal A (log fields + files, hover / right-click quick actions,
  double-click = column of Rows), the schema menu's "New Query in <schema>". Left: B – remembered log searches,
  **personal** (device only, `settings.json` – user 2026-12-17: never in connections.yaml or team exports); C (MCP
  servers without a table tool) is done (ADR 0075); the log mode (jq / grep /
  SFTP) as a sidebar line; tree reload per schema (needs a per-schema catalog update).
- Glossary ideas (user, 2026-12-27; to be discussed again): `find_data` matches other word forms ("Bestellungen" / "Bestellung" – today only
  the alias guess of ADR 0084 does); a review dialog for "Import Terms…" (new / changed / same, team rules marked); warnings for an alias
  or term used twice, also across glossary files; a "Needs attention" filter (missing tables, unknown columns, example queries the
  read-only check refuses).
- Activity page (ADR 0087): undo for applied changes of Monitor checks and glossary terms (both keep no versions; a check's
  login is dropped when its hosts change).
- AI-proposed changes (ADR 0065) follow-ups: Open in Editor for Monitor checks / glossary terms – `2026-12-ai-config-changes.md` → Not done yet.
- Glossary scopes for remote MCP modules (ADR 0042): a `scope: <connection>/<mcp module>` is valid but matches
  nothing – the gateway's tool answers could carry those terms' team rules.
- MCP data catalog for servers never connected: a colleague could share theirs – but access differs per user.
- Security hardening left from the security check 2026-11-05 (hardened runtime and askpass peer check are done
  2026-11-17, ADR 0022): tunnels listen on 127.0.0.1 TCP – other local users of the Mac could use them (MySQL `auth_socket`
  as the tunnel owner). Only relevant on shared Macs.

## Platforms (ADR 0028)
- One running app (ADR 0064 addendum 2026-12-24): on Wayland an open main window may only ask for attention on a second
  start – hand the new process' `XDG_ACTIVATION_TOKEN` over (like the tray does for the panel).
- macOS: `main.rs` does not handle `RunEvent::Reopen` – check what a click on the app in the Finder / Dock does in menu
  bar mode without a window.
- Master key rotation ("New master key": seal with a new key, keep the old one until the file reads back; the backup
  copy in a password manager is then outdated – say so) – ADR 0043 left it out.
- Windows build (plan: `2026-12-windows.md`, planned; prepared, not built). Mounts on Windows come after the first
  Windows release (user, 2026-12-13): WinFsp with the own SFTP client or SSHFS-Win with its own login – own plan.
- Linux: Flatpak/Snap only if ssh/sshfs can run on the host (`flatpak-spawn --host`) – not planned.
- Drag from the file browser to Finder: only as a native file promise (`NSFilePromiseProvider`, download starts on
  drop – engine `browser_deliver` / `Job::Promise` exist for it). Never download on drag start (decided 2026-11-22).

- Found in the Windows test of 0.17.0 (2026-12-23), open: programs installed with winget while MoleCP runs are found
  only after a restart of the app; a mount login cannot be cancelled in the row, only in its dialog.
- **Windows out of the preview** – what is missing: `2026-12-windows.md` → "Out of the preview".

## Known limitations
- Remote commands (log scripts, SCP sources, server-side SQLite) are quoted for POSIX shells, fish and csh
  (`remote_cmd::quote`, ADR 0073 addendum). A Windows server whose OpenSSH default shell is `cmd.exe` or PowerShell
  parses them differently – not examined; refuse such servers (probe for a POSIX shell first) or quote per shell.
- ClickHouse external table functions are refused by name (ADR 0073 items 2 / 10) – a list is never complete. The real
  protection is a database user without the `SOURCES` privileges; `readonly=1` would refuse them on the server but
  also the row limit the app sets.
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
- `--mcp` processes from before an app update keep running the former `molecp-cli` until the AI client restarts
  them – MCP → Activity names them and ends them on request (ADR 0040 addendum 2026-11-30); the client must still
  reconnect by itself (Claude Desktop: restart).
- Tunnel failure message, pipe held open: when another process keeps ssh's stderr open after ssh ended (a jump
  master started by the ProxyJump child), the engine waits at most 500 ms for the remaining output
  (`OUTPUT_GRACE` in `molecp_engine::tunnels`) – in that case the failure can, in theory, still read "ssh exited
  with code …" without its hint. Without such a process the end of the output is awaited (fixed 2026-11-27).
- Engine test `transitions.rs` `waits_for_the_security_key` failed once in the Linux Docker run (2026-11-27, not
  reproduced, cause open; the fake scripts are written by a child process since then, and the assertion prints the
  tunnel status now).

## Decided against (don't propose again)
- A general plugin system (2026-12-08, ADR 0058 context): plugin code next to secrets, tunnels and the MCP socket
  needs a WASM sandbox + capability manifest; revisit only when several ideas need the same host functions.
- Distributing the team's connections file centrally (URL / repo) with an "update available" hint – the file stays sent around
  (2026-11-17).
- Auto-selecting all servers on the first import (2026-11-17).
- Confirming the MCP "connect" approval by touching the security key, or with Return / Escape (2026-12-01). A FIDO key
  reports a touch only while an operation runs: the app would have to open the device and start a dummy request
  (CTAP), which the rules forbid (`30-ssh-security-keys.md`: never open the device) – and an aborted request leaves the
  key busy until it is re-plugged, so the ssh login right after the dialog would fail. Return / Escape stay off: the
  dialog takes the focus while the user types elsewhere (`DialogView.vue`). The user: "if it is too much effort or
  costs too many resources, we rather skip it" (translated).
- Upload progress / cancel button – files are usually small (2026-11-17) – applies to the row upload only; the SFTP browser
  gets progress + cancel (user, 2026-11-20).
- Temporary query tabs (2026-11-30): hidden columns of a temporary tab (`<server>|query:<id>` in `dataHiddenColumns`)
  stay in settings.json when the app quits with the tab open – clean up keys of tabs that no longer exist on load.
  "Open in Query" from the Activity log covers database calls only; remote MCP query tools (`kind: remote`, arguments
  as JSON) are not offered yet.
- Security audit follow-ups (2026-11-30, ADR 0046): full Tauri ACL per window for app commands (`AppManifest` +
  capabilities per window family – today only `dialog-*` windows are limited); release integrity (signatures or
  GitHub artifact attestations next to `SHA256SUMS`, actions pinned by commit SHA in `release.yml`, Node/rustup in
  `rust/docker/linux-dev.Dockerfile` with checksums, base image by digest); raise `rust-version` to 1.92+ so Tauri 2.13 (+ plugins) is no longer held back by the MSRV-aware resolver.
- AI access rows in Connect (ADR 0066) follow-ups: a "Live" button on a log row that opens the Data tab's live view of
  that log (needs a command that opens the Data window on a given source); local folder connections (no host) have
  no Connect row, so their AI access stays in AI Assistants → Sources.

## Data rules (ADR 0083)
- Log fields. MongoDB: a rule for a field of one collection with a dot in its name (`fs.files`; today only in every collection),
  attributes kept as name and value. Elements of a ClickHouse `Tuple` / `JSON` column by name (today only the whole column or `Nested`).
- Redis: rules per database (`db1`), paths inside JSON values (today a field rule closes the whole value).
- `SELECT *` in a CTE over a table with excluded columns is refused; `sqlparser` could put the open columns in.
- A list of allowed own functions (today every function that is not built in is refused).
- The server's hint in an error text can name an excluded column (`Perhaps you meant …`).

## Teams (2026-12-24, ADR 0078)
- Adding a team to a connection gives it every module that is for "all teams" without asking – ask which modules it gets.
- "My teams": one device setting that filters Connect, the menu bar panel and Connections alike, other teams' modules
  folded as "+ 2 from other teams" (today panel and Connections have separate filters, Connect has none).

## Elasticsearch (ADR 0085 – built 2026-12-27)
- ES|QL as a second language of the Query tab and `query` (needs its own check, also for data rules).
- Exports beyond 10,000 documents: `search_after` with a point in time – that keeps state on the server and needs its own cleanup.
- OpenSearch: the search API is close, `_security/_authenticate` and the license parts differ – untested, no engine name of its own.
- Completion of field names in the filter and in request bodies.
- A log module over Elasticsearch (time window, live view) for teams that keep their logs there.
- A field that is really called `script` cannot be used in a request (the check refuses the key anywhere).
