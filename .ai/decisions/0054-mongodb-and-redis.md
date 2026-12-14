# 0054 MongoDB and Redis as database engines
**Status:** accepted (2026-12-02) – extends 0027, 0031, 0052
**Context:** The user asked to onboard MongoDB and Redis into MCP and the Data tab (translated: "path B – own engines,
right away including the Data tab and Docker containers to test"). Path A (a remote MCP server per database, ADR
0034/0036) was not chosen: the Data tab could only show its tools, and whether it reads only would be the foreign
server's decision. Everything so far is SQL (`ReadOnlySQL`, `TableQuery`, lexer, catalog queries).
**Decision:**
- `engine: mongodb` / `engine: redis` – database modules like the others: a tunnel to `host:port` (a socket target is
  refused), local ports 48xxx, logins of ADR 0031 (MongoDB: the login's database is the **authentication database**,
  `admin` when empty – the URI meaning of the path; Redis: an ACL user, empty / `default` = plain password, the
  database is the db number). `tls: require` = TLS without the certificate check (the clients only see 127.0.0.1),
  `verify` refused like for MySQL.
- Clients on this computer, no driver library (ADR 0001): `mongosh` and `redis-cli`, each a Requirements entry with
  its own usage flag and a path in Settings → Databases (`mongoshPath`, `redisCliPath`).
- **No text is ever evaluated.** mongosh runs only the fixed script `molecp_sql::mongo::SCRIPT` (`--nodb --norc --eval`,
  no user text in argv). The request arrives on stdin as JSON, built by MoleCP from the checked request; the script
  calls one driver read method per operation. Users and AI assistants write shell syntax that MoleCP parses itself
  (`molecp_sql::mongo::parse`): `db.<coll>.find(filter, projection).sort().skip().limit()`, `findOne`, `aggregate([…])`,
  `countDocuments`, `distinct`, `getIndexes`, `show dbs`, `show collections`, `db.getSiblingDB("x")…`,
  `db.getCollection("…")`. Arguments are documents: JSON plus bare keys, '…', `ObjectId`, `ISODate`, `new Date`,
  `NumberLong/Int/Decimal`, `UUID`, `/regex/` – no identifiers, expressions or functions. Refused anywhere in a
  document: `$where`, `$function`, `$accumulator`, `$code` (server JavaScript), `$out`, `$merge` (writes),
  `$changeStream` (never ends); duplicate keys refused. The check runs again on the request right before the client
  (`DatabaseConnection::mongo_documents`). MongoDB has no read-only session – recommend a user with the `read` role.
- Key order is meaning in MongoDB (`sort({b: 1, a: 1})`, pipelines, index keys, result columns): requests and results
  use an own ordered document type (`mongo::Doc`) – `serde_json`'s map sorts keys (no `preserve_order` in the build).
- Redis: one command of an allowlist (`molecp_sql::redis::READ_COMMANDS`, read-only subcommands for `OBJECT`,
  `MEMORY`, `XINFO`) per request; refused with a reason: `KEYS` (blocks the server), `EVAL*`/`FCALL*` incl. `_RO`,
  blocking reads (`BLPOP`, `XREAD`), `SELECT`, `MONITOR`, subscriptions, `STORE` arguments. Text is split like
  `redis-cli` (`sdssplitargs`), the client gets MoleCP's re-quoting of the checked words on stdin (`\xHH` for every
  unusual byte) – what is sent is exactly what was checked. Password only in `REDISCLI_AUTH`, every other `REDISCLI*`
  variable removed. Recommend an ACL user with `+@read -@dangerous`.
- Output: `redis-cli --json` (readable text); the key browser's `SCAN` uses `--quoted-json` and decodes its escapes
  back to bytes, so keys with any bytes can be read again. `redis-cli` exits 0 in stdin mode even on login failures –
  a reply count below the command count is the failure, stderr names it.
- Data tab: MongoDB collections are tables (`database.collection`), the filter is a document, sort / skip / limit page
  it, Count = `countDocuments`, Structure = fields of 200 sampled documents (types, how often present) + indexes.
  Redis: key groups by the part before the first `:` (`user:*`, keys without `:` under `*`) per database (`db0`) are
  tables; the key browser scans (`SCAN … MATCH`, at most 200 rounds / 10,000 keys) and shows key, type, TTL, size,
  memory and a value preview (string 4 KB, 50 elements); the filter is a glob pattern that replaces the group's; sort
  by key over the scanned keys, other columns within the page. Query tab: MongoDB runs the block under the cursor
  (blank lines separate requests), Redis the line; no SQL completion, function help, Format, quick filters or "Open in
  Query" (they build SQL). Schema overview: not offered.
- Catalog (names and types only, never values): MongoDB one script run – every database except admin/config/local,
  collections and views, `estimatedDocumentCount`, fields of 20 sampled documents; Redis `INFO keyspace` → up to 16
  databases, 10,000 scanned keys each grouped by prefix, the type of one key per group, a hash's field names as columns.
- MCP: the existing tools – `query`'s `sql` carries the MongoDB request / Redis command (tool texts and server
  instructions say so), `browse_table` takes `database.collection` / `db0.prefix:*` (split at the first dot) with a
  filter document / key pattern, `describe_table` reads MongoDB indexes live. No new tool names: assistants already
  know the four, and the check is the same one the Data tab uses.
- mongosh runs with its own home folder (`<app runtime folder>/mongosh-home`, 0700, removed by Reset) whose config
  turns telemetry and log files off (`mongo::SHELL_CONFIG`). `DO_NOT_TRACK=1` alone was ignored: mongosh sent
  telemetry and wrote one log file per run to `~/.mongodb/mongosh` (seen 2026-12-02) – the user's own mongosh
  settings are never touched.
- Tests: `testenv` services `db-mongo` and `db-redis` (modules `mongodb` 48903 and `redis` 48904 on
  `dev-postgres-key`; the `dev` users may write on purpose), `crates/data/tests/mongo_e2e.rs` and `redis_e2e.rs`.
**Consequences:** two more clients to install; MongoDB requests are a subset of the shell (pipelines incl. `$lookup`
work, JavaScript helpers and variables do not); Redis counts over a
pattern are approximate beyond 200 SCAN rounds.

**Addendum 2026-12-02 – mongosh kept open, login over stdin** (user, translated: "can mongosh be kept alive … tie it to
Connect"): a shell start costs ≈ 0.6–1 s, a running shell answers in milliseconds. `molecp_data::mongo_session` keeps
one shell per tunnel + client + login and sends it one request per line; the fixed script loops over its stdin and
ends every answer with a marker line (`mongo::END_MARKER`). Every request is still checked in Rust right before it is
written. The password reaches the shell only as the first stdin line (`mongo::login_line`) – never argv or the
environment, also for single runs – and the script forgets it after connecting. The shell lives only while its
module's tunnel is connected (no idle timeout – the user ties it to Connect): the app checks every second and ends it
when the tunnel is down or the saved passwords are locked (a request needs the unlocked password anyway); a changed
password, a login error, a timeout, too much output or a dead shell end it as well; Reset and quit end all. Requests to
one shell run one after another. The CLI keeps the one-shell-per-request mode.

**Addendum 2026-12-02 – no Query pane for Redis; "Open in Data" from the activity** (user, translated: "does Redis
in the Query tab make sense at all? … the Data Browser itself should be enough"):
- The Data tab offers no Query pane for Redis sources (`hasQueryPane` in the browser store; `data_query_open` refuses a
  Redis source). MCP `query` keeps single read commands for AI assistants – same allowlist.
- The activity log of a Redis `browse_table` carries details `engine`, `table` and `pattern` (every database call now
  logs `engine`). Its row offers **Open in Data** (`data_table_open`, event `data-open-table`, or `openTable` in an
  extra window's start state): the key group with the pattern in the filter field, read right away – a key browser
  page is the same read as a click on the group (user 2026-12-03, translated: "can be loaded directly"). Before, "Open in Query" copied the logged `SCAN … MATCH` line – a display text, not a command –
  and Redis answered "invalid cursor".
- "Open in Query" (SQL, MongoDB) puts the caret into the editor and never runs the statement (user 2026-12-02,
  translated: "definitely do not run it directly").
- Install commands: `mongosh` from MongoDB's packages / the AUR (`mongosh-bin`) instead of npm; `clickhouse` and
  `mongosh` are also found in `~/.local/bin` (single-binary downloads); remarks are shown next to a command, never in it.

## Addendum 2026-12-14 – own RESP client instead of redis-cli
`redis-cli` has no official Windows build (ADR 0064). Redis modules without TLS now use an own minimal client on
every OS: `molecp_sql::resp` (pure RESP2/RESP3 codec – claimed sizes capped by the answer limit, nesting depth 32,
self-test `redis: own client`) and `molecp_data::redis_client` (TCP to `127.0.0.1:<tunnel port>`, `HELLO 3` with
`AUTH`, falling back to `AUTH` for servers before 6, `SELECT`, deadline and byte cap per run). The command allowlist
(`molecp_sql::redis`) stays unchanged in front of it, and `redis::reply_of` turns replies into the same `Reply` the
redis-cli JSON output gave (keys as `repr` text, read back byte for byte), so key browser, catalog and MCP did not
change. The password goes over the socket only, buffers are zeroed. A module with `tls` other than `prefer` still
uses `redis-cli --tls` (no TLS library in `molecp-data`); Requirements lists `redis-cli` only for those.
