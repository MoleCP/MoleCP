# 0050 Host key pins live in the connection; errors lead there
**Status:** accepted (2026-12-01, extends 0023)
**Context:** Settings → Keychain listed every pinned host key (owner + fingerprint) read-only. The user asked what host
keys do under "Secrets" (translated) – they are no secret, they are edited per connection, and the list helped with
nothing. What was missing is the way from an error to the pin: the "Host key does not match" dialog and the
`known_hosts` conflict in Connect only said "update it in Settings → Connections".
**Decision:**
- The host key list under Settings → Keychain / Secrets is gone (`SecretsStatus.host_keys` removed).
- `molecp_ssh::host_keys::pin_owner` (pure, self-test case) finds the connection whose endpoint pins the host ssh
  named – the server itself or its mount endpoint (`sftp`).
- Command `open_host_key_pin { host? | server?, sftp? }` opens Settings → Connections at
  `#/settings/connections/servers?connection=<id>&focus=hostKey|endpointHostKey&n=<nonce>`: the connection selected,
  its edit form (or the mount module) open, the field scrolled into view, focused and marked red with a note until it
  is edited. The id comes from the catalog and is percent-encoded before it reaches the window's script.
- The owner is resolved when the user clicks, on a command thread – never on the askpass thread that shows the
  mismatch dialog (the engine lock must not be taken there).
- The mismatch dialog gets **Show Pinned Key…** (refuses, then opens the pin); dialog windows may call this one
  command besides `dialog_get` / `dialog_answer` / `app_info` (ADR 0046 – it only opens Settings, no data leaves).
  The compact `known_hosts` conflict in Connect gets the same link.
