# 0031 Several databases per server: one database source per MySQL/PostgreSQL forward
**Status:** accepted (2026-11-24) – extends 0016, 0019, 0025 and 0027

**Context:** The Data tab, MCP, the data catalog and database logins used only the **first** MySQL/PostgreSQL forward
of a server. Servers run several instances (MySQL + PostgreSQL, two MySQL with different logins – password over TCP
and `auth_socket` over the socket); the test host `dev-password1` showed it: only MySQL appeared, PostgreSQL was
unreachable, and its login could not be set separately.

**Decision:**
- Every forward whose `ForwardEntry::engine` is MySQL/PostgreSQL is a **database source**
  (`molecp_core::models::DatabaseSource`, from `ServerEntry::database_sources`). Its id is the unit of the Data tab
  (server picker, query tabs, hidden columns, filter history), MCP (`list_servers` entries, `server` argument),
  catalog files and login assignments (`databaseLoginAssignments`).
- Id: the server's **first** database keeps the **server id** – everything saved before (catalog files, login
  assignments, query tabs, MCP habits) keeps working without migration. Further ones are `<server>/<forward label>`
  (`dev-password1/postgres`); `<server>/forward<n>` (n = position, 1-based) when the label is not unique among the
  server's forwards or not a valid name. `/` occurs in no server id; `<server>/<label of the first>` also finds the
  first one. MCP matches `<alias>/<forward>` case-insensitively like aliases.
- Tunnel, SSH login, Connect selection and the MCP approval stay per **server**: a database's tunnel state is its
  server's (`data-tunnel-status` carries the server id, the UI applies it to every database of the server). A tunnel
  connect collects the catalogs of the databases behind it (`CatalogUpdater::update_tunnel`, see the addendum); user
  actions collect one (`update_source`).
- Catalog file of a further database: `catalog/<server>@<forward>.json` (`@` occurs in no server id, `_` does).
- The Servers tab shows one login picker per database forward (also with MCP off – the Data tab uses the logins too);
  Settings → **Databases** lists the logins (edit, password, used by) and the mysql/psql client paths. "Access
  denied" answers (Data tab, catalog, MCP) say which login was used (assigned login / SSH user via `auth_socket`) and
  where to change it (`molecp_data::db::access_denied_hint`).

**Consequences:** Keys depend on the forward label (renaming the forward in servers.yaml loses that database's login
assignment and catalog – like port overrides depend on the forward position). Renaming a server in the Servers tab
moves `old/<forward>` assignments to `new/<forward>`. MCP processes of older versions still see one entry per
database; old ones only knew server ids, which still name the first database. `testenv`: `dev-password1` is a
multi-database host (MySQL with password, PostgreSQL, second MySQL `mysql-socket` with `auth_socket` only –
`db-mysql-socket`, uids shared with the `pw` container).

**Rejected:** one entry per server with a database switch inside the Data tab (logins, catalogs and MCP would still
need a per-database key, and the AI assistant could not name the database); keys by forward position only (`#n` like
port overrides – unreadable for AI assistants and in the UI); renaming the first database to `<server>/<label>`
(would orphan every saved assignment and catalog).

**Addendum 2026-12-01 – catalog on tunnel connect:** the connect hook collects only the databases behind the tunnel
that connected (module key `<server>+<module>`, ADR 0033; a plain server id = all of them) and only when the catalog
is missing or older than a day (`force = false`, `catalog::MAX_AGE`). Before, every module tunnel and every automatic
reconnect (network change, dropped tunnel) forced a run for all connected databases of the server – the Data tab's
tree reloaded without a visible cause (user report, translated: "I still get reloads here and there and don't know
where from"). Forced runs stay for user actions and hints of a changed schema: the Reload button, MCP
`refresh_catalog`, a login change, "unknown table" answers.
