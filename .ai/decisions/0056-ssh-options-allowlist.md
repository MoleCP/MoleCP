# 0056 A connection's `ssh:` block: a fixed allowlist of plain ssh options
**Status:** accepted (2026-12-07)
**Context:** A colleague's host needed `AddressFamily inet` (a `.local` mDNS name that resolves to an IPv6 link-local
address first) – the app had no way to write it. The user (2026-12-07, translated) asked to add it and to check which
other ssh config features are useful, "clearly arranged in the config". connections.yaml is shared through chat
(untrusted, ADR 0033): a generic "any ssh option" map would let a file add `ProxyCommand`, `LocalCommand`,
`StrictHostKeyChecking no`, `UserKnownHostsFile /dev/null` or replace the algorithm lists with weak ones.
**Decision:**
- One optional `ssh:` block per connection with a fixed set of typed keys: `address-family` (`any | inet | inet6`),
  `compression` (yes/no), `connect-timeout` (1–300 s), `keepalive` (`ServerAliveInterval`, 5–300 s),
  `host-key-algorithms`, `pubkey-algorithms`, `kex-algorithms`, `ciphers` (lists of algorithm names). Unknown keys
  refuse the file (`SSH_KEYS` in `connections.rs`) – an older app never drops a key silently.
- Algorithm lists only **add** to ssh's defaults: the writer emits `+a,b`; names are `[a-z0-9@.-]`, starting
  alphanumeric (`models::is_algorithm_name`), so `,`, `+`, `-`, `^` never come from the file. Adding them is a risk in
  the import review ("Allows older ssh algorithms …").
- Written into both configs for the host and its SFTP alias (not for a mount endpoint on another host). The app's own
  timing stays where nothing is set (10 s `ConnectTimeout` without jump host, keepalive 15 s × 3); a set value wins.
  The user's own config gets only what is set (plus the SFTP alias' keepalives as before).
- Import from ~/.ssh/config takes the same options over; algorithm lists only when written as `+…`.
- Editor: Settings → Connections → connection → section "SSH Options" (edit mode).
**Consequences:** No new command can come from a file; `config::single_line` stays the second line. Settings that
are personal (e.g. a different timeout on a slow link) are not covered – they would be device settings.
**Rejected:** a free `options:` map with a denylist (every new ssh keyword would be allowed by default);
`PreferredAuthentications` (the app decides it with `auth:`); `IdentityAgent` / `ForwardX11` / `RemoteForward` /
`DynamicForward` / `SendEnv` (agent and forwards change what the server can reach – separate decisions if needed);
replacing algorithm lists (`-`/`^`) – a shared file must not weaken the defaults of others.
