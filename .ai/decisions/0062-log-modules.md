# 0062 Log modules: server logs (JSON, nginx, MySQL) evaluated on the server, for AI assistants and the Data tab
**Status:** proposed (2026-12-12, draft for the user) – plan `2026-12-log-modules.md`. Extends 0033 (modules), 0037
(file sessions, remote command quoting), 0027 / 0036 (Data tab sources), 0040 (MCP log), 0046 (untrusted input),
0055 (read the setup only on request).

**Context:** The user wants to check remote logs through MCP – nginx, access logs, database audit logs – "ideally
without pulling the whole log file to the PC: evaluated directly on the server, only the matching data transferred",
and to evaluate them in the Data tab as well (user, 2026-12-12, translated). First nginx and MySQL; "everything those
offer as logs should be usable", binary logs not needed for now. Filtering and sorting are enough in the Data tab,
plus aggregation; some questions need a complete evaluation, e.g. "which IP sees a 404 page most often?" (attacks on
a server). Follow-ups (translated): JSON in general instead of a fixed format per service ("many services can switch
their logs to JSON – then we could save extra parsers"); "jq rather than the built-in tools, those only in an
emergency – check for jq and fall back, maybe with a smaller feature set"; security with templates and escaped
parameters; Docker test containers.
File sources (ADR 0037) can already read a log file, but only whole files or byte windows: no time window, no fields,
no counting, and a 2 GB access log is far over the read limit.

**Decision:**
- **One module per log, `type: logs`** (ADR 0033), on a connection with an SSH login or next to its database module:
  ```yaml
  - type: logs
    name: web-access            # unique per connection like every module
    format: json                # json | nginx-combined | nginx-error | mariadb-audit | mysql-table
    path: /var/log/nginx/access.json
    rotated: yes                # also access.json.1, access.json.2.gz … in the same folder (default yes)
    time-field: time            # json only, optional – detected otherwise
    ai: named                   # auto | named | off – default named (logs hold personal data)
    mask-ips: yes               # optional: AI answers get masked addresses (default no)
  - type: logs
    name: mysql-slow
    format: mysql-table
    database: mysql             # a database module of this connection – read with SQL, read-only
    table: slow                 # error (performance_schema.error_log) | slow (mysql.slow_log) | general (mysql.general_log)
  ```
  `path` is absolute, a single line, no `..`; `database` names a database module of the same connection.
- **JSON is the main format** (one object per line, "JSON Lines"): no knowledge of the service. Every key is a field,
  nested keys are joined with `.` (`login.user`), the type comes from the values. On access MoleCP reads the newest
  few hundred lines (`tail`) and derives the field list and types for filters and the AI (like MongoDB's sampled
  fields, ADR 0054). Time: `time-field` or the first of `time`, `timestamp`, `@timestamp`, `ts`, `date`; values in
  RFC 3339 / ISO 8601, `YYYY-MM-DD HH:MM:SS` or Unix seconds / milliseconds. Covers nginx with a JSON `log_format`
  (`escape=json`), the MySQL error log's JSON sink, the Percona audit log, journald exports, and any application
  that logs JSON. Lines that are not JSON objects are counted as "unparsed" and shown raw, never dropped silently.
- **Few own parsers, only where a service cannot write JSON:** `nginx-combined` (nginx's default access format –
  recommendation: switch to a JSON `log_format`; no compiler for arbitrary `log_format` strings), `nginx-error`
  (nginx cannot write its error log as JSON), `mariadb-audit` (`server_audit` writes CSV only). MySQL's slow,
  general and error logs are read from their **tables** (`mysql-table`: `log_output=TABLE`, MySQL ≥ 8.0.22 for
  `performance_schema.error_log`) – columns are already fields, no parser. Not planned: binary and relay logs, the
  MySQL Enterprise audit log as a multi-line JSON array (its `audit_log_read()` SQL function could come later).
- **Three server modes, chosen per access by a probe** (`command -v jq` + `jq --version`, `command -v timeout`; the
  result is shown on the module: "jq 1.7 – full", "no jq – reduced"):
  1. **jq ≥ 1.6 on the server (full, preferred):** filter, time window, projection and aggregation run on the
     server; only result rows or counters travel. Works for `json` modules (for the other file formats jq is not
     used – those are line formats without JSON).
  2. **No jq (reduced, emergency):** POSIX tools only – `grep -F` prefilter (a superset of the wanted lines), output
     through `gzip -1 -c`, exact filter and aggregation locally while the stream passes. Same answers, but more
     transfer: complete evaluations stop at the transfer limit (shown as incomplete), and the UI suggests
     installing jq on the server.
  3. **SFTP-only login (minimal):** no remote commands at all – newest lines and byte windows through the own SFTP
     client (binary search on the time stamps of a sorted log); no complete evaluation.
  jq is never needed on this computer; nothing is installed on a server by MoleCP.
- **Templates, never built command or program text** (security, ADR 0046):
  - Every operation is one fixed POSIX script run as `sh -c '<fixed script>' molecp-log <arg>…` – values (paths,
    search strings, numbers) are **positional parameters** (`"$1"`, `"$@"`), never part of the script text. Each
    word that reaches the remote login shell goes through `molecp_ssh::remote_cmd::quote` (single quotes, control
    characters refused) – the one quoting rule; `--` before every path; `LC_ALL=C`; `nice`; `timeout` when
    present. File lists come from `find <dir> -maxdepth 1 -name <pattern>` – the remote shell never expands a glob
    from the connection file.
  - jq programs are fixed templates in the app, one per operation. Values reach them only as `--arg` / `--argjson`
    variables (jq's own parameter binding – a value can never become jq code); field names travel as path arrays
    (`getpath($path)`), operators are an enum mapped to fixed template branches. jq runs with `-n -c -M -R` (raw
    lines, `try fromjson` – a broken line is counted, not fatal), `HOME` pointing nowhere (jq sources `~/.jq`
    automatically), no `-L`, no `include`/`import`, no `$ENV`/`env`/`input_filename` in any template.
  - Aggregation in jq streams (`reduce inputs`), never `-s` / `group_by` over the whole file; the group count is
    capped in the program, the output capped with `head -c`.
  - No `awk`, `sed`, `perl` or other interpreters with program text (an awk script can call `system()`), no
    `sudo`, no free regular expressions (grep `-F`, jq without `test`/`match`). The AI and the UI send structured
    conditions (`field`, operator enum, value) – never grep patterns, jq code or SQL.
  - Server output is untrusted: parsed with size caps (line 16 KB, answer caps), control characters escaped,
    invalid UTF-8 replaced, answers handed to AI assistants marked as data (user agents, URLs and queries are
    written by anyone who sends a request – prompt injection). A value from a log never becomes part of a command.
  - Table-based MySQL logs: statements built by MoleCP with `molecp_sql::quote`, `ReadOnlySQL` as the second line,
    read-only transaction (ADR 0027) – filtering and grouping on the database server.
  The templates and their argument building live in one pure place (`molecp_ssh::remote_cmd` for the shell,
  `molecp-logs` for jq) with self-test cases for hostile values (quotes, `$(…)`, newlines, `--`-prefixed values).
- **Complete evaluation** ("group by field(s), count / sum / avg / max, top N" over the whole time window): with jq
  on the server; without jq as a local streaming aggregation of the prefiltered, compressed stream (only counters
  kept, ≤ 100 000 groups locally, the rest "other"). Example "top IPs with 404 in the last 24 h", jq mode: files by
  mtime → `jq` keeps `status == 404` in the window and counts by `remote_addr` → ≤ top N pairs travel. Limits per
  run, shown when reached: transfer (default 200 MB compressed), time (default 5 min; Cancel closes the channel and
  ends the remote command), lines. The answer names what was scanned (files, lines, matched, unparsed) – a cut-off
  result is never presented as complete.
- **Access like file sources:** nothing is read before access – the user's click or the assistant's `access_logs`
  after an approval dialog ("Allow log access to <connection>+<module>?"); status dot and "End access"; network
  change, key removal, lock and quit end it. Scope (ADR 0025): only modules of Connect connections, `ai` respected.
- **MCP tools:** `list_log_sources` (modules, formats, fields, mode, files with sizes and time range from the last
  access), `access_logs`, `search_logs` (source, time window, conditions `field op value` with `=`, `!=`,
  `contains`, `prefix`, `<`, `>`, `in`, IP/CIDR; fields to return; ≤ 200 rows / 256 KB), `aggregate_logs`
  (conditions + group by + metric + top N), `tail_log` (newest n lines, parsed). Every call goes into the MCP
  activity log (requests, mode and scan counts, never lines).
- **Personal data:** logs hold IPs, user names, e-mail addresses in URLs and (general/audit log) whole queries.
  Default `ai: named`, approval per access, optional `mask-ips` for AI answers, server instructions ask the
  assistant to report aggregates instead of copying lines. Nothing from a log is stored on disk.
- **Data tab source `log:<connection>/<module>`** (like `mcp:` sources, ADR 0036): grid of the fields with time
  window, field filters, local sort on the loaded rows (≤ 50 000), export (`molecp_sql::export`), and a "Group by"
  view that runs the complete evaluation – the 404/IP question is two clicks.
- **Detection on request (ADR 0055):** "Detect logs…" says what it reads, then reads the nginx configuration
  (`/etc/nginx/nginx.conf` + readable `include`s: `access_log` / `error_log` / `log_format`, JSON formats recognized)
  or asks MySQL (`@@log_output`, `@@log_error_services`, log file variables, audit plugin variables) and proposes
  modules – nothing is added without the user's OK.
- **Permissions:** MoleCP reads with the login's rights. Unreadable files show "Permission denied – the login
  needs read access (e.g. group adm)"; no `sudo`, no `nginx -T` (needs root).
- **Pure logic in a new crate `molecp-logs`** (no I/O, no new dependency): JSON field model and sampling, the three
  line parsers, time parsing, conditions + exact filter, prefilter strings, jq templates + arguments, file choice by
  mtime, streaming aggregation, IP masking, MCP tool texts. Shell templates in `molecp_ssh::remote_cmd`; runner in
  `molecp_data::logs`. Local decompression with `flate2` if it is in the runtime build, else the system `gzip -dc`.
- **Test environment (`testenv/`):** a log generator writes deterministic synthetic traffic (192.0.2.0/24,
  198.51.100.0/24, `example.com` paths, 404 bursts with known counts) into `logs-web` (nginx, JSON + combined access
  log, error log, jq installed) and `logs-nojq` (BusyBox, the same files, no jq – reduced mode); `db-mysql` gets
  `log_output=TABLE,FILE`, the slow and general log and the JSON error sink; `db-mariadb-audit` runs `server_audit`.
  Expected results are written next to the logs so the end-to-end test compares exact counts in every mode.

**Consequences:**
- With jq a complete evaluation of a large log costs CPU on the server and almost no transfer; without jq the same
  question transfers the prefiltered lines – the limits make that visible instead of slow and silent.
- An evaluation is always a deliberate click or tool call, never automatic or scheduled.
- Teams that switch nginx to a JSON `log_format` get every field nginx knows (request time, upstream times, host)
  without MoleCP changes; `nginx-combined` only has the combined fields.
- jq is a requirement on the *server* that MoleCP cannot check before access: the probe result is shown per module,
  and Requirements (local tools) stays unchanged.
- jq 1.5 (old distributions) is treated as "no jq" – its `try` / `inputs` behavior differs; reduced mode still works.

**Rejected:**
- Reading logs through file sources (ADR 0037) only: whole files to the PC, no fields, no counting.
- One parser per service and a compiler for arbitrary nginx `log_format` strings: JSON covers the services that can
  write it (user, 2026-12-12).
- `awk` / `perl` one-liners: interpreters – a value placed into program text could run commands. jq has no command
  execution and binds values as variables.
- POSIX tools as the main path: the user prefers jq; grep can only prefilter, the exact evaluation must then happen
  locally.
- A log agent on the server (Vector, Promtail, an own binary): something to install and run on every server.
- Free regular expressions (`grep -E`, jq `test`): backreferences can be very slow on large files and jq's regex
  support depends on the build (oniguruma); structured conditions cover the use cases.
- Loading rows into a local SQLite for SQL over logs: filtering, sorting and grouping are enough (user, 2026-12-12).
- Binary logs (user, 2026-12-12: not needed for now).
