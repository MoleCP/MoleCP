# 0023 Warn when known_hosts bypasses a pinned host key
**Status:** accepted (2026-11-17) – extends 0018
**Context:** 0018 checks pins only when ssh asks about an unknown key. A key already in `~/.ssh/known_hosts` (accepted
before the pin existed, or stale) is trusted silently, so the pin is not enforced.
**Decision:** `molecp_ssh::host_keys::conflicts` looks up every pinned host (`ssh-keygen -F`, handles hashed names and
`[host]:port`) in `known_hosts`/`known_hosts2`; a conflict = known_hosts has keys for it and none of them is pinned
(marker lines ignored). Shown in the Connect row (server, own SFTP host, its jump host) and next to the host key field
in the Servers tab, with "Remove from known_hosts" (`ssh-keygen -R` on the symlink-resolved file, keeps `.old`). The
next connection asks again and the pin decides. Checked when servers change and when the Servers tab appears; no pins
→ no process.
**Consequences:** Hosts without pins are never checked. If the pin is the outdated side, removing the entry leads to the
"Host key does not match" refusal – correct: the yaml must be fixed. Does not read `UserKnownHostsFile` from the
user's `~/.ssh/config` (the app's own connections don't use it).
**Rejected:** `StrictHostKeyChecking yes` with an app-managed known_hosts (see 0018); removing entries automatically
(modifies a user file without asking).
