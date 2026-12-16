# 0052 ClickHouse as a database engine; SQLite prepared
**Status:** accepted (2026-12-01/02) – extends 0027, 0031
**Context:** The user asked for more database types (translated: "MariaDB, SQLite, ClickHouse"), working in the Data
tab and for AI assistants, with Docker containers to test against. MariaDB: ADR 0051.
**Decision – ClickHouse:**
- `engine: clickhouse` – a database module like the others: a tunnel to the native protocol (`127.0.0.1:9000` target
  by default), the client on this computer (`clickhouse-client`, or the single `clickhouse` binary with `client` as
  first argument; `clickhousePath` in settings).
- Read-only: the server enforces it – `--readonly=2` (no writes, settings stay changeable; `1` would refuse the row
  limit MoleCP sets) – plus `molecp_sql::read_only` as second line: backticks/`#` comments like MySQL, `INTO OUTFILE`
  refused (any `INTO`), and `$` outside strings refused: a heredoc (`$$'$$`) is text the scanner would read as code,
  so a quote inside could hide a second statement from it.
- Password only in `CLICKHOUSE_PASSWORD`; every other `CLICKHOUSE*` variable of the user is removed.
- Output `TabSeparatedWithNames` with NULL printed as `NULL` – the MySQL batch parsers read it (Data grid, MCP,
  catalog). Row limit: `max_result_rows` + `result_overflow_mode=break`; `max_execution_time=110`.
- Catalog from `system.columns` / `system.tables` (system databases left out), structure from `system.columns`
  (primary key = sorting key prefix, no foreign keys). TLS `require`/`verify` = `--secure` without the certificate
  check – the client only sees `127.0.0.1` (like the MySQL clients).
- Table functions (`file()`, `url()`, `remote()`) are governed by the server's grants – recommend a read-only user.
- Test: `testenv` service `db-clickhouse` (module `clickhouse` on `dev-postgres-key`), `crates/data/tests/clickhouse_e2e.rs`.
**Decision – SQLite:** `engine: sqlite`, the file as `target` (`/…` or `~/…`), `process: server | local`,
`cache-hours` (default 24, ≤ 720). The module is a database "forward" that never gets a port (no tunnel, also not
through a port override – `View::forward_port`); `DatabaseSource::sqlite` carries the file. It reads through the app's
file sessions (`RemoteFiles::open/stat/read/run`, `TunnelInfo::files`): `~/` resolved against the login folder;
`db::source_state` counts it as connected; MCP `connect_server` asks like a tunnel outside the MCP scope. Settings →
Connections has "Test" (`database_test`). The cached copy is valid while size + modification time (seconds, what
SFTP / `find` report) are unchanged – a change within the same second with the same size is not noticed; a database in
WAL mode may have recent data only in `-wal` (not copied) – read such files on the server.
- Processing chosen per module: on the server (recommended – `ssh <alias> sqlite3 -readonly -safe <quoted path>` over
  the session master, the statement on stdin; needs sqlite3 ≥ 3.37 there) or on this computer (the file copied over
  SFTP into the private temp folder, read with the local `sqlite3`). Local files: a database module with
  `engine: sqlite` in a connection without host (like `folder`).
- Read-only: the file opened read-only (`-readonly`), `-safe` (no `.shell` / `.output` / `ATTACH` …), and the check:
  no `PRAGMA`, no line starting with `.`, no `[…]` identifiers (scanner/server mismatch), single statement.
- A "Test" button: sqlite3 present (version), file readable, tables found – each failure names the next step.
- Cache of a copy processed on this computer (user, 2026-12-01, translated): hours as an integer field, default 24.
  Encrypted at rest (XChaCha20-Poly1305, `molecp_data::sqlite::SqliteCache`, key in the secret store account
  "sqlite cache key"); invalid when the remote file's size / modification time changed or the hours passed.
- Reading a copy: decrypted into `molecp_platform::memfile::MemFile` and handed to sqlite3 as stdin with
  `-deserialize` – Linux: a memfd, never on a disk (a `/proc/<pid>/fd` path cannot be opened by sqlite3, it resolves
  the link to `/memfd:… (deleted)`; stdin avoids inheriting a descriptor into other children). macOS has no memfd:
  a 0600 file in the private temp folder for the query – the module editor says so when the copy is processed locally
  on macOS (user accepted that with a visible hint). Writes into the deserialized copy only change sqlite3's memory.
- Local files: changes are detected automatically (modification time / size before a query and by a file watch for
  the catalog) – user's wish.
- **Files on this computer**: a database module with `engine: sqlite` in a connection without host (like `folder`; no
  `process` / `cache-hours`). `ConnectionsFile::local_databases` projects such connections into
  `Catalog::local_databases` – a list beside `servers`, so they never reach an ssh config, Connect, tunnels or exports;
  only the database paths look at both (`Catalog::database_servers`: Data tab, MCP, catalog, Test). Read in place with
  the local `sqlite3 -readonly -safe` (always the current content). In the MCP scope like a local folder.
- **Changes noticed automatically** (user's wish): `CatalogUpdater::update_local_files` – whenever the Data tab lists its
  sources – collects a local file's catalog when it is missing or the file changed after it (modification time).
  A SQLite file on a server gets its catalog through Reload / `refresh_catalog` (no automatic ssh login).

**Addendum 2026-12-03 – a SQLite file on a server is read when it is opened** (user, translated: "I would like the
files to be read automatically"): a SQLite module has no tunnel, so every "can it be read now?" check goes through
`molecp_data::db::source_state` (always connected). The Data tab's server list, its status events, the catalog
collection behind Reload / opening a source and the MCP tab's list asked the tunnel directly – the file showed as
disconnected, "Connect" did nothing and Reload never started. Opening the source in the Data tab now reads a missing
table list (a user action – the ssh login over the session master may ask for a PIN/passphrase); the automatic
updater on connect still does not log in for it. The Connect tab shows "No tunnel" instead of port and Connect.

**Addendum 2026-12-03 – fresh copies, progress, encryption switchable** (user, translated: "a way to fetch the data
fresh … the Reload button should always fetch fresh data … a hint and a progress bar"; "disable the encryption,
default on, with an info button on pros and cons"):
- Reload in the Data tab drops the cached copy first (`data_sqlite_refresh` → `SqliteCache::remove`) and then reads the
  table list; the open table is read again afterwards. An error of such a source offers "Fetch fresh copy".
- Downloads report their progress (`molecp_data::sqlite::download`, bytes / size from `stat`); the Data tab polls
  `data_sqlite_cache` while it reads (400 ms) – no event per chunk.
- Encryption off is a **device setting** (`sqliteCachePlain`, source ids, Your settings of the module), never a
  connections.yaml key: a shared file must not switch a protection off on the colleagues' computers. Off = the copy
  is a plain 0600 `<source>.db` + `<source>.meta` (state, time) in the cache folder, opened by sqlite3 in place
  (`-readonly`) – no decryption of the whole file per query and no keychain key. Switching either way removes the
  current copy; storing one form removes the other.
- Not done: reading an old copy while the server is unreachable – its unchanged state cannot be checked then.


## Addendum 2026-12-14 – ClickHouse over HTTP (`protocol: http`)
`clickhouse-client` has no official Windows build (ADR 0064), and the user wants every module there. A ClickHouse
database module may say `protocol: http` (default `native`): the Data tab and MCP then talk to the server's HTTP
interface (usually `host:8123`, through the module's tunnel like every database) with the system curl – on every OS,
not a Windows special case, so it is tested with the same `testenv` server (`clickhouse-http` module).
- The request is a curl config on stdin (`-q -sS --fail-with-body -K -`): URL, login headers `X-ClickHouse-User` /
  `X-ClickHouse-Key` and the statement as body – the password never reaches argv.
- The URL carries the native client's settings (`molecp_sql::client::clickhouse_http_url`): `readonly=2` (the server
  refuses writes and DDL but allows the settings below), `max_result_rows` + `result_overflow_mode=break`,
  `max_execution_time`, `wait_end_of_query=1` (an error after the first rows is a failed request, not a cut table),
  `default_format=TabSeparatedWithNames` + `format_tsv_null_representation=NULL` – the existing tabular parser reads
  it. `molecp_sql::read_only::check` stays the second line, unchanged.
- `tls` other than `prefer` = `https` with `insecure` (the certificate names the server, not `127.0.0.1` – the same
  trade-off as the native client's `--accept-invalid-certificate`).
- `protocol: http` is refused for other engines and for a socket target (`Connection::problem`, self-test
  `clickhouse http`). Requirements lists curl for such a module instead of `clickhouse`.

## Addendum 2026-12-15 – `process: auto` is the default (server first, copy as fallback)
The user (translated): "for logs we check whether jq is installed on the server and use it first – could SQLite check
whether sqlite3 can run on the server, and use the current copy only as fallback? … that should be the default".
- `process: auto | server | local`; no `process` = `auto` (`SqliteProcess::Auto`). Files written before meant
  `server` by omission – they are read the same way as long as the server has sqlite3 ≥ 3.37, else they now fall back
  to the copy instead of an error (accepted by the user). `server` / `local` are explicit choices and are written;
  `auto` is never written. A connection without host still takes no `process`.
- The probe (`molecp_sql::sqlite::PROBE`, a fixed `sh -c` script quoted by `remote_cmd::quote`): `sqlite3 -version`
  when `command -v` finds it, plus a last line only a shell prints (an SFTP-only account answers nothing – copy).
  Usable = a shell ran it and the version is ≥ 3.37 (`ServerProbe::usable`, self-test `sqlite: auto …`).
- Decided once per app run and source (`molecp_data::sqlite::auto_choice`), not per query like the log probe: a probe
  costs an ssh round trip, a Data tab page is many queries. Re-checked by **Test** in Connections
  (`forget_choice`) and when a server read fails because sqlite3 is missing / too old. A probe that could not run
  chooses the copy for that read only, unremembered.
- The fallback says why (Test: "chosen automatically, no sqlite3 on the server"); errors name both ways (install
  sqlite3 on the server, or locally for the copy); a file over the copy limit names the server install as the way out.
- Where the copy matters (Requirements' local sqlite3, the Data tab's cache / download state) `auto` counts once its
  probe chose the copy (`sqlite::reads_copy`); the cache settings (Your settings, Settings → Tools) are offered for
  `auto` from the start. The cache key is made only when a copy may be read.
- Known limit, unchanged: a copy misses a database's `-wal` file – with `auto` that happens only on servers without
  a usable sqlite3; install it there to read WAL databases current.

## Addendum 2026-12-16 – a copy only when the login runs no commands; untrusted schema

Security audit of `process: auto` (supersedes "A probe that could not run chooses the copy for that read only"):
- A failed probe chooses the copy only when the server refused to run a command for this login – an SFTP-only account
  or a `nologin` shell (`molecp_ssh::ssh_output::shell_refused`, the same rule log modules use for their SFTP-only mode;
  remembered like any probe outcome). Any other failure (network, timeout, a dropped master) is shown as "Could not
  check sqlite3 on the server" and nothing is copied: a short network error had copied the whole database file to this
  computer – also for an AI assistant's query. A login whose shell is `/bin/false` (exit 1 without a message) is no
  recognized refusal: choose `process: local` there.
- With `auto` the server decides, by its probe answer, whether its file is opened on this computer – a server someone
  else controls can make that happen. Every sqlite3 run therefore starts with `PRAGMA trusted_schema=OFF` (views and
  triggers of the file may call only functions marked harmless – SQLite's advice for untrusted files) on top of
  `-readonly -safe`. `.dbconfig defensive on` was left out: it prints its state into the result and adds little to
  `-readonly`. Not covered: a crafted file that hits a memory bug in the local sqlite3 – keep sqlite3 updated.
  A copy on stdin (`-deserialize /dev/stdin`) gets the PRAGMA as an SQL argument after the file, never as `-cmd`:
  as a `-cmd` macOS' sqlite3 printed nothing and exited 0 – every query of a copy came back empty (macOS CI,
  2026-12-16; Linux read it fine). `-cmd` carries dot commands only (`sqlite::stdin_copy_arguments`).
