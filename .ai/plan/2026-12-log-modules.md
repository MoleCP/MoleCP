# Log modules – JSON, nginx and MySQL logs for AI assistants and the Data tab
Status: planned (2026-12-12) – proposed decision record ADR 0062 (`.ai/decisions/0062-log-modules.md`)

## Goal
"Check remote logs through MCP – nginx, access logs, DB audit logs. Ideally the whole log file is not pulled to the
PC but evaluated directly on the server and only the matching data transferred. Maybe evaluate them in the Data tab
as well?" Follow-ups: "First nginx and MySQL. Everything those offer as logs should be usable. Filtering and sorting
should be enough, maybe aggregating. Some cases probably need a complete evaluation – e.g. which IP sees a 404 page
most often (attacks on servers)." "Binary logs are not needed for now." "Allow JSON files in general, without a
fixed format – many services can switch their logs to JSON, then we could save extra parsers." "jq rather than the
built-in tools, those only in an emergency – check for jq and fall back, maybe with a smaller feature set." "Think of
security – templates for the requests, escaped parameters – and Docker test containers." (user, 2026-12-12,
translated)

## Decisions
- One module per log, `type: logs` with `format` (`json` | `nginx-combined` | `nginx-error` | `mariadb-audit` |
  `mysql-table`), `path` + `rotated` or `database` + `table`, `time-field`, `ai` (default named), `mask-ips` – ADR 0062.
- **JSON Lines is the main format**: fields from the keys (sampled from the newest lines), no service knowledge.
  Own parsers only where a service cannot write JSON (nginx combined default, nginx error log, MariaDB audit CSV);
  MySQL slow / general / error logs from their tables. No `log_format` compiler, no binary logs.
- **Server modes** by a probe per access: jq ≥ 1.6 = full (filter + aggregation on the server), no jq = reduced
  (`grep -F` prefilter + gzip, exact evaluation locally, complete evaluations bounded by the transfer limit),
  SFTP-only = minimal (newest lines / byte windows).
- **Templates only**: fixed `sh -c` scripts with values as positional parameters (each word through
  `remote_cmd::quote`), fixed jq programs with values as `--arg` / `--argjson`, structured conditions from AI and UI
  – never grep patterns, jq code or SQL text from outside.
- Data tab: filter + sort + export on loaded rows, "Group by" = complete evaluation. No SQL over logs.
- New pure crate `molecp-logs`; runner `molecp_data::logs`; no new dependency.

### Coverage
| Log | Module | Fields (examples) | Phase |
|---|---|---|---|
| nginx access with a JSON `log_format` (`escape=json`) | `json` | everything in the format: time, remote_addr, method, uri, status, bytes, referer, user_agent, request_time, upstream_*, host | 1 |
| nginx access, default `combined` | `nginx-combined` | time, remote_addr, remote_user, method, path, query, protocol, status, bytes, referer, user_agent | 1 |
| nginx error log | `nginx-error` | time, level, pid, connection, message, client, server, request, upstream, host | 1 |
| Any JSON Lines log (apps, journald export, …) | `json` | from the keys | 1 |
| MySQL error log (JSON sink `log_sink_json`) | `json` | from the keys (prio, err_code, subsystem, msg, …) | 2 |
| MySQL error log as table (`performance_schema.error_log`, ≥ 8.0.22) | `mysql-table` (`error`) | logged, thread_id, prio, error_code, subsystem, data | 2 |
| Slow query log (`mysql.slow_log`, `log_output=TABLE`) | `mysql-table` (`slow`) | start_time, user_host, query_time, lock_time, rows_sent, rows_examined, db, sql_text | 2 |
| General query log (`mysql.general_log`) | `mysql-table` (`general`) | event_time, user_host, thread_id, command_type, argument | 2 |
| Percona audit log (JSON) | `json` | from the keys | 3 |
| MariaDB `server_audit` (CSV) | `mariadb-audit` | time, server_host, user, host, connection, query_id, operation, db, object, retcode | 3 |
Not planned: binary / relay logs (user, 2026-12-12), slow / general logs as files (multi-line; the table variant is
proposed by detection), MySQL Enterprise audit log (multi-line JSON array – `audit_log_read()` later if needed).

### Server modes
| | jq ≥ 1.6 (full) | no jq (reduced) | SFTP-only (minimal) |
|---|---|---|---|
| Newest lines, parsed | ✅ | ✅ | ✅ |
| Search with conditions + time window | ✅ exact on the server | ✅ prefilter on the server, exact locally | only within byte windows |
| Complete evaluation (group by, top N) | ✅ only counters travel | ✅ up to the transfer limit (shown when cut) | ❌ |
| Projection (only the needed fields travel) | ✅ | ❌ whole lines (compressed) | ❌ |
| Line formats (`nginx-combined`, `nginx-error`, `mariadb-audit`) | reduced path (jq is not used for them) | ✅ | minimal |

### Example: "Which IP sees a 404 most often?" (last 24 h, JSON access log)
1. `find` lists `access.json*` with mtimes → only files touched in the window.
2. jq mode – one fixed script, values as parameters:
   `sh -c '<fixed script: per file gzip -cd or cat, piped into jq -n -c -M -R with the fixed program>' molecp-log
   <since> <until> <top> -- <files>` (each word quoted; the script hands `$1`… to jq as `--arg`); the jq program keeps `status == 404` in the window and counts by `remote_addr` with `reduce inputs`, sorts and
   cuts to top N → only ≤ N pairs + scan counts travel.
3. Reduced mode: `grep -F -e 404` per file → `gzip -1 -c` → local parse, exact `status = 404` and window, count.
4. Answer: top N IPs with counts, first/last seen, mode, scan info ("2 files, 1.2 M lines, 48 102 matched,
   0 unparsed"). MCP: `aggregate_logs(source, since: "24h", where: [status = 404], group_by: [remote_addr], top: 20)`;
   Data tab: filter `status = 404`, Group by `remote_addr`.

### Security checklist (templates and parameters)
- Shell: one fixed script per operation; values only as positional parameters; each word through
  `remote_cmd::quote` (control characters refused); `--` before paths; `LC_ALL=C`; `nice`; `timeout` when present;
  globs only through `find -name` with a quoted pattern; no `sudo`; stderr kept apart and capped.
- jq: fixed program text in the app; values only `--arg` / `--argjson`; field names as path arrays (`getpath`);
  operators enum → fixed branches; `HOME` unset/pointing nowhere (`~/.jq` is sourced automatically), no `-L`,
  no `include` / `import` / `$ENV` / `env` / `input_filename` / `test` / `match`; `reduce inputs` streaming, never
  `-s`; group cap in the program; output `head -c` capped.
- Inputs validated before a template is filled: path (absolute, single line, no `..`), field names (length,
  characters), values (length, no NUL), numbers in range, time window bounded.
- Output untrusted: size caps, control characters escaped, UTF-8 replaced, AI answers marked as data, values never
  reused in commands. MySQL: `molecp_sql::quote` + `ReadOnlySQL` + read-only transaction.
- Self-test cases with hostile values: `'`, `"`, `$(id)`, backticks, `;`, newline, `--rm`-like values, `../`, very
  long values, field names like `__loc__`, `$ENV`, `"]|env|.["`.

## Steps
- [ ] ADR 0062 accepted by the user (open points below decided)
- [ ] `molecp-core::connections`: `ModuleKind::Logs` (format enum, path + rotated / database + table, time-field, ai,
      mask-ips), `Connection::problem` checks, YAML read/write, round trip, self-test cases,
      `tests/fixtures/shop.yaml` + golden update, `40-connections.md` example
- [ ] New pure crate `rust/crates/logs` (`molecp-logs`): field model + JSON sampling, time parsing, parsers
      `nginx-combined` / `nginx-error` / `mariadb-audit`, conditions + exact filter, prefilter strings, jq templates
      + argument building, file choice by mtime, streaming aggregation with caps, IP masking, MCP tool texts;
      self-test cases + unit tests; row in `00-project.md` Layout
- [ ] `molecp-ssh::remote_cmd`: probe, list, tail, window, grep (reduced) and jq-run templates as fixed scripts with
      positional parameters; self-test cases for hostile values
- [ ] `molecp-data::logs`: log sessions over the session master (like `engine::files`), probe + mode, run, stream,
      decompress, parse, aggregate, limits, cancel; `mysql-table` through `db.rs`; detection (nginx config on
      request, MySQL variables)
- [ ] Control socket ops + `molecp-cli --mcp` tools `list_log_sources`, `access_logs`, `search_logs`,
      `aggregate_logs`, `tail_log`; approval dialog; MCP activity log entries; server instructions
- [ ] App commands + UI: connection editor (module form, "Detect logs…", mode badge "jq 1.7 – full" / "no jq –
      reduced"), AI Assistants → Sources (log sources, access, end access), Data tab source `log:` (grid, time
      window, field filters, sort, export, Group by)
- [ ] Mocks (`lib/mock*.ts`); Reset: nothing new on disk (file lists stay in memory)
- [ ] `testenv/`: see below; connections `dev-logs-web-key`, `dev-logs-nojq-key`, `dev-logs-sftp-key`,
      `dev-mysql-logs`; checks in `check_all`; README rows
- [ ] Docs: user guide section + screenshots (mock data), CHANGELOG, ADR index

### Test environment (`testenv/`)
- `testenv/logs/generate.py` (deterministic, seeded): synthetic nginx traffic over three days – JSON access log,
  `combined` access log and error log for the same requests, rotation (`.1`, `.2.gz`), 404 bursts from known
  addresses in 192.0.2.0/24 and 198.51.100.0/24, slow requests, a few broken / hostile lines (control characters,
  a 1 MB line, prompt-injection user agents, quotes); writes `expected.json` with the exact counts for the test
  questions (top 404 IPs per window, 5xx per hour, slowest paths).
- `logs-web`: sshd + the generated logs under `/var/log/nginx/` (group `adm`, the test user is a member), **jq
  installed** → full mode. A real nginx is not needed for the files; one small nginx serving `web-internal` with a
  JSON `log_format` checks that the real output parses.
- `logs-nojq`: BusyBox-based sshd with the same files, no jq → reduced mode; one file without read permission
  (error message).
- `sftp-only` gets a copy of the access log → minimal mode.
- `db-mysql`: `log_output=TABLE,FILE`, slow log (`long_query_time=0` for a test schema), general log, JSON error sink;
  a test user with SELECT on `mysql.slow_log` / `mysql.general_log` / `performance_schema.error_log`.
- `db-mariadb-audit`: MariaDB with `server_audit` (CSV to a file), reachable through `logs-web` or its own sshd.
- End-to-end test `rust/crates/data/tests/logs_e2e.rs` (`MOLECP_TEST_LOGS_*` variables): every test question in every
  mode equals `expected.json`; hostile values from the checklist return a refusal or an empty result, never a
  command error that shows execution; Cancel ends the remote process (`ps` in the container).

## Verification
- `tests/regression.sh` (round trip with the new module, golden configs of the other modules unchanged), self-tests.
- Parser tests with generated sample lines per format, including broken and hostile lines.
- End-to-end against `testenv` as above; transfer measured: jq mode only the result, reduced mode ≈ compressed
  prefiltered size.
- MySQL table logs: statements pass `ReadOnlySQL`, run in a read-only transaction; MariaDB too (ADR 0051 setup).
- UI: Data tab against the mocks, screenshot; CPU while a long aggregation streams.
- Not testable here: real production log sizes and server load – the user tries a big access log in both modes and
  reports times.

## Open points
- Default limits (200 MB compressed transfer, 5 min, 200 rows / 256 KB for AI answers) – fine?
- `mask-ips` only for AI answers, or also an option for the Data tab / exports?
- SFTP-only logins: is the minimal mode needed for the team's servers?
- Monitor (ADR 0058) could later alert on log counts ("> 500 × 5xx in 5 min") – separate decision.
