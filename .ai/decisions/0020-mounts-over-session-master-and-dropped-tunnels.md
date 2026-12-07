# 0020 Mounts log in over the session master; dropped tunnels notify, reconnect only without touch
**Status:** accepted
**Context:** Every sshfs mount logged in on its own (PIN + touch), also when a terminal to the same endpoint was
already logged in, and sshfs' own `reconnect` asked for PIN/touch unexpectedly. Dropped tunnels went unnoticed until a
query failed.
**Decision:** A mount first ensures the session master (`molecp-engine` `sessions.rs`) (the server's alias when the
SFTP endpoint is the server itself with the same login, else `<id>-sftp`), then starts sshfs with `ssh_command=ssh -v
-o ControlMaster=no -o ControlPath=<cm socket>`. The master outlives the app like sshfs (ControlPersist; an open mount
keeps it alive). "Close terminal" uses `-O stop` on a master with a mount (mount stays); network change and key
removal tear the mounts down **before** closing their masters (otherwise sshfs reconnects at once and asks for a PIN).
Tunnels are **not** put on the master: forwards requested by a mux client stay in the master after the client ends
(Disconnect would leave the port open). A tunnel that ends on its own while connected (`tunnel_dropped` / `drops.rs`,
not during quit/stop) waits 6 s (a network change reconnects anyway; drops of a sleep become one notification), then:
logins without a security key and with unlocked secrets reconnect automatically (max 3 per 10 min); all others get a
macOS notification whose click reconnects – with a security key a reconnect always needs a touch (the server logs in
again even behind a living jump master), so it never starts unasked. Tunnel logs are also appended to
`tunnel-<id>.log` (survive a restart).
**Consequences:** Mount progress/errors of the login are in `session-<alias>.log` (shown in the mount log as "Login
(shared connection)"). The first notification asks for macOS permission. Not end-to-end tested with sshfs (not
installed on the dev Mac); the drop detection and log file were tested against a local sshd.
**Rejected:** tunnels over the master (see above); automatic reconnect with a security key (unexpected touch/PIN
prompts, e.g. while away).

**Addendum (2026-12-07):** The fallback of sshfs' ssh to an own login is gone. After a server restart the master died
and sshfs' `reconnect` logged in by itself hundreds of times (dialogs after every "Cancel", stuck security key,
server `PerSourcePenalties`). sshfs' ssh now gets `-o ProxyCommand=false -o BatchMode=yes` (mux only); a master that
vanishes while a mount uses it ends the mount with "Connection to the server lost – unmounted" (`mounts_master_lost`,
not for the app's own closes – `Sessions::closing`). Mounting again is the user's click (one login). Rejected: sshfs
without `reconnect` (the user's sshfs options; a short master hiccup is survived when the master comes back), an
automatic remount (logins while the server still starts, unexpected touches).

**Addendum 2 (2026-12-07):** Automatic remount after a lost connection (user's wish – sshfs' `reconnect` had done
that before, through the uncontrolled own logins). After `mounts_master_lost` tore the mount down,
`mounts_remount` waits 1 s and calls `mount()` – a fresh login of the app over the session master, exactly like a
click: saved passphrase/PIN/password, unlock prompt after the timeout lock, dialogs, **also with a security key**
(one touch; the user chose this over "only without key", which supersedes that part of "Rejected" above for mounts –
tunnels keep their rule). Retried only while the attempt's login output says the server did not answer
(`ssh_output::login_failed_server_down`: refused, unreachable, reset, `kex_exchange_identification`, the target
refused behind the jump host – and no `Permission denied`, PIN/key error or "Not allowed at this time"); a down
server fails before authentication, so retries cost no dialog or touch. Settings → SSH → Lost mount (user, same day):
on/off (`autoRemount`, default on), attempts (`remountAttempts`, 1–1000, default 10) and seconds before each attempt
(`remountPauseSeconds`, 1–3600, default 10) – the defaults are slow on purpose: firewalls that limit new ssh
connections per minute (iptables `recent`, fail2ban-like rules) must not lock the user out while the server restarts.
After the last attempt: "the server did not come back (n attempts)"; at most 3 runs per mount in 10 minutes
(`ReconnectLimiter`). The down attempts' errors are not shown – the row kept flipping between the waiting text and
"Connection refused". Any other failure
(rejected/cancelled login, wrong PIN, server penalties, sshfs error, key not plugged – then it waits for the key)
ends the run with that status. Unmount/Cancel (shown while it runs), a network change or key removal (generation)
stop it. Rejected: retrying every failure (dialogs and touches in a
loop – the incident this addendum's predecessor fixed); retrying without limit.
