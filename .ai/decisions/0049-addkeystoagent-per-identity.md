# 0049 AddKeysToAgent per SSH identity, written only when asked
**Status:** accepted (2026-12-01, extends 0030)
**Context:** Settings → SSH had one global `AddKeysToAgent yes|no` switch (default no), written into every Host block
of both configs. The user asked whether it is still needed and whether it belongs to the identity (translated). It did
nothing for the app: the app-internal config sets `IdentityAgent none` for every explicit key, so the app's ssh never
talks to an agent. In the exported `generated-servers.conf` it did harm: the `Include` sits before the user's first
`Host` block and ssh keeps the first value, so our `AddKeysToAgent no` silently overrode a `Host * AddKeysToAgent yes`
in the user's own `~/.ssh/config`. And the choice is about a key: useful for a key with a passphrase used in a
terminal, wrong for a security key (ssh-agent and FIDO keys don't mix – "agent refused operation",
`30-ssh-security-keys.md`).
**Decision:**
- The global switch is gone. An SSH identity has **Add the key to the ssh-agent in your terminal (SSH export)**
  (`addToAgent` in `sshIdentities`, default off, only for `auth: key`; hidden for security keys).
- `AddKeysToAgent yes` is written only into the exported config, only for logins resolved to an identity that asks for
  it (`config::login`, part of the login options so a files module's own login replaces it). The default identity's
  choice applies only to servers that use its key – a connection's own `key` and an SFTP endpoint's own key stay out.
  Otherwise **no line** is written and the user's own ssh config decides.
- The engine never sets it for a security key (`SshIdentity::adds_to_agent` reads the `.pub`), whatever the file says.
- Migration: a former global `addKeysToAgent: true` becomes the setting of every key identity at the next load; the
  key vanishes with the next save. Without an identity nothing carries it (ssh's own config decides).
- `molecp-cli --print --add-keys yes` stays: it stands for the default identity's setting.
**Consequences:** The golden configs lost their `AddKeysToAgent no` lines. Colleagues who relied on the global "no"
to override their own `Host *` agent setting now get their own setting – intended.
