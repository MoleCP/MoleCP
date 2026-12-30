# Project: MoleCP

Desktop app for macOS and Linux (Rust + Tauri 2, Vue 3 frontend; ADR 0001; Windows in progress – ADR 0028, 0064) to manage
SSH port forwards, SFTP mounts, a file browser, terminal sessions and read-only database access (Data tab, MCP server
for AI assistants) for the connections in `connections.yaml` (ADR 0033: connections with modules – terminal, files,
mount, database, port forward, remote MCP server), and to generate an SSH config from them.
Cargo workspace in `rust/` (crates `molecp-*`, rules `25-rust.md`), frontend in `rust/ui/`.
Names: product **MoleCP**, bundle id `local.molecp`, binaries `molecp` (app; macOS bundle executable `MoleCP` –
`tauri.macos.conf.json`, system UIs like Control Center show the process name with only the first letter capitalized:
"Molecp"), `molecp-cli` (headless CLI + MCP server),
`molecp-askpass` (SSH_ASKPASS helper); folders/sockets `molecp` / `molecp-*`, env vars `MOLECP_*`.

## Communication
- Talk to the user in their language (chat only). Personal preferences and machine-specific steps live in
  `CLAUDE.local.md` (not in git) – read it when it exists, never copy its content into the repo.
- **Repository language is English** (user, 2026-11-27): everything written into the repo – code, comments, UI texts,
  logs, README, docs, CHANGELOG, `.ai/` rules/decisions/plans/prompts, test names, scripts – is English. Quotes of
  the user's wishes in plans/ADRs are translated (marked "translated"). German is allowed only as test or
  dummy data where it is the point: non-ASCII handling (umlauts, "Straße"), German search words (glossary aliases,
  `find_data` stop words), German-style dummy names/addresses.
- Bugs often come as chat quotes or pasted logs from other people's machines – setups differ
  (FUSE-T vs macFUSE, 1Password agent, no Touch ID, Linux desktops, …).
- When asked a pure question (the user writes e.g. "just a question", "do NOT implement") answer only – do not implement.
- UX preference: quick actions over detailed overviews – one click for common tasks (e.g. connect a favorite), flat
  menus without deep submenus, compact rows (favorites as one line with "n/m"). Ask before adding detail views.
- A message about a missing or wrong setting offers the fix as a button right there, not only the path in words (user,
  2026-12-24, ADR 0077). Windows where personal logins are typed say that they stay on this computer and are never
  exported.
- UI conventions: clickable text buttons in the accent color, informational text (version, counts) grey; settings
  apply immediately – the Settings "Close" button with "Changes are saved automatically." only closes the window
  (same as the red close button; no Return shortcut, it would close while typing).
- Password / PIN fields use `components/ui/PasswordInput.vue` (eye button to show the text for a moment – user,
  2026-12-10); never a bare `<input type="password">`.
- Search and filter fields: `|` separates alternatives everywhere (user, 2026-12-08) – use `lib/search.ts`
  (`phraseQuery` / `wordsQuery`) in the web view and `molecp_core::search::SearchQuery` in Rust, never an own
  `toLowerCase().includes`. Searches that the backend repeats (menu bar Return, export, file sources) must use the
  same rule on both sides.
- Wording: the page **Connections** (Setup group of the sidebar, page id `connections` – ADR 0061), a connection has **modules**,
  a group is a **group** (never "department", also not in code), scope **Team / Personal** (ADR 0033).
- Icons wherever they help recognition (user's wish, 2026-11-24): action buttons, choice dialogs ("Skip" /
  "Take over"), export/import variants, module chips, connection types. Icon + text for actions and choices;
  icon-only only in compact rows/toolbars, then with a tooltip and `aria-label`. Use the bundled inline-SVG sets
  (`components/ui/Icon.vue`, `components/data/DIcon.vue`) and add new paths there – no icon fonts, no remote assets
  (strict CSP), no emoji in the UI. One icon per meaning across the app (the same module icon in list, Connect,
  panel and Data tab). Context menus of the Data tab give their items icons too (`menuIcon` in
  `components/data/menu.ts`, user 2026-12-17).
- The window should rarely appear on its own: in menu bar mode the app starts without window; don't add flows that
  open/activate the main window unless the user triggered them. The exceptions: the setup wizard window
  (`#/setup`) at a real first start (no settings, no connections – also after a full Reset); later only from Settings →
  General → Run Setup Again. And the What's new window (`#/update`, user 2026-12-10, ADR 0057 addendum): after the
  first update check of an app run, once per version, created **unfocused** without activating the app or a Dock
  icon – it must never take the keyboard (`updatePopup` switches it off).

## Layout
Keep this table complete – every module in `rust/crates/*/src/` has a row (check:
`for f in rust/crates/*/src/*.rs rust/crates/*/src/*/*.rs; do grep -q "${f#rust/crates/}" .ai/rules/00-project.md || echo $f; done`;
modules in `commands/<area>/` only need their name in the area row).
Crate responsibilities and what a crate must not contain: `25-rust.md` → Architecture.

| Module | Purpose |
|---|---|
| `core/src/lib.rs` | Pure logic root: connections, SSH config, text helpers – no I/O |
| `core/src/models.rs` | Runtime view `ServerEntry` (forwards, SFTP endpoint, database sources, `unsafe_value_problem`), projected from connections.yaml |
| `core/src/connections.rs` | connections.yaml (ADR 0033): `Connection` + modules, reader/writer, validation, projection to `ServerEntry`, editable YAML blocks, `servers_of` for inline test fixtures |
| `core/src/reset.rs` | Reset rules, pure (ADR 0039): levels, which catalog/data/temp files go, owner checks for the SSH export file and our Include block |
| `core/src/sharing.rs` | Export filter (Team/Personal/Complete), import review (actions, changes, risks) and merge |
| `core/src/yaml.rs` | Own minimal YAML parser (block style, literal blocks) and `quote` for connections.yaml / glossary.yaml |
| `core/src/config.rs` | SSH config rendering: the user's generated file and the app-internal `connections.conf` (`single_line`) |
| `core/src/ssh_config.rs` | Reader of the user's `~/.ssh/config` + every `Include` like ssh (files injected, depth 16) – SSH export conflict check, ssh config import; read only on request (ADR 0055) |
| `core/src/ssh_import.rs` | "Import from ~/.ssh/config": `Host` blocks → connections (plain login settings, `ProxyJump` → `via`, `LocalForward` → forwards; never commands) |
| `core/src/merge.rs` | Duplicate connections and merging two into one (ADR 0086), pure: same server (host, port, route), what becomes of each module, values the user is asked for, former → new keys (`Moves`) for this computer's settings |
| `core/src/monitor.rs` | Monitor, pure (ADR 0058): `monitors.yaml` model / reader / writer (checks and folders as untrusted input), rules → level, visible HTML text, certificate dates from curl's `%{certs}`, export, import review + merge (new checks paused) |
| `core/src/api_rule.rs` | Rules of API modules (ADR 0060): `exclude` / `include` entries – operationId, `METHOD /path` with `*` / `**` / `{x}`, `tag:name` – parsed once, shared by the connections check and `molecp-api` |
| `core/src/data_rule.rs` | Data rules for AI assistants (ADR 0083): grammar of `exclude` (`schema.table[.column]`, `*`; Redis `KeyRule`: `session:*`, `user:*->field`; Elasticsearch `parse_for`: `customers-*`, `*->email`) and `exclude-fields`, what a change loosens, rules kept in AI proposals, keys that follow renamed modules |
| `core/src/log_format.rs` | Log modules (ADR 0062): `LogFormat`, csv delimiter, field names, time layouts (`%Y %m %d …`), the `pattern` parser (`{field}`, `{field:quoted}`, `{field:%layout}`), table names, log path rule – shared by the connections check and `molecp-logs` |
| `core/src/search.rs` | Search texts of filter/search fields: `|` alternatives, phrase or words per field (`SearchQuery`; the web view's twin is `lib/search.ts`) |
| `core/src/text.rs` | String helpers with exactly defined whitespace/line semantics (golden output depends on them) |
| `core/src/topology.rs` | Connection map (plan `2026-12-connection-map.md`): the route tree this computer → cloud entry / jump hosts → servers → module targets, columns, `chain_problem` (jump host loops), `molecp-cli --print-topology` |
| `core/src/update.rs` | Update check, pure (ADR 0057): release tags → versions (no pre-releases), the release file for this computer (`Package`), links only of this repository, the macOS quarantine command for the installed bundle |
| `core/src/order.rs` | Drag-sorted lists (ADR 0061 addendum): `reorder` applies a new order only when the ids are an exact permutation of the list |
| `core/src/proposal.rs` | Configuration changes proposed by AI assistants (ADR 0065), pure: diff of one item (fields, word diff, modules / rules, YAML line diff), add / extend / change, `revision`, risks of a connection / check |
| `core/src/versions.rs` | Earlier versions of connections.yaml, pure (ADR 0082): file names (`<unix ms>-<reason>.yaml`, the only form accepted from the web view), which ones go, comparison of two states over `proposal::diff`, renames and ids of a restored state |
| `core/src/check.rs` | Self-test infrastructure (`Checks`) shared by all crates; `molecp-cli --self-test` prints it |
| `core/src/self_test.rs` | Self-test cases: YAML, connections files as untrusted input, sharing rules |
| `ssh/src/lib.rs` | Pure SSH logic root – no I/O |
| `ssh/src/ssh_output.rs` | Interpreting `ssh -v` output: progress, noise, root-cause errors, PIN/signing failures, login phases |
| `ssh/src/login_context.rs` | Which login an askpass request is for (jump host 1/2 or server 2/2) from the asking ssh's argv |
| `ssh/src/askpass.rs` | Askpass decision logic: prompt kinds (passphrase, PIN, password, code, host key, touch), wire format |
| `ssh/src/secrets.rs` | Secret values (`***` in Debug), secret-store entry names, in-memory PIN/passphrase/password state |
| `ssh/src/sealed.rs` | Secrets file format (ADR 0043): XChaCha20-Poly1305 seal/open, master key + `MCPK1-…` text; v2 header with the unlock password slot (Argon2id, ADR 0059) |
| `ssh/src/host_keys.rs` | `HostKeyPins` (`hostkey:` → fingerprints) and `known_hosts` entries that bypass a pin |
| `ssh/src/sha1.rs` | SHA-1 / HMAC-SHA1 – only for hashed `known_hosts` names |
| `ssh/src/sftp.rs` | SFTP v3 codec and `SFTPPath` (`is_safe_name`) for the own client (ADR 0026) |
| `ssh/src/remote_cmd.rs` | SCP file sources (ADR 0037): the only path quoting for the remote shell, `find`/`ls` listing parser |
| `ssh/src/log_cmd.rs` | Log modules (ADR 0062): the fixed one-line `sh -c` scripts (probe, rotated file list, sample, jq run with the program on stdin, `grep -F` run, tail, follow (live view), detect) – values only as quoted positional parameters; parsers of their output; file choice by time |
| `ssh/src/text.rs` | String helpers of the crate |
| `ssh/src/self_test.rs` | Self-test cases: PIN errors, prompt kinds, host keys, known_hosts |
| `sql/src/lib.rs` | Pure SQL building blocks root (Data tab and MCP share them – ADR 0027) |
| `sql/src/read_only.rs` | `ReadOnlySQL`: single read-only statements only (MySQL + PostgreSQL dialect), `check_select` |
| `sql/src/quote.rs` | `SQLQuote`: identifier and literal quoting per engine |
| `sql/src/table.rs` | `TableRef`, `SortKey`, `TableQuery` (filter/order/limit/offset, `checked`) |
| `sql/src/tabular.rs` | Parser for `mysql --batch` / `psql` output (structured mode for the Data tab) |
| `sql/src/structure.rs` | Columns (with collation), keys, foreign keys of one table; table metadata line |
| `sql/src/data_rules.rs` | Data rules (ADR 0083): the live structure, closed tables / columns / views, the one check of an assistant's statement (`AiStatement`), GRANT text |
| `sql/src/key_rules.rs` | Data rules of Redis (ADR 0083 addendum): which words of every read command are keys, whether it shows hash fields, excluded names taken out of `SCAN` / `HKEYS`, ACL text |
| `sql/src/doc_rules.rs` | Data rules of MongoDB (ADR 0083 addendum): operators and stages a request may use, collections it reads, views, excluded fields taken out of the documents, role text |
| `sql/src/structure_state.rs` | Known tables and columns by name, what is new or gone since the user confirmed them, name hints and suggestions (ADR 0083) |
| `sql/src/overview.rs` | Schema overview: tables with engine/rows/sizes/collation/times, columns with another collation |
| `sql/src/lexer.rs` | SQL tokens (colors), statement under the cursor, SELECT-only check |
| `sql/src/completion.rs` | Autocompletion of the Query editor and WHERE filter from the catalog |
| `sql/src/variables.rs` | MySQL user variables in the Query tab (`SET @var` substitution before the check) |
| `sql/src/qualify.rs` | Database prefix for table names of a query sent to a remote MCP query tool without a database argument (runs before the read-only check) |
| `sql/src/saved.rs` | Named query tabs (`SavedQuery`/`QueryStore`) |
| `sql/src/history.rs` | Query history (ADR 0079), pure: entries (statement + outcome as numbers), collapsing repeats, caps, expiry, file format, renamed connections |
| `sql/src/explain.rs` | "Explain" (ADR 0080): the only way to an EXPLAIN (`check_select` → fixed prefix → `check`, never ANALYZE), plan → lines + certain facts (full scans) |
| `sql/src/kind.rs` | Column kind for type colors |
| `sql/src/binary.rs` | Binary columns as readable text (UUIDs, hex) |
| `sql/src/format.rs` / `sql/src/xml.rs` | Value viewer formats (JSON/XML pretty, hex); minimal XML parser + printer |
| `sql/src/pretty.rs` | "Format" in the Query tab: readable SQL layout – whitespace and reserved words only, result re-checked against the input's tokens |
| `sql/src/export.rs` | Export rendering (CSV, TSV, JSON, SQL, Markdown, …) and options |
| `sql/src/functions.rs` | Short help for ≈100 MySQL/PostgreSQL functions, call/argument under the cursor |
| `sql/src/grid.rs` | Text helpers of the Data grid (copy formats, menus) |
| `sql/src/index_use.rs` | Index hints (ADR 0067): columns in WHERE / ON / the filter that no index can serve, functions and leading wildcards that keep one from being used (notices), unknown columns with a typo hint (errors) – static, against the live structure |
| `sql/src/source.rs` | Server picker icons of the Data tab |
| `sql/src/catalog.rs` | Catalog tables as the completion needs them |
| `sql/src/client.rs` | Pure parts of the database clients (argument lists, read-only wrapper) |
| `sql/src/sqlite.rs` | `SQLite` scripts and output (ADR 0052): row limit, `-readonly -safe` arguments, ascii-mode parser, batch text, the `process: auto` probe (`ServerProbe`) |
| `sql/src/mongo.rs` | `MongoDB` requests (ADR 0054): shell-syntax parser, the read-only check (no JavaScript, `$where`/`$out`/…), ordered documents (`Doc`), the fixed mongosh script, documents → rows, sampled fields, indexes |
| `sql/src/elastic.rs` | `Elasticsearch` requests (ADR 0085): Dev Tools text → `Request` of a closed list → method, path and body built anew, scripts refused; answers and aggregations → rows, mapping → fields, tables of the catalog (aliases, data streams, series), errors |
| `sql/src/elastic_rules.rs` | Data rules of Elasticsearch (ADR 0085): query and aggregation types a request may use, fields that hand a value on (`copy_to`, alias, runtime), excluded fields taken out of the hits, role text |
| `sql/src/redis.rs` | `Redis` commands (ADR 0054): redis-cli word splitting + re-quoting, the read command allowlist, replies → rows, key browser helpers (SCAN, groups, previews) |
| `sql/src/resp.rs` | RESP2/RESP3 codec of the own Redis client (ADR 0054 addendum 2026-12-14): commands as bulk arrays, replies with sizes capped by the answer limit and a depth limit |
| `sql/src/text.rs` | String helpers of the crate |
| `sql/src/self_test.rs` | Self-test cases: Data tab queries, read-only check, formats |
| `catalog/src/lib.rs` | Pure logic of the MCP data features root |
| `catalog/src/gaps.rs` | "Asked, but not explained" (ADR 0084), pure: words of a `find_data` search no term explains, what is kept of a search, caps, expiry, the list with alias guess and tables, file format |
| `catalog/src/glossary.rs` | glossary.yaml model, reader/writer, drafts; term scopes and bound tables (`SourceScope`, ADR 0042) |
| `catalog/src/catalog.rs` | Per-user data catalog model (JSON per server) |
| `catalog/src/search.rs` | `find_data` / `describe_table`: ranks glossary terms and catalog tables (rare keywords weigh more); scoped terms/rules, bound tables first |
| `catalog/src/mcp.rs` | MCP scope (ADR 0025), server instructions, team rules from the glossary |
| `catalog/src/mcp_log.rs` | MCP activity log, pure (ADR 0040): what a tool call records (requests + outcome, never answers), JSON Lines format, retention by the day file's date; filter and overview of a whole day (ADR 0087) |
| `catalog/src/ai_access.rs` | Access of AI assistants, pure (ADR 0076): ask modes, `Ledger` (grants per session and target, refusals, task end, 30-minute expiry, what gets closed), the dialog's types |
| `catalog/src/favorites.rs` | Favorite groups (members `<id>`, `<id>:tunnel`, `<id>:mount`, `<id>+<module>`, `<id>:terminal`, `<id>:files[/<name>\|/mount]`, `<id>:ai:…`; windows `open` / `openWindows`), adding, removing and splitting entries – the model the settings file stores (`molecp-engine` re-exports `FavoriteGroup`) |
| `catalog/src/favorite_run.rs` | One start of a favorite, pure (ADR 0074): which entry starts next, which window opens when |
| `catalog/src/parallel.rs` | Parallel MCP calls, pure (ADR 0068): limits (`mcpParallel`), which tools wait for the user or may not be in a batch, `run_parallel` arguments, the gate's slot (target, server), the batch answer with a shared budget, tool definitions |
| `catalog/src/tool_finder.rs` | `find_tools` / `call_tool`, pure (ADR 0069 addendum 2026-12-22): tools added after the assistant listed them – search over the offered tools, unwrapping of `call_tool` |
| `catalog/src/remote.rs` | Remote MCP gateway, pure (ADR 0034): HTTP/SSE parsing, JSON-RPC, OAuth helpers (PKCE, metadata URLs), tool review, gateway names |
| `catalog/src/files.rs` | Files for AI assistants, pure (ADR 0037): file catalog (metadata, SHA-256, summaries), paths inside a source, search, personal-data check of summaries, file tool definitions |
| `catalog/src/remote_data.rs` | MCP servers in the Data tab, pure (ADR 0036): tool roles (list tables / describe / query), answers → rows (JSON, TSV, Markdown, CSV), tool browser form + argument check |
| `catalog/src/text.rs` | String helpers of the crate |
| `catalog/src/self_test.rs` | Self-test cases: MCP scope |
| `api/src/lib.rs` | API modules, pure (ADR 0060) root: REST APIs from OpenAPI / Swagger for AI assistants |
| `api/src/yaml.rs` | YAML → JSON value over `saphyr-parser` with limits (size, depth, nodes, aliases) – descriptions are untrusted |
| `api/src/spec.rs` | OpenAPI 3.0 / 3.1 and Swagger 2.0 → one normalized model (operations, parameters, bodies, `$ref` with cycle guard, size caps) |
| `api/src/rules.rs` | Team rules + the user's review → each operation's state (read / write / excluded, pending), what an assistant is offered |
| `api/src/fields.rs` | Field rules (`exclude-fields`, ADR 0083): fields taken out of answers and descriptions, requests that name one refused |
| `api/src/request.rs` | Building a call from the assistant's arguments (path/query/header/cookie, body), denied headers, method overrides, `excluded_by` on the built request |
| `api/src/tools.rs` | `api_list` / `api_describe` / `api_call` definitions and texts, the neutral "not available" answer, the wrapped API answer |
| `api/src/client_cert.rs` | Client certificates (ADR 0070), pure: file kind by content, PKCS#12 (legacy too) read and rewritten under a random passphrase, PEM / DER, certificate details + validity, TLS error → next step |
| `api/src/self_test.rs` | Self-test cases: descriptions, rules, request checks, YAML limits |
| `logs/src/lib.rs` | Log modules, pure (ADR 0062) root: any server log in generic formats, evaluated on the server |
| `logs/src/time.rs` | Time layouts → Unix ms (UTC), auto layouts, time fields tried, user times (`24h`, dates), RFC 3339 output |
| `logs/src/parse.rs` | Lines → flat records (json with dotted keys, logfmt, csv, pattern, text), value typing, time of a line – the jq program's twin |
| `logs/src/query.rs` | Conditions (`=`, `contains`, `in`, `cidr`, …) checked once, time window, line text, the `grep -F` prefilter of the reduced mode |
| `logs/src/eval.rs` | Rows (newest matches) / groups (count, sum, avg, min, max, time buckets, top N, group cap) over a line stream; the shared `Outcome` |
| `logs/src/jq.rs` | The one fixed jq program of the full mode (values only in `$p`, no env/files/regex, streaming) and its arguments; jq version check |
| `logs/src/catalog.rs` | Data Catalog entry of a log module: fields (folded keys, kind, share), time field, files, mode – never values |
| `logs/src/live.rs` | Live view of the Data tab (ADR 0062 addendum): read position (rotation, falling behind), bytes → whole lines → matching rows in a ring buffer with sequence numbers |
| `logs/src/mask.rs` | IP masking of AI answers (`mask-ips`) |
| `logs/src/presets.rs` | Presets (data only: Combined Log Format, nginx / Apache error, syslog, JSON / csv audit logs, MySQL log tables, …) and format detection from sample lines |
| `logs/src/tools.rs` | MCP log tools (`list_log_sources`, `access_logs`, `search_logs`, `aggregate_logs`, `tail_log`): definitions, arguments → `Request`, the answer text (counts, limits, rows/groups as JSON lines between data markers, budget) |
| `logs/src/self_test.rs` | Self-test cases: hostile values stay data, field names, prefilter words, masking, catalog without values |
| `platform/src/lib.rs` | OS layer root: everything that differs between macOS/Linux/(Windows) |
| `platform/src/paths.rs` | Where the app reads and writes files and sockets, per OS |
| `platform/src/fs.rs` | 0600/0700, atomic writes, writing through symlinks |
| `platform/src/memfile.rs` | Memory file for a decrypted `SQLite` copy (Linux memfd, macOS 0600 temp file – ADR 0052) |
| `platform/src/secrets.rs` | Secret store: macOS Keychain / Linux Secret Service / Windows Credential Manager (ADR 0064), the one JSON item (ADR 0007); `store_provider` (who serves the Secret Service) |
| `platform/src/localauth.rs` | Unlock prompt after the timeout lock (Touch ID / Mac password; Linux: own dialog) |
| `platform/src/fido.rs` | Security key plugged in? (IOKit / udev / Windows device manager, usage page `0xF1D0`, never opens the device) |
| `platform/src/certstore.rs` / `platform/src/ffi/keychain.rs` | System certificate stores (ADR 0070): macOS Keychain identities / trusted CAs (list without a prompt, `SecItemExport` as PKCS#12), Windows `CurrentUser\MY` (Schannel reference), Linux none |
| `platform/src/net.rs` | Network change detection (LAN ↔ WLAN; Windows: adapter list polled) |
| `platform/src/mounts.rs` | Mount table (`getmntinfo(MNT_NOWAIT)` / `/proc/self/mountinfo`) and unmount helpers |
| `platform/src/peer.rs` | IPC sockets and peer lookups for the askpass peer check (ADR 0022) |
| `platform/src/instance.rs` | One running app per user (ADR 0064 addendum 2026-12-24): endpoint `instance`, who is first (pipe / lock file), handing a second start over, quitting / hanging / crashed app |
| `platform/src/command.rs` | `command()` for external tools: children get no AppImage library/data paths |
| `platform/src/desktop.rs` | Linux AppImage: desktop entry + hicolor icon so Wayland shows the logo as window icon |
| `platform/src/procs.rs` | Parent pid, executable path, argv, process list, descendants, signals |
| `platform/src/terminal.rs` | Opens a terminal running a command script (Windows: Windows Terminal or a console window with an argument array – ADR 0064) |
| `platform/src/tools.rs` | Where external programs are installed per OS: ssh, curl, AWS CLI candidates, `.exe` names, Windows database client folders (ADR 0064) |
| `platform/src/autostart.rs` | "Open at login" (LaunchAgent / XDG autostart / Windows Run value) |
| `platform/src/notify.rs` | Notifications with a click action (dropped tunnels) |
| `platform/src/time.rs` | Local timestamps without a date crate |
| `platform/src/ids.rs` | UUID text for connections/logins/query tabs; OS randomness (`/dev/urandom`) for OAuth |
| `platform/src/ffi.rs` / `platform/src/ffi/auth.rs` / `platform/src/ffi/windows.rs` | The only `unsafe`: thin libc / framework / Win32 wrappers (Windows: user SID, local time, process lookups and argv, private DACL, 8.3 paths, the Job Object – ADR 0064) |
| `platform/src/pipe.rs` / `platform/src/ffi/pipe.rs` | Windows IPC (ADR 0064): named pipes `molecp-<name>-<SID>` behind the `LocalListener` / `LocalStream` API – user-only DACL, server/client SID checks, overlapped reads with timeout and cancel |
| `auth/src/lib.rs` | Askpass server and secrets layer root (security critical – `30-ssh-security-keys.md`) |
| `auth/src/server.rs` | Askpass unix socket, peer check (ADR 0004, 0022) |
| `auth/src/coordinator.rs` | One dialog at a time, one ssh per security key operation, touch notices, cancelled logins |
| `auth/src/responder.rs` | Answers one request: saved values, PIN/passphrase/password/one-time-code rules |
| `auth/src/presenter.rs` | What the UI must implement for askpass dialogs |
| `auth/src/vault.rs` | The one secrets item: read once, never write while unread |
| `auth/src/sealed_store.rs` | `SealedStore` (ADR 0043): `secrets.bin` + master key from the OS store, migration, recovery, discard; unlock modes + password slot (ADR 0059) |
| `auth/src/lock.rs` | Timeout lock for remembered secrets |
| `auth/src/tests.rs` | Rule tests with a scripted presenter and an in-memory store |
| `askpass/src/main.rs` | `SSH_ASKPASS` helper: forwards the prompt, prints the answer |
| `askpass/src/client.rs` | Helper → app request over the askpass socket |
| `askpass/src/fallback.rs` / `askpass/src/dialog.rs` | App not running: serialized own dialogs, no secret store access |
| `askpass/src/output.rs` | The helper's only stdout writer (protocol) |
| `engine/src/lib.rs` | Orchestration root |
| `engine/src/engine.rs` | The engine: settings, servers, connection managers |
| `engine/src/settings.rs` | Per-user settings file (`settings.json`, camelCase keys) |
| `engine/src/servers.rs` | Loaded servers and derived state (selection, ports, aliases) |
| `engine/src/connection_store.rs` | The only writer of connections.yaml (ADR 0082): keeps the state before each change in `connection-versions/`, no copy = no save |
| `engine/src/config.rs` | Engine paths, binaries, session strategy |
| `engine/src/process.rs` | Child processes: argument arrays, askpass environment, log files |
| `engine/src/tunnels.rs` | One `ssh -N` per forward module (`<server>+<module>`, ADR 0033; a server id = all of them), queue, status, orphaned tunnels at launch |
| `engine/src/sessions.rs` | Pre-authenticated ControlMaster per host alias (ADR 0009/0020) |
| `engine/src/mounts.rs` | sshfs mounts over the session master, tear-down, reconnect |
| `engine/src/browser.rs` / `engine/src/sftp_client.rs` | SFTP file browser: state, queue, transfers; client over `ssh -s … sftp` |
| `engine/src/uploads.rs` | Uploads with `sftp -b` |
| `engine/src/files.rs` | File sessions for AI file access (ADR 0037): login over the session master, SFTP client or SCP (`ssh … ls/find`, `scp -O -T`) – never through a mount |
| `engine/src/login_test.rs` | "Test Login" in Connections |
| `engine/src/drops.rs` | Dropped tunnels: notification and automatic reconnect; grouping by shared jump host / server and the cause as far as facts show it, late drops join (ADR 0020 addendum 3) |
| `engine/src/ssh_state.rs` | SSH setup state for the export (`Include`, foreign `Host` patterns via `molecp_core::ssh_config`), the `~/.ssh` key list on request |
| `engine/src/logs.rs` | Caps/cleans log files |
| `engine/src/events.rs` / `engine/src/hub.rs` | Engine events to the UI, throttled (≤ 10/s) |
| `engine/src/failures.rs` | Failed tunnels / mounts / terminal logins on screen: dismiss (✕, Clear errors) and fade to a grey note 10 minutes after the UI showed them (`Marks` per manager, dropped on the next status change) |
| `engine/src/hooks.rs` | What the managers need from `molecp-auth` |
| `data/src/lib.rs` | Database and MCP parts root |
| `data/src/app_update.rs` | Update check (ADR 0057): GitHub release list over the system curl at launch + daily, state for Settings → General / panel – only suggests, never downloads |
| `data/src/db.rs` | Database connection of a server, client processes (MySQL/PostgreSQL/ClickHouse read-only transaction, ClickHouse and Elasticsearch over HTTP with curl, mongosh script, redis-cli for TLS), the `Wire` a module uses |
| `data/src/redis_client.rs` | Own Redis client (ADR 0054 addendum 2026-12-14): TCP to the tunnel port, `HELLO 3` / `AUTH` login, `SELECT`, deadline and byte cap – the password only on the socket |
| `data/src/data_rules.rs` | Data rules with I/O (ADR 0083): rules of a database (connection + device), structure read before a statement, confirmed state in `data-rules/`, catalog / keys / glossary without excluded names |
| `data/src/sqlite.rs` | `SQLite` modules (ADR 0052): read on the server or a cached encrypted copy (`auto`: probe once per app run, copy as fallback), local files |
| `data/src/mongo_session.rs` | `mongosh` kept open while the module's tunnel is connected (ADR 0054 addendum): one shell per tunnel + login, login over stdin, ended on disconnect / lock / quit; its private home folder (no logs, no telemetry) |
| `data/src/nosql.rs` | `MongoDB` / `Redis` / `Elasticsearch` beyond single requests (ADR 0054, 0085): catalog, structure, Redis key browser and count |
| `data/src/logins.rs` | Personal database logins (ADR 0019); user check (Redis: empty = `default`, Elasticsearch: empty = the password is an API key) |
| `data/src/query_history.rs` | Query history file: record a run, list, remove, clear, switch off, closed by a reset; an unreadable file is never overwritten |
| `data/src/task_hooks.rs` | End of a task reported by coding agents (ADR 0076): hook files per agent, the `--agent-hook` command, which session a hook belongs to (processes above hook and relay) |
| `data/src/browser.rs` / `data/src/store.rs` | Data tab backend; state shared by all Data windows |
| `data/src/catalog_store.rs` / `data/src/updater.rs` | Catalog files; collecting catalogs on connect |
| `data/src/glossary_gaps.rs` | File of the unexplained words (ADR 0084): last search per assistant session, tables read next (`tables_read`), ignored words, switch off, closed by a reset; an unreadable file is never overwritten |
| `data/src/glossary_store.rs` | Glossary files (main = own copy or chosen file, further files – ADR 0044), file watch, all files for MCP |
| `data/src/config_undo.rs` | Undo / Apply Again of one applied AI change on the Activity page (ADR 0087): before / after, state against the stored connection, three-way merge, saved like an edit |
| `data/src/control.rs` | Control socket for the MCP mode (server list/status, approval before a tunnel, `mcpSession` connections of the relay – ADR 0069) |
| `data/src/ai_requests.rs` | Access requests of AI assistants (ADR 0076): collecting them into one dialog per session, applying the answer, blocking, claims of the user – every assistant call that reaches a connection goes through `Asker` |
| `data/src/mcp_stdio.rs` | The MCP server, run inside the app on a relay's session (ADR 0069; `Link::App` → the control handler) – every tool call on its own thread behind the `Gate`, `run_parallel` batches (ADR 0068) |
| `data/src/mcp_relay.rs` | `molecp-cli --mcp` (ADR 0069): small, stable relay stdio ↔ control socket session – reconnects after an app restart, answers itself while no app runs |
| `data/src/registration.rs` | MCP registration: `Client` = the one table of AI clients (Claude Code, Claude Desktop, Codex, VS Code, Copilot CLI, Grok Build, Antigravity, Gemini CLI, Windsurf, OpenCode – name, config file, format, setup kind, detection); add a client only there |
| `data/src/access.rs` / `data/src/ids.rs` | Traits the app implements for this crate; ids for logins/query tabs (re-export of `platform::ids`) |
| `data/src/remote.rs` | Remote MCP servers (ADR 0034): HTTP over the system curl (request on stdin), sessions, OAuth login, tool cache, review |
| `data/src/files.rs` | File sources (ADR 0037): sources, access, metadata walk, read with SHA-256, search, summaries with consent, clearing – the file tools of the control socket |
| `data/src/reset.rs` | Reset (ADR 0039): plan (what exists, sizes) and run – folders, logs, catalogs, secret item, login item, desktop entry, SSH export, MCP entries; app and `molecp-cli --reset` |
| `data/src/login_wait.rs` | Browser / device logins waiting for the user, by module key: "Cancel" in Your settings → Login ends the wait (`remote::wait_for_code`, device code polling) |
| `data/src/http_login.rs` | Logins of API and MCP modules (ADR 0060, ADR 0034 addendum 2026-12-15): saved values (one JSON per module, former MCP token entries read), what a login adds to a request (headers, query, cookies, curl options), client credentials tokens, browser / device login, "Test Login" outcome |
| `data/src/client_cert.rs` | Client certificates of logins (ADR 0070): the curl options + memory files per call, Keychain exports cached per app run and lock generation, the optional sealed copy (`client-cert <sha256>`), views for the certificate rows and pickers |
| `data/src/proposals.rs` | `read_config` / `propose_config_change` (ADR 0065): areas the user allowed (`aiChanges`), validation like an import, refusal without a dialog, the dialog view, waiting proposals per assistant, apply through the normal save paths (connections via `TunnelInfo::save_connections`, Monitor, glossary files) |
| `data/src/cancel.rs` | Stopping an AI assistant call from the Activity page (ADR 0040 addendum 2026-12-15): tagged control requests on a worker thread, the early "cancelled" answer, the per-thread stop flag (log runs, database clients, file reads, API / remote sends) |
| `data/src/mcp_log.rs` | MCP activity log (ADR 0040): day files `mcp-YYYY-MM-DD.jsonl`, size cap, retention, live entries + changes for the `mcp-log` event – fed by the control socket's `logStart` / `logEnd` |
| `data/src/monitor.rs` | Monitor runner (ADR 0058): store, scheduler (≤ 4 parallel), one curl per request (config + secrets on stdin), OAuth client credentials, states + history, notifications through a hook, `monitor_status` / `monitor_page` |
| `data/src/api.rs` | API modules (ADR 0060): endpoints, stored descriptions (`catalog/api-*.json`), every login kind (keys, basic/digest/NTLM/Negotiate, OAuth client / code + PKCE / device / OIDC, AWS SigV4, mTLS), curl calls through the module's tunnel, rate limit, answer cap, the control socket's `apiTools` / `api` / `apiFind` |
| `data/src/logs.rs` | Log modules (ADR 0062): log sources, sessions over the file sessions (connection's login, shared master), the editor's setup session per connection (detect / preview / Add Logs from Server, ADR 0068), probe → mode (full jq / reduced grep + gzip / minimal SFTP), runs with limits (transfer, time, rows), the catalog files `catalog/logs-*.json` |
| `data/src/log_live.rs` | Live views of logs in the Data tab (ADR 0062 addendum): one polling thread per view (`log_cmd::follow` / SFTP `read_from`), stops on Stop, Disconnect, error, transfer limit or a minute without a window asking |
| `data/src/mcp_data.rs` | MCP servers as Data tab sources (ADR 0036): `mcp:<connection>/<module>`, pages / structure / query / table list through the reviewed tools, tool calls of the tool browser |
| `cli/src/main.rs` / `cli/src/output.rs` | Headless CLI; its only stdout/stderr writer |
| `app/src/main.rs` | Tauri app: windows (hidden at start), tray, single instance, startup |
| `app/src/core.rs` | Central app state: engine, auth, data |
| `app/src/auth_setup.rs` / `app/src/dialogs.rs` | Askpass layer with dialog windows as presenter; the access request dialog of AI assistants (one per session, updated while open – ADR 0076) |
| `app/src/focus.rs` | Window focus around system prompts (Keychain, Touch ID): the focused window gets it back, nothing else changes |
| `app/src/tray.rs` | Tray / menu bar status item: icon state (`status`: failures, Monitor outages, a waiting unlock), panel window on left click (Linux / Windows ADR 0032 / 0064), right-click menu from one `model` – `native` (macOS + Windows), Linux `ksni`; unlock by a click on the icon (ADR 0071) |
| `app/src/hotkey.rs` | Global shortcut for the menu bar panel (ADR 0071, `tauri-plugin-global-shortcut`): parse `panel.hotkey` (Command/Ctrl/Alt required), register off the main thread |
| `app/src/instance.rs` | What a second start does (Windows, Linux): show the running app's window, the question when it does not answer, `--autostart` |
| `app/src/commands/mod.rs` | Tauri commands root: input validation, typed errors |
| `app/src/commands/connect.rs` + `connect/*.rs` | Connect tab, panel, tray actions; `overview`, `ai` (AI access of log / file sources as module rows, ADR 0066), `favorites` (members as modules, runs, windows – ADR 0074), `topology` (connection map), `personal` (ADR 0021), `browser`, `windows`, `known_hosts`, `diagnostics` ("Copy Diagnostics", no secrets) |
| `app/src/commands/servers/mod.rs` + `servers/*.rs` | Connections editor (`drafts`, `editor`: save, import review, export), SSH export (`export`, `ssh_export`), `remote_mcp` (AI Assistants → Sources → Remote Servers), `module_login` (Connections → an API / MCP module → Your settings → Login, Test Login), `certificates` (the Certificate / Own CA rows and pickers of module logins and Monitor checks, ADR 0070), `file_sources` (AI Assistants → Sources → File Sources, Clear All), `log_sources` (AI Assistants → Sources → Logs, Data Catalog → Logs, ADR 0062), `api` (AI Assistants → Sources → APIs, Data Catalog → APIs, ADR 0060), `mcp_log` (the Activity page: day, overview, undo – ADR 0087), `monitor` (Monitor page, ADR 0058), `reset` (Settings → General → Reset), `reviews` (Sources reviews waiting – sidebar badge, cached per source), `settings`, `secrets`, `requirements`, `pin_retries`, `ssh_import` (Import from ~/.ssh/config, ADR 0055), `merge` (duplicate hint, merge dialog, settings that follow a merge – ADR 0086), `versions` (Connections → Versions…: list, compare, restore – ADR 0082), `data_rules` (rules in the Data Catalog, waiting columns, GRANT text – ADR 0083) |
| `app/src/commands/data/mod.rs` + `data/*.rs` | Data tab (also Glossary / Data Catalog), Data windows: `tables`, `queries`, `catalogs`, `glossary`, `logins`, `export`, `cache`, `events`, `dto`, `validate`, `windows` (`TabStart` of a moved tab), `mcp_tools` (tool browser, roles), `recent` (earlier tool arguments, memory only – ADR 0075), `history` (query history, ADR 0079), `gaps` (unexplained words of the Glossary page, ADR 0084) |

Frontend (`rust/ui/src`): `views/` (MainView: sidebar `components/nav/Sidebar.vue` with the pages Work = Connect / Data /
Monitor, AI Assistants = Activity / Glossary / Data Catalog / Sources / Access, Setup = Connections / SSH Export /
Requirements, and the command palette `components/nav/CommandPalette.vue` + `lib/commands.ts` (⌘K / Ctrl+K) – ADR 0061; what it lists, ranking and Recent: `lib/paletteSearch.ts`; tables / saved queries by name: `lib/dataSearch.ts`, shared with the Data page's picker;
pages in a window of their own (`views/PageWindow.vue` around `components/nav/PageBody.vue`, route `#/page/<page>`, right click
on a sidebar item), drag sorting `lib/dragSort.ts` (pointer events, ↑/↓ on the handle);
Connect (ADR 0072): one state / menu implementation for rows, "Running now" and the details pane in
`lib/connectState.ts`, `connectMenus.ts`, `connectActions.ts` – every action must stay reachable without the pane;
favorites (ADR 0074): `lib/favorites.ts` (`favModules` = twin of Rust `modules_of`), `favoriteProgress.ts` (rows per module), `favoriteEdit.ts`,
`favoriteDrag.ts` (pointer drag onto tiles / the editor), `components/connect/Favorite*.vue`;
Glossary page: `views/mcp/GlossaryGaps.vue` + `stores/glossaryGaps.ts` + `lib/glossaryGaps.ts` (unexplained words, ADR 0084);
Data page (ADR 0075): `stores/dataTabs.ts` (tabs of a window; engine calls take the window id `browser.host`, never the tab's),
`components/data/DataView.vue` (strip + sidebars + bodies), `lib/toolJump.ts`;
Activity page (ADR 0087): `views/mcp/McpActivity.vue`, `components/activity/`, `lib/activityFilter.ts` (twin of `mcp_log::Filter`), `activityTasks.ts`, `activityReason.ts`, `ruleSuggestions.ts`;
PanelView with `lib/panelSearch.ts` and `lib/favoriteProgress.ts`, SettingsView with the tabs General / Logins & Keychain / Network & Mounts / Tools, SetupView (setup wizard),
BrowserView, DialogView), `components/<area>/`, `stores/` (Pinia), `lib/api.ts` + `lib/api-data.ts` (typed command
contract), `lib/mock*.ts` (browser mocks for `npm run dev`). Tests: `rust/ui/tests/unit` (pure `lib/`), `tests/ui` (pages against the mocks) – ADR 0081.

## Files the app writes
Paths per OS come from `molecp-platform::paths` (macOS first, Linux in brackets). Settings → General → Reset /
`molecp-cli --reset` (ADR 0039, `molecp_data::reset`) removes all of them – a new place must be added there too.
- Askpass and MCP control sockets `molecp-askpass-<uid>.sock`, `molecp-control-<uid>.sock` (0600) in `$TMPDIR`
  (`$XDG_RUNTIME_DIR`). `molecp-instance.sock` + `.lock` there (Linux;
  Windows: named pipe): the running app (ADR 0064 addendum 2026-12-24).
- App runtime folder (ADR 0041, `paths::app_runtime_dir`, 0700): macOS `~/Library/Caches/MoleCP/` (Linux
  `/run/user/<uid>/molecp/`, fallback `/tmp/molecp-<uid>/`): `connections.conf` (app-internal config, written before
  every ssh start), `cm-*` control sockets, `sqlite-cache/` (SQLite copies read on this computer – encrypted `*.bin`, or `*.db` + `*.meta` when the user switched the encryption off, ADR 0052), `mongosh-home/` (mongosh's private home: config without telemetry and logs – ADR 0054),
  terminal scripts (`*.command` / `*.sh`), short-lived `test-login.conf` /
  `test-login.batch` / `upload-<id>.batch`.
- Logs (ADR 0041, `paths::log_dir`, 0700, `EnginePaths::log_file`): macOS `~/Library/Logs/MoleCP/` (Linux
  `~/.local/state/molecp/log/`): `session-*.log`, `mount-*.log`, `tunnel-*.log` (all attempts appended,
  `=== Connect <time> ===`), `browse-*.log` (file browser's ssh), `upload-*.log`, `test-login*.log`, `shell-check-*.log` (shell check before a terminal opens). `~/.ssh/molecp/`
  of builds before 2026-11-29 is removed once at launch (`Engine::clean_former_dir`).
- `molecp-drag/` in `paths::temp_work_dir` (the temp folder; Linux: the app runtime folder – `/tmp` is shared) – files dragged from the file browser (cleared when the first browser opens and at
  quit); downloads write `.<name>.molecp-download` next to the target until complete.
- `~/.ssh/conf.d/generated-servers.conf` (Servers → SSH Export, optional) + `Include ~/.ssh/conf.d/*.conf` in `~/.ssh/config`.
- Data folder `~/Library/Application Support/MoleCP/` (`~/.local/share/molecp/`): `connections.yaml` (0600, the app's
  only connections store – no external file, data in/out by import/export, ADR 0033), `connection-versions/` (0700, the newest 20 states of connections.yaml before each change, 0600 – ADR 0082; Clear Cache keeps them), `glossary.yaml` (or the file
  chosen in AI Assistants → Glossary; further glossary files the user added stay where they are – `glossaryExtraPaths`, ADR 0044), `catalog/<server>.json` (0600, folder 0700; further databases of a server
  `catalog/<server>@<forward>.json` – ADR 0031) – MCP data catalog; `catalog/mcp-<connection id>@<module>.json` – tools
  of a remote MCP server (ADR 0034); `catalog/api-<connection id>@<module>.json` – the stored description of an API module (ADR 0060); `catalog/logs-<connection id>@<module>.json` – the structure of a log module (fields, kinds, files, mode – never values, ADR 0062; rebuilt on the next access);
  `catalog/filecat-<source>.json` – file catalog of a file source (paths, sizes, times,
  SHA-256, AI summaries – never content, ADR 0037). SCP reads go through `molecp-files-<pid>/` next to `molecp-drag/`
  (removed at quit); AI file sessions log to `<log folder>/files-<server>.log`. MCP activity log (opt-in, ADR 0040):
  `<log folder>/mcp-YYYY-MM-DD.jsonl` (0600, one line per finished tool call, ≤ 20 MB per day, deleted after
  `mcpLogDays`; the ssh log janitor leaves `*.jsonl` alone).
- `data-rules/<connection>%2f<module>.json` in the data folder (0600, folder 0700, ADR 0083): tables and columns the user confirmed last, PostgreSQL one
  file per database (`…#<database>.json`) – names only. Clear Cache keeps them: without them a disappeared column goes unnoticed.
- `query-history.json` in the data folder (0600, ADR 0079): statements run in the Query tab per database – never rows or
  error texts; removed when the setting is switched off.
- `glossary-gaps.json` in the data folder (0600, ADR 0084, only while switched on): search texts of AI assistants with words no glossary
  term explains, tables read next, ignored words – never answers, SQL or rows; removed when the setting is switched off.
- `monitors.yaml` in the data folder (0600, ADR 0058): Monitor checks and their folders – never login values (those are `monitor <id>`
  entries in `secrets.bin`; certificate / CA choice per check in `settings.json` → `monitorChecks`, ADR 0070); page texts, history and OAuth tokens stay in memory.
- Settings `settings.json` in the data folder (`~/.config/molecp/`): selection, port/mount/user overrides, favorites,
  extra groups (`extraCategories`), ignored Requirements (`ignoredRequirements`: tool ids without the Attention warning), update check (`updateCheck` default on – ADR 0057; What's new window `updatePopup` default on, `updateShown` = the
  version it was shown for), Monitor (`monitorEnabled` default off, `monitorMcp` default on – ADR 0058), changes proposed by AI assistants (`aiChanges { connections, monitor, glossary }`, all default off – ADR 0065), menu bar panel (`panel { recent 3, copyButton, lockKey, aiRunning, networkBanner, statusIcon, hotkey }` – ADR 0071), recent connections (`recentConnections`, written by the app only), `appearance` (`system` default / `light` / `dark` – `data-theme` on every window,
  `lib/theme.ts`), remote MCP review, write access and Data tab roles (`mcpRemote` – ADR 0034, 0075), AI file access
  (`fileCatalogMaxAgeHours` default 24, `fileReadMaxMb` default 10 (1–100), `fileSummaries` absent = ask once – ADR 0037;
  modules may override all three), MCP
  how often AI assistants ask (`aiAskMode` once / task / close, default once) and connections blocked for them (`aiBlocked`, connection id → unix time – ADR 0076), duplicates the user accepted (`intendedDuplicates`, pairs of connection ids – ADR 0086), own data rules (`dataRules`, `<connection>/<module>` → entries – ADR 0083),
  activity log (`mcpLogEnabled` default off, `mcpLogDays` default 1 = today only, choices 1/3/7/14/30 – ADR 0040 addendum 2026-12-03), parallel MCP calls (`mcpParallel { enabled, overall 4, perServer 2, maxCalls 16, waitSeconds 60 }` – ADR 0068), your settings of files / mount modules
  (`fileModuleSettings`: identity, path, AI access – ADR 0048), SQLite copies cached without encryption (`sqliteCachePlain`, source ids – ADR 0052), log modules (`logMaxTransferMb` 200, `logMaxSeconds` 300, `logMaxRows` 200, `logMaxAnswerKb` 256, `logMaxGridRows` 50000 – ADR 0062; a module's `max-*` keys override the first three), API modules (`apiModules`: write
  access, operation review, client certificate (file, Keychain or Windows store) / key / own CA per module – ADR 0060, 0070), SSH identities (`sshIdentities`, `defaultIdentity`, `identityAssignments` – ADR 0030; empty =
  ssh's own user name and default keys), database logins (`databaseLogins`,
  `databaseLoginAssignments` keyed by database source id – ADR 0031; passwords only in the secret store), UI state under `ui` (`dataTabs` = the main window's Data tabs and `dataToolJumps`, names only – ADR 0075, `paletteRecent` = entries used last in the command palette, ids only, `dataQueries`, `dataHiddenColumns`, `dataExportOptions`, `dataFilterHistory`, `mainTab`,
  …); `menuBarEnabled` and `launchAtLogin` default **on**, `showWindowAtLaunch` default off; `queryHistory` (default on), `queryHistoryDays` (default 30, 1–365 – ADR 0079);
  `glossaryGaps` (default **off**), `glossaryGapDays` (default 30, 1–365 – ADR 0084);
  `launchAtLoginApplied` – the login item was written once (first start or toggle), after that only the toggle
  changes it.
  Two server selections: `connectServers` (Connect tab + menu bar, ticked in Connections; single modules
  switched off in `disabledModules` – ADR 0053) and `selectedServers` (SSH export). Device settings of a connection are edited in Connections (section
  "Personal settings", applied immediately, never in connections.yaml or exports) – ADR 0021, 0033.
- Hooks of the coding agents (ADR 0076, table `molecp_data::task_hooks::Agent`) – only with the setup of the client (click or copied
  command, `molecp-cli --agent-hook <agent> add|remove`) and Reset; our own entries only, a backup of the former content is kept:
  `~/.claude/settings.json`, `~/.codex/hooks.json`, `~/.copilot/hooks/molecp.json` (own file; VS Code + Copilot CLI), `~/.cursor/hooks.json`,
  `~/.gemini/config/hooks.json` (Antigravity), `~/.gemini/settings.json` (Gemini CLI), `~/.codeium/windsurf/hooks.json`,
  `~/.config/opencode/plugins/molecp.js` (own file).
- "Open at login": `~/Library/LaunchAgents/local.molecp.autostart.plist` (`~/.config/autostart/`).
- Linux AppImage only: `~/.local/share/applications/molecp.desktop` (shown in the start menu, marker
  `X-MoleCP-AppImage=true` – a foreign file of that name is left alone) and `~/.local/share/icons/hicolor/256x256/apps/molecp.png`, rewritten
  when the AppImage moved (`molecp_platform::desktop`).
- Saved secrets (ADR 0043): `secrets.bin` in the data folder (0600, JSON of passphrases/PINs/passwords sealed with
  XChaCha20-Poly1305 – never plain on disk); its master key in the secret store: macOS Keychain generic password
  service "MoleCP" / account "master-key", Linux Secret Service attributes `application=molecp`, `account=master-key`
  (a copy in the user's password manager is only a backup – the app never runs one, ADR 0043 addendum). The former single item (account
  "secrets") is migrated into the file and removed on the first read. With an unlock password (ADR 0059) the file is
  version 2 and holds the key wrapped by the password; in "password only" the store has no `master-key` item.

## Real connection files
Real `connections.yaml` / `glossary.yaml` files are user data, not app code: they stay outside the repo, and nothing is
copied from them into it – examples, fixtures and test data use neutral names (`50-user-files-and-release.md`). Ask for
the source of a hostname before adding or correcting one, and only add servers the user asked for.
