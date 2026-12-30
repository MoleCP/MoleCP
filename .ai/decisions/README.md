# Decisions (ADRs)

Short records of decisions that are not obvious from the code. Read the relevant one before changing that topic;
if a decision changes, add a new record that supersedes the old one (don't rewrite history).

Format: `NNNN-title.md` with **Status**, **Context**, **Decision**, **Consequences**, optional **Rejected**.

| # | Decision |
|---|---|
| 0001 | Rust + Tauri 2, OpenSSH binaries instead of an SSH library, few dependencies |
| 0002 | Homebrew OpenSSH instead of macOS ssh |
| 0003 | Separate app-internal SSH config |
| 0004 | Askpass dialogs are shown by the running app (socket) |
| 0005 | No ssh-agent for security keys |
| 0006 | Security-key PIN: at most one failed automatic attempt |
| 0007 | One Keychain item, read once, plus timeout lock |
| 0008 | sshfs in foreground, mount detected via mount table |
| 0009 | Terminal sessions via a pre-authenticated ControlMaster |
| 0010 | servers.yaml is shipped separately, not bundled |
| 0011 | Per-user data in the settings file, shared data in servers.yaml |
| 0012 | Menu bar as a flat panel (window style), on by default |
| 0013 | Dock icon only with an open window; open at login by default |
| 0014 | Key errors are not PIN errors; a proven PIN is not deleted |
| 0015 | Built-in read-only MCP server; tunnels only after approval |
| 0016 | MCP finds servers via a per-user data catalog and a shared glossary (in part superseded by 0042) |
| 0017 | Per-server user/key/password login; passwords at most once per ssh process |
| 0018 | Host key pinning (`hostkey:`) checked in the askpass prompt |
| 0019 | PostgreSQL via psql, personal database logins, MCP queries run in the app |
| 0020 | Mounts over the session master; dropped tunnels notify, reconnect only without touch |
| 0021 | Connect selection separate from the SSH export; personal server settings in the Servers tab |
| 0022 | Askpass answers only the app's helper under an ssh the app started; hardened runtime |
| 0023 | Warn when a known_hosts entry bypasses a pinned host key |
| 0024 | One-time codes (OTP / 2FA) are their own askpass kind and never saved |
| 0025 | MCP searches only Connect servers; other servers only by name, with a note |
| 0026 | SFTP file browser: own SFTP v3 client over the session master, Finder as the local side |
| 0027 | Data tab: HeidiSQL-like table browser, read-only, building blocks shared with MCP |
| 0028 | Linux support with (almost) the same feature set; Windows prepared, not built |
| 0030 | Personal SSH identities: one default, others assigned per server; the user is optional |
| 0031 | Several databases per server: one database source per MySQL/PostgreSQL forward |
| 0032 | Linux tray: left click opens the panel window, right click the native menu |
| 0033 | Connections with modules replace servers.yaml (team/personal, sharing with review) |
| 0034 | Remote MCP servers through the MoleCP gateway (curl transport, OAuth on click, tool review) |
| 0035 | Personal module settings (database login, own port, mount point) live in the module: "Your settings" |
| 0036 | Remote MCP servers as Data tab sources (tools for table list / structure / query) and a tool browser |
| 0037 | Files for AI assistants: SFTP, SCP, local folders – access like a tunnel, metadata + SHA-256, summaries with consent |
| 0038 | Releases are built by GitHub Actions (tag `v<version>`) with `rust/build.sh`, as a draft release |
| 0039 | Reset: Clear Cache / Clear Cache & Config (owner checks for foreign files, app quits, no uninstaller) |
| 0041 | The app's ssh files (config, control sockets, scripts) go to the runtime folder, logs to the OS log folder – `~/.ssh` only for the SSH export |
| 0040 | MCP activity log: requests and outcome only (no responses), opt-in, day files with retention, live list and flow view |
| 0042 | Glossary terms scoped to a connection or database (`scope:`), tables optionally bound to a database source |
| 0044 | Several glossary files; a file can be dedicated to a connection or database (`scope:` + `terms:`); moved tables are looked up on the same server first |
| 0043 | Saved secrets sealed in `secrets.bin` (XChaCha20-Poly1305), master key in the OS store (password manager source removed 2026-11-30); never overwritten without its key |
| 0045 | Connections and MCP configuration are Settings tabs; glossary and data catalog are Data tab sections; the Activity tab is always live (log files optional) |
| 0046 | Security audit 2026-11-30: server keyboard-interactive prompts never get saved secrets, `psql -d` only as `dbname=`, no links out of local file sources, socket owners checked, http MCP warned / OAuth endpoints https, dialog windows limited |
| 0047 | Cloud access: `cloud: aws-ssm` renders a fixed `ProxyCommand` (AWS Session Manager, validated names only); `tls:` per database module (`require`, `verify` = PostgreSQL certificate check through the tunnel) |
| 0048 | Several files modules per connection; your own login, path and AI access per files / mount module |
| 0049 | AddKeysToAgent per SSH identity, written only when asked |
| 0050 | Host key pins live in the connection; errors lead there |
| 0051 | MariaDB as its own database engine (MySQL dialect) |
| 0052 | ClickHouse as a database engine; SQLite prepared |
| 0053 | Modules can be switched on and off per device, like the Connect selection |
| 0054 | MongoDB and Redis as database engines: parsed requests / a command allowlist, never evaluated text |
| 0055 | The user's own setup (`~/.ssh` keys, ssh config) and servers are read only on an explicit click, every time |
| 0056 | A connection's `ssh:` block: a fixed allowlist of plain ssh options; algorithm lists only add to ssh's defaults |
| 0057 | Update check suggests a newer regular release with a direct link for this computer, never installs; macOS ships as a disk image |
| 0058 | Monitor: scheduled checks of web pages, optional and self-contained, levels notice/warning/failure/blocker, own export file, per-check MCP access – instead of a plugin system |
| 0059 | Optional unlock password as a second key slot of the secrets file (Keychain only / Keychain or password / password only) |
| 0060 | API modules: REST APIs from an OpenAPI / Swagger description (kept in the data catalog) as MCP tools, many login kinds, read by default, excluded operations invisible to the AI |
| 0061 | Main window with a sidebar (Work · AI Assistants · Setup) and a command palette ⌘K; connections edited in the window; Settings only app behavior (four tabs) – supersedes the placement of 0045 |
| 0062 | Log modules: any server log in generic formats (JSON, logfmt, CSV, pattern, text, table) evaluated on the server – jq, fallback POSIX tools / SFTP – through fixed templates; structure in the Data Catalog, MCP tools, Data tab source |
| 0063 | Teams per module: a module can be for some of its connection's teams; a team export takes only that team's modules, importing it keeps the other teams' modules |
| 0064 | Windows: Win32-OpenSSH with Direct logins, named pipes, Credential Manager, Windows 10 22H2+ |
| 0065 | Configuration changes proposed by AI assistants (connections, Monitor checks, glossary terms): opt-in per area, a dialog with the diff and risks, applied only by the user's click, never deleted |
| 0066 | AI access of logs and file sources as module rows in Connect, the menu bar panel and favorites (folding several of a kind, remembered fold / pin state); a whole connection in a favorite stays tunnels + mount |
| 0067 | Index hints in the Data tab: columns in a WHERE filter / query conditions that no index can serve (or that a function / leading wildcard keeps from one) are underlined as notices, unknown columns as errors – static check against the live structure, never `EXPLAIN` |
| 0068 | Parallel MCP calls: every tool call on its own thread with overall / per-server / per-target caps, `run_parallel` + `run_parallel_result` batches shown grouped in Activity; one editor session per connection for setting up logs, "Add Logs from Server…" multi-select |
| 0069 | `molecp-cli --mcp` is a relay to the MCP server inside the app (`mcpSession` on the control socket): app updates reach running assistants, no "End Old Sessions"; `find_tools` / `call_tool` reach tools added while an assistant runs – supersedes the 0040 addendum 2026-11-30 |
| 0070 | Client certificates without converting: `.p12` / `.pfx` rewritten per call under a random passphrase, PEM passed through, macOS Keychain identities exported once per app run (optional sealed copy), Windows store used in place; Monitor checks take the module logins |
| 0071 | Menu bar panel quick actions (recent, copy, search keys, retry, lock / key, AI calls running, reviews, network-change banner with Stop, filter chips, each configurable in Settings → General) and a global shortcut via `tauri-plugin-global-shortcut` |
| 0072 | Connect: Running now on top, details pane beside the list (window gets wider, never squeezes the rows), filter bar with counts, row buttons always visible |
| 0073 | Security-check hardening (2026-12-22): the read-only SQL scanner follows PostgreSQL's identifier/tag rule (non-ASCII), ClickHouse external table functions refused; a host with shell metacharacters is rejected (ProxyCommand injection); the Monitor follows redirects only for anonymous checks; the write-approval dialog shows query parameters and marks a cut body; a unique SCP temp name; `mysql --local-infile=0`. Addendum (re-check): no `,` in a mount point (sshfs `volname` option injection), remote quoting without a backslash inside quotes (fish), ClickHouse quoted names + function families |
| 0074 | Favorites connect and open their windows (Data, browser, Finder, terminal, file browser; together / each / by click), ▾ list, adding by drag, an editor beside the list; `<id>:terminal` / `<id>:files…` entries, the pure run in `favorite_run` |
| 0075 | Data page: tabs with a connection each (chosen in the tab), side by side, move to a window; restored without filters or arguments; MCP tools in the sidebar, roles chosen by the user, recent arguments in memory only, jump from a value to another tool |
| 0076 | Access requests of AI assistants: one dialog per session with a switch per connection, refuse once / session / never (block), `aiAskMode` once / per task / per task then disconnect, task end reported by hooks of the coding agents (Claude Code `task_boundary`, others `molecp-cli --agent-hook`, matched by process), 30 minutes without a report |
| 0077 | Database logins are set up where they fail: typed `LoginDenied` error with the matching action in the Data tab, one login window (private note, saved logins, Test Login), jump to the module in Connections, "Login missing" at the module in Connect after a real refusal |
| 0078 | Team matrix (Connections → Teams…, wizard) with at most four teams side by side, a plain team list in the module editor; new modules of a connection with several teams start unassigned (`unassigned: yes`): in no single team's export, only in one without team filter; rename a team everywhere |
| 0079 | Query history of the Query tab: statements the user ran with their outcome as numbers, own local file, default on with 30 days, switching off removes it, a click only fills the editor |
| 0080 | "Explain" button: `check_select` → fixed prefix → `check`, never `ANALYZE`, plan as grid or text with the full scans it names |
| 0081 | Frontend tests: `@playwright/test` for pure logic and every page against the mocks, a step of the Linux CI job; `cargo audit` / `npm audit` weekly and on lock file changes, not required |
| 0082 | Earlier versions of connections.yaml: every write keeps the state before it (newest 20, reason, byte for byte), compare and Restore in Connections → Versions…; no copy = no save; device settings are not part of it |
| 0083 | Data rules: `exclude` on MySQL / MariaDB / PostgreSQL modules and `exclude-fields` on API modules – tables, columns and fields AI assistants never read; token check without a parser, refuse never mask, structure read before every statement, new items wait when an excluded one disappears, file version 2 |
| 0084 | "Asked, but not explained": words AI assistants searched for that no glossary term explains, with the tables they read next, as suggestions on the Glossary page; off by default, own local file, 30 days (configurable), computed from the searches |
| 0085 | Elasticsearch as an engine: curl, Dev Tools syntax parsed and rebuilt from a closed list of read endpoints, no scripts, structure from the mapping, API key login; data rules `customers->email` with an own request check and stripped answers |
| 0086 | Connections to the same server: a hint that never blocks (wizard, list, import review, AI proposal), "It's Intended" per pair on this computer; merging two connections with a preview, former name kept as ssh alias, settings follow, protection only gets stricter |
| 0087 | Activity page: quick filters over the whole day, calls grouped by the reported task (never by pauses), actions on a call (End AI Access also works with "Ask once"), overview of a past day, undo of one applied AI change as a three-way merge |
