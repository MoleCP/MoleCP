# 0035 Personal module settings live in the module ("Your settings")
**Status:** accepted (2026-11-25, supersedes the "Personal settings" placement of 0021 for module settings)
**Context:** Since ADR 0033 a connection has modules, but the per-user settings that belong to one module – database
login (ADR 0019/0031), own local port of a forward, SFTP user and mount point – stayed in the connection's
"Personal settings" section. A colleague adding the BI server's database login looked for it in Connections → connection
→ Modules → Database and did not find it there (2026-11-25).
**Decision:** Every module that has per-user settings shows a block **"Your settings"** in its editor ("only on this
machine – not saved in the connection, not exported; apply immediately"), and its tile shows a one-line summary
(login, a port or mount point that differs from the connection's): database module → login + local port, port
forward / tunnelled MCP module → local port, mount module → SFTP user + mount point. "Personal settings" of the
connection keeps only what concerns the whole connection: Connect selection and SSH identity (ADR 0030).
The settings themselves are unchanged (same keys in `settings.json`: `databaseLoginAssignments` by database source id,
port overrides, SFTP user / mount text) – only the place in the UI moved. The block is shown for the **saved** module
only (matched by the saved connection and the module's tunnel label); a new or renamed module says "Save the
connection first". Its fields stop their input/change events so they never mark the connection draft unsaved.
"Access denied" hints name the new place (`Connections tab → <server> → module “<name>” (<engine>) → Your settings →
Login`).
**Consequences:** One place per thing: the module holds the team's definition and, visibly separated, your own
settings for it. The guide and the Settings → Databases / MCP texts point there.
**Rejected:** showing the login in both places (two places to look, see 0021); putting personal values into the module
draft (they would be saved into connections.yaml and exported).
