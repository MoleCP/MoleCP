# 0005 No ssh-agent for security keys
**Status:** accepted (supersedes an app-internal ssh-agent that was briefly used)
**Context:** Goal was "passphrase once per session". An app-owned `ssh-agent` held the key, but signing with the
FIDO key from the agent failed: `agent refused operation`. Foreign agents (1Password) blocked ssh.
**Decision:** No agent: passphrase/PIN are cached in memory (`PassphraseCache`) and answered via askpass; ssh signs
with the key file directly. App connections use `IdentityAgent none`.
**Consequences:** One touch per login remains (inherent to FIDO).
