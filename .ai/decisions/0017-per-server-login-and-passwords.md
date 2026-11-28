# 0017 Per-server login (user, key, password) – passwords at most once per ssh process
**Status:** accepted
**Context:** External SFTP servers have other users, own keys or only password login, sometimes without jump host.
Until now user and key came from Settings for every host and the app waited for the security key for every login.
**Decision:** `servers.yaml` gets optional `user`, `key`, `auth: password` per server and per `sftp:` block (the
block inherits from its server; without `host` it *is* the server incl. port and jump host; an own host may have its
own `proxy`). Password logins disable public keys in the config. The password is asked via the askpass dialog and
saved in the existing single Keychain item (account `password user@host`). A saved password is sent at most once per
ssh process; a repeated request of the same process = rejected → removed from the Keychain and asked for.
Waiting for / disconnecting on the security key is decided per host alias.
Cancelling a password or one-time-code dialog ends the asking ssh before the helper answers (2026-11-24): ssh
would send an empty password and ask again up to 3× per method – each a failed login on the server.
**Consequences:** No per-user overrides for user/key except the existing SFTP user field (team data in servers.yaml).
Two hosts with the same user@host but different ports share one saved password.
**Rejected:** sshpass / `password_stdin` for sshfs (secret on stdin/command line, no dialog); a separate Keychain
item per password (one macOS prompt each with the ad-hoc signed app).
