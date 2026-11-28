# 0004 Askpass dialogs are shown by the running app
**Status:** accepted
**Context:** ssh runs without a terminal; the askpass helper process could not bring its dialogs to the front
(macOS 14+ ignores activation from background processes) → invisible dialogs, "Connecting…" forever.
Later: several reconnects at once stacked dialogs and froze the screen.
**Decision:** The bundled `molecp-askpass` helper is `SSH_ASKPASS`; it forwards `<kind> <ssh pid> <prompt>` over a unix socket to
the app. The coordinator (`molecp-auth` `coordinator.rs`) shows one dialog at a time and gives passphrase/PIN to one ssh process at a time until
its touch notice ends. Fallback: the helper shows its own dialog if the app is not reachable
(since 2026-10-19: serialized via `flock` on `<socket>.lock`, retries the app socket while waiting, no Keychain access –
each helper process would cause its own macOS password prompt; seen as 6–8 prompts after killing the app with
3 sshfs mounts reconnecting).
**Consequences:** The app must run for dialogs (mount reconnects after quitting cannot ask).
