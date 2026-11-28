# 0018 Host key pinning in the askpass prompt, not in known_hosts
**Status:** accepted
**Context:** External servers: colleagues accept unknown host keys blindly. Partners usually hand out a SHA256
fingerprint, not the full public key; OpenSSH has no option to pin a fingerprint.
**Decision:** `hostkey:` in servers.yaml (fingerprint or public key line, list allowed). The config is unchanged; when
ssh asks about an unknown key, the app compares the prompt's fingerprint: match → "yes" without dialog (ssh adds it
to `~/.ssh/known_hosts` as usual), mismatch → refused with a warning. "Test Login" shows the key and pins it.
**Consequences:** A key that is already in the user's known_hosts is not re-checked (ssh accepts it without asking) –
since 2026-11-17 such entries are shown as a warning (ADR 0023).
Several key types: pin all fingerprints, ssh may pick any. Works only while the app answers askpass.
**Rejected:** writing an app-managed known_hosts + `StrictHostKeyChecking yes` (needs the full key; would also hide
the user's own known_hosts entries in the generated config).
