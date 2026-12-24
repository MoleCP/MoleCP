# 0077 Database logins are set up where they fail
**Status:** accepted (2026-12-24, with the user – mockups first). Extends 0019 (personal logins), 0027 (Data tab), 0035.

**Context (translated):** a denied Redis module showed the server's error and a sentence with the path Connections →
connection → module → Your settings → Login. "Could such messages link to the matching configuration, so the login is
added quickly?" – and: the login window must say that the login is private and never exported.

**Decision:**
- **The error is typed, not a text.** `DataError::LoginDenied(LoginProblem)` (`molecp_data::db`): `missing` (no login
  assigned), `password` (none saved for it), `rejected`; title, one sentence, the server's words apart. The UI picks the
  action from it (`DatabaseLoginError.vue` in every pane and the sidebar). AI assistants keep the text with the path
  (`access_denied_hint`) – they cannot click.
- **One login window** (`DatabaseLoginModal.vue`) for the Data tab, Connect, Connections and Settings. From an error it
  also offers the saved logins. It says on top that user and password stay on this computer. After "Save and Retry" the
  denied reads run again; that is safe, everything the Data tab sends is read-only.
- **The window's state lives in the tab's store**, not in the error: a table list arriving meanwhile replaces the error
  and would close the window while the user types.
- **"Open in Connections"** opens the module with the login marked (`open_database_login`, `focus=login`).
- **"Test Login"** (`db::test_login`) tries typed values without saving them, once per click: `SELECT 1`, Redis `PING`
  (`NOPERM` = logged in, only not allowed), MongoDB `show dbs` in a shell of its own (`ping` answers without a login).
- **Connect shows a denied login at the module** (`ForwardView.login_issue`) – only after the server refused the table
  list, never as a guess: MySQL `auth_socket` and an open Redis need no login. One refused query is no reason (it may
  lack one right). Kept in memory; a stored "no access" list is recalled on connect
  **without** another login attempt while it is fresh (a day, as before).
- **A changed login forgets the denial** (`CatalogUpdater::login_changed`), including the stored "no access" list: it
  counted as fresh for a day, so a login set up while the tunnel was down stayed "no access".
- **Redis without a user name** is the user `default` (`logins::checked_user`). Redis and MongoDB messages no longer name
  the SSH user, which is never sent there.

**Rejected:** a login window that opens on its own after an error (it would catch the user's typing; windows open only on
a click – rule 00).
