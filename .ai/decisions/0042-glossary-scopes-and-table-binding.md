# 0042 Glossary terms can be scoped to a connection or database, tables can be bound to a database source
**Status:** accepted (2026-11-29) – supersedes in part 0016 ("references without server names")

**Context:** ADR 0016 kept the glossary global: one `glossary.yaml`, tables only as `schema.table`, the catalog
resolves the server so a moved table needs no glossary change. The user (translated): "it should be possible to
dedicate a glossary to a connection/module. Global glossaries must stay possible. It should also be possible to bind
tables to a schema – optional too, because tables get moved etc." Terms like "status 3" mean different things on
different servers, and team rules ("use the replica") often belong to one database. Two equal schema names on two
servers (`shop.orders` on a live and an archive server) were indistinguishable.

**Decision:**
- **Scope per term, one file.** A term gets an optional `scope:` – one value or a list. A value is a connection
  (`reports1` – all its databases) or one database module (`reports1/mysql`, the `<connection>/<module>` of ADR
  0031/0033). Without `scope` a term is **global** (as before). There stays exactly one glossary file per user (own
  copy or the chosen shared file, polling unchanged) – no list of files, no file header, no binding in
  `connections.yaml` or settings: the team keeps one file, a term carries its own binding, and moving a term between
  scopes is one edit.
- A scope value matches a database source when the connection equals the source's server id and, if given, the
  module equals the source's module label (the first database's id is the bare server id, so `reports1/mysql` also
  matches the source `reports1` when its module is `mysql`). Case-insensitive like MCP server names. The control
  socket's server items carry the module label (`module`) for this.
- **`find_data`:** a scoped term is only considered when at least one searched Connect source matches it; its line
  says `(only for reports1/mysql)`. **`describe_table`:** scoped terms only when one of the sources that have the
  table matches. **Team rules (`always: yes`) per scope:** global rules come with every answer as before; scoped
  rules come with `find_data` / `describe_table` when a matching source is involved and with `query` on a matching
  server, prefixed `[only for …]`. `list_servers` and the MCP `instructions` list all rules, scoped ones prefixed
  (the session-start text must not depend on the Connect selection).
- **Table binding:** an entry of `tables:` is `schema.table` (unbound, as before) or a map
  `{table: schema.table, source: <connection>[/<module>]}`. A bound table is looked up on its source first:
  `find_data` / `describe_table` name that source first. When the bound source does not have the table in its
  catalog (moved, renamed, no catalog yet) the catalog lookup works as today and the answer says
  "not on its bound source … (moved?)" – the binding never hides a table. The 50-point glossary bonus of 0016 stays.
- **Untrusted input:** glossary files come from chats. Scope and source values are names
  (`molecp_core::models::is_valid_alias` for each part: letters, digits, `. _ -`, not starting with `-`, at most one
  `/`). Invalid values reject the file on load (like connections.yaml) and are problems in the editor. They only end
  up in MCP answer text and in comparisons – never in a config, shell or SQL.
- **Editor:** the MCP tab's term form gets "Used for" (Everywhere / picked connections or databases, chips) and a
  binding menu per table ("Any server" / the database sources that have the table in the catalog).

**Consequences:** Files without `scope`/bound tables render byte-identically (golden file unchanged for them). Older
app versions reading a new file ignore `scope` (the term becomes global) and read a bound table entry as nothing
(the map has no scalar) – acceptable in the beta. A scope that names a connection the user does not have simply
never matches (colleagues with other access see only global terms). Remote MCP modules (`type: mcp`) are no
`find_data` sources: a scope naming one is valid but matches nothing yet (backlog).

**Rejected:** several glossary files (one per connection) – a file list, several watchers and the question which
file a new term goes to, for no gain over a per-term key; the binding in `connections.yaml` (a team export would
carry glossary decisions, and the glossary is maintained by others); binding only to a schema name without a
source (the schema is already part of `schema.table`; what was missing is the server).
