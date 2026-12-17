# 0062 Log modules: any server log evaluated on the server, for AI assistants, the Data tab and the Data Catalog
**Status:** accepted (2026-12-12, with the user) – plan `2026-12-log-modules.md`, mockup
`../plan/mockups/log-modules.html`. Extends 0033 (modules), 0037 (file sessions, remote command quoting, file
catalog), 0027 / 0036 (Data tab sources), 0040 (MCP log), 0042 (glossary scopes), 0046 (untrusted input), 0055 (read
the setup only on request).

**Context:** The user wants to check remote logs through MCP – web server access logs, database audit logs and the
like – "ideally without pulling the whole log file to the PC: evaluated directly on the server, only the matching
data transferred", and to evaluate them in the Data tab as well (user, 2026-12-12, translated). nginx and MySQL are
the first test cases, but the tool must be **universal** – "not cut to one company or purpose". Filtering and sorting
are enough in the Data tab, plus aggregation; some questions need a complete evaluation, e.g. "which IP sees a 404
page most often?" (attacks on a server). Follow-ups (translated): JSON in general instead of a parser per service;
jq preferred, POSIX tools only in an emergency, SFTP as a further fallback; templates with escaped parameters;
limits configurable globally and per module; IP masking only as an option for the AI; the log keys in the Data
Catalog so the assistant knows where to find what; Docker test containers; binary logs not needed.
File sources (ADR 0037) can already read a log file, but only whole files or byte windows: no time window, no fields,
no counting, and a 2 GB log is far over the read limit.

**Decision:**
- **One module per log, `type: logs`** (ADR 0033), on a connection with an SSH login or next to its database module:
  ```yaml
  - type: logs
    name: web-access            # unique per connection like every module
    format: json                # json | logfmt | csv | pattern | text | table
    path: /var/log/web/access.json
    rotated: yes                # also access.json.1, access.json.2.gz … in the same folder (default yes)
    time-field: time            # optional – detected otherwise
    ai: named                   # auto | named | off – default named (logs hold personal data)
    mask-ips: yes               # optional: AI answers get masked addresses (default no)
    max-transfer: 500           # optional overrides of the global limits (MB, seconds, rows)
    max-time: 600
  - type: logs
    name: error
    format: pattern
    pattern: '{time:%Y/%m/%d %H:%M:%S} [{level}] {pid}#{tid}: {message}'
    path: /var/log/web/error.log
  - type: logs
    name: slow-queries
    format: table
    database: main              # a database module of this connection – read with SQL, read-only
    table: mysql.slow_log
    time-field: start_time
  ```
  `path` is absolute, a single line, no `..`; `database` names a database module of the same connection; `table` is
  a qualified name checked like the Data tab's `TableRef`.
- **Generic formats, no service built in.** Formats describe *how* a line is written, never *which* product wrote it:
  - `json` – one object per line (JSON Lines); every key is a field, nested keys joined with `.` (`login.user`),
    types from the values. The main format: most services can log JSON.
  - `logfmt` – `key=value key2="quoted value"` lines.
  - `csv` – a delimiter (`,` `;` tab `|`), columns from `columns:` or a header line, quotes per RFC 4180.
  - `pattern` – literal text with `{field}` placeholders and an optional time layout (`{time:%d/%b/%Y:%H:%M:%S %z}`),
    matched left to right by the literals (no regular expressions); `{field:quoted}` reads a `"…"` value with
    escapes. Covers line formats like the Common / Combined Log Format, error logs, syslog-style lines and most
    application logs.
  - `text` – plain lines; time detected at the line start, search by text only (no fields beyond `time`, `line`).
  - `table` – any table or view of a database module (MySQL, MariaDB, PostgreSQL, ClickHouse, SQLite …): columns are
    the fields, `time-field` the time column; SQL built by MoleCP, filtering and grouping on the database server.
  **Presets** in the editor and in detection only fill these settings ("Combined Log Format", "nginx error log",
  "MySQL slow log table", "MariaDB audit CSV", "PostgreSQL csvlog", "syslog RFC 3164", "JSON (any)" …); the
  connections file stores the generic values (`format`, `pattern`, `columns`), so a team file is self-describing and
  a new product needs no app change. A preset list is data in the app, extended freely.
- **Time** from `time-field` or the first of `time`, `timestamp`, `@timestamp`, `ts`, `date`, `datetime`, `logged`,
  `event_time`, `start_time`; values in RFC 3339 / ISO 8601, `YYYY-MM-DD HH:MM:SS`, `YYYY/MM/DD HH:MM:SS`,
  `DD/Mon/YYYY:HH:MM:SS ±zzzz`, RFC 3164 (`Mon DD HH:MM:SS`, year from the file's mtime), Unix seconds / ms / µs. Lines
  that do not parse are counted as "unparsed" and shown raw, never dropped silently.
- **Three server modes, chosen per access by a probe** (`command -v jq`, `jq --version`, `command -v timeout`; shown
  on the module, e.g. "jq 1.7 – full"):
  1. **jq ≥ 1.6 (full, preferred):** filter, time window, projection and aggregation on the server; only result
     rows or counters travel. Formats `json`, `pattern` (one fixed jq program walks the literals with `index` /
     string slicing, the literals come in as `--argjson`), `logfmt` and `csv` (fixed programs, quotes handled
     without regex).
  2. **No jq (reduced, emergency):** POSIX tools only – `grep -F` prefilter (a superset of the wanted lines), output
     through `gzip -1 -c`, exact filter and aggregation locally while the stream passes. Same answers, more transfer;
     a complete evaluation stops at the transfer limit and says so. The UI suggests installing jq.
  3. **SFTP-only login (minimal fallback, needed – user 2026-12-12):** no remote commands – newest lines and byte
     windows through the own SFTP client (binary search on the time stamps of a time-sorted log), filtering locally
     within what was read; no complete evaluation.
  `table` runs as SQL in every mode. jq is never needed on this computer; MoleCP installs nothing on a server.
- **Templates, never built command or program text** (security, ADR 0046):
  - Every operation is one fixed POSIX script run as `sh -c '<fixed script>' molecp-log <arg>…`; values (paths,
    search strings, numbers) are **positional parameters**, never part of the script text. Each word that reaches
    the remote login shell goes through `molecp_ssh::remote_cmd::quote` (single quotes, control characters refused) –
    the one quoting rule; `--` before every path; `LC_ALL=C`; `nice`; `timeout` when present. File lists come from
    `find <dir> -maxdepth 1 -name <pattern>` – the remote shell never expands a glob from the connection file.
  - jq programs are fixed templates in the app, one per operation and format. Values reach them only as `--arg` /
    `--argjson` variables (jq's parameter binding – a value never becomes jq code); field names travel as path
    arrays (`getpath`), operators are an enum mapped to fixed branches. jq runs with `-n -c -M -R` (raw lines,
    `try fromjson` – a broken line is counted, not fatal) and `HOME` pointing nowhere (jq sources `~/.jq`
    automatically); no `-L`, no `include` / `import` / `$ENV` / `env` / `input_filename` / `test` / `match` in any
    template; aggregation streams with `reduce inputs` (never `-s`), the group count is capped in the program, the
    output capped with `head -c`.
  - No `awk`, `sed`, `perl` or other interpreters with program text (an awk script can call `system()`), no `sudo`,
    no free regular expressions. The AI and the UI send structured conditions (field, operator enum, value) – never
    grep patterns, jq code or SQL. A `pattern` from a connections file is parsed into literals + field names and
    validated (length, field name characters) before it reaches any template.
  - Server output is untrusted: size caps (line 16 KB, answer caps), control characters escaped, invalid UTF-8
    replaced, answers handed to AI assistants marked as data – log lines are written by anyone who sends a request
    (prompt injection in user agents, URLs, queries). A value from a log never becomes part of a command.
  - `table`: statements built with `molecp_sql::quote`, `ReadOnlySQL` as the second line, read-only transaction
    (ADR 0027).
  Shell templates live in `molecp_ssh::remote_cmd`, jq templates in `molecp-logs`, both with self-test cases for
  hostile values (quotes, `$(…)`, backticks, newlines, `--`-prefixed values, field names like `$ENV`).
- **Limits are settings** (AI Assistants → Access → Logs), each overridable per module like `max-file-size`
  (ADR 0037): transfer per run (`logMaxTransferMb`, default 200 MB compressed; module `max-transfer`), time per run
  (`logMaxSeconds`, default 300; `max-time`), rows per AI answer (`logMaxRows`, default 200; `max-rows`), answer size
  for AI (`logMaxAnswerKb`, default 256), rows loaded into the Data tab (`logMaxGridRows`, default 50 000). Every
  reached limit is named in the answer – a cut-off result is never presented as complete.
- **Complete evaluation** ("group by field(s), count / distinct / sum / avg / min / max, top N" over the whole time
  window): with jq on the server; without jq as a local streaming aggregation of the prefiltered stream (only
  counters kept, ≤ 100 000 groups, the rest "other"). Example "top IPs with 404 in the last 24 h": files by mtime →
  jq keeps `status == 404` in the window, counts by the client address field → ≤ N pairs travel. The answer names
  mode and scan (files, lines, matched, unparsed, limits reached).
- **Data Catalog: the structure, never the content.** On every access (and by "Refresh") MoleCP samples the newest
  lines and stores `catalog/logs-<connection id>@<module>.json` (0600, like file catalogs): format and mode (jq
  version), fields with type, share of lines that have them, which is the time field, the files (names, sizes,
  mtimes, first/last time stamp) and the time of the sample. **No values, no lines.** Field names are capped (≤ 500
  per log); siblings that look like data rather than names (many keys of one parent, numbers, UUIDs, addresses – the
  personal-data check of ADR 0037 summaries) are folded into one `parent.*` entry. `list_log_sources` and
  `find_data` answer from it **without access** (like file sources), so an assistant learns "`shop-web+access` has
  `status`, `remote_addr`, `request_time`, 3 days" before it asks for access. The glossary describes fields with the
  existing `scope: connection/module` + `columns` (ADR 0042). The Data Catalog page lists logs next to databases,
  APIs and file sources; "Clear" per source; Reset already covers the catalog folder.
- **Access like file sources:** nothing is read before access – the user's click or the assistant's `access_logs`
  after an approval dialog ("Allow log access to <connection>+<module>?"); status dot and "End access"; network
  change, key removal, lock and quit end it. Scope (ADR 0025): only modules of Connect connections, `ai` respected.
- **MCP tools:** `list_log_sources` (from the catalog: modules, formats, fields, mode, files, time range),
  `access_logs`, `search_logs` (source, time window, conditions `field op value` with `=`, `!=`, `contains`,
  `prefix`, `<`, `>`, `in`, IP/CIDR; fields to return), `aggregate_logs` (conditions + group by + metric + top N),
  `tail_log` (newest n lines, parsed). Every call goes into the MCP activity log (requests, mode and scan counts,
  never lines).
- **Personal data:** logs hold addresses, user names, e-mail addresses in URLs and whole queries. Default
  `ai: named`, approval per access, `mask-ips` (module option, **AI answers only** – user 2026-12-12; the Data tab and
  exports show the real values to the user, who reads them anyway), server instructions ask the assistant to report
  aggregates instead of copying lines. No log line or value is stored on disk.
- **Data tab source `log:<connection>/<module>`** (like `mcp:` sources, ADR 0036): grid of the fields with time
  window, field filters, local sort on the loaded rows, export (`molecp_sql::export`), and a "Group by" view that runs
  the complete evaluation – the 404/IP question is two clicks.
- **Detection on request (ADR 0055):** "Detect Logs…" says what it reads, then looks at well-known places the login
  can read (`find` in `/var/log` to depth 2, the web server configuration files it can read for `access_log` /
  `error_log` / `log_format` / `CustomLog` / `ErrorLog`, a database module's log variables) and proposes modules with
  a preset each – nothing is added without the user's OK. The well-known places are a list in the app, not code per
  product.
- **Permissions:** MoleCP reads with the login's rights. Unreadable files show "Permission denied – the login needs
  read access (e.g. group adm)"; no `sudo`.
- **Pure logic in a new crate `molecp-logs`** (no I/O, no new dependency): formats + pattern parser, presets, time
  parsing, field model + sampling + folding, conditions + exact filter, prefilter strings, jq templates + arguments,
  file choice by mtime, streaming aggregation, IP masking, catalog model, MCP tool texts. Runner in
  `molecp_data::logs`. Local decompression with `flate2` if it is in the runtime build, else the system `gzip -dc`.
- **Test environment (`testenv/`):** a seeded generator writes synthetic logs (192.0.2.0/24, 198.51.100.0/24,
  `example.com` paths, a web shop and a background-job application as invented sources) in every format – JSON,
  logfmt, CSV, Combined, an error-log pattern, syslog lines – plus rotation and broken / hostile lines, and an
  `expected.json` with exact answers. Containers: `logs-jq` (jq), `logs-nojq` (BusyBox, no jq), `sftp-only` (a copy –
  minimal mode); `db-mysql` with log tables, `db-postgres` with a log table / csvlog, `db-mariadb-audit` with
  `server_audit`. The end-to-end test compares every question in every mode with `expected.json`.

**Consequences:**
- With jq a complete evaluation of a large log costs CPU on the server and almost no transfer; without jq the same
  question transfers the prefiltered lines – the limits make that visible instead of slow and silent.
- An evaluation is always a deliberate click or tool call, never automatic or scheduled.
- New products need a preset at most (data), usually nothing: JSON logs and `pattern` cover them.
- jq is a requirement on the *server* that MoleCP cannot check before access: the probe result is shown per module
  and stored in the catalog; Requirements (local tools) stays unchanged. jq 1.5 counts as "no jq".
- The catalog holds field names of logs: dynamic keys could carry data – folding and the personal-data check reduce
  that, the user can clear a log's catalog at any time.

**Rejected:**
- Reading logs through file sources (ADR 0037) only: whole files to the PC, no fields, no counting.
- A parser per product (nginx, MySQL, …) and a compiler for nginx `log_format` strings: generic formats + presets
  keep the tool universal (user, 2026-12-12).
- `awk` / `perl` one-liners: interpreters – a value placed into program text could run commands. jq has no command
  execution and binds values as variables.
- POSIX tools as the main path: the user prefers jq; grep can only prefilter.
- A log agent on the server (Vector, Promtail, an own binary): something to install and run on every server.
- Free regular expressions (`grep -E`, jq `test`, regex in `pattern`): backreferences can be very slow on large
  files, jq's regex support depends on the build; literals + structured conditions cover the use cases.
- Loading rows into a local SQLite for SQL over logs: filtering, sorting and grouping are enough (user, 2026-12-12).
- Masking in the Data tab / exports: the user sees the logs anyway; masking protects what reaches the AI
  (user, 2026-12-12).
- Binary logs (user, 2026-12-12: not needed for now).

## Addendum 2026-12-13: live view in the Data tab

**Context:** The user wants to watch access / error logs as they are written (translated: "Can the logs be streamed
in the Data browser, e.g. to watch the access / error logs?").

**Decision:**
- A third view **Live** of a log in the Data tab follows the end of the current file. The app **polls**: every 1–30 s
  (default 2) one fixed script (`log_cmd::follow`: `ls -iLn` for inode + size, then `tail -c +<offset> | head -c
  <max>`) over the Data tab's session; an SFTP-only login uses `stat` + `read_from`. Where to read is pure logic
  (`molecp_logs::live::step`): a new inode or a smaller file = rotated → read the new file from its start; more than
  4 MB written between two reads → only the newest 4 MB, the rest named as "skipped". The first read shows the last
  64 KB.
- `molecp_logs::live::LiveFeed` cuts the bytes into whole lines (an unfinished line waits, at most 256 KB per line),
  filters with the conditions and text of the pane (no time window), and keeps the newest 5000 rows with a sequence
  number; a line the format cannot read is shown as text while no field condition is set.
- The window asks for the new rows about once a second while it is visible (`log_live_poll` with the last sequence
  number) – no event stream. The reading thread (`molecp_data::log_live`) ends on Stop, Disconnect, an error, the
  module's transfer limit, or when no window asked for a minute.
- Live is a Data tab feature only: AI assistants keep `tail_log` (request / answer); masking does not apply (Data tab).

**Rejected:**
- A long-running `tail -F` streamed to the app: a process on the server that outlives a closed window, stops only on
  the next line, and needs an own path for SFTP-only logins. Polling ends by itself and works the same everywhere.
- Engine events per line to the UI: CPU and event floods (`25-rust.md`); the window pulls in batches instead.
- `inotify` / `tail -f` on the server: not on every system, BusyBox differences – a short request every few seconds
  costs one mux session.

## Addendum 2026-12-15: wildcards in the file name

**Context:** The user wants one module for several logs of the same format (translated: "Could we use wildcards, e.g.
`/var/log/nginx/*.access.log`? I don't insist on `*` – any fitting character will do.").

**Decision:**
- A module's `path` may hold `*` (any characters) and `?` (one character) **in the file name only**
  (`log_format::path_problem`). Folders never hold one, `[` is refused (no character classes), and a name of wildcards
  only (`/var/log/*`) is refused – it would take binary files like `wtmp`. `*` / `?` were chosen because they are what
  `find -name` and every shell already mean by them; a second syntax would need translating.
- The pattern reaches the server only as the `-name` argument of the fixed listing script (`log_cmd::list_files`,
  still one quoted positional parameter, no shell expansion). Every reading script (sample, runs, tail, follow) takes
  concrete files from that listing; `log_cmd::path_ok` refuses `*` / `?` there, `pattern_ok` allows them for the
  listing only. The listing's output is checked locally with `log_format::name_matches` (folder + `<name>*`), the
  SFTP-only mode filters its folder listing with the same function.
- `rotated: yes` keeps meaning `<name>*` – with a pattern `*.access.log*`.
- Runs read every chosen file one after another (oldest first, the time window still skips old files). Counts and
  groups do not depend on the order; **rows** do: with a pattern the newest rows are chosen by the lines' time
  (`eval::Mode::Rows { by_time }`, jq `$p.by_time`, stable, lines without time count as oldest) – the file written
  last may hold older lines than another one.
- Sample, preview, the catalog's time range and the live view use one file: the newest file the name matches itself
  (`Logs::current` – not a rotated copy, not `.gz`). The live view names it in its status line.

**Also fixed:** the listing helper chose GNU `-printf` / `stat -c` / BSD `stat -f` by the exit status of the listing
itself (`a || b || c`). GNU find ends with 1 after printing everything when one folder below cannot be read (or when
`head` closes the pipe), so the next variant listed everything again – "Detect Logs…" showed each file twice (three
times on some systems: GNU `stat -f` prints file system data). The variant is now chosen once by a probe on `/`;
`parse_detect` drops repeated paths.

**Rejected:**
- Wildcards in folders (`/var/log/*/access.log`): a recursive listing, more files than the run limits are made for,
  and paths the user never looked at.
- Following several files in the live view at once: one position per file, interleaved lines – much more for a view
  the user can switch to the file they care about.

## Addendum 2026-12-17: fields and files in the Data tab sidebar

**Context:** The Data tab's sidebar lists tables for databases but stayed empty for a log (translated: "where the
tables are for databases it is rather empty for other Data categories"). The user chose proposal A of
`.ai/plan/mockups/data-sidebar.html`: the log's fields and files, with a double-click that shows a field as a column
of Rows.

**Decision:**
- The sidebar of a log module shows the **catalog** the app already keeps (`catalog/logs-*.json`, structure only):
  fields with kind, share and the time field, and the files with size and time (newest first). No new data is read
  for it, and no value ever reaches the sidebar – the catalog holds none.
- Quick actions are views on existing requests: the filter icon adds a condition row in the Rows / Group by pane, the
  bars icon runs Group by over the field (Lines per Hour for the time field); the right-click menu adds CIDR for IP
  fields, Group by entries, Top Values per Hour, Average per Hour for numbers, Show as Column and Copy Field Name.
  Everything goes through the same `data_run` arguments as typed requests – one checked request format.
- **Columns of Rows** (double-click, or the menu) are held per log for the app run in the window's store only – not
  in `settings.json`. Rows always fetch whole records; the columns only choose what the grid shows.
- **Reload** (`log_data_refresh` → `Logs::data_refresh`) reads the field list again over the Data tab's own session
  (`log-data:`), so it never counts as AI access, and a log table (`format: table`) is refused – its fields are the
  table's columns. Connecting a log from the Data tab reads the fields fresh, like the table list of a database.

**Rejected:**
- Value counts per field in the sidebar (top values next to each field): a run over the whole window per field the
  user never asked for – the bars icon runs it on request.
- Remembered searches (proposal B) now: a later step, then **personal** (device only, `settings.json`; user
  2026-12-17) – never in connections.yaml or team exports.
