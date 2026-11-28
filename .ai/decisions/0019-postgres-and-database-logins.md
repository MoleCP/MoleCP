# 0019 PostgreSQL via psql, personal database logins, queries run in the app
**Status:** accepted (extends 0015)
**Context:** A BI server's repository is PostgreSQL with a read-only user and password; some MySQL servers need a
password user instead of `auth_socket`. Passwords must not end up in the MCP process, in `ps` or in servers.yaml.
**Decision:** The database of a forward is detected from its name/target (`ForwardEntry::engine`: `mysql`,
`mysqld.sock`, `:3306` → MySQL; `postgres`, `pgsql`, `pg`, `:5432`, `.s.PGSQL.` → PostgreSQL). Per user (settings file,
never servers.yaml) there are named **database logins** (`databaseLogins`: name, user, default database; password in
the one Keychain item, account `database <uuid>`) that can be assigned to any number of servers – picker in MCP tab →
Data Catalog with "New Login…" (like favorites). No login = SSH user without password (MySQL `auth_socket`).
The MCP process no longer runs clients itself: `query` goes to the app (control socket op `query`), which checks the
statement again (any local process can use the socket), resolves the login (a locked password asks for Touch ID –
the user's AI assistant asked; automatic catalog updates never prompt) and runs the client off the main thread.
Passwords go to the client via environment (`MYSQL_PWD`, `PGPASSWORD`). PostgreSQL runs `psql -X -w -A` with one
`-c` per statement (sent to the server as is – no psql backslash commands), `BEGIN TRANSACTION READ ONLY`, a cursor
(`DECLARE … CURSOR FOR` + `FETCH n`) as row limit for SELECT/WITH, and `PGOPTIONS` `default_transaction_read_only=on`,
`statement_timeout`; `PGPASSFILE`/`PGSERVICEFILE` = /dev/null. `ReadOnlySQL` got a PostgreSQL dialect (no `#`
comments, no backticks, no backslash escapes, dollar quotes, `SELECT INTO` rejected) that errs towards "code".
The PostgreSQL catalog reads every database the login may connect to (max 20) and names tables
`database.schema.table`.
**Consequences:** Needs `brew install libpq` for PostgreSQL (Requirements tab). MCP processes of older app versions keep
working (they still get `user` for auth_socket servers and fall back to the detected mysql). *(Update 2026-11-28:
the per-server `user` for older MCP processes was removed.)* Not tested against a real
PostgreSQL server in development (no server on the dev Mac) – MySQL with password was tested against a local mysqld.
**Rejected:** handing the password to the MCP process over the socket (any local process could fetch it); passwords in
servers.yaml (shared file); an own wire-protocol client (see 0015).
