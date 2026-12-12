# 0062 Log modules: server logs (nginx, MySQL) evaluated on the server, for AI assistants and the Data tab
**Status:** proposed (2026-12-12, draft for the user) – plan `2026-12-log-modules.md`. Extends 0033 (modules), 0037
(file sessions, remote command quoting), 0027 / 0036 (Data tab sources), 0040 (MCP log), 0046 (untrusted input),
0055 (read the setup only on request).

**Context:** The user wants to check remote logs through MCP – nginx, access logs, database audit logs – "ideally
without pulling the whole log file to the PC: evaluated directly on the server, only the matching data transferred",
and to evaluate them in the Data tab as well (user, 2026-12-12, translated). First nginx and MySQL; "everything those
offer as logs should be usable". Filtering and sorting are enough in the Data tab, plus aggregation; some questions
need a complete evaluation, e.g. "which IP sees a 404 page most often?" (attacks on a server).
File sources (ADR 0037) can already read a log file, but only whole files or byte windows: no time window, no fields,
no counting, and a 2 GB access log is far over the read limit.

**Decision:**
- **One module per log, `type: logs`** (ADR 0033), on a connection with an SSH login or next to its database module:
  ```yaml
  - type: logs
    name: nginx-access          # unique per connection like every module
    format: nginx-access        # fixed list, see below – never guessed
    path: /var/log/nginx/access.log
    rotated: yes                # also access.log.1, access.log.2.gz … in the same folder (default yes)
    log-format: '$remote_addr - $remote_user [$time_local] "$request" $status …'   # optional, nginx only
    ai: named                   # auto | named | off – default named (logs hold personal data)
    mask-ips: yes               # optional: AI answers get 192.0.2.0/24-style masked addresses (default no)
  - type: logs
    name: mysql-slow
    format: mysql-slow
    database: mysql             # table-based logs: read through this database module (SQL, read-only)
    source: table               # file (default) | table
  ```
  `path` is absolute, a single line, no `..`; `database` names a database module of the same connection. The
  formats of the first phases:
  - nginx: `nginx-access` (`combined` by default, any `log_format` given as `log-format`, also `escape=json`
    variants), `nginx-error` (`YYYY/MM/DD HH:MM:SS [level] pid#tid: *cid message, client: …, server: …,
    request: "…", host: "…"`).
  - MySQL / MariaDB: `mysql-error` (file: traditional or JSON sink; table: `performance_schema.error_log`, MySQL ≥
    8.0.22), `mysql-slow` (file: multi-line records `# Time:` / `# User@Host:` / `# Query_time:` …; table:
    `mysql.slow_log`), `mysql-general` (file or `mysql.general_log`), `mysql-audit` (MySQL Enterprise / Percona
    audit log, JSON), `mariadb-audit` (`server_audit` plugin, CSV lines), `mysql-binlog` (events only, through
    `SHOW BINARY LOGS` / `SHOW BINLOG EVENTS` – who changed which table when, never row data – later phase).
  Every format is a parser into named, typed fields (time, ip, status, path, query time, user, …) in a new pure
  crate.
- **Evaluation on the server with fixed commands only.** Over the session master like file sources (ADR 0037),
  MoleCP runs one of a few fixed command templates; values (paths, fixed search strings, line counts) reach the
  remote shell only through `molecp_ssh::remote_cmd::quote`:
  - list: `find <folder> -maxdepth 1 -name <pattern> -printf …` (names, sizes, mtimes – the remote shell never
    expands a glob from the file),
  - filter: `LC_ALL=C nice grep -F -h [-e <string>]… -- <file>…`, rotated `.gz` files with `gzip -cd -- <file> |`,
    chained greps for AND, output piped through `gzip -1 -c` (decompressed locally – `flate2` is already in the
    build through Tauri, else the system `gzip -dc`),
  - newest lines: `tail -n <n> -- <file>`; byte windows: `tail -c +<offset> -- <file> | head -c <len>`.
  No `awk`, `sed`, `perl` or other interpreters (an awk script is a program: `system()`), no `sudo`, no free
  regular expressions (grep `-F` only – no backtracking cost on the server, no regex crate locally, ADR 0058). The
  server step is a **prefilter**: it may let through more lines than asked (a fixed string `" 404 ` can also match
  inside a URL); the exact filter runs locally on the parsed fields. Files are chosen by mtime against the time
  window first; the time window becomes fixed day/hour prefixes of the format (`[12/Dec/2026:1`) when there are few.
- **Table-based MySQL logs** run as SQL through the database module (read-only transaction, statements built by
  MoleCP with `molecp_sql::quote`, `ReadOnlySQL` as the second line) – filter, time window and grouping run on the
  database server (`WHERE`, `GROUP BY`, `LIMIT`), only results travel.
- **Complete evaluation = streaming aggregation.** "Group by field(s), count / sum / avg / max / p95, top N" over the
  whole time window: the server prefilters, the compressed stream is parsed and aggregated line by line locally and
  thrown away – only the counters are kept (memory capped: ≤ 100 000 groups, the rest counted as "other").
  Example "top IPs with 404 in the last 24 h": files by mtime → `grep -F -e '" 404 '` → `gzip` → parse, exact
  `status = 404` and time → count by `remote_addr`. Limits per run, shown when reached: transfer (default 200 MB
  compressed), time (default 5 min, Cancel ends the remote command through the closed channel), lines. The answer
  names what was scanned (files, lines received, lines matched) – a cut-off result is never presented as complete.
- **Access like file sources:** nothing is read before access – the user's click or the assistant's
  `access_logs` after an approval dialog ("Allow log access to <connection>+<module>?"); status dot and "End access";
  network change, key removal, lock and quit end it. Scope (ADR 0025): only modules of Connect connections, `ai`
  respected.
- **MCP tools:** `list_log_sources` (modules, formats, fields, files with sizes and time range from the last
  access), `access_logs`, `search_logs` (source, time window, structured conditions `field op value` with `=`, `!=`,
  `contains`, `prefix`, `<`, `>`, `in`, IP/CIDR; fields to return; ≤ 200 rows / 256 KB), `aggregate_logs`
  (conditions + group by + metric + top N), `tail_log` (newest n lines, parsed). Every call goes into the MCP
  activity log (requests and the scan counts, never lines).
- **Log content is untrusted** (ADR 0046): user agents, URLs, referers and queries are written by anyone who sends a
  request. Lines are capped (16 KB), control characters escaped, invalid UTF-8 replaced, and answers are handed over
  marked as data like remote MCP answers – never as instructions. A line never becomes part of a command.
- **Personal data:** logs hold IPs, user names, e-mail addresses in URLs and (general/audit log) whole queries.
  Default `ai: named`, approval per access, optional `mask-ips` for AI answers (the Data tab shows the real values to
  the user), MCP server instructions tell the assistant to report aggregates instead of copying lines. Nothing from a
  log is stored on disk (no catalog of lines; the file list with sizes and times may be stored like file metadata).
- **Data tab source `log:<connection>/<module>`** (like `mcp:` sources, ADR 0036): a grid of the parsed fields with a
  time window, field filters, local sort on the loaded rows (≤ 50 000), export (`molecp_sql::export`), and a
  "Group by" view that runs the complete evaluation (above) on the server/stream and shows the result as a table
  (count descending) – the 404/IP question is two clicks.
- **Detection on request (ADR 0055):** "Detect logs…" in the connection editor says what it reads and then reads
  the nginx configuration (`/etc/nginx/nginx.conf` + `include`s it can read, for `access_log` / `error_log` /
  `log_format`) or asks MySQL (`SELECT @@log_error, @@log_output, @@general_log_file, @@slow_query_log_file, …`,
  audit plugin variables) and proposes modules – nothing is added without the user's OK.
- **Permissions:** MoleCP reads with the login's rights. Unreadable files show "Permission denied – the login
  needs read access (e.g. group adm)"; no `sudo`, no `nginx -T` (needs root).
- **Pure logic in a new crate `molecp-logs`** (no I/O, no new dependency): formats and parsers (nginx `log_format`
  compiler), conditions, prefilter strings, time-window → file choice, aggregation, IP masking, MCP tool texts. The
  command templates live in `molecp_ssh::remote_cmd` (the one quoting rule); the runner in `molecp_data::logs`.

**Consequences:**
- Big logs are evaluated without copying them; a broad question (all 200 statuses of a busy site) still streams
  many lines – the limits make it visible instead of slow and silent.
- grep cost lands on the server (with `nice`); an evaluation of a large log on a busy server is a deliberate click
  or tool call, never automatic.
- Slow / general query logs as files are multi-line: the prefilter is weaker there (time window by file and byte
  windows; record-aware filtering locally). The table variant is the efficient one – detection proposes it when
  `log_output` contains `TABLE`.
- Custom nginx formats need the `log-format` text; a line that does not match the format is counted as
  "unparsed" and shown raw, never dropped silently.
- SFTP-only logins cannot run grep: those modules fall back to byte windows over the own SFTP client (newest part,
  binary search on the time stamps of sorted logs) – no complete evaluation there (later phase).

**Rejected:**
- Reading logs through file sources (ADR 0037) only: whole files to the PC, no fields, no counting.
- `awk` / `perl` one-liners on the server for exact server-side counting: they are interpreters – a team file or an
  assistant could turn a "pattern" into a program. Fixed coreutils pipelines (`cut | sort | uniq -c`) would count
  wrongly on prefiltered lines and positions that shift with the format.
- A log agent on the server (Vector, Promtail, an own binary): something to install and run on every server.
- Free regular expressions from the assistant (`grep -E`): backreferences can be very slow on large files; fixed
  strings + local field conditions cover the use cases.
- Loading rows into a local SQLite for SQL over logs: filtering, sorting and grouping are enough (user, 2026-12-12).
