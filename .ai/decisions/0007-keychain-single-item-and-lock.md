# 0007 One Keychain item, read once, plus timeout lock
**Status:** accepted – extended by 0042: the item's JSON now lives sealed in `secrets.bin`, the OS store keeps only
its master key (read once, never write while unread and the lock stay as decided here).
**Context:** The app is ad-hoc signed; every Keychain access (and every new build) can trigger a macOS password
prompt. Users got 3–4 prompts per session. The user wants secrets to expire after N minutes.
**Decision:** All secrets in one generic password item (JSON), read once per app run, written only on change.
Timeout lock (default 5 min) forgets in-memory secrets; unlocking costs exactly one prompt (keychain prompt detected
via read duration, otherwise LocalAuthentication). Auto-fill and "Remember" default on.
**Consequences:** After an app update macOS asks once again (new code signature) until Developer ID signing exists.
