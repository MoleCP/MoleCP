# SSH, security keys (YubiKey FIDO2) and secrets

## ssh binary & config
- Use OpenSSH from Homebrew on macOS (`molecp_engine::config::Tools::detect`, `/opt/homebrew/bin/ssh` first). Apple's
  `/usr/bin/ssh` silently ignores `*_sk` keys ("no SecurityKeyProvider") → `Permission denied (publickey)`.
- The app's own connections use `connections.conf` in the app runtime folder (ADR 0041; rendered with `app_internal = true`,
  `molecp_core::config`):
  - `IdentityAgent none` – a foreign agent (1Password, Secretive, gpg) waiting for approval blocks ssh silently
    right after `Next authentication method: publickey`.
  - `ServerAliveInterval 15` / `ServerAliveCountMax 3` on **every** host incl. jump hosts – options given on the
    command line do not reach the implicit ProxyJump ssh.
  - `ConnectTimeout 10` only on hosts **without** `ProxyJump` (jump hosts, direct/`-sftp` hosts): ssh also applies
    it to the wait for the server banner, and behind a jump host that banner arrives only after the jump login
    (PIN + touch can take longer). The jump host's timeout makes the outer ssh fail anyway.
- The `-F` path must not contain spaces: ssh passes it **unquoted** to the ProxyJump command
  (`~/Library/Application Support` broke it → "Can't open user config file …/Library/Application").
- The generated user config (`generated-servers.conf`) stays plain: no `IdentityAgent none`, no extra keepalives.
- Do **not** use ssh-agent for FIDO keys from the GUI app ("agent refused operation").

## Askpass / dialogs
- **Server prompts (ADR 0046):** keyboard-interactive prompts reach askpass as `(user@host) <server text>` – the text
  is the server's. They are never `passphrase`/PIN or `hostKey` and never get a saved value; only ssh's own wording
  (`Enter passphrase for …`, `Enter PIN for …`) is a key prompt, anything unknown is asked like a one-time code. A
  server once got a saved passphrase by imitating ssh's prompt. Keep the cases in `prompt_kinds` and the responder's
  re-check; OpenSSH < 8.4 lacks the prefix (Requirements flags it).
- **Socket owners (ADR 0046):** sockets are bound only in a folder of this user or root that nobody else can replace
  entries in (no group/other write bit, or sticky like `/tmp` – `peer::trusted_dir`; links followed only when the link
  passes too, macOS `/tmp`) (`peer::bind_private`), clients use `peer::connect_own` (server runs as this user); the askpass helper checks the
  file and folder owner itself. New socket clients must do the same.
- **Peer check (ADR 0022):** every askpass connection is checked (`molecp_ssh::askpass::check_peer` →
  `AskpassPeer`): peer = the bundled `molecp-askpass` helper (`molecp_platform::peer`: macOS `LOCAL_PEERPID` +
  `proc_pidpath`, Linux `SO_PEERCRED` + `/proc/<pid>/exe`), its parent = the claimed pid and named `ssh`. ssh started
  by this app process (any depth) → normal; ssh not from this app run (orphaned sshfs after a restart) → secrets only
  by dialog, no saved values; anything else → CANCEL. New code that runs ssh must start it from the app process (the
  engine's process helpers), otherwise saved values are not used. Anything other than `ssh` asking (e.g.
  `ssh-keygen`, `ssh-add`) is rejected – use the askpass value mode (environment) for those.
- **One-time codes (ADR 0024):** kind `code` – OTP/2FA prompts are never saved or sent automatically. The
  classification must never touch key prompts (`passphrase`, `PIN for `): keep the cases in
  `molecp_ssh::self_test::prompt_kinds`.
- The bundled `molecp-askpass` binary is the `SSH_ASKPASS` helper (`SSH_ASKPASS_REQUIRE=force`, environment from
  `Auth::child_env` in `molecp_auth`). The helper forwards every request over a unix socket
  (`molecp_platform::peer::askpass_socket_path`, macOS `$TMPDIR/molecp-askpass-<uid>.sock`) to the running app, which
  shows the dialog. Request format: `<kind> <ssh pid> <base64 prompt>`.
- The askpass coordinator (`molecp_auth` `coordinator.rs`): one dialog at a time, and **only one ssh process at a
  time** gets passphrase/PIN until its touch notice ends (FIDO keys handle one operation; parallel/aborted requests
  leave the key stuck until re-plugged).
- App not reachable (quit/killed, sshfs still reconnecting): helpers serialize with a file lock on `<socket>.lock`
  (`molecp-askpass` `fallback.rs`), keep retrying the socket while waiting (restarted app takes over), and never
  read/write the secret store (one macOS prompt per helper process otherwise). Windows has no fallback: the helper
  answers CANCEL (a touch notice ends at once) – ADR 0064 addendum 2026-12-13.
- Host key prompts ("continue connecting") get an Accept/Reject dialog answering `yes`/`no`.
- Dialogs that pop up unasked (askpass, MCP approval) are visible on all workspaces and over full-screen apps
  (`visible_on_all_workspaces`, else they wait unseen on the desktop Space behind a full-screen app) and have no
  Return/Escape shortcut on decisions (the user is typing elsewhere; Escape interrupts Claude Code).
- ssh's prompts never name the host ("Confirm user presence for key ED25519-SK …"). `LoginContext::describe`
  (`molecp_ssh::login_context`) reads the asking ssh's argv: the ProxyJump child has `-W <target>:<port> <jump alias>`
  → "1/2 Jump host …", others contain the host alias → "2/2 <server> (via …)" / server. Used in the touch panel
  (headline), PIN/password dialogs, `Auth::touch_notices` (banner `TouchBanner.vue` in window + panel, hand icon in
  the tray).
- Progress texts: `molecp_ssh::ssh_output::LoginPhase` (state over the lines: "Executing proxy command" → jump alias,
  the child's "Connecting to" → step 1, its "Authenticated to" → step 2). A reused jump master logs no "Connecting to"
  → no steps. When testing with dummy processes: `sh -c 'sleep 30'` execs `sleep` (argv gone) – use `'sleep 30; :'`.
- The touch notice (`SSH_ASKPASS_PROMPT=none`) has a Cancel button: it records a cancelled login, sends SIGTERM to the
  asking ssh and shuts down the helper's socket (otherwise helper and server thread would block forever).

## Passphrase & PIN rules (safety critical)
- Passphrases are verified locally (`ssh-keygen -y -f key` with the askpass "value mode") before caching/sending.
- OpenSSH maps FIDO errors coarsely: `signing failed for ED25519-SK …: incorrect passphrase supplied` = PIN invalid /
  required (empty, e.g. cancelled dialog) / operation denied → may be a wrong PIN. `… : invalid format` = any other
  device error (touch timeout, key busy with an aborted request, PIN blocked until re-plug) → **never** a reason to
  reject or delete a PIN (`molecp_ssh::ssh_output::signing_failure`). Debug lines never count.
- A rejection of a PIN that already logged in successfully in this app run keeps the saved entry, stops automatic
  attempts and asks again with a "re-plug the key" hint (a once-proven PIN is very unlikely to be wrong).
- **At most one failed automatic PIN attempt per value**: while an automatic attempt is open no other process gets
  the PIN; success = `Authenticated to …` in the log; failure → value rejected, removed from the secret store, dialog
  next. Unclear outcome (process ended without either) → no further automatic attempts.
- A **cancelled** passphrase/PIN dialog makes ssh try an empty PIN → same "incorrect passphrase" message. The
  coordinator records cancelled requests per ssh pid (+ parent pid, for ProxyJump children / sshfs' ssh); failures of
  that process are shown as "Login cancelled" and must **not** reject or delete the PIN.
- Never use time-based heuristics like "asked again within N seconds = rejected" (jump host + target ask twice
  legitimately).
- A YubiKey has 8 PIN retries in total; check with `fido2-token -L` / `fido2-token -I <dev>` (read-only).
  Still 8 after a "PIN rejected" report → no real wrong attempt happened (key error, cancel, …).
- Tunnel logs are kept in memory and appended to `<log folder>/tunnel-<id>.log` (macOS `~/Library/Logs/MoleCP`, Linux `~/.local/state/molecp/log`) (every attempt starts with
  `=== Connect <time> ===`) – ask colleagues for that file or the copied log (magnifier).

## Server passwords (`auth: password`)
- Askpass kind `password` (prompt contains "password" but not "passphrase": `user@host's password:`,
  keyboard-interactive `(user@host) Password:`). Secret store account `password user@host` (same for both prompts).
- Passwords cannot be verified locally: a saved/remembered value is sent **at most once per ssh pid**. ssh only asks
  the same process again after a rejection → the value is removed from session cache and secret store, dialog with
  "rejected" note. Not a time heuristic – jump host and target are different pids. External servers may lock the
  account after a few failures, so never retry a value automatically.
- Password requests are not serialized with the security key (the coordinator only owns `passphrase` requests).
- Security-key waiting and "key removed → disconnect" are per host alias (`uses_security_key` in
  `molecp_engine::servers`: own key or the jump host's; password logins and non-`sk` keys never wait and stay
  connected).

## Pinned host keys, test login, upload
- known_hosts entries of pinned hosts that match no pin bypass the pin (ssh never asks) →
  `molecp_ssh::host_keys::conflicts`, warning + "Remove from known_hosts" (ADR 0023; `host_keys::remove` with
  `ssh-keygen -R` semantics on the symlink-resolved file, written through the link).
- `HostKeyPins` (`molecp_ssh::host_keys`) maps hostname (as in the prompt `host '[name]:port (…)'`) → fingerprints of
  all servers/SFTP hosts. Askpass `hostKey`: match → `yes` without dialog, mismatch → critical alert with only
  "Reject" (`no`). Only for **unknown** keys – a key already in `~/.ssh/known_hosts` is never prompted (ssh decides
  alone).
- Test Login (`molecp_engine::login_test`): pins of unsaved drafts count via `HostKeyPins::set_testing`. It runs
  `ssh -T <id> exit` (success = `Authenticated to <host> ` in `-v` output – sftp-only accounts reject the command but
  still authenticate) and `sftp -b` with `cd <path>`. The target's host key = `Server host key:` line, the jump
  host's first one dropped.
- `sftp -b` adds `-obatchmode yes` (→ no askpass, no passwords/PINs): always pass `-o BatchMode=no` **before** `-b`
  (ssh keeps the first value). Pass `-S <ssh>` (`Tools::ssh`). Every run goes through
  `molecp_ssh::ssh_output::note_authentication`.
- Upload: drop in the tray panel is not possible (the panel closes when a drag starts in the file manager) → context
  menu.

## SFTP file browser (ADR 0026)
- Logs in like a mount (`with_session` on `mount_master` from `molecp_engine::servers`), then runs
  `ssh -s <id>-sftp sftp` as a mux client of that master with **pipes** (ends with the app). New code must keep it
  started from the app process.
- A master a browser uses counts like a mount for "Close terminal" (`uses_master` in `molecp_engine::browser` →
  `-O stop`); network change and key removal disconnect browsers first (`browsers_disconnect_all`), the user
  reconnects by button.
- Remote names are untrusted: `SFTPPath::is_safe_name` (`molecp_ssh::sftp`) before a name becomes a local file;
  symbolic links inside folders are not followed (neither direction); a selected link is followed only to a regular
  file.
- End-to-end tests need short socket paths: an engine folder in `$TMPDIR/<short>` and a master alias of 1–2
  chars – ssh adds a 17-char suffix while creating the ControlMaster socket (limit 103 chars).
- Masters a file browser logged in are ended when the last browser on them disconnects (`session_release` in
  `molecp_engine::sessions`); only terminals (marked in the sessions' terminal set by `open_terminal`) and mounts keep
  a master. New code that opens a terminal on a master must mark it.

## AI file access (ADR 0037)
- Remote file sources log in over the session master like the file browser and are read with the own SFTP client
  (`ssh -s … sftp`) – **never through a mount**, even for paths under the mount point (mapped to the remote path).
  Sessions count as master users (`FileSessions::uses_master`); network change, key removal and quit end them.
- SCP sources: a path reaches the remote shell only through `molecp_ssh::remote_cmd::quote` (single quotes, control
  characters refused, every backslash outside the quotes as `'\\'` – the server's login shell parses the line, and fish
  reads `\'` inside single quotes as an escape; ADR 0073 addendum). Never a second quoting function for remote commands. `scp -O -T` (name check off) only into one fixed file of the private temp folder, never `-r`.
- Only modules with `ai: auto|named` (files/mount default off) and `folder` modules are sources; hidden names stay out
  unless `hidden-files: yes` – also `read_file` refuses them (`.env`, `.ssh`).
- `read_file` hands images over as MCP `image` content and other binary files as an embedded `resource` blob, up to
  the read limit (`fileReadMaxMb` / module `max-file-size`, addendum 2026-11-29); above it metadata only.
- Local folders: no symbolic links below the root (`no_symlink_below` in `molecp_data::files`, ADR 0046) – a link
  from a cloned repository led out of the shared folder.
- Nothing is listed or read before access (user click or an allowed access request – ADR 0076). Summaries need the consent setting
  and pass `molecp_catalog::files::check_summary` (personal data / secrets refused) – keep its self-test cases.

## Shared masters for mounts, dropped tunnels
- Mounts log in over the session master (`molecp_engine::sessions`; server alias if the SFTP endpoint is the server
  with the same login, else `<id>-sftp`) and run sshfs with `ssh_command=ssh -v -o ControlMaster=no -o
  ControlPath=<cm>` (`molecp_engine::mounts::sshfs_args`; sshfs splits it at spaces; the `-o` list at commas). Login
  progress/errors are in `session-<alias>.log`. ADR 0020.
- Close masters with a mount on them only **after** the mount is torn down (network change, key removal): when the
  master dies, sshfs reconnects at once with an own login → PIN request. UI "Close terminal" uses `-O stop` then.
- Never put tunnels on a master: forwards of a mux client stay in the master after the client ended. Tunnels run with
  `-o ControlMaster=no -o ControlPath=none`.- sshfs' ssh is **mux-only** (`MUX_ONLY`: `-o ProxyCommand=false -o BatchMode=yes` after the mux options): without
  it a dead master (server restart, connection lost) made sshfs' `reconnect` log in on its own again and again –
  endless passphrase/PIN dialogs and touches, a stuck key and the server's `PerSourcePenalties` ("Not allowed at this
  time"). The mux client is tried before any proxy, a command-line `ProxyCommand` wins over `ProxyJump` / a configured
  one. `poll_masters` treats a master whose socket vanished while a mount uses it (and not in `Sessions::closing`, the
  app's own `-O exit/stop`) as lost → `mounts_master_lost` tears the mount down, then `mounts_remount` mounts it again
  with the app's own login (`mount()`: saved values, unlock prompt, dialogs, touch – also with a security key, user
  2026-12-07): Settings → Network & Mounts → Lost mount (`autoRemount` default on, `remountAttempts` 1–1000 default 10,
  `remountPauseSeconds` 1–3600 default 10 – slow by default so firewalls limiting new connections don't lock the user
  out); a new attempt only while `ssh_output::login_failed_server_down` (refused / unreachable / reset, nothing
  answered the login) – that attempt's error is not shown (`remount_down`, no flicker), at most 3 runs per 10 minutes; a rejected or cancelled login, a
  wrong PIN, "Not allowed at this time" or a missing key end the run at once (never a retry that costs dialogs,
  touches or server penalties). Unmount/Cancel, a network change or key removal stop it. ADR 0020 addendum 2.
  While a run waits, `remount_next` holds the next attempt's unix time (`MountView::retry_at`); the UI counts down
  locally (`lib/countdown.ts`, a timer only while a target is set) – never an event per second, and the phase text
  carries no time.

- **One tunnel per forward module** (ADR 0033): key and host alias `<server>+<module>` (rendered only into the
  app-internal `connections.conf`, one `LocalForward` each). Each module connects and drops on its own – one login
  (security key: one touch) per module. A server id in engine calls means all its module tunnels (connect, disconnect,
  summary status); the Data tab, MCP and the remote gateway use the database's / module's own key
  (`DatabaseSource::tunnel`). Favorites may hold a module key. Logs: `tunnel-<server>+<module>.log`.
- Dropped tunnel (`tunnel_dropped` in `molecp_engine::engine`, connected before, not stopped/quitting): after 6 s
  (network change wins) reconnect automatically only without security key and with unlocked secrets (max 3/10 min,
  `molecp_engine::drops`), else notification (click = reconnect). With a security key every reconnect needs a touch,
  also behind a living jump master.
  Drops of one batch are one message naming the shared jump host / server and the cause only as far as facts show it
  (`drops::cause`, ADR 0020 addendum 3): "closed by remote host" behind a jump host does **not** mean the server closed
  the connection – never phrase it that way.
- `fido2-token -I` (PIN retries) opens the device: only while no login is in progress (`pin_retries::blocker` in the
  app's Settings commands).

## Read-only SQL (MCP)
- MCP server scope (ADR 0025): `list_servers` / `find_data` only see servers ticked for Connect or with an active
  tunnel (`ControlHandler` in `molecp_data::control`); named servers outside it still work, with a note + hint in the
  approval dialog. New MCP code must take the server list from `{"op":"servers","all":true}` and filter with
  `molecp_catalog::mcp::in_connect`.
- Access (ADR 0076): a tool that reaches a connection – database, log, files, API, remote MCP – asks through `Asker`
  (`molecp_data::ai_requests`) on **every** call, also with the tunnel up: the block, refusals and the ask mode are decided
  there. Tunnels the user starts or uses call `TunnelInfo::note_user` / `AppCore::user_uses`, or the end of a task closes them.
- "End AI Access" must hold with *Ask once* too: `Ledger::ended` makes an open tunnel alone no longer enough (ADR 0087). A new way
  to be allowed goes through `Ledger::check`, never around it.
- Undo of an applied AI change (ADR 0087): only `proposal::revert` decides what is taken back, the result is checked like a file; a
  conflict is never resolved by guessing.
- **Data rules (ADR 0083):** SQL of an assistant reaches a database only as an `AiStatement` (`molecp_sql::data_rules::statement` →
  `run_for_assistant`); never call `run` with an assistant's text. Everything fails closed: unreadable structure, state or rule
  → nothing is sent. The check never rewrites; a new way around it gets a line in `crates/sql/tests/data_rules/refused.txt`
  first (tags: `my`, `pg`, `ch`, `li`). Redis: `key_rules::KeyGuard::statement`; a new entry in `redis::READ_COMMANDS` needs its shape
  there (which words are keys, does it show hash fields) – a test fails without. MongoDB: `doc_rules::DocGuard`,
  requests in `tests/data_rules/mongo.txt`; an operator joins `OPERATORS` only when it cannot turn a document into text, a number
  or name/value pairs, and an answer or error text reaches the assistant only through `run_documents_for_assistant`. Elasticsearch: `elastic_rules::ElasticGuard`,
  requests in `tests/data_rules/elastic.txt`; a query or aggregation type joins the lists only when every field it reads is named in the
  request, and an answer reaches the assistant only through `run_search_for_assistant`. How many names were taken out of an answer is
  never told to the assistant. New places that tell an assistant names go through `catalog_for_assistants` / `visible_keys` / `visible_glossary`.
- `molecp_sql::read_only::check` is the second line of defense (read-only transaction first): the normalized
  statement keeps string contents verbatim, so the scanner must end every string where the server does. Backslash
  escaping depends on the server (PostgreSQL `E'…'`/`standard_conforming_strings`, MySQL `NO_BACKSLASH_ESCAPES`/
  `ANSI_QUOTES`) → a backslash directly before the string's quote is rejected (`E'\'' ; COMMIT; …` bypassed the
  check before). The scanner's identifier / dollar-quote-tag rule must match the server's: PostgreSQL reads every
  non-ASCII byte as an identifier character, so `$€$…$€$` is a string there – `is_identifier` and the tag loop accept
  any non-ASCII character, or a `;` behind such a tag would slip through (ADR 0073; a multi-statement query defeats the
  read-only transaction via `COMMIT; BEGIN READ WRITE`). ClickHouse refuses external table functions (`url`, `file`,
  `remote`, …: SSRF / server-side file read, allowed by `readonly=2`) – also quoted (`` `url`( ``) and by family prefix
  (`iceberg*`, `s3*`, …); the list can never be complete, recommend a user without `SOURCES` privileges. Comments are dropped from the sent statement, so
  a comment mismatch is harmless. Recommend a read-only database user anyway (`SELECT dblink_exec(…)` or side-effect
  functions are not caught).

## Secret store & lock
- ADR 0043: the values (JSON) are sealed in `secrets.bin` (`molecp_ssh::sealed`, `molecp_auth` `SealedStore` as the
  vault's store); the OS store (macOS Keychain service "MoleCP", Linux Secret Service, `25-rust.md`) keeps only the
  master key (account "master-key"); the app never runs a password manager – a copy there is the user's backup
  (ADR 0043 addendum 2026-11-30). Read
  once per app run, written only when a value changed – every access of the ad-hoc signed app can trigger a macOS
  password prompt.
- A file whose key is missing, different or that does not authenticate is **never** overwritten and no new key is
  made while it exists – only "Unlock with Key" (must open the file) or an explicit "Discard Saved Values". The
  master key reaches the UI only via "Show Master Key" after `Auth::confirm_owner`.
- `SecretStore::exists` / `delete_item` are per account; `delete_all` removes every item of the service (Reset).
- A failed read (macOS prompt denied/cancelled, any status other than success / not found) is **not** cached
  and the item is never written while unread – saving on top of an empty cache would drop every other saved value.
- `Auth::stored_secret` returns `StoredSecret::Found` / `NotSaved` / `Locked` / `Unreadable`
  (`molecp_ssh::secrets`): never report "no password" when the values are only locked or unreadable (that sent users
  to re-enter a password that was saved).
- Database login passwords: account `database <uuid>` in the same item; `stored_secret(account, interactive)` – the
  automatic catalog update never prompts (only while unlocked and the item was read already), MCP queries may.
- Settings → Logins & Keychain lists the saved entries (names only, `molecp_ssh::secrets::label`, servers via `usage` in the
  app's secrets commands) to remove one by one: right away when the item was read in this app run
  (`Auth::is_loaded`), otherwise only after "Show Entries" – opening the tab must not trigger the macOS keychain
  prompt.
- "Use passwords, passphrase and PIN saved in the Keychain without asking" is default **on**; "Remember in Keychain" is
  pre-checked.
- Lock by hand (`Auth::lock_now`) also holds with the timeout lock off (ADR 0007 addendum 2026-12-22). "Lock and
  disconnect" (`connect::lock_disconnect` → `Engine::disconnect_everything`) shares `end_connections` with the key
  removal but ends every connection.
- Timeout lock (default on, 5 min): forget in-memory secrets; unlock with exactly one prompt – either the keychain
  prompt (detected by read duration) or LocalAuthentication (Touch ID / Mac password).
- **Unlock password (ADR 0059):** an optional password wraps the master key in a key slot of `secrets.bin` v2
  (Argon2id → XChaCha20-Poly1305, header = associated data of the values' seal; files without a slot stay v1). The
  mode is derived, never stored: slot + key item in the store = "Keychain or password", slot without item = "password
  only", no slot = "Keychain only" (`SealedStore::mode`). Mode changes only through `SealedStore::set_password` /
  `set_mode`, each reads the result back before the previous copy goes. "Password only": the store is never asked,
  the lock forgets key **and** values (`Auth::lock_now`), the password dialog (`Presenter::ask_unlock_password`, one
  at a time) opens only when a value is needed – never at launch, never for `stored_secret(…, false)`. "Continue
  without saved values" stops further dialogs for the app run (`Auth::password_declined`; "Unlock…" clears it). A
  wrong password never deletes, rewrites or counts anything (no lockout – no time rule). `secretLockPassword`: the
  password instead of Touch ID after the lock (mode 2); Linux `confirm_owner` uses it where a slot exists.

## Broken jump master
- A jump host restart can leave the ControlMaster process alive with a dead connection; new tunnels via mux then fail
  (`mux_client…`, `Stdio forwarding request failed`, `Control socket…`; `ssh_output::is_jump_master_error`). After
  such a tunnel failure the app ends the jump master (`ssh -O exit <alias>`) so the next attempt connects fresh. A
  dead master *process* is handled by ssh itself (stale socket removed, fresh connection) – it never produces PIN
  errors.

## Security key not plugged in
- `molecp_platform::fido::SecurityKeyWatcher` watches for HID devices with primary usage page `0xF1D0` (FIDO): macOS
  IOKit registry via `IOServiceAddMatchingNotification`, Linux `hidraw` uevents + sysfs report descriptor – never
  opening the device (PIN/ssh conflicts, Input Monitoring prompt). Required only if the configured identity's `.pub`
  starts with `sk-` (fallback: name `*_sk`).
- Without a key, tunnels stay queued, mounts and terminal masters are `WaitingForKey` (`MountStatus`,
  `SessionStatus`; cancel = unmount); on plug-in (`security_key_plugged`) all start (mounts one after another). An
  existing ControlMaster (`-O check`) needs no key and is used right away.
- Key **removal** (last FIDO device gone, `KeyCallbacks::on_removed`) → `security_key_removed` in
  `molecp_engine::engine`, only if the identity is a security key and "Watch the security key" is on (default on,
  `key_removal_watch`). Sub-options (default on, disabled while the watch is off): `key_removal_disconnect` ends
  tunnels (incl. queue), mounts (`mounts_tear_down_all`, also waiting/in-progress ones), terminal logins
  (`sessions_cancel_logins` → idle, not failed), terminal masters and jump masters (`ssh -O exit`), and bumps the
  engine's generation counter so a running reconnect stops; `key_removal_lock` calls `Auth::lock_now` – only
  meaningful with the timeout lock on (without it saved values are always used), so the toggle is disabled then. The
  3 s debounced network handler that follows a dock pull finds nothing active → no reconnect.
- With the watcher off, pulling the key alone does not end an established ssh connection – an unexpected "drop when
  the key was pulled" is usually the watcher (on by default) or a dock/hub with LAN (→ network change → reconnect).
  Check the colleague's setup before suspecting other software.

## Network changes
- `molecp_platform::net::NetworkWatcher` (interfaces + gateways signature, 3 s debounce) → `network_changed` in
  `molecp_engine::engine`: on LAN ↔ WLAN switch end jump masters (`ssh -O exit <jump alias>`) and terminal masters,
  reconnect active tunnels one after another (setting).
- Same setting: SFTP mounts are torn down right away (`mounts_tear_down`: SIGTERM/SIGKILL sshfs + all descendants,
  also sshfs from earlier app runs; then `molecp_platform::mounts::unmount` – `umount -f` / `diskutil unmount force`
  on macOS, `fusermount3 -u` on Linux – each with timeout, off the UI thread) and mounted again **one after another**.
  Otherwise sshfs' own `reconnect` kicks in only after the keepalive timeout and asks for PINs unexpectedly. A newer
  network change cancels the older reconnect run (generation counter).
- The askpass coordinator drops queued requests/touch notices of ssh processes that no longer exist (answers CANCEL).

## Data tab (ADR 0027)
- Everything the Data tab sends is read-only: read-only transaction (`DatabaseConnection::run` in `molecp_data::db`)
  plus `molecp_sql::read_only::check` for every statement built from user text – table browsing via
  `TableQuery::checked` (`molecp_sql::table`; identifiers and values only through `molecp_sql::quote`, the WHERE
  filter is user text), the Query tab via `read_only::check_select` (SELECT / `WITH … SELECT` only). Never
  concatenate identifiers or values without `molecp_sql::quote`.
- Query tab order: `molecp_sql::variables::prepare` (SET @var substitution) → `read_only::check_select` → server. The
  check is always the last step; never transform the statement after it.
- Explain (ADR 0080) goes only through `molecp_sql::explain::statement`: `check_select` on the user's text, then a constant
  prefix, then `read_only::check` on the result as the last step (it must come back unchanged). `EXPLAIN ANALYZE` runs
  the statement – never build one, never put user text or an option between `EXPLAIN` and the checked SELECT; keep the
  `explain:` self-test cases.
- Query history (ADR 0079): only `molecp_data::query_history` reads or writes the file; it keeps statements the user ran,
  never rows or error texts, and never reaches exports, diagnostics or MCP answers.
- psql output for the Data tab: structured mode (NUL records, U+001F fields, U+001E NULL) – the plain `-A` output
  splits values with line breaks into rows. MCP keeps the tab format.
- Reuse the `molecp_sql` building blocks for MCP instead of writing new SQL strings: `browse_table` is a
  `TableQuery` (`TableRef::from_name`, `table::parse_order`), `describe_table`'s keys come from `TableStructure`
  (`browser::read_structure`), MCP `query` runs `variables::prepare_script` before `read_only::check` (ADR 0027
  addendum 2026-11-29).
- `psql -d` is always `dbname='…'` (`molecp_sql::client::dbname_conninfo`): a name with `=` is otherwise a libpq
  connection string whose `host` overrides `-h` – the password went to another host (ADR 0046).
- The control socket answers only peers with the app's uid (`peer::is_same_user`) – the 0600 socket file is the
  first line, not the only one. `AppCore::set_control` binds/releases it when AI Assistants → Access changes.
