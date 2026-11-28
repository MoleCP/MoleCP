# 0022 Askpass answers only the app's own helper under an ssh the app started; hardened runtime
**Status:** accepted (2026-11-17)
**Context:** The askpass socket (0600) accepted every process of the user. A request names the asking ssh pid, but
nothing checked it: any local program could ask "passphrase/password <pid> <prompt>" and get a saved value without a
dialog (auto-fill is on by default). Code running as the user could also inject a dylib into the ad-hoc signed app and
read the Keychain item as "the app".
**Decision:** `molecp_ssh::askpass::check_peer` → `AskpassPeer` per connection: peer pid via `LOCAL_PEERPID` (Linux
`SO_PEERCRED`); its executable (`proc_pidpath`, Linux `/proc/<pid>/exe`) must be the bundled `molecp-askpass` helper,
its parent must be the claimed pid and that process' executable must be named `ssh`.
- ssh is a descendant of this app process (direct, ProxyJump child, sshfs/sftp child) → trusted: normal behavior.
- ssh not started by this app run (parent chain ends at launchd: sshfs from before a restart, detached ssh) →
  foreign: host key / notice / confirm as usual, but passphrase, password and code only via a dialog without saved
  values (nothing read from or written to the Keychain, nothing cached).
- anything else → rejected (CANCEL, logged).
The app is signed with `--options runtime` (ad-hoc works, no entitlements needed: no Apple Events, no JIT).
**Consequences:** A mount that outlived an app restart and re-logs in asks for the PIN by dialog once (the next
network change remounts it as a descendant anyway). Same-user code can still replace Homebrew's ssh
(`/opt/homebrew` is user-writable) – this is defense in depth, not a boundary against malware running as the user.
`ssh-keygen` never uses the socket (passphrase check uses the askpass value mode via environment).
**Rejected:** a shared secret in the environment of ssh (readable via `ps -E`/`KERN_PROCARGS2` by the same user);
requiring descendant for every request (would break host key prompts of orphaned sshfs).
