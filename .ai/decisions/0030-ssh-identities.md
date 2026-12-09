# 0030 Personal SSH identities: one default, others assigned per server; the user is optional
**Status:** accepted (2026-11-23) – extends 0011, 0017 and 0021

**Context:** The SSH user was one required global setting and the key one global `IdentityFile`. Colleagues use
other logins for some servers (partner SFTP accounts, a second key, a password), and a user who relies on the local
user name or the own `~/.ssh/config` was forced to enter one. Login values in `servers.yaml` are team data – a
personal second login does not belong there.

**Decision:**
- Settings → SSH holds a list of **identities** (`sshIdentities`): name, optional user, and either a key file
  (`IdentityFile` + `IdentitiesOnly yes`; empty path = ssh's default keys) or a password (asked via askpass, saved per
  `user@host` like ADR 0017). One identity is the **default** (`defaultIdentity`).
- A server gets a **personal identity** in the Servers tab → Personal settings (`identityAssignments`, server id →
  identity id) – only for this user, never in servers.yaml or the SSH export's yaml.
- Resolution (one implementation: `molecp_core::config::server_login` / `sftp_login`, used by the config generator
  and by everything that needs the login – security-key detection, database user, file browser, mount master, saved
  password usage): **personal identity > `user`/`key`/`auth` from servers.yaml > default identity**. The servers.yaml
  login stays before the default because external accounts (partner SFTP) only work with it. A personal identity
  replaces the whole login (no fallback to the default key). The SFTP endpoint keeps its own `sftp:` values and
  inherits the rest from the server's resolved login; the per-user SFTP user override still wins for the user.
- An empty user writes **no `User` line** (ssh sends the local user name); MySQL `auth_socket` and the copy menu then
  use the local user name too. The user must not contain spaces or start with `-`; values are single-line (config
  injection, see `unsafe_value_problem`) – checked when the settings are saved.
- Settings without identities (older settings files) get one synthesized identity "Default" from `lastUser` /
  `identityFile` / `useIdentityFile` (and a `user.yaml` user) until the user edits the list; editing or assigning makes
  the list explicit. No migration code that rewrites the file.
- Settings → SSH shows per identity how many servers use it (assigned, or default and not fully covered by an own
  servers.yaml login); hover or click shows the server names.

**Consequences:** `GlobalOptions` carries the default login (`user`, `identity_file`, `default_auth`) and the personal
logins (`personal`); the CLI (`--print --user`) and the golden files are unchanged. Jump hosts are not in the Connect
list, so they cannot get a personal identity from the UI (backlog). A saved password follows `user@host`, so two
identities with the same user on one host share it.

**Rejected:** an `identity:` name in servers.yaml that each user maps locally (team-wide naming, format change – the
user chose personal assignment); the default identity before the servers.yaml login (would break external accounts);
keeping the user required.

**Update 2026-11-28:** a `user.yaml` next to the connections file is no longer read (it came from a former team repo
layout). The synthesized identity has no key file by default – ssh then tries its own default keys; security-key
users pick their key in Settings → SSH. Later the same day the synthesized identity was removed: `lastUser` /
`identityFile` / `useIdentityFile` are no longer settings fields. `Settings::load` turns non-empty values into one
identity "Default" (id `default`, so assignments to it stay valid) while `sshIdentities` is empty, and they vanish with
the next save – remove that conversion once no colleague runs a build from before 2026-11-28. No identities = ssh's
own user name and default keys (same as the former empty "Default"); the last identity may be deleted.

**Update 2026-12-09:** the identity is chosen in the connection's **Login** section (Settings → Connections → Edit,
and the New connection wizard), first row *Your identity*, instead of the folded Personal settings (user, translated:
"you can't choose an identity in the login, you always have to write everything out"). It is still the device
setting `identityAssignments` (applied at once via `set_identity`; for an unsaved connection kept in the connections
store's `pendingIdentities` and assigned by name right after Save) – never in the draft, the file or an export, so
the rejected `identity:` key stays rejected. The written login stays below it for colleagues (folded while an
identity is chosen and nothing is written). Jump hosts get the same row: the backend always resolved a personal
login for every host block, only the UI was missing (backlog item removed).
