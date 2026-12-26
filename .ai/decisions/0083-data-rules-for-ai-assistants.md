# 0083 Data rules: tables, columns and API fields AI assistants never read
**Status:** accepted (2026-12-26). Extends 0015 / 0025 (MCP), 0033 (connections), 0060 (API modules), 0065 (proposals).
Plan with the prototype's numbers: `../plan/2026-12-ai-data-rules.md`.

**Context:** A database was open to AI assistants as a whole or not at all. The user wants to exclude single tables and columns
(and fields of API answers), and asked what happens when an excluded column moves to another table in a refactoring.

**Decision:**
- **Rules in the connection** (`exclude:` on MySQL / MariaDB / PostgreSQL modules: `schema.table`, `schema.table.column`, `*` for a
  whole part; `exclude-fields:` on API modules), not in the glossary: that explains data, can be missing, and assistants may
  propose changes to it. Own rules of a device (`dataRules` in the settings, key `<connection>/<module>`) only add.
- **Exclude, never mask.** With masked values `COUNT(*) … WHERE email LIKE …` gave 0 instead of 60 without an error. A refusal
  is honest.
- **`molecp_sql::data_rules` is the one check**, on the tokens of our own lexer. It accepts or refuses, never rewrites, and refuses
  what it cannot follow. Order: `variables::prepare_script` → `read_only::check` → data rules → `read_only::check` (must return the
  same text). Only `data_rules::statement` makes an `AiStatement`, and `run_for_assistant` takes nothing else.
- **Views** are closed when their own SELECT would be refused, or when the login may not read their definition. **Partitions** and
  inherited tables take the rules of their parents. **Functions** that are not built in are refused (except those of a fixed
  list of extensions that only work on their arguments).
- **The structure is read right before every statement** of an assistant (one client run; 3000 tables: 0.1–0.35 s). Without it
  nothing is sent.
- **A disappeared table or column holds everything new back.** The structure confirmed last is kept in `data-rules/` (names
  only). Per item, not per rule – a rule for every table with two matches still notices one that is gone – and not when a rule
  covers the new place already. `new-columns: review` holds new items back always. A first look at a database that lacks a table
  a rule names closes all of it: the shared file may be older than the database.
- **The UI prefers `*.*.<column>`** (every table), except for very common names.
- **File version 2 only with rules**: older apps ignore unknown keys and would drop the protection; they refuse version 2.
- **Neutral answers**: names are left out of catalog, keys and glossary with "some columns are not available"; refusals name only
  what the assistant wrote. The rule stands in the activity log (status Excluded).
- **Proposals (0065) cannot touch rules**: `read_config` leaves them out, a proposal keeps them and may not rename or remove
  their module. Loosened rules are a risk in the import review and in Versions.

**Consequences:** `SELECT *` on a table with excluded columns is refused with the list of usable ones. Names can still appear in
`information_schema` and error texts – they are not the secret. It prevents accidental access; the hard limit is a database
user with limited rights (Data Catalog → ⋯ → Copy GRANT Statements, never run by MoleCP).

**Not covered:** values copied into a JSON or text column (without strict mode), SQL dumps in file sources, logs, databases
behind remote MCP servers, own operators of PostgreSQL. The order of
rows a query does not sort can depend on an index of an excluded column.

**Rejected:** `sqlparser` (new dependency with a C / assembler build step, for one refusal less in about 60 queries; it stays the
option if the check turns out too strict); masking in the result (aliases and filters already used the value); rules per glossary
term; a warning only when a rule loses its match (the data would be open until somebody reads it).

## Addendum 2026-12-26: ClickHouse, SQLite and Redis
**Fixed first:** words after a table that a server accepts as an alias without AS (`FROM customers full` on MySQL, `… set` on
PostgreSQL) were read as the next clause, so `full.email` passed. The list of such words is now per engine (`after_table`), after AS
every word is the alias, and such a word used as `word.` refuses the statement.

**For every SQL engine:** `x IN table` introduces a table; a column the server computes from an excluded one is excluded too (by
the text of its expression).

**ClickHouse** – the same check with a structure of its own: Distributed / Buffer tables share the rules of the table behind them,
Merge and Dictionary tables are closed (what they read cannot be told), a materialized view closes its target table, `.inner` tables
are always closed. Table functions only from a fixed list (`numbers`, `values`, …); `COLUMNS('…')`, `merge`, `dictGet`, `SETTINGS` and
`system` tables beyond names are refused. A nested column `contact.email` goes by `contact` and by `email`.

**SQLite** – schema `main`; strings in the place of a name are names (`c.'email'`). A full-text table that names a table with excluded
data is closed, its shadow tables always. The structure is read with the first statement, not on connect (a copied file is not
fetched for it). No GRANTs: the rules are the only limit.

**Redis** – no tables, so an own check (`molecp_sql::key_rules`) with own rules: key patterns (`*`, `?`; no case, every database) and hash
fields (`user:*->password`). Every command of the read allowlist says which of its words are keys; commands that show a whole
value are refused when a field rule fits its key. `SCAN` and `HKEYS` are the only answers that are changed: key names are often
the secret (`session:<token>`), and refusing `SCAN` would make Redis useless. The answer carries the same sentence whether
something was left out or not, otherwise `MATCH session:a*` finds names letter by letter. No `new-columns`: keys have no structure
that could be confirmed. A rule for the keys of one database only was left out – a number says nothing about its content.

**Checked** against ClickHouse 25.3, SQLite 3.45 and Redis 7.0: every statement of the lists and about 6500 random changes of them per
SQL engine, each run on two databases that differ only in excluded values. One difference: the row order of an unsorted
`LIMIT 1` (see Not covered).

## Addendum 2026-12-26: MongoDB
**Decision:** rules as for SQL (`shop.cards`, `shop.customers.password`, `*.*.email`), a field counts at any depth of a document. An own
check (`molecp_sql::doc_rules`) in two parts, neither is enough alone:
- **The request** is refused when it names an excluded field anywhere (filter, sort, `$path`, `localField`, …; `{email: 0}` in a
  projection is fine). In collections with excluded fields only listed operators pass – none that turns a document into text, a
  number or name/value pairs (`$objectToArray`, `$getField`, `$toString`, `$bsonSize`, `$meta`, `$jsonSchema`, …). So a value never
  leaves its name.
- **The answer** loses the excluded fields at every depth, before it becomes text. SQL refuses `SELECT *` instead: there the
  columns are known and can be named. Documents have no fixed fields, and refusing `find({})` would close the collection.
  This is no masking – the field is missing, and a filter on it is an error, never a wrong number.

**Server errors** end before the first bracket where fields are excluded: `$trim`, `$reduce` and others print the document they could
not work with.

**Collections** are read before every request, with the definitions of views. An open view takes over the rules of what it reads; one
that renames an excluded field, uses an unknown stage or is not readable is closed. `$lookup`, `$graphLookup` and `$unionWith` count for
all collections they read, with one common set of excluded fields. `admin`, `config`, `local` (the replication log) and `system.*` are
refused.

**Disappeared data:** the collections are the structure. A dropped or renamed collection that a rule names holds new ones back, like a
table. A renamed field cannot be noticed – documents are only sampled, and a field missing in a sample means nothing.

**Not covered:** data kept as name and value; the order of whole documents that contain an excluded field (`sort({contact: 1})`).
**Checked** against MongoDB 8.0: every listed operator on documents with excluded fields in several argument forms (about 3500
requests), twice with other excluded values – same answers and errors, no value in either.
