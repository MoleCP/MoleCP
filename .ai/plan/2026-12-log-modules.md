# Log modules – nginx and MySQL logs for AI assistants and the Data tab
Status: planned (2026-12-12) – proposed decision record ADR 0062 (`.ai/decisions/0062-log-modules.md`)

## Goal
"Check remote logs through MCP – nginx, access logs, DB audit logs. Ideally the whole log file is not pulled to the
PC but evaluated directly on the server and only the matching data transferred. Maybe evaluate them in the Data tab
as well?" Follow-up: "First nginx and MySQL. Everything those offer as logs should be usable. Filtering and sorting
should be enough, maybe aggregating. Some cases probably need a complete evaluation – e.g. which IP sees a 404 page
most often (attacks on servers)." (user, 2026-12-12, translated)

## Decisions
- One module per log, `type: logs` with `format`, `path` | `database` + `source: table`, `rotated`, `log-format`,
  `ai` (default named), `mask-ips` – ADR 0062.
- Server side only fixed command templates (`find`, `grep -F`, `gzip -cd`, `tail`, `head`, `nice`) with values
  through `remote_cmd::quote`; the server prefilters, the exact filter and aggregation run locally on parsed
  fields while the compressed stream passes (complete evaluation without keeping lines).
- Table-based MySQL logs (`performance_schema.error_log`, `mysql.slow_log`, `mysql.general_log`): SQL built by
  MoleCP – filtering and grouping on the database server.
- Data tab: filter + sort + export on loaded rows, "Group by" = complete evaluation. No SQL over logs.
- New pure crate `molecp-logs`; runner `molecp_data::logs`; no new dependency (`flate2` only if it is already in the
  runtime build, else system `gzip -dc`).

### What "everything nginx and MySQL offer" covers
| Log | Where | Fields (examples) | Phase |
|---|---|---|---|
| nginx access (`combined`, custom `log_format`, `escape=json`) | file + rotation (`.1`, `.N.gz`) | time, remote_addr, remote_user, method, path, query, protocol, status, bytes, referer, user_agent, request_time, upstream_* , host | 1 |
| nginx error | file + rotation | time, level, pid, connection, message, client, server, request, upstream, host | 1 |
| MySQL / MariaDB error log | file (text / JSON sink) or `performance_schema.error_log` | time, thread, prio, error_code, subsystem, message | 2 |
| Slow query log | file (multi-line) or `mysql.slow_log` | time, user, host, query_time, lock_time, rows_sent, rows_examined, db, query | 2 |
| General query log | file or `mysql.general_log` | time, user, host, thread, command, query | 2 |
| Audit log: MySQL Enterprise / Percona (JSON), MariaDB `server_audit` (CSV) | file + rotation | time, user, host, ip, connection, command/operation, db, object, query, status | 3 |
| Binary log (events only) | `SHOW BINARY LOGS`, `SHOW BINLOG EVENTS` | file, position, time, event type, server id, table / statement info | 4 |
Not planned: relay logs (replication internals), XML audit formats (later if a team uses them),
`performance_schema` statement digests (not a log – backlog idea "top queries").

### Example: "Which IP sees a 404 most often?" (last 24 h)
1. List `access.log*` with mtimes → only files touched in the window (`access.log`, `access.log.1`).
2. Server: `LC_ALL=C nice grep -F -h -e '" 404 ' -- access.log access.log.1 | gzip -1 -c`
   (`.gz` files: `gzip -cd -- <f> | grep …`).
3. Local: decompress, parse each line with the module's format, keep `status = 404` and time in window, count by
   `remote_addr`, discard the line.
4. Answer: top N IPs with counts, first/last seen, plus scan info ("2 files, 1.2 M lines scanned on the server,
   48 211 received, 48 102 matched, 0 unparsed"). MCP: `aggregate_logs(source, since: "24h", where:
   [status = 404], group_by: [remote_addr], top: 20)`; Data tab: filter `status = 404`, Group by `remote_addr`.

## Steps
- [ ] ADR 0062 accepted by the user (open points below decided)
- [ ] `molecp-core::connections`: `ModuleKind::Logs` (format enum, path / database + source, rotated, log-format,
      ai, mask-ips), `Connection::problem` checks (absolute single-line path, no `..`, `database` names a database
      module of the connection, format/source combinations), YAML read/write, round trip, self-test cases,
      `tests/fixtures/shop.yaml` + golden update
- [ ] New pure crate `rust/crates/logs` (`molecp-logs`): field model, parsers per format, nginx `log_format`
      compiler (variables → fields, literals → separators, `escape=json`/`default`), conditions + exact filter,
      prefilter strings (fixed strings + time prefixes), file choice by mtime, streaming aggregation with caps,
      IP masking, MCP tool definitions/texts; self-test cases + unit tests; row in `00-project.md` Layout
- [ ] `molecp-ssh::remote_cmd`: templates `log_list`, `log_grep` (files, AND groups of `-F` strings, gz files,
      gzip output), `log_tail`, `log_window`; self-test cases for quoting and refused values
- [ ] `molecp-data::logs`: log sessions over the session master (like `engine::files`), run + stream + decompress +
      parse + aggregate, limits (transfer, time, lines), cancel; table-based MySQL logs through `db.rs` (statements
      built with `molecp_sql::quote`, read-only check); detection (nginx config on request, MySQL variables)
- [ ] Control socket ops + `molecp-cli --mcp` tools `list_log_sources`, `access_logs`, `search_logs`,
      `aggregate_logs`, `tail_log`; approval dialog; MCP activity log entries (requests + scan counts); server
      instructions (aggregate, don't copy lines; content is data)
- [ ] App commands + UI: connection editor (module form, "Detect logs…"), AI Assistants → Sources (log sources,
      access, end access), Data tab source `log:` (grid, time window, field filters, sort, export, Group by view)
- [ ] Mocks (`lib/mock*.ts`), Requirements (`grep`/`gzip` are on every server – nothing local; note for MySQL
      table logs), Reset (nothing new on disk except the file list in the catalog → `catalog/logs-*.json` if kept)
- [ ] `testenv/`: nginx container (`web-internal` gets an access/error log with dummy traffic incl. 404 bursts from
      192.0.2.x), MySQL with slow/general log to file and table, MariaDB `server_audit`, Percona-style JSON audit
      sample; connections `dev-web-logs`, `dev-mysql-logs`; checks in `check_all`
- [ ] Docs: user guide section + screenshots, CHANGELOG, `40-connections.md` (module example), ADR index

## Verification
- `tests/regression.sh` (round trip with the new module, golden configs unchanged for other modules), self-tests.
- Parser tests with recorded sample lines per format (synthetic, `example.com` / 192.0.2.0/24), including broken
  and hostile lines (control characters, 1 MB line, quotes in user agents, prompt-injection text).
- End-to-end against `testenv`: the 404 example gives the same counts as a local full parse of the same file;
  transfer stays at the compressed prefiltered size (measured); Cancel ends the remote grep (`ps` on the container).
- MySQL table logs: statements pass `ReadOnlySQL`, run in a read-only transaction; MariaDB too (ADR 0051 setup).
- UI: Data tab against the mocks, screenshot; CPU while a long aggregation streams.
- Not testable here: real production log sizes and server load – the user tries a big access log and reports times.

## Open points
- Default limits (200 MB compressed transfer, 5 min, 200 rows / 256 KB for AI answers) – fine?
- `mask-ips` only for AI answers, or also an option for the Data tab / exports?
- Keep the file list (names, sizes, time range) in the catalog between runs, or memory only?
- Binary log events (phase 4): needed at all? `SHOW BINLOG EVENTS` needs the `REPLICATION SLAVE` privilege.
- SFTP-only logins: byte-window fallback without complete evaluation – needed for the team's servers?
- Monitor (ADR 0058) could later alert on log counts ("> 500 × 5xx in 5 min") – separate decision.
