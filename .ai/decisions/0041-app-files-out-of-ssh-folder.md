# 0041 The app's ssh files and logs leave `~/.ssh/molecp`
**Status:** accepted (2026-11-29, with the user) – supersedes the folder choice of 0003 (the rules of 0003 stay).

**Context:** Since the first builds the app kept everything of its own ssh use in `~/.ssh/molecp/`: the app-internal
`connections.conf`, the `cm-*` control sockets of the masters, terminal scripts, short-lived batch / test-login files
and all logs. The user asked (translated) whether a MoleCP folder in `~/.ssh` makes sense at all – at most for the SSH
export; everything else belongs where it makes more sense. Two constraints had put it there: the `-F` path must not
contain spaces (ssh passes it unquoted to the ProxyJump command – `~/Library/Application Support` broke it once) and
control socket paths must stay short (≤ 103 bytes; ssh adds 17 characters while creating one).

**Decision:**
- **Runtime folder** (`molecp_platform::paths::app_runtime_dir`, `EnginePaths::dir`): `connections.conf`, `cm-*`
  sockets, terminal scripts, `test-login.*` and `upload-*.batch`.
  - Linux: the user's runtime folder `/run/user/<uid>/molecp` (`$XDG_RUNTIME_DIR`, else `/run/user/<uid>` when it is
    the user's 0700 folder, else `/tmp/molecp-<uid>` – `peer::runtime_dir`). It is emptied at logout; masters end with
    the session anyway, and the engine writes `connections.conf` before every ssh start.
  - macOS: `~/Library/Caches/MoleCP` – no space, short enough for sockets (`$TMPDIR` under `/var/folders/…` is too
    long for `cm-<alias>` plus ssh's suffix, `Application Support` has a space).
- **Logs** (`paths::log_dir`, `EnginePaths::log_dir`): macOS `~/Library/Logs/MoleCP` (Console shows it), Linux
  `$XDG_STATE_HOME/molecp/log` (`~/.local/state/molecp/log`). The MCP activity log (ADR 0040) lives there too.
- `~/.ssh` is only touched by the optional SSH export (`conf.d/generated-servers.conf` + the `Include`).
- **One-time cleanup** of `~/.ssh/molecp` at launch (`Engine::clean_former_dir`, background thread): masters of an
  earlier run that still listen there end (`-O exit`) and the folder goes – unless an sshfs mount still runs over one
  of them (ending the master would make sshfs log in again with a PIN prompt); then only the old logs and config go and
  the next launch tries again. The reset (ADR 0039) and `molecp-cli --reset` remove the old folder too. Remove the
  cleanup when no colleague runs a build from before 2026-11-29.

**Consequences:** a tunnel orphaned by a crashed build before 2026-11-29 is not recognized by `end_orphaned_tunnels`
(its argv names the old `-F` path) – a one-time edge case. Support asks for logs in the new folders (issue template,
troubleshooting). Socket path budget on macOS: `/Users/<name>/Library/Caches/MoleCP/cm-` + alias + 17 ≤ 103.

**Rejected:** keeping `~/.ssh/molecp` (the user's folder for their own ssh setup); `$TMPDIR` on macOS (too long for
control sockets); `/tmp` on macOS (periodic cleanup of files not accessed for days could take sockets of long-running
masters); the data folder for the config on macOS (space in the path).
