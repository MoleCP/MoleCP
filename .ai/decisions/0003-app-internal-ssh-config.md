# 0003 Separate app-internal SSH config
**Status:** accepted
**Context:** Tunnels should work with the current (unsaved) settings, independent of the user's `~/.ssh/config`;
foreign agents and dead connections caused silent hangs.
**Decision:** The app renders `~/.ssh/molecp/connections.conf` (`app_internal`: `IdentityAgent none`,
keepalives on every host) and calls ssh with `-F`. The path has no spaces because ssh passes `-F` unquoted to the
ProxyJump command. The generated user config stays plain.
**Consequences:** The user's own ssh options (e.g. `~/.ssh/config` Host * blocks) do not apply to app connections.
**Rejected:** `~/Library/Application Support/…` as location (space breaks ProxyJump).

**Update (2026-11-29):** the folder moved out of `~/.ssh/molecp` – runtime folder for config and sockets, the OS log
folder for logs (ADR 0041). The rules above stay: no spaces in the `-F` path, short socket paths.
