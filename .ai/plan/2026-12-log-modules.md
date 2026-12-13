# Log modules – any server log for AI assistants, the Data tab and the Data Catalog
Status: in progress (2026-12-12) – ADR 0062 accepted (`.ai/decisions/0062-log-modules.md`), mockup
`mockups/log-modules.html`

## Goal
"Check remote logs through MCP – nginx, access logs, DB audit logs. Ideally the whole log file is not pulled to the
PC but evaluated directly on the server and only the matching data transferred. Maybe evaluate them in the Data tab
as well?" Follow-ups: "First nginx and MySQL. Everything those offer as logs should be usable. Filtering and sorting
should be enough, maybe aggregating. Some cases probably need a complete evaluation – e.g. which IP sees a 404 page
most often (attacks on servers)." "Binary logs are not needed for now." "Allow JSON files in general, without a
fixed format." "jq rather than the built-in tools, those only in an emergency – check for jq and fall back, maybe
with a smaller feature set." "Think of security – templates, escaped parameters – and Docker test containers."
"Limits fit, but configurable (global and overriding in the module); masking only as an option for the AI; the SFTP
mode is needed as a fallback. Think of the tool universally – not cut to one company or purpose. Are the keys of the
logs stored in the Data Catalog, so the MCP knows where to find what?" (user, 2026-12-12, translated)

## Decisions
- One module per log, `type: logs`: `format` (`json` | `logfmt` | `csv` | `pattern` | `text` | `table`), `path` +
  `rotated` or `database` + `table`, `pattern` / `columns` / `delimiter` per format, `time-field`, `ai` (default
  named), `mask-ips` (AI answers only), limit overrides `max-transfer` / `max-time` / `max-rows` – ADR 0062.
- **Universal:** generic formats only; product knowledge lives in **presets** (data in the app) that fill the
  generic settings – nginx and MySQL are the first test cases, not special code.
- **Server modes** by a probe per access: jq ≥ 1.6 = full, no jq = reduced (`grep -F` + gzip, exact locally),
  SFTP-only = minimal fallback (newest lines / byte windows). `table` = SQL in every mode.
- **Templates only**: fixed `sh -c` scripts with values as positional parameters (each word through
  `remote_cmd::quote`), fixed jq programs with values as `--arg` / `--argjson`, structured conditions from AI and UI.
- **Limits** global in AI Assistants → Access → Logs, overridable per module; reached limits always named.
- **Data Catalog** stores the structure per log (fields, types, time field, files, time range, mode) – never values;
  `list_log_sources` / `find_data` answer from it without access.
- Data tab: filter + sort + export on loaded rows, "Group by" = complete evaluation. No SQL over logs.
- New pure crate `molecp-logs`; runner `molecp_data::logs`; no new dependency.

### Formats and presets
| Format | Reads | Full mode (jq) | Presets (examples, data only) |
|---|---|---|---|
| `json` | one object per line, keys → fields, nested `a.b` | ✅ | JSON (any), nginx JSON `log_format`, MySQL error log JSON sink, Percona audit, journald export, Docker json-file |
| `logfmt` | `key=value` / `key="value"` | ✅ | logfmt (any), many Go services |
| `csv` | delimiter, header line or `columns` | ✅ | MariaDB `server_audit`, PostgreSQL csvlog, CSV (any) |
| `pattern` | literals + `{field}` / `{field:quoted}` / `{time:layout}` | ✅ | Common / Combined Log Format (nginx, Apache, …), nginx error log, Apache error log, syslog RFC 3164 / 5424 |
| `text` | lines, time at the start | ✅ (contains only) | plain text |
| `table` | a table / view of a database module | SQL | MySQL `slow_log` / `general_log` / `performance_schema.error_log`, PostgreSQL log tables, any audit table |
First test cases (user): nginx access (Combined + JSON), nginx error, MySQL error / slow / general (tables + JSON
sink), MariaDB audit (CSV), Percona audit (JSON). Not planned: binary / relay logs, multi-line records (slow / general
logs as files – the table variant is proposed by detection; MySQL Enterprise audit as a JSON array).

### Server modes
| | jq ≥ 1.6 (full) | no jq (reduced, emergency) | SFTP-only (minimal fallback) |
|---|---|---|---|
| Newest lines, parsed | ✅ | ✅ | ✅ |
| Search with conditions + time window | ✅ exact on the server | ✅ prefilter on the server, exact locally | ✅ within what was read (newest part / byte windows) |
| Complete evaluation (group by, top N) | ✅ only counters travel | ✅ up to the transfer limit (named when cut) | ❌ |
| Projection (only the needed fields travel) | ✅ | ❌ whole lines (compressed) | ❌ |

### Limits (AI Assistants → Access → Logs; module overrides)
| Setting | Default | Module key |
|---|---|---|
| Transfer per run (compressed) | 200 MB | `max-transfer` |
| Time per run | 300 s | `max-time` |
| Rows per AI answer | 200 | `max-rows` |
| AI answer size | 256 KB | – |
| Rows loaded into the Data tab | 50 000 | – |

### Example: "Which IP sees a 404 most often?" (last 24 h)
1. `find` lists the log's files with mtimes → only files touched in the window.
2. jq mode: one fixed script, values as quoted positional parameters handed to jq as `--arg`; the program keeps
   `status == 404` in the window and counts by the address field with `reduce inputs`, sorts and cuts to top N →
   only ≤ N pairs + scan counts travel.
3. Reduced mode: `grep -F -e 404` per file → `gzip -1 -c` → local parse, exact `status = 404` and window, count.
4. Answer: top N addresses with counts, first/last seen, mode, scan info ("2 files, 1.2 M lines, 48 102 matched,
   0 unparsed"). MCP: `aggregate_logs(source, since: "24h", where: [status = 404], group_by: [remote_addr], top: 20)`;
   Data tab: filter `status = 404`, Group by `remote_addr`. The assistant found `status` / `remote_addr` in the Data
   Catalog before asking for access.

### Security checklist (templates and parameters)
- Shell: one fixed script per operation; values only as positional parameters; each word through
  `remote_cmd::quote`; `--` before paths; `LC_ALL=C`; `nice`; `timeout` when present; globs only through
  `find -name` with a quoted pattern; no `sudo`; stderr kept apart and capped.
- jq: fixed program text; values only `--arg` / `--argjson`; field names as path arrays (`getpath`); operators
  enum → fixed branches; `HOME` pointing nowhere, no `-L`, no `include` / `import` / `$ENV` / `env` /
  `input_filename` / `test` / `match`; `reduce inputs`, never `-s`; group cap; output `head -c` capped.
- Inputs validated before a template is filled: path (absolute, single line, no `..`), `pattern` (parsed, length,
  field name characters), field names, values (length, no NUL), numbers in range, time window bounded.
- Output untrusted: size caps, control characters escaped, UTF-8 replaced, AI answers marked as data, values never
  reused in commands. `table`: `molecp_sql::quote` + `ReadOnlySQL` + read-only transaction.
- Catalog: field names only, capped, data-like keys folded, personal-data check.
- Self-test cases with hostile values: `'`, `"`, `$(id)`, backticks, `;`, newline, `--rm`-like values, `../`, very
  long values, field names like `__loc__`, `$ENV`, `"]|env|.["`, patterns with unbalanced braces.

## Steps
- [x] ADR 0062 accepted by the user (mockup reviewed, 2026-12-12)
- [x] `molecp-core::connections`: `ModuleKind::Logs` (format + per-format settings, path + rotated / database +
      table, time-field, ai, mask-ips, limit overrides), `Connection::problem` checks, YAML read/write, round trip,
      self-test cases, `tests/fixtures/shop.yaml` + golden update, `40-connections.md` example
- [x] New pure crate `rust/crates/logs` (`molecp-logs`): formats + pattern parser, presets, time parsing, field model
      + sampling + folding, catalog model, conditions + exact filter, prefilter strings, jq templates + arguments,
      file choice by mtime, streaming aggregation with caps, IP masking, MCP tool texts; self-test cases + unit
      tests; row in `00-project.md` Layout (done 2026-12-12; file choice by mtime and the MCP tool texts follow with
      the runner and MCP steps; the jq program is compared with the local evaluator in `crates/logs/tests/jq.rs`)
- [x] `molecp-ssh::log_cmd` (quoting from `remote_cmd`): probe, list, tail, window, grep (reduced) and jq-run templates as fixed scripts with
      positional parameters; self-test cases for hostile values
- [x] `molecp-data::logs` (table logs go through the database query path with the MCP/Data tab steps): log sessions over the session master (like `engine::files`), probe + mode, run, stream,
      decompress, parse, aggregate, limits, cancel; SFTP fallback (newest part, byte windows, binary search);
      `table` through `db.rs`; catalog store (`catalog/logs-*.json`); detection
- [x] Settings: `logMaxTransferMb`, `logMaxSeconds`, `logMaxRows`, `logMaxAnswerKb`, `logMaxGridRows`
      (`00-project.md` → Files the app writes)
- [x] Control socket ops + `molecp-cli --mcp` tools `list_log_sources`, `access_logs`, `search_logs`,
      `aggregate_logs`, `tail_log`; `find_data` ranks log fields; approval dialog; MCP activity log entries; server
      instructions (done 2026-12-12: ops `logTools` / `logFind` / `logs`; `find_data` appends matching log sources
      after the tables; the approval uses the file access dialog with "log <source>" until the UI step)
- [x] App commands + UI (mockup): connection editor (module form with presets and live preview of parsed sample
      lines, "Detect Logs…", mode badge), AI Assistants → Sources → Logs, AI Assistants → Access → Logs (limits),
      Data Catalog → Logs, Data tab source `log:` (grid, time window, field filters, sort, export, Group by)
      (done 2026-12-12 without export of log results – backlog; the Data tab, the editor preview and detection each
      use a session of their own, so only the approval or "Access" opens a log for AI assistants; the Data tab
      shows unmasked values – masking is for AI answers only)
- [x] Mocks (`lib/mock*.ts`, `lib/mock-logs.ts`); Reset: nothing new beyond the catalog folder and settings keys
- [x] `testenv/`: see below; connections `dev-logs-jq-key`, `dev-logs-nojq-key`, `dev-logs-sftp-key`,
      `dev-mysql-logs`, `dev-postgres-logs`; checks in `check_all`; README rows
      (done 2026-12-12 as a first cut: `ssh-logs` / `ssh-logs-nojq` + the logs on `sftp-only`, generated by BusyBox
      `awk` in `sshd/entrypoint.sh` instead of `generate.py`; `logs_e2e.rs` checks the three modes with fixed
      answers – it found two bugs: BusyBox without `nice`, and an SFTP-only login that accepts a command but runs
      none was taken for a shell. Still open (backlog): database log tables in the containers, hostile lines, a real
      nginx, the Cancel check in the container)
- [x] Docs: user guide section + screenshots (mock data), CHANGELOG, ADR index (done 2026-12-12)

- [x] Live view in the Data tab (user, 2026-12-13; ADR 0062 addendum): polling `log_cmd::follow` / SFTP `read_from`,
      `molecp_logs::live` (positions, ring buffer), `molecp_data::log_live` (thread per view), `LogLive.vue`;
      tested with local shells and SFTP reads in `logs_local.rs` (appends, a line written in two parts, rotation)

### Test environment (`testenv/`)
- `testenv/logs/generate.py` (deterministic, seeded): three days of synthetic activity of invented sources – a web
  shop (requests, 404 bursts from known addresses in 192.0.2.0/24 and 198.51.100.0/24, slow requests, errors) and a
  background-job application (JSON and logfmt events) – written in every format: JSON, logfmt, CSV, Combined, an
  error-log pattern, syslog lines; rotation (`.1`, `.2.gz`); broken / hostile lines (control characters, a 1 MB
  line, prompt-injection user agents, quotes, keys that look like data). Writes `expected.json` with the exact
  answers to the test questions (top 404 addresses per window, 5xx per hour, slowest paths, failed jobs per queue)
  and the expected catalog (fields, folded keys).
- `logs-jq`: sshd + the generated logs under `/var/log/` (group `adm`, the test user is a member), jq installed →
  full mode; one small nginx with a JSON `log_format` writes real lines to check a real product's output parses.
- `logs-nojq`: BusyBox-based sshd with the same files, no jq → reduced mode; one file without read permission.
- `sftp-only` gets a copy of two logs → minimal fallback.
- `db-mysql`: `log_output=TABLE,FILE`, slow log (`long_query_time=0` for a test schema), general log, JSON error
  sink; `db-postgres`: a log table (`csvlog` read through `file_fdw` or an app-style audit table);
  `db-mariadb-audit`: MariaDB with `server_audit` (CSV to a file, read through `logs-jq` or its own sshd).
- End-to-end test `rust/crates/data/tests/logs_e2e.rs` (`MOLECP_TEST_LOGS_*` variables): every test question in
  every mode equals `expected.json`; hostile values from the checklist return a refusal or an empty result, never
  evidence of execution; Cancel ends the remote process (`ps` in the container); limits cut and name the cut.

## Verification
- `tests/regression.sh` (round trip with the new module, golden configs of the other modules unchanged), self-tests.
- Parser tests with generated sample lines per format and preset, including broken and hostile lines.
- End-to-end against `testenv` as above; transfer measured: jq mode only the result, reduced mode ≈ compressed
  prefiltered size.
- `table`: statements pass `ReadOnlySQL`, run in a read-only transaction; MySQL, MariaDB, PostgreSQL.
- UI: against the mocks, screenshots; CPU while a long aggregation streams.
- Not testable here: real production log sizes and server load – the user tries a big log in each mode and reports
  times.

## Open points
- Monitor (ADR 0058) could later alert on log counts ("> 500 × 5xx in 5 min") – separate decision.
- Multi-line records (stack traces, slow log files) – later, if needed.
