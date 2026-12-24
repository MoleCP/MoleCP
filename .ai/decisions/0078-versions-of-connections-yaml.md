# 0078 Earlier versions of connections.yaml, with restore
**Status:** accepted (2026-12-24, proposed to the user and chosen). Extends 0033 (connections store), 0039 (Reset), 0065 (AI
proposals).

**Context:** every save replaced connections.yaml without a copy. A wrong "Replace all" import, an applied AI proposal or
a deleted connection could not be undone; a file broken by hand was gone with the next save (the editor starts empty
then).

**Decision:**
- **One way to write the file:** `molecp_engine::connection_store::write`. It first copies the current text, byte for
  byte, to `connection-versions/<unix ms>-<reason>.yaml` in the data folder (0600 / 0700). Writers: the editor's Save,
  imports, applied AI proposals, a restore, and the ids the app adds to a hand-written file at launch (that rewrite drops
  free comments). A new writer must use it, never `write_private`.
- **A version is the state before a change;** its reason names the change that followed ("Before an import"). The newest
  20 stay. No version without a change, and none that equals the newest one. A clock set back never reorders them.
- **No version, no save.** If the copy fails, nothing is written and the error says so; the editor keeps its unsaved
  drafts. A save that silently cannot be undone would be worse. If the file itself cannot be written, the copy is
  removed again.
- **The comparison reuses `proposal::diff`** (`molecp_core::versions::compare`), connection by connection, matched by id,
  else by name. The list says what each change did; the detail what restoring changes compared to the *stored* file.
- **Restore is a save** (`EngineAccess::store_connections`, shared with the editor and AI proposals): checked like a file,
  settings follow renamed connections, servers reloaded, running tunnels treated as after any save – and the state before
  it becomes a version, so a restore can be undone. A version without ids takes them by name from the current file: logins
  and tool reviews are keyed by the id.
- **Unsaved edits** are dropped only after a second click ("Drop Changes and Restore"). Another window with unsaved edits
  shows the same warning as after an AI proposal.
- **An unreadable version** (broken by hand, newer format) stays listed with the reason and its path, not restorable.
- **Undo… beside Save** after an import, an AI change or a restore opens the versions with the newest one selected – no
  separate undo path.
- **The web view names a version by its file name only;** `VersionId::parse` accepts exactly the app's form, never a path.
- **Settings of this computer are not in a version** (Connect selection, identities, logins, favorites) – the dialog says
  so. Consequence: a connection deleted and restored comes back unticked in Connect.
- **Reset:** Clear Cache keeps the versions (they cannot be rebuilt), Clear Cache & Config removes them with the data
  folder.

**Rejected:** git or a diff store (a dependency / own format for ≤ 20 files of ≈ 30 KB); versions in exports (they hold
former hosts and personal connections); snapshots of `settings.json` next to them (restoring device state together with
team data would undo unrelated settings).
