# Analyze a user's log

Here is a log / error message from <user> (<tunnel | terminal | mount>, server <name>):

```
<paste log>
```

- PIN problems – distinguish: `incorrect passphrase` (maybe a wrong PIN / cancelled dialog) vs. `invalid format`
  (key error, not a PIN problem) vs. `mux_client…` / `Stdio forwarding request failed` (jump master).
  Ask for the PIN counter (`fido2-token -I <dev>` → `pin retries`). Name competing hypotheses, don't just confirm one.
- Check `.ai/troubleshooting.md` first; name the cause from the last successful line
  (e.g. hangs after "Next authentication method" = agent; "Server accepts key" present = key ok).
- Mind differences in their setup (FUSE-T vs macFUSE, 1Password agent, no Touch ID, old build →
  Settings → Version, build time).
- Explain first, then fix if needed. After a fix: add an entry to `.ai/troubleshooting.md`.
- Never provoke PIN attempts (a YubiKey has only 8).
