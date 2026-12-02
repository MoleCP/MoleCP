# 0051 MariaDB as its own database engine (MySQL dialect)
**Status:** accepted (2026-12-01, extends 0027, 0031)
**Context:** The user wants more database types for a broad audience (translated: "MariaDB, SQLite, ClickHouse").
MariaDB already worked as `engine: mysql` – same protocol, the MySQL dialect for everything MoleCP sends
(`information_schema`, `START TRANSACTION READ ONLY`, backticks). But users look for "MariaDB" in the editor, MySQL's
client lacks MariaDB's ed25519 / PAM logins, and the install hint pointed at the wrong client.
**Decision:**
- `engine: mariadb` in connections.yaml (`DatabaseEngine::Mariadb`, title "MariaDB", kept on save and in exports).
- Everything dialect-related treats it as MySQL: `DatabaseEngine::is_mysql()` – read-only check, quoting, lexer,
  completion, variables, structure/overview/catalog queries, client arguments, error classification. The read-only
  rules never loosen for it (self-test `mariadb: MySQL read-only rules and quoting`).
- The UI keeps two dialects: DTOs send `dialect_name()` (`mysql` / `postgresql`); only the connection editor knows
  `mariadb` (`EngineDraft::Mariadb`, `DraftEngine` in api.ts). MCP `list_servers` names the engine as in the file.
- One client setting for both (`mysqlPath`; candidates include `mariadb` binaries). Settings → Requirements / Databases
  name it "MariaDB client" with MariaDB's install command (`brew install mariadb`, `mariadb-client`) when no MySQL
  module needs a client.
- Verified end to end: `crates/data/tests/mysql_e2e.rs` with `MOLECP_TEST_MYSQL_ENGINE=mariadb` against MariaDB 10.11.
**Consequences:** SQLite and ClickHouse need their own transport, dialect and catalog queries – separate work
(ADR to follow), not part of this engine variant.
