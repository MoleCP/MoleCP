# Data rules for AI assistants: excluded tables, columns and API fields
Status: done in code 2026-12-26 – ADR 0083 (see Differences)
Mockup: `mockups/ai-data-rules.html` (Data Catalog, suggestions, module editor, disappeared column, answers, Activity, API
fields, import, file)

## Goal
User (2026-12-26, translated): "I have just put excluding tables or columns (or other data points, e.g. in APIs) on my to-do
list." Today a database is open to AI assistants as a whole or not at all (`ai: auto | named | off`). A connection should be
able to name tables and columns that no assistant reads, while the rest stays usable. The Data page is not affected.

## Decisions
1. **Exclude only, no masking** (user: "if in doubt I would leave masking out"). The prototype showed why: with `'***'` in
   place of the values, `SELECT COUNT(*) … WHERE email LIKE '%@example.com'` returned 0 instead of 60 – a wrong answer without
   an error. A refusal is honest.
2. **The rule belongs to the connection, not to the glossary.** The glossary explains data, may be missing or outdated and can
   be changed by proposals of assistants (ADR 0065). `connections.yaml` already holds `ai:`, `exclude` (API) and `mask-ips`.
3. **Format:** `exclude:` on a database module, entries `schema.table` or `schema.table.column`; `*` stands for a whole part
   (`*.*.email`), no partial wildcards. PostgreSQL: schema of the module's database. Compared case-insensitively. Later on API
   modules: `exclude-fields:` (`exclude` there already means operations).
4. **File version 2 only when a file holds data rules.** Older apps ignore unknown keys and would drop the protection
   silently; version 2 makes them refuse the file. Files without rules stay version 1.
5. **Device rules** (`settings.json` → `dataRules`, per source id) only add exclusions, they never undo a team rule. Never
   exported.
6. **Token check on our own lexer, no SQL parser** (`sqlparser` was tested, see Prototype). Refuses whatever it cannot
   follow – only for databases with rules, all others behave exactly as today.
7. **Moved and renamed columns** (user, translated: "what happens when the column moves to table b in a refactoring?"):
   - A column is excluded in **every table** by default (`*.*.email`); "only in this table" is preselected for very common
     names (`id`, `name`, `status`, `type`, …).
   - **An excluded table or column has disappeared** → every table and column that is new since the last confirmed structure
     waits for the user's review and is refused until then. This counts per target, not per rule: `*.*.email` with two
     matches still loses one when `customers.email` becomes `contacts.address`. No review when a rule already covers the new
     place (same column name).
   - **Current structure:** a query on a database with rules is checked against a structure read just before it. If that
     fails, the query is refused.
   - **Strict mode** `new-columns: review`: everything new waits, always. Also covers a column that was copied under another
     name while the old one stays.
8. **What the assistant learns:** excluded names are left out of `find_data`, `describe_table`, keys and catalog texts, with one
   neutral line ("Some columns are not available to AI assistants."), so it does not call the list complete. A statement with an
   excluded name: "email is not available." `SELECT *` is refused with the list of usable columns.
9. **Assistants never see or change the rules:** `read_config` leaves them out, a proposal that contains or would drop them is
   handled so that the existing rules stay; adding rules by proposal is refused as well.
10. **Loosening is a risk** in the import review and in Connections → Versions… → Restore ("AI assistants can read more: …").
11. **Engines:** MySQL, MariaDB, PostgreSQL first. `exclude` on another engine is refused by `Connection::problem` – never a
    rule that looks active and does nothing.
12. **Honest wording:** it prevents accidental access. The hard limit is a database user without these rights; the editor
    offers GRANT statements to copy (never run).

## Prototype (2026-12-26, outside the repo)
Three variants against PostgreSQL 16, MariaDB and MySQL 8.4: about 60 typical queries, 43–63 attacks and about 3000 generated
variants per engine. Oracle: every accepted statement ran on two databases that differ only in the protected values – another
result is a leak (a third copy filters out random row order).

| | Tokens, exclude | `sqlparser`, exclude | `sqlparser`, mask |
|---|---|---|---|
| Leaks | 0 | 0 | 0 |
| Refused without need | 2–3 of about 60 | 0–1 | 0–1 |
| Wrong result without error | – | – | yes |

27–51 of the attacks leaked without rules. The check takes well under 1 ms in most cases. `sqlparser` stays an option when the
token check turns out too strict: it replaces each protected table by a subquery without the excluded columns, so `SELECT *`
works. It would be a new dependency (ADR + the user's OK) and brings a C / assembler build step (`psm`) with its default features.

Limits: the queries were written for the test, not taken from real assistants; only some hundred generated variants per engine
were valid SQL; views and functions were given by hand.

## The check (from the prototype)
Order in `query` / `browse`: `variables::prepare_script` → **data rules** → `read_only::check` as the last step (rule 30). The data
rules only accept or refuse, they never change the statement.

Refused anywhere in the statement, for a database with rules:
- an excluded table or a view that reads excluded data; a table or column waiting for review
- functions that are not built in, and built-in ways around the names: SQL in strings (`query_to_xml`, `ts_stat`, `dblink`,
  `crosstab`), files (`pg_read_file`, `load_file`), `get_raw_page`
- statistics and activity with sample values: `pg_stats*`, `pg_statistic*`, `pg_stat_activity`, `pg_stat_statements`,
  `column_statistics`, `processlist`, the schemas `mysql`, `performance_schema`, `sys`
- `U&"…"` names

Refused when the statement uses a table with excluded columns:
- the name of an excluded column, unless qualified with the alias of another table (`n.email`)
- `*`, except `COUNT(*)`, `EXISTS (SELECT * …)` and multiplication; `NATURAL JOIN`
- the whole row (PostgreSQL): `SELECT c`, `row_to_json(c)`, `c.to_jsonb`, `(c).x`, an alias with a column list `c(a, b, …)`, a join
  in parentheses with an alias, `ONLY`, `TABLE x`, `TABLESAMPLE`
- non-ASCII names, and any table position or token after the table name the check does not know

`"x"` counts as a name on MySQL too (`ANSI_QUOTES`).

## Steps
### 1 – Rules and check (pure)
- [x] `core/src/data_rule.rs`: parse / text / match of an entry, shared by the connections check and the SQL check.
- [x] `core/src/connections.rs`: `exclude`, `new-columns` on `DatabaseModule`; read, write, `problem` (syntax, engine), version 2
      only with rules; editable YAML blocks.
- [x] `core/src/sharing.rs`, `proposal.rs`, `versions.rs`: risk "AI assistants can read more: …", decision 9.
- [x] `sql/src/data_rules.rs`: `Structure` (tables, columns, views with their sources, functions) + rules → `check(sql) ->
      Result<AiStatement, Refusal>`. `AiStatement` can only be made there; the refusal holds the neutral text and, separately,
      the rule for the user.
- [x] `sql/src/data_rules.rs`: structure comparison – lost targets, new items, hints by name and type.
- [x] Self-test cases: every attack class above, the harmless queries, the comparison. Fixture + golden update.
### 2 – Backend
- [x] `data/src/db.rs`: structure query per engine, incl. view dependencies (PostgreSQL `pg_depend` / `pg_rewrite`, MySQL
      `VIEW_TABLE_USAGE` + `VIEW_DEFINITION`, MariaDB `VIEW_DEFINITION`; also views on views) and functions. A view whose
      sources cannot be read counts as excluded.
- [x] Confirmed structure and waiting items in `data-rules.json` in the data folder (0600, names only). Clear Cache keeps it
      (without it a lost column would go unnoticed); "Clear Cache & Config" removes it (`data/src/reset.rs`).
- [x] `data/src/control.rs`: `query`, `browse` (explicit column list instead of `*`; filter and order go through the same check),
      `structure` (keys), `refresh_text`. The run of an assistant's statement takes an `AiStatement` when the source has rules.
- [x] `data/src/mcp_stdio.rs`: the one `load_catalog` closure returns the catalog without excluded and waiting items – covers
      `find_data`, `describe_table`, `list_servers`. Glossary `tables` / `columns` of excluded items left out too.
- [x] `data/src/mcp_log.rs`: status `Excluded` with the rule in the detail; `data/src/proposals.rs`: decision 9.
- [x] No baseline yet (first use, new computer): the first structure becomes the baseline. If a rule matches nothing in it, the
      whole database waits for one confirmation – a team file may be older than the refactoring.
### 3 – UI
- [x] Data Catalog: column "AI assistants", menu, filter, suggestions by column name (picture 1, 2).
- [x] Module editor: rule list with "Matches now", strict mode, Copy GRANT Statements (picture 3).
- [x] Disappeared column: notice in Data Catalog, entry in Sources → To Review with badge, dialog (picture 4).
- [x] Activity detail, import review, Versions (picture 6, 8). Mocks, `tests/unit`, `tests/ui`.
### 4 – API fields (own pull request)
- [x] `exclude-fields`: field name at any depth, or a path (`customer.iban`). Removed from the parsed JSON before
      `answer_text` cuts it, also in error answers; an answer that is not JSON is refused while rules exist.
- [x] `api_describe` without these fields; request parameters with such a name refused (a filter reveals values).
### 5 – Documentation
- [x] ADR 0083, rules `00` (modules, files), `30` (Read-only SQL), `40` (format), user guide, `CHANGELOG.md`.

## Verification
- `tests/regression.sh`; version 1 files stay byte-identical; a version 2 file is refused by the previous release.
- End-to-end per engine with the two-database oracle as an ignored-by-default test like `mysql_e2e.rs`, databases from `testenv`.
- Refactoring test: exclude `customers.phone`, move it to `contacts.phone_number` with the tunnel up → refused before any catalog
  update, the notice appears; the same with `*.*.phone` and the same name → excluded without a review.
- Timing of the structure query on a database with some thousand tables (MariaDB opens each table for `information_schema`).
- The user: a normal working day with an assistant on a database with rules – which harmless queries are refused?

## Differences to the plan
- No own `exclude-fields` per device: an API field rule is always in the connection.
- The check allows more than the prototype: `SELECT *` over subqueries and tables without excluded columns, index hints, joins in
  parentheses without a name, aliases like the table's name. One of about 60 usual queries is still refused (`SELECT *` in a CTE).
- State and own rules are keyed by `<connection>/<module>`, not by the source id: that changes when a database module is added
  before another one, and the rules would move to the wrong database.
- The structure query took 0.13 s (PostgreSQL), 0.22 s (MySQL 8.4) and 0.33 s (MariaDB) with 3000 tables on a local server – kept
  before every statement.
- The Data Catalog menu lists the four choices directly (every table / only here, for the team / this computer).
- Limited testing: a real assistant on a real database, and the UI in the real app, are still to do.

## Open points
- A schema change between the structure query and the statement remains possible (milliseconds).
- A database login with fewer rights sees fewer tables: a rule can look "lost" on one computer only. The dialog should name
  this cause.
- Functions of extensions (PostGIS) are refused with rules – maybe a list of allowed functions.
- Not covered: values copied into a JSON or free text column (without strict mode), SQL dumps in file sources, server logs,
  databases behind remote MCP servers. The editor text must not promise more.
- ClickHouse, SQLite, MongoDB (fields), Redis (key patterns), log fields: later, each with its own check.
