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
- mongosh keeps its own log under `~/.mongodb/mongosh/` (outside MoleCP's folders, not removed by Reset); requests
  reach it only as JSON on stdin, passwords never. Telemetry is turned off with `DO_NOT_TRACK=1`.
- Tests: `testenv` services `db-mongo` and `db-redis` (modules `mongodb` 48903 and `redis` 48904 on
  `dev-postgres-key`; the `dev` users may write on purpose), `crates/data/tests/mongo_e2e.rs` and `redis_e2e.rs`.
**Consequences:** two more clients to install; MongoDB requests are a subset of the shell (pipelines incl. `$lookup`
work, JavaScript helpers and variables do not); mongosh starts in about a second per request; Redis counts over a
pattern are approximate beyond 200 SCAN rounds.
