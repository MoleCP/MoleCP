# 0002 Homebrew OpenSSH instead of macOS ssh
**Status:** accepted
**Context:** The team uses `id_ed25519_sk` (YubiKey, FIDO2). macOS' `/usr/bin/ssh` has no built-in security-key
provider and silently skips such keys → `Permission denied (publickey)`.
**Decision:** Prefer `/opt/homebrew/bin/ssh` (then `/usr/local/bin/ssh`); show a blocker with
`brew install openssh` if only Apple's ssh exists and an `*_sk` key is configured.
**Consequences:** Homebrew openssh is a requirement for colleagues. ssh-keygen/ssh-add are taken from the same dir.
