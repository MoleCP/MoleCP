# Troubleshooting

Error message / symptom → cause → fix. First step for any connection problem: open the log (magnifier icon next
to the server) – it contains the full `ssh -v` / sshfs output. Logs on disk: macOS `~/Library/Logs/MoleCP/`, Linux `~/.local/state/molecp/log/` (builds before 2026-11-29: `~/.ssh/molecp/log/`) (`tunnel-*.log`,
`session-*.log`, `mount-*.log`, `browse-*.log`). "Copy Diagnostics" (Settings → General → Support) collects versions,
setup, states and recent logs without secrets.

## Saved passwords (secrets file, ADR 0043)

### Settings → Logins & Keychain: "The master key of the secrets file is missing" / "does not belong to the secrets file"
- **Cause:** `secrets.bin` exists, but the Keychain / Secret Service has no `master-key` item (new login keychain,
  item deleted, other computer) or a different key. The app never overwrites the file then – every login asks again.
- **Fix:** "Unlock with Key" with the `MCPK1-…` key from the password manager (or where it was noted). Without the key:
  "Discard Saved Values" and let the dialogs save them again.

- Also seen after the password manager key source was removed (ADR 0043 addendum 2026-11-30): a build of
  2026-11-29 had moved the key out of the Keychain into the password manager – same fix, the key is in the password
  manager.

## Elasticsearch (ADR 0085)

### "Empty reply from server – the server probably expects HTTPS" / "wrong version number"
- **Cause:** the module's `tls` does not fit the port: Elasticsearch 8 speaks HTTPS by default, older or changed setups plain HTTP.
- **Fix:** Connections → the module → TLS: **on (https)** (`tls: require`) or **off (http)**.

### The table list has no document counts, or is empty
- **Cause:** counts need the index privilege `monitor`, the list itself `view_index_metadata`. A login with `read` alone can search but sees no list.
- **Fix:** add `view_index_metadata` (and `monitor`) to the role.

## Connecting / tunnels

### "Could not write config: … is not a folder of this user (another user's folder or a link) – remove it and try again"
- **Cause:** the app's runtime / temp folder (Linux without `XDG_RUNTIME_DIR` and `/run/user/<uid>`: `/tmp/molecp-<uid>`)
  exists but belongs to another user or is a symbolic link. The app refuses to write `connections.conf`, terminal
  scripts or downloads there – another user could read or swap them (audit 2026-12-15). Same text with "No temp
  folder" for AI file reads over SCP and "Cannot create a temporary folder" for drags.
- **Fix:** check who owns the folder (`ls -ld <folder>`); remove it if it is not yours (ask the admin if someone
  else created it on purpose) and try again – the app creates it 0700 for you.

### Windows: `banner exchange: Connection to UNKNOWN port -1: Connection refused`
- **Cause:** Win32-OpenSSH with `ConnectTimeout` (the app sets it on direct hosts) takes a refused first address for
  connected and never tries the next one – a name with an IPv6 address nobody listens on (`localhost` → `::1`) fails
  although IPv4 works (2026-12-23, `OpenSSH_for_Windows_9.5p2`).
- **Fix:** a newer build than 0.17.0 (no `ConnectTimeout` for host names); with a `connect-timeout` of its own:
  `ssh: address-family: inet` in the connection (Edit → SSH options), or the IPv4 address as host.

### Windows (0.17.0 and older): `getsockname failed: Not a socket` / "Host key verification failed." with a pinned key
- **Cause:** a jump host with `control:` / the app refused its own askpass helper (stderr: "askpass request refused").
- **Fix:** a newer build (ADR 0064 addendum 2026-12-23).

### Windows (0.17.0 and older): a mount fails with "sshfs exited with code 1" right after the login
- **Cause:** SSHFS-Win and the Windows ssh cannot talk to each other (ADR 0064 addendum 2026-12-23).
- **Fix:** a newer build; until then the file browser.

### `Permission denied (publickey)` with a security key (`id_ed25519_sk`)
- **Cause:** macOS' own `/usr/bin/ssh` is used – it cannot use FIDO keys and skips the key silently
  (log: `ignoring authenticator-hosted key … no SecurityKeyProvider`).
- **Fix:** `brew install openssh` (the app prefers `/opt/homebrew/bin/ssh`; MoleCP → Requirements shows the status).
  Linux: the distribution's `openssh-client` needs FIDO support (`libfido2`).
- If Homebrew ssh is used: the key may not be authorized on that host – check whether `Server accepts key` appears.

### `Connection closed by UNKNOWN port 65535` on a `cloud: aws-ssm` connection (ADR 0047)
- ssh's own line after the AWS CLI (the `ProxyCommand`) failed – the CLI's message is the line before it in the log;
  the app adds the next step (`ssh_output::cloud_session_problem`).
- `SessionManagerPlugin is not found` → the plugin is missing or not in the folders of the command's own `PATH`
  (`engine::config::aws_command`: plugin folder, aws folder, Homebrew, `/usr/local/bin`, `/usr/bin`, `/bin`).
- `Token has expired` / `Error when retrieving token from sso` → `aws sso login --profile <profile>` in a terminal.
- `TargetNotConnected` → the instance is stopped or its SSM agent is offline / has no SSM instance role.
- `AccessDeniedException` → the user's AWS role lacks `ssm:StartSession` on the instance (or the
  `AWS-StartSSHSession` document).
- Check by hand: copy the `ProxyCommand` line from `connections.conf` and run it with `%h`/`%p` filled in – it must
  print `SSH-2.0-…`.

### Stuck after `debug1: Next authentication method: publickey`, no dialog appears
- **Cause:** a foreign ssh-agent (1Password, Secretive, gpg-agent) in `SSH_AUTH_SOCK` waits for approval.
  Check: `launchctl getenv SSH_AUTH_SOCK`.
- The app sets `IdentityAgent none` in its internal config (`connections.conf` in the runtime folder: macOS `~/Library/Caches/MoleCP/`, Linux `/run/user/<uid>/molecp/`) – if the log still
  shows the agent, check that the connection runs through the app (not a terminal with the user's own config).

### Spinner for a long time, then `ssh: connect to host … Operation timed out` (not in the VPN)
- **Cause:** the jump hosts resolve to public IPs that only answer from the VPN; without VPN the SYNs are dropped.
- The app-internal config sets `ConnectTimeout 10` (jump hosts, direct hosts, `-sftp` hosts) → fails after 10 s
  with "the server is not reachable. Check your network connection (VPN?)." (`molecp-ssh` `is_unreachable`); click again after
  connecting the VPN.

### `Stdio forwarding request failed: Session open refused by peer` / `channel N: open failed: connect failed: Name or service not known`
- **Cause:** the jump host cannot resolve or is not allowed to reach the target hostname → wrong `host:` in
  connections.yaml (e.g. `db1.example.com` instead of `db1.dc1.example.com`).
- **Fix:** use the canonical hostname (ask the user for its source). Close a stale jump
  master: `ssh -O exit <JumpAlias>`.

### Import refused: `host "…" is not a valid hostname (letters, digits, ".", "-", "_", ":" and "%" only)`
- **Cause:** a connection's `host` (or a mount endpoint host) contains characters that are not part of a hostname.
  A host reaches the user's shell through ssh's `ProxyCommand` / `-W [%h]:%p` of a jump, so shell metacharacters
  (`'`, `` ` ``, `$`, `;`, spaces, …) are refused – otherwise an imported connection could run a command (ADR 0073,
  2026-12-22). IPv6 literals (`2001:db8::1`), cloud instance ids (`i-…`) and normal names pass.
- **Fix:** correct the host to the real hostname / IP. A real host never needs those characters.

### Import refused: `mount point "…" must not contain ","`
- **Cause:** the mount folder name joins sshfs' comma separated `-o` list (`volname=` on macOS / Windows) – a `,` would
  add an sshfs option of its own, e.g. `ssh_command`, which runs a program at the first mount (ADR 0073 addendum,
  2026-12-22). Linux never had the label, but the check is the same everywhere (the file is shared).
- **Fix:** rename the mount folder without a comma (spaces and umlauts are fine).

### `Local port NNNNN is already in use`
- Another tunnel/terminal (or a local DB) uses the port → find the process with
  `lsof -nP -iTCP:NNNNN -sTCP:LISTEN` and stop it.
- `lsof` shows an `ssh … -F …/molecp/connections.conf -N … <server>` whose parent is no MoleCP app
  (`ps -o ppid= -p <pid>` → PID 1, or on Linux `systemd --user`): a tunnel orphaned by an app run that did not quit
  normally. The app ends these at launch (`molecp-engine` `end_orphaned_tunnels`) → restart the app. Linux builds
  before 2026-11-28 only ended tunnels with parent PID 1 and missed the ones `systemd --user` had adopted.

### App disappeared
- **Check (macOS):** crash reports `~/Library/Logs/DiagnosticReports/molecp-*.ips`; exits without a report:
  `/usr/bin/log show --last 1h --style compact --predicate 'eventMessage CONTAINS "molecp" AND eventMessage CONTAINS
  "Process exited"'` (in zsh `log` is a builtin – use `/usr/bin/log`). Signal exits such as SIGTERM/SIGKILL write no
  crash report. Linux: `journalctl --user -n 200`, or start `molecp` from a terminal to see stderr.
- Tunnels of a crashed run keep running as orphans → see "Local port … already in use".

### `Host key verification failed`
- New server → the app shows an "Unknown host key" dialog; if it was declined, connect once via the terminal button.
  Changed host key → remove the old entry: `ssh-keygen -R "[host]:port"`.

### Orange "known_hosts has another host key for … – the pinned key is not checked"
- `~/.ssh/known_hosts` has a key for a server with `hostkey:` that matches none of the pins; ssh trusts it without
  asking, so the pin is bypassed (ADR 0023). "Remove from known_hosts" → the next connection asks and the pin
  decides. If it is then refused with "Host key does not match", the pin (`hostkey:` in connections.yaml) is outdated – check with the
  server's admin before changing it.

### Dialog "This login was not started by MoleCP in this run – saved values are not used"
- An ssh that the running app did not start asks (usually sshfs of a mount from before an app restart that
  reconnects). Enter the value or cancel; unmount/mount again (or the next network change) puts the mount under the
  app again. Requests from anything other than the app's askpass helper under ssh are refused without an answer
  (ADR 0022).

### Askpass dialogs suddenly come from the helper ("MoleCP is not running – …") although the app runs; MCP tools fail to reach the app
- The socket files (`molecp-askpass-<uid>.sock`, `molecp-control-<uid>.sock` in `$TMPDIR` on macOS,
  `$XDG_RUNTIME_DIR` on Linux) no longer belong to the running app – e.g. a second instance took them over and ended.
  Check: `lsof -U | grep molecp-` shows only the app, but connecting is refused. Only a restart of the app helps.
- The app logs "askpass socket is served by another instance" when another instance already answers on the socket –
  quit the other instance.

### App hangs after LAN ↔ WLAN with SFTP mounts
- The app never touches a mount point (mount state comes from the mount table only); a call on a dead mount would
  block. Diagnose a hang with `sample <pid> 5` (macOS) – a stack in `lstat`/`getattrlist` means a file system call
  on a mount.
- Still hanging mount: `mount | grep -i fuse`, then `umount -f <mount point>` (or `diskutil unmount force <path>`;
  Linux: `fusermount3 -u -z <mount point>`).

### Hangs for a long time after switching LAN ↔ WLAN
- Dead jump master reused. The app detects network changes and reconnects (Settings → Network & Mounts → Network); otherwise
  `ssh -O exit <JumpAlias>` and connect again. All app connections have keepalives (~45 s detection).

### `Can't open user config file /…/Library/Application: No such file or directory`
- A config path with a space was passed unquoted to ProxyJump. The app's config lives in a folder without spaces (ADR 0041; no
  space); if this shows up, an ssh outside the app was started with a `-F` path containing a space.

## Security key / passphrase / PIN

### `sign_and_send_pubkey: signing failed for ED25519-SK …: incorrect passphrase supplied to decrypt private key`
- **Cause:** a **wrong PIN** (ssh reports it as passphrase) – **or a cancelled PIN/passphrase dialog**: ssh then tries an
  empty PIN and prints the same message. The app recognizes the cancel ("Login cancelled …") and keeps the PIN; only
  a real wrong PIN is dropped and removed from the saved values.
- Seen e.g. as "Terminal: … incorrect passphrase" while the tunnel of the same server is "Connected" (the PIN worked
  for the tunnel; the terminal login's dialog was closed).
- **Careful:** a YubiKey has 8 PIN retries in total. Check (read-only): `fido2-token -L`, then `fido2-token -I <dev>`
  → `pin retries`. A correct PIN resets the counter.

### `… signing failed … invalid format` / key not recognized anymore
- **Cause:** a generic security-key error, **not** a wrong PIN: touch timed out, key still busy with an aborted
  request (e.g. after a connection drop / reconnects), or PIN blocked until re-insert (3 wrong attempts per insertion).
- **Fix:** unplug and re-plug the key, try again. The app keeps the PIN in this case (ADR 0014).

### `fido_dev_get_assert: FIDO_ERR_PIN_AUTH_BLOCKED` (shown as `… signing failed … invalid format`)
- **Cause:** the key accepts no PIN until it is re-plugged – normally after 3 wrong PINs since insertion; the PIN
  entered for this attempt was not even checked. Seen at a user who still had an **ssh session in a terminal (own
  `~/.ssh/config`)** open in parallel: ssh outside the app is not serialized by the askpass coordinator, so its
  key/PIN requests can collide with the app's. That user had only **2 of 8** `pin retries` left → 6 real wrong PIN
  verifications (the counter only drops on a wrong PIN, not on collisions or key errors) – collisions alone don't
  explain it; ask where wrong PINs were typed (terminal prompts).
- **Fix:** close/finish the other ssh sessions, re-plug the key, connect again via the app. Check
  `fido2-token -I <dev>` → `pin retries` before guessing PINs (8 total; 0 = `FIDO_ERR_PIN_BLOCKED`, reset needed).

### PIN dialog keeps coming back after a connection drop, PIN is surely correct
- Re-plug the key. Check the PIN counter (`fido2-token -I <dev>` → `pin retries`): still 8 = no real wrong attempt
  happened. A PIN that already logged in during this app run is kept and asked again with a re-plug hint (ADR 0014).
- The log (magnifier) shows which case it was: `incorrect passphrase` (PIN) vs `invalid format` (key) vs
  `mux_client…` / `Stdio forwarding request failed` (broken jump master, closed automatically by the app).

### Password / one-time code dialog comes back up to 3 times after "Cancel" (builds before 2026-11-24)
- ssh takes a failed askpass for an empty answer, sends it and asks again (`NumberOfPasswordPrompts` = 3, per
  method: keyboard-interactive and password). Since 2026-11-24 the coordinator ends the asking ssh (SIGTERM) before
  answering the cancel (`Kind::ends_login_on_cancel`) → "Login cancelled". Passphrase/PIN dialogs are unchanged.

### `… from agent: agent refused operation`
- An ssh-agent tried to sign with the FIDO key (agent + FIDO from GUI apps is unreliable). App connections use
  `IdentityAgent none` (ADR 0005) – the message comes from an ssh outside the app.

### Connection dropped when the YubiKey was pulled / status "Waiting for security key – plug it in"
- With Settings → Logins & Keychain → Security key "Watch the security key" on (default), pulling the key ends the connections on
  purpose. Otherwise an established connection does not need the key; a drop then comes from a network change –
  usually the key sits in the same dock/hub as the LAN adapter.
- Logins wait until a FIDO key is plugged in and then connect on their own. If a key *is* plugged in but the status
  stays: macOS `ioreg -r -c IOHIDDevice -l | grep -B30 '"PrimaryUsagePage" = 61904'` must list it; Linux: the key's
  `hidraw` device must exist and be readable (udev rules from `libfido2`).

### "Touch your security key" stays open / key keeps blinking
- Click **Cancel** in the notice: the app ends the waiting ssh process, the key stops waiting and the login is shown
  as "Login cancelled" (PIN kept). Then connect again.

### "This password does not open your saved values" (unlock password, ADR 0059)
- **Cause:** a different password than the one set (password manager entry of another computer, old entry after a
  change). Nothing is deleted or counted – try again as often as needed.
- **Fix:** the entry under the account "MoleCP unlock" that belongs to this computer's file; else "Use Keychain
  instead" (mode Keychain or password), or Settings → Logins & Keychain → "Unlock with Key" with the `MCPK1-…` master key.
  Password and master key both lost → only "Discard Saved Values".

### The password manager does not fill the unlock dialog (Proton Pass, ADR 0059)
- **Cause:** the dialog is a window of the app, not a web page. Managers that fill only through their browser
  extension (Proton Pass, seen 2026-12-10) never see it; 1Password (Universal Autofill ⌘\) and KeePassXC (auto-type)
  fill any window. macOS Passwords AutoFill is unverified.
- **Fix:** copy the "MoleCP unlock" entry in the manager and paste it (the eye button shows what was pasted).

### Settings → Logins & Keychain: "the secrets file has version 2 – update MoleCP" (older build)
- **Cause:** an unlock password was set in a newer build (file version 2), then an older build was started. The older
  build never overwrites the file; saved values are asked again.
- **Fix:** update the app (or start the newer build again).

### macOS asks for the Mac password (Keychain) repeatedly
- The app is ad-hoc signed → each new build is a "new app" for the Keychain. Choose **Always Allow**.
  The app reads its single Keychain item (service "MoleCP") once per run; after the timeout lock only Touch ID / Mac
  password is asked.

### Linux: saved values are not remembered after a restart
- No Secret Service is running (gnome-keyring, KWallet, KeePassXC) → secrets stay in memory for the session only,
  never in a file. Install/start a Secret Service provider; a locked collection asks for its unlock password once.
  Or set an unlock password with "Unlock password only" (Settings → Secrets, ADR 0059) – it needs no Secret Service.

## SFTP mounts

### Mount button disabled
- sshfs not found → macOS: install macFUSE + sshfs (`/usr/local/bin/sshfs`) or FUSE-T
  (command in MoleCP → Requirements, `MAC_SSHFS`); Linux: `sshfs` + `fuse3`. Set the path in Settings → Network & Mounts
  if it is not found. The file browser works without FUSE.

### `Refusing to load cask macos-fuse-t/cask/fuse-t-sshfs from untrusted tap macos-fuse-t/cask`
- Homebrew 6+ (Tap Trust) loads casks of third-party taps only after `brew trust`. The old install command
  (`brew tap … && brew install fuse-t fuse-t-sshfs`) fails there. Trust only the two casks, not the whole tap:
  `brew trust --cask macos-fuse-t/cask/fuse-t macos-fuse-t/cask/fuse-t-sshfs`, then
  `brew install --cask macos-fuse-t/cask/fuse-t macos-fuse-t/cask/fuse-t-sshfs` (current Requirements command).
  `macos-fuse-t` is FUSE-T's own vendor tap. Don't recommend `HOMEBREW_NO_REQUIRE_TAP_TRUST` (deprecated).

### Stuck on "Unmounting…"
- With a dead connection the app ends sshfs after 10 s and forces the unmount; "Resource busy" (a file is still open
  on the mount) is reported and never forced – unless the mount's session master is gone (connection lost, builds
  from 2026-12-07): then sshfs is ended and the unmount forced too. Before, the mount jumped back to "mounted" and
  sshfs kept reconnecting (Linux: `fusermount: failed to unmount …: Device or resource busy`).

### Stuck on "Mounting…", log shows `fuse: daemonize requested after mount started; continuing in foreground`
- Expected text: FUSE-T / newer macFUSE keep sshfs in the foreground; the app runs sshfs with `-f` and detects the
  mount via the mount table. If it hangs, the log shows the ssh step where it stops.

### `Cannot create <mount folder>/… – check permissions`
- The mount folder (default `~/mnt`) does not exist / is not writable for this user → change Settings → Network & Mounts →
  Mount folder.

### sshfs does not start: `Library not loaded: …libglib-2.0…` (dyld)
- **Cause:** `glib` (dependency of Homebrew sshfs) is missing.
- **Fix:** `brew install glib`, then mount again.

### `unknown option` from sshfs
- The FUSE variant does not support an option (e.g. `modules=iconv` on some FUSE-T builds) → adjust Settings →
  SFTP → sshfs options.

### connections.yaml import: "… must not contain line breaks or control characters" / "name … may only contain letters …"
- Security check on load: such values could inject lines into the ssh config or the terminal script.
  Fix the file (no `|` blocks for values, names without spaces/shell characters). If a user's
  file suddenly contains such values, ask where it came from.

### Passphrase / PIN / touch dialogs keep coming back after a server restart, "Cancel" does not stop them (only mounts)
- **Cause (builds before 2026-12-07):** the server restarted or the connection broke → the mount's session master
  died → sshfs' `reconnect` started its ssh again and again, and that ssh fell back to an **own login** (socket
  gone): one passphrase/PIN dialog and touch per attempt, "Cancel" ended only that one ssh. A colleague's mount log
  had 573 attempts; 449 ended with `kex_exchange_identification: banner line 0: Not allowed at this time` – the
  server's `PerSourcePenalties` (OpenSSH ≥ 9.8) blocking the client IP because of the many failed logins (other users
  behind the same NAT address are blocked too). Aborted FIDO requests left the key stuck (no blinking).
- **Fix:** sshfs' ssh now only uses the master (`MUX_ONLY` in `molecp_engine::mounts`: `ProxyCommand=false`,
  `BatchMode=yes`); a lost master ends the mount with "Connection to the server lost – unmounted"
  (`mounts_master_lost`); since the second build of 2026-12-07 the app mounts it again by itself with one own login
  (new attempts only while the server refuses / is unreachable – Settings → Network & Mounts → Lost mount, `mounts_remount`). Old build: unmount, re-plug the key, wait
  until the server lets you in again (penalty ends after a while), mount.
- Log signs (mount log): the line pair `Control socket "…/cm-…" does not exist` → `Connecting to …` repeated many times.

### Mount asks for PIN although a terminal to the server is open
- The mount uses the terminal's connection only when the SFTP endpoint is the server itself with the same login
  (no own `sftp.host`, user, key or auth); otherwise it logs in over its own `<id>-sftp` connection.

## Menu bar / tray

### App uses a lot of CPU
- Check with `ps -o pcpu= -p $(pgrep -x MoleCP)` (Linux: `molecp`); an idle app is near 0 %. `sample <pid> 5` (macOS) shows the busy
  thread – note it in the bug report.

### The window does not appear when starting the app
- Expected with the menu bar / tray icon: the app starts without a window. Open it via "Open Window" in the panel /
  tray menu or by launching the app again; or tick Settings → General → Start → "Show window at launch".

### Linux: no tray icon
- GNOME needs the "AppIndicator and KStatusNotifierItem Support" extension (MoleCP → Requirements). Without a tray
  the app is fully usable from the main window.

### Linux (AppImage): `/bin/fish: /tmp/.mount_…/usr/lib/libpcre2-8.so.0: no version information available` as the error
- Builds before 2026-11-24 passed the AppImage's library paths to ssh; ssh starts the user's shell for `ProxyJump`
  (`$SHELL -c`), which then loaded the AppImage's libraries. Fixed: children get an environment without the
  AppImage paths (`molecp_platform::command`), and such linker warnings are no longer shown as the error. The
  real error was hidden behind it – look at the next lines of the log (magnifier).

### Test environment on Linux: `no such identity: /Users/…/testenv/keys/id_ed25519_dev`
- `testenv/dev-connections.yaml` was generated on the Mac with absolute paths and arrived on Linux via the sync folder.
  Since 2026-11-24 `testenv/setup.sh` writes `~/…` paths (works when the project is at the same place below the
  home folder on both machines); otherwise run `testenv/setup.sh` on the Linux machine. Connections imported from it
  into the app's store need a new import.

### Linux: the panel does not open at the tray icon / does not close when clicking elsewhere
- Wayland does not let apps place windows: the compositor decides where the panel appears (KDE: System Settings →
  Window Management → Window Behavior → placement). On X11 it opens at the icon (ADR 0032).
- Not closing on outside clicks = the panel never got the focus (host without XDG activation token, older Plasma /
  GNOME extension). Click into it once, or click the tray icon again to close it. The right click always opens the
  native menu.

### Linux: `panicked … Cannot start a runtime from within a runtime`; tray menu only "Open Window / Settings / Version / Quit"; "Reading tables…" forever
- Builds before 2026-11-23: `ksni` (tray) enabled zbus' `tokio` feature, so zbus' blocking API (notifications, Secret
  Service) built an own tokio runtime – called on a Tauri async worker it panicked. The tray task died before its
  first refresh (menu without servers, "Version" without value), later secret store reads could die the same way.
  Fixed: `ksni` with `async-io` (`crates/app/Cargo.toml`), blocking D-Bus calls only on the blocking pool. Check after
  dependency changes: `rust/cargo tree --target x86_64-unknown-linux-gnu -e features -i zbus` must not list `tokio`.
- `Gtk-Message: Failed to load module "colorreload-gtk-module"` / `"window-decorations-gtk-module"` and `GStreamer
  element appsink not found` are harmless (host GTK modules not in the AppImage; GStreamer plugins missing –
  `gst-plugins-base`/`-good`, `testenv/setup-linux.sh`).

### "Open at login" does not start the app
- macOS: the app installs a LaunchAgent `~/Library/LaunchAgents/local.molecp.autostart.plist`; it takes effect at the
  next login. System Settings → General → Login Items must allow it ("Allow in the Background"). Check:
  `sfltool dumpbtm | grep -A6 molecp`. Linux: `~/.config/autostart/molecp.desktop`.
- Builds before 2026-11-29 wrote the entry only when the setting was toggled – the default "on" never took effect.
  Now the first start writes it once (`launchAtLoginApplied` in settings.json); a debug build never does. An entry
  removed outside the app later stays removed – toggle the setting off and on to write it again.

### "Do I have to save the settings?"
- No – settings apply immediately. The "Close" button and the window's close button both just close the window.

### Dock icon (macOS)
- `lsappinfo info -only ApplicationType MoleCP`: `UIElement` while no window is open (menu bar mode), `Foreground`
  while a window is open.

## App start / distribution

### "Apple could not verify … is free of malware"
- Not notarized. `xattr -dr com.apple.quarantine "/Applications/MoleCP.app"` or System Settings →
  Privacy & Security → Open Anyway.

### App starts in the Connections tab with "No connections yet"
- Expected on first start: import the team export (`connections_team*.yaml`) that was sent along – the first import is saved automatically
  (only if it has problems, e.g. duplicate names, it stays unsaved and the problems are shown).

### GitHub Actions: macOS job cancelled, "The configuration 'macos-14-arm64-us-xl' is not supported"
- **Cause:** the `runs-on` image was retired by GitHub (macos-14 on 2026-11-02); the job is cancelled before any step.
- **Fix:** move `runs-on` in `ci.yml` and `release.yml` to a supported image (`macos-15` since 2026-11-29). The
  runner image does not decide the minimum macOS – `MACOSX_DEPLOYMENT_TARGET` does (14.0). A release tag pushed
  before the fix runs the old workflow file: move the tag to the fixed commit or push a new one.

### GitHub Actions: regression step "no such file or directory: …/rust/target/debug/molecp-cli"
- **Cause:** `cargo test` builds test harnesses, not the `molecp-cli` binary (the crate has no integration tests), and
  `tests/regression.sh` does not build when `MOLECP_BIN` is set.
- **Fix:** `ci.yml` builds `-p molecp-cli` right before the regression step – keep it when changing the steps.

### GitHub Actions: `socket_peer_and_ownership` fails with equal `SocketIdentity` (dev, ino)
- **Cause:** the runner's file system reused the inode number of the replaced socket file. `SocketIdentity` holds the
  birth time since 2026-11-29 (`molecp_platform::peer`); keep it – (dev, ino) alone is not unique over time.

## Data tab / databases

### Redis: `NOAUTH HELLO must be called with the client already authenticated…`
- No database login is assigned to the module: **Set Up Login…** next to the message (ADR 0077). Only a password, no user:
  leave the user empty (= `default`). Builds before 2026-12-24 named the SSH user here – it was never sent to Redis.

### `ERROR 1045 (28000): Access denied for user 'dev'@'localhost' (using password: NO)`
- No database login is assigned: the app uses the SSH user without password (MySQL `auth_socket`). Connections tab →
  connection → database module → Your settings → Database login (one per database module, ADR 0031) → New Login…;
  logins themselves: Settings → Logins & Keychain. Since 2026-11-24 the error text says which login was used and where to
  change it. Test environment: `testenv/setup.sh --credentials` prints user and password.
- Colleague says "I can't set the database user": before 2026-11-24 the login row in the Connections tab (then: Servers tab) was hidden while
  MCP access was off, and only the first database of a server had one.
- The line `WARNING: option --ssl-verify-server-cert is disabled, because of an insecure passwordless login.` before it
  comes from the MariaDB client (Linux) – the app drops it since 2026-11-23 (`molecp_sql::client::client_error`).

### `certificate verify failed` / `does not match host name` / `root certificate file "system"` (database `tls: verify`)
- `tls: verify` (PostgreSQL, ADR 0047) checks the certificate against the target's host name and the **system's** CA
  store (`sslrootcert=system`). RDS / Azure CAs are not in every system store – import the provider's CA bundle or
  use `tls: require`. `root certificate file "system"` = psql / libpq older than 16.
- `server does not support SSL, but SSL was required` → the module says `tls: require`, the server has no TLS.

### Data tab "Reading tables…" forever / data catalog not updated after connect although a database login is set
- Builds before 2026-11-24: a password typed into a database login was saved but not kept for the session; the
  automatic update on connect never prompts, so it found the saved passwords "locked" (MCP tab shows the failure).
  And a failed update sent no event, so a pane already showing "Reading tables…" waited forever. Fixed: the typed
  password is kept for the session; every finished update (also a failed one) notifies the UI.
- Still expected after an app restart: the automatic update on connect cannot read a saved database password until
  the saved passwords were unlocked once in this run (Data tab "Reload" or MCP "Update Now" unlocks them).

### Data tab keeps "The tunnel of … is not connected." with Connect / Reload after connecting
- Builds before 2026-11-25: `data-tunnel-status` carries the **database source id** (one tunnel per module, ADR 0033),
  the UI matched it against the server id – for a further database (`<server>/<name>`) it reloaded the server list
  asynchronously and the browser still saw the old state; the Structure was only reloaded when the Data grid had no
  result. Fixed: `dataShared.setTunnel` matches the source id, the browser *watches* the tunnel state and reloads data,
  structure and schema overview after connect.

### `ERROR 1267 (HY000): Illegal mix of collations (…) for operation '='` in a query
- Not an app error: the joined/compared text columns have different collations. Structure (orange collation) and the
  schema overview (click the schema; "Mixed collations") show which. Fix in the query:
  `ON a.email = b.email COLLATE utf8mb4_0900_ai_ci` – an index on the converted side is then not used.

### `the url(…) table function is not allowed (it reads from outside this database)` (ClickHouse)
- Not a bug: the read-only check refuses ClickHouse table functions that reach outside the module's database –
  `url`, `remote`, `file`, `s3`, `jdbc`, `mysql`, … (SSRF / a file on the DB server; `readonly=2` would still allow
  them). ADR 0073. A column or alias named like one is fine – only `name(` is refused. Query the module's own tables.

### `only one statement per query` / `unterminated dollar quote` on a query that looks like one statement (PostgreSQL)
- The read-only scanner follows PostgreSQL's rule that every non-ASCII character is an identifier / dollar-quote tag
  character (ADR 0073, 2026-12-22). A `$tag$…$tag$` with a non-ASCII tag is read as a string, so text after it that
  the writer thought was inside the string is seen as a second statement. Intended: close the dollar string with the
  exact same `$tag$`, or use a plain `'…'` string. The Data tab / MCP allow one read-only statement only.

## Claude / MCP mode

### "MoleCP is not running (or MCP access is turned off in its AI Assistants → Access) – please start the app."
- The MCP process (`molecp-cli --mcp`) could not reach the control socket `molecp-control-<uid>.sock`: app not
  running, or MCP is off (no socket while off). Builds before 2026-11-29 also needed an app restart after enabling
  MCP; newer ones start/stop the socket when the setting changes (`AppCore::set_control`; an alert names the cause
  when it cannot bind, e.g. another instance serves it). A connection from another user id gets no answer at all
  (peer uid check) – also shows up as this text.
- Linux, app runs, sockets in `/run/user/<uid>/`: builds before 2026-11-29 looked in `/tmp/molecp-<uid>/` when the
  MCP client started them without `XDG_RUNTIME_DIR` (Claude Desktop passes only ~5 variables – check
  `tr '\0' '\n' < /proc/<pid of molecp-cli>/environ`). Fixed by `peer::runtime_dir`; with an old build a symlink
  `/tmp/molecp-<uid>/molecp-control.sock → /run/user/<uid>/molecp-control.sock` works around it.

### After an update the assistant still behaves like the old version
- Builds before 2026-12-15 ran the MCP server in the `--mcp` process the client keeps for days, so it stayed on the
  former code (seen 2026-11-29 / 2026-11-30: old texts, calls missing from Activity). Since ADR 0069 that process is
  a relay and the server runs in the app – restart the assistant **once** after updating from an older build; later
  updates reach it at once. Check which kind runs: `ps -o lstart= -p <pid>` of the `--mcp` process vs. the update.
- A relay that the app refuses ("speaks relay version …") is from a build with another relay protocol – restart the
  assistant once.

### A tool appears only after restarting the assistant (Claude Desktop)
- Seen 2026-12-15: switching on AI changes (Access → Changes) or adding a remote MCP server showed the new tools in
  Claude Desktop only after a restart. The MCP server notices the change within 5 s and sends
  `notifications/tools/list_changed` (`control_mcp` test `tool_list_change_reaches_a_running_session`); Claude Code
  re-lists, Claude Desktop does not. Since 2026-12-22 `find_tools` / `call_tool` (listed always) reach such tools
  without a restart – ask for the MCP server by name; older builds: quit Claude Desktop fully and start it. Tools
  that should work without that are listed always and refuse while switched off (`run_parallel`, ADR 0068).
- Claude Desktop does not start an MCP server again that ended – that is why "End Old Sessions" (builds before
  2026-12-15) always needed a restart of Claude Desktop; it is gone with ADR 0069.

### A running Claude (also Claude Code) does not find a newly set up MCP server
- **Not reviewed:** only confirmed tools are offered – `find_tools` names servers that wait for the login or review.
- **The assistant started before MoleCP** (builds before 2026-12-22): the relay answered `tools/list` with the
  built-in tools and did not announce the app's first start, so the client kept that list until it reconnected
  (`control_mcp` test `relay_announces_the_tools_when_the_app_starts_after_the_client`). Workaround: `/mcp` → MoleCP →
  Reconnect. After updating, restart the assistant once – a running relay is still the old binary.
- **The client ignores `tools/list_changed`** (Claude Desktop): see the entry above; `find_tools` / `call_tool`.

### MCP client does not list the MoleCP tools / "command not found"
- The registration points to `molecp-cli` inside the app bundle; after moving the app AI Assistants → Access shows
  "Outdated – app location or name changed" – register again there (Claude Code, Claude Desktop, Grok Build (Cursor)).
- Linux AppImage, builds before 2026-11-29: the registration pointed into the AppImage's mount
  (`/tmp/.mount_…/usr/bin/molecp-cli`), which is gone after every app restart. Newer builds register the AppImage
  itself (`<path>.AppImage --mcp`) – register once more in AI Assistants → Access (Claude Desktop must not run while its file
  is written).

### MoleCP is listed twice in the assistant (`molecp` and `MoleCP`), every tool exists twice
- Builds before 2026-11-27 registered the server as `molecp`, newer ones as `MoleCP`; the clients keep both
  entries. AI Assistants → Access shows "Outdated": the copied Claude Code command removes the former entry
  (`claude mcp remove --scope user molecp`), "Add to Claude Desktop" replaces it. Grok Build (formerly Cursor) writes its config itself –
  remove the `molecp` entry in its MCP settings (or from `~/.cursor/mcp.json`).
- Cursor was renamed **Grok Build** on 2026-11-30. MoleCP shows it as "Grok Build (Cursor)" and finds it under either
  bundle name; the install link (`cursor://…`) and `~/.cursor/mcp.json` stayed. Should a later Grok Build release move
  them, "Add to Grok Build" does nothing / the status stays "not added" – check `registration::cursor_*` then.
- Claude Code permission rules name the server: `mcp__molecp__…` rules no longer match, the tools are
  `mcp__MoleCP__…` now.

### "MCP access is turned off …"
- AI Assistants → Access → Access is unticked.

### "No mysql client found"
- `brew install mysql-client` (Linux: `mysql-client` / `mariadb-clients`), or set the path in AI Assistants → Access.

### "No psql client found"
- `brew install libpq` (keg-only: the app finds `/opt/homebrew/opt/libpq/bin/psql`; Linux: `postgresql-client`), or
  set the path in AI Assistants → Access.

### Database login: "…are locked and were not unlocked" / "could not read its Keychain item" / "No password is saved for the database login …"
- Locked: the timeout lock expired and the Touch ID / Mac password prompt was cancelled or failed – run again and
  confirm it.
- Could not read: macOS' keychain access prompt was denied/cancelled (the ad-hoc signed app asks again after an
  update). Try again and allow; a failed read is never cached and the item is never written while unread.
- Not saved: Settings → Logins & Keychain → Show Entries lists what is saved; set the password in Connections tab → connection →
  database module → Your settings → Database login → Edit….

### MCP: connection "denied" / "not allowed", but no dialog was seen
- After a denial the same server is not asked again for a minute ("denied … less than a minute ago, no dialog shown").
- "… is blocked by the user for AI assistants": "Never" in the dialog or "Block for AI Assistants" in Connect – AI
  Assistants → Access → Blocked for AI → Allow Again. "refused … for this session" ends with the assistant's session.
- Asks after 30 minutes instead of per task: the hooks are missing (setup shown as outdated) – set the assistant up again
  and restart it (ADR 0076). Codex: the hook is not trusted yet (`/hooks`). VS Code: only its Copilot agent reads
  `~/.copilot/hooks`. Claude Desktop has no hooks.
- Asks too often in an editor: all chats of one program share the reports. By hand: `molecp-cli --agent-hook <agent> stop`
  in a terminal does nothing (no agent above it) – check with the agent itself.
  The approval dialog shows on all Spaces and has no keyboard shortcuts. Other causes: "not running" = the MCP process
  cannot reach the control socket (app quit, or an MCP client started before the app); "MCP access is turned off" =
  AI Assistants → Access.

### Data catalog: "Saved passwords are locked – use “Update Now” to unlock them."
- Automatic catalog updates never show Touch ID / Keychain prompts. Click "Update Now" (asks once) or connect after a
  login that unlocked the saved values.

### PostgreSQL: "password authentication failed" / server shows "no database access"
- Wrong user/password of the database login, or no login set (default = SSH user without password, which PostgreSQL
  over TCP usually rejects). Set a login in the Connections tab (database module → Your settings); the catalog is collected again right
  away when connected.

### "… is not connected – call connect_server first"
- Expected: the tunnel is down. The assistant asks via `connect_server`; the user approves in the dialog and logs in.
  A denied server is answered "denied" for 60 s without a new dialog.

### Query fails with "Cannot execute statement in a READ ONLY transaction"
- The statement tried to write (e.g. `WITH … UPDATE`) – blocked by design.

### Query rejected: "a backslash directly before a quote is not allowed …"
- By design (security): `\'` inside a string is read differently depending on server settings. Write `''`
  instead (`'it''s'`), PostgreSQL also `$$…$$`.

### Claude Desktop chat does not show the molecp tools
- AI Assistants → Access → "Add to Claude Desktop", then quit Claude completely (⌘Q) and open it again – it reads
  `claude_desktop_config.json` only at start. The browser chat (claude.ai) cannot use local MCP servers.
- Claude rewrites the file from memory while running ("Config file written" in `~/Library/Logs/Claude/main.log`);
  the app therefore writes only after Claude has quit.
- "Could not add: … is not valid JSON": the config file is broken; the app does not touch it. Fix it (or restore
  `claude_desktop_config.json.bak-molecp`) and click again.

### Terminal shows `PTY allocation request failed on channel 0`, no prompt
- **Cause:** the server allows no terminal for this login (`PermitTTY no` in sshd_config, or `no-pty` / `restrict`
  in `authorized_keys`). Checked 2026-11-24 against a local sshd: tunnels, the session master, Test Login, the file
  browser and mounts work with it – only the terminal is affected (shell without prompt or line editing, or none).
- **Fix:** none on the client side; use the file browser / mount. (Connections plan: such a connection simply gets
  no terminal module.)

### Terminal: "The server allows no shell for this login" / window closes at once
- **Cause:** the login's shell is `/sbin/nologin` / `/bin/false`, or sshd forces a command (`ForceCommand
  internal-sftp` prints "This service allows sftp connections only."). Tunnels and the master need no shell
  (`ssh -N`), so they work; any command ends with exit status 1 and one line from the server. Since 2026-12-02 the app
  runs `ssh -T <alias> -- exit 0` over the master before the window opens (`ssh_output::shell_check`, log
  `shell-check-<alias>.log`): status 1–254 → no window, this message, master ended when unused; 255 / timeout → the
  window opens as before. Test Login adds "No terminal: …" for connections with a terminal module. Before, the row
  showed the terminal as connected and the window closed (Linux terminals: before anything could be read) – the
  terminal script now keeps the window open with "[MoleCP] Session ended with exit status N". Reproduce: testenv
  `dev-web-nologin`.
- **SFTP on such a login:** works only with `Subsystem sftp internal-sftp`. With the `sftp-server` binary (some
  distributions' default) sshd starts it through the login shell → `sftp` says `Received message too long
  1416128883` (the bytes of "This…" read as a length), the file browser and mounts fail. testenv: `SFTP_SUBSYSTEM=external`.
- **Fix:** remove the terminal module of the connection (or ask for a shell); for SFTP ask for `internal-sftp`.

### "Port forwarding not allowed for this login" (`open failed: administratively prohibited`)
- **Cause:** the login may not forward ports – `restrict` or `no-port-forwarding` in `authorized_keys`,
  `AllowTcpForwarding no` / `AllowStreamLocalForwarding no` (socket targets) / `PermitOpen` in sshd_config. ssh keeps
  running and the local port listens, so the tunnel looks up; the refusal only appears per connection. Since
  2026-11-29 the app ends the tunnel at the first refused connection (`ssh_output::is_forward_refused`) and shows
  this message – no drop, no automatic reconnect. Before the first connection the tunnel still shows "connected"
  (the app never probes the target). Such a login can't be a jump host either: ProxyJump fails with the same line
  plus `stdio forwarding failed` ("port forwarding is not allowed for this login" hint). Reproduce: testenv
  `dev-web-noforward`.
- **Fix:** server side (`restrict,port-forwarding` re-enables forwards).

## Remote MCP servers (ADR 0034)

### Remote tools don't show up in Claude / Grok Build (Cursor)
- Only **reviewed** tools are offered: MCP tab → Remote Servers → *Fetch tools* → choose Read/Write/Blocked →
  *Confirm*. A tool the server changed since (description or schema) is "changed – blocked" until confirmed again.
- Write tools need "Allow writing tools on this Mac"; every call asks in a dialog.
- The client is told after the review; one that does not list again (Claude Desktop) uses `find_tools` / `call_tool`.

### "not logged in – click “Log in” in MoleCP"
- OAuth servers need *Log in…* in the MCP tab (opens the browser; nothing happens on its own). Tokens are in the
  Keychain / Secret Service (`mcp <connection id>/<module>`); a refused refresh token means logging in again.
- Through a tunnel: connect the connection in Connect first. For `http://` URLs the app calls
  `http://127.0.0.1:<local port>/…`, so the server's login page is reachable by the browser too; an `https://` server
  behind a tunnel keeps its host name (TLS) – its login page must be reachable from the Mac.

### "curl is not installed"
- The gateway uses the system `curl` (MoleCP → Requirements). macOS ships `/usr/bin/curl`; Linux: distribution
  package `curl`.

### Browser login: the login page says "Invalid parameter: redirect_uri", MoleCP keeps waiting
- **Cause:** the login server (Keycloak and others) does not accept MoleCP's return address for this client. MoleCP
  listens on `http://127.0.0.1:<random port>/callback` (`http_login::login_browser`, `remote.rs` MCP OAuth) and the
  page never redirects there – the login waited the full five minutes (seen 2026-12-22 with an OIDC client).
- **Fix:** enter the client's registered port as **Callback port** (`callback-port`, redirect
  `http://localhost:<port>/callback` – e.g. the `--callback-port` of `claude mcp add`; for the gateway's own OAuth
  also its **Client id**), or allow the loopback address with any port for the client (Keycloak:
  `http://127.0.0.1/*` under Valid redirect URIs; RFC 8252). **Cancel** next to **Log in…** ends the wait
  (`login_wait`).

## AI file access (ADR 0037)

### `protocol error: filename does not match request` when reading an SCP source
- **Cause:** scp's own name check (glob match of the request against the server's name) fails for a single-quoted
  path. Builds before 2026-11-27 ran without `-T`.
- **Fix:** current builds pass `-O -T` (only into one fixed temp file, never `-r`).

### `… is on a network mount – local folders must not be on a mount`
- **Cause:** the local folder lies in the MoleCP mount folder or on a FUSE/NFS/SMB mount (mount table). Reading it
  could hang the app when the connection dies.
- **Fix:** use the connection's `files` / `mount` module as the source (read over SFTP) instead of the mounted path.

### File browser says only `Connection closed` (server without SFTP)
- **Cause:** the server has no SFTP subsystem. Over the shared ControlMaster login ssh reports that only as exit 255
  (no message in `browse-*.log`); a direct login logs `subsystem request failed on channel 0` (the app then says
  "The server offers no SFTP").
- **Fix:** set the files module to SCP only (`protocol: scp`) – Connect greys out the browser button with the reason,
  AI file access reads over scp. The file browser itself needs SFTP.

### SCP source: `list_files` fails, `read_file` works
- **Cause:** the server allows scp only (no shell for `find` / `ls`, e.g. scponly / rssh).
- **Fix:** none needed for reading known paths; listings need a shell or the SFTP subsystem (then use `protocol: sftp`).

## Notifications / reconnect

### No notification when a tunnel dropped
- macOS: the notification is shown via `osascript` and attributed to Script Editor – allow notifications for
  "Script Editor" in System Settings → Notifications. A click does not reconnect on macOS; reconnect from the panel.
  Linux: needs a notification daemon (GNOME Shell, KDE Plasma, dunst, mako, …).
- Only tunnels that were *connected* count; failed logins and "Disconnect" never notify. A network change reconnects
  on its own (no notification). Settings → Logins & Keychain → "Dropped tunnel" can turn it off.

### testenv: "Permission denied, please try again" for `pwuser` / database "Access denied" with the printed password
- **Cause:** containers or database volumes from an earlier setup with another `testenv/.env` (another copy of the
  project, a deleted `.env`). `docker compose restart` keeps a container's old environment, and MySQL/PostgreSQL users
  are created only on a fresh volume (Linux test 2026-11-25). A value saved in the app's secret store from that earlier
  run is sent once, too.
- **Fix:** `testenv/setup.sh` (recreates containers, resets the volumes, checks every login – `--check` only checks).
  In the app remove old saved entries (Settings → Secrets / Keychain) if a dialog keeps coming back.

### Data tab / AI assistant: "Not logged in to <connection> · <module>" right after an app restart (remote MCP)
- Builds before 2026-11-26: the OAuth tokens live in the one secrets item; after a restart (or the timeout lock) they
  are locked until unlocked once. Every non-"found" answer of the secret store was reported as "not logged in", so a
  cancelled unlock prompt (or a keychain prompt of a newly installed ad-hoc build that was denied) looked like a lost
  login. Fixed: `RemoteError::LoginLocked` / Data tab error kind `mcpLogin` with `login: locked` → "Try again"
  (confirm the prompt); a real missing login offers "Log in…" right there. The MCP server's container log shows
  whether the app sent anything at all (`docker logs molecp-dev-mcp-oauth-public-1` in the test environment).


### `rust/docker/linux.sh cargo clippy|test`: errors in crates you did not touch (`missing: <method>`, unknown items)
- Every checkout (main folder, `.claude/worktrees/*`) is mounted at the same `/src` and shares the Docker volume
  `molecp-linux-target`. Cargo's freshness check is by path + modification time, so a crate built from another
  worktree (another branch, another session) can count as fresh – seen 2026-11-29: `molecp-auth` failed with
  `missing: delete_item`, a method that only existed on another worktree's branch. Fix: rebuild the workspace crates,
  e.g. `rust/docker/linux.sh cargo clean -p molecp-platform -p molecp-auth -p molecp-engine -p molecp-data
  -p molecp-app -p molecp-cli -p molecp-askpass` (dependencies stay cached), then run the check again.

## `ERR invalid cursor` (Redis, Data tab Query pane)
- Cause: MCP activity → "Open in Query" on a Redis `browse_table` copied the log's display text `SCAN … MATCH <pattern>`
  (the key browser's many SCAN rounds, the cursor shown as "…") into a query tab; Redis read "…" as the cursor.
- Fix (2026-12-02, ADR 0054 addendum): Redis has no Query pane; the activity offers "Open in Data" for its key browser
  calls. A log display text is never a command.

## Requirements: a database client is "missing" although it was installed
- ClickHouse's `curl https://clickhouse.com/ | sh` only downloads `./clickhouse` into the current folder. MoleCP looks
  in the usual system folders and (since 2026-12-02) `~/.local/bin`; anything else needs its path in Settings →
  Databases. Same for MongoDB's mongosh archive.

## CI on main: "macOS (clippy, tests)" cancelled after 15 minutes, no step ran
- **Cause:** "The job was not acquired by Runner of type hosted even after multiple attempts" (annotation of the job)
  – GitHub had no free macOS arm64 runner ("Due to capacity constraints … longer queue times"). Not the code: seen
  2026-12-14/15 on most pushes to main; the same job passed in ≈3 minutes when it got a runner.
- **Fix:** `.github/workflows/runner-retry.yml` re-runs such a job automatically (only when every unsuccessful job of
  the run was never acquired, for CI only while the commit is still main's head). Cancelled again: Actions → the run →
  "Re-run failed jobs".

## Data tab: "Could not check sqlite3 on the server: … – try again, or choose where the file is read"
- **Cause:** a SQLite module with `process: auto` (default) could not run its probe (`sqlite3 -version`) – network error,
  timeout, a dropped master, or a login whose shell ends without a message (`/bin/false`). Since 2026-12-16 the app does
  not fall back to a copy then (ADR 0052 addendum): only a login that refuses commands (SFTP-only, nologin) reads a copy.
- **Fix:** try again once the connection works; for a login without shell set Connections → the module → Read: on this
  computer (`process: local`).

## Building on macOS 27: `error[E0463]: can't find crate for` `serde` / `time_macros`
- The crate is there: macOS 27 refuses to load a proc macro whose symbols our Rust version (1.94.1) stripped ("mis-aligned
  LINKEDIT string pool"), and rustc reports that as a missing crate. An empty build cache does not help (2026-12-23).
- Fix: `[profile.release.build-override] strip = "none"` in `rust/Cargo.toml` – only proc macros and build scripts, the
  shipped binaries stay stripped. Needed until the pinned Rust writes aligned files (rust-lang/rust#157750).

## Building on Windows: `error: Error calling dlltool 'dlltool.exe': program not found`
- **Cause:** the GNU Rust toolchain (`x86_64-pc-windows-gnu`) on Windows; `windows-sys` links with `raw-dylib` and
  needs MinGW's `dlltool.exe` (seen 2026-12-13 on the test PC).
- **Fix:** build with the MSVC toolchain (`rustup default stable-x86_64-pc-windows-msvc` + Visual Studio Build Tools,
  as on the CI runner), or put MinGW's binutils on `PATH`. The Linux cross-check uses the GNU target with
  `binutils-mingw-w64` (`25-rust.md`).

## Windows test run: `could not execute process … (never executed)` – `os error 740` / "requires elevation"
- **Cause:** UAC installer detection – an executable without a manifest whose name contains `update`, `setup`,
  `install` or `patch` needs admin rights (seen 2026-12-13 with `tests/updater.rs`).
- **Fix:** rename the test file / binary (`25-rust.md` → Tests). The CI runner is an administrator and does not show it.

## Assistant: "read_config / propose_config_change do not exist" although AI Assistants → Access → Changes is on
- **Cause:** the client works with a cached tool list – no `molecp-cli --mcp` process was running at all
  (`ps -eo args | grep -- --mcp` empty, seen 2026-12-15), so neither `tools/list` nor `notifications/tools/list_changed`
  could reach it; the assistant's "reload" only searched that cache.
- **Check:** `{"op":"configTools"}` on the control socket lists both tools; a probe `initialize` + `tools/list` to
  `…/molecp-cli --mcp` (stdin kept open a few seconds) shows them.
- **Fix:** reconnect MoleCP in the client – Claude Code: `/mcp` → MoleCP → Reconnect (or a new session); Claude
  Desktop: quit and start it again.
- **Claude Desktop does not restart an ended server:** `~/Library/Logs/Claude/mcp-server-molecp.log` showed "Server
  transport closed unexpectedly" (the `--mcp` process ended – e.g. "End Old Sessions" after an update) and no
  "Server started" afterwards for hours; the chat still offered the old tools. A connector toggle only logged
  "Shutting down server…". Only quitting Claude Desktop completely (⌘Q) and starting it again starts the server – check
  for a new "Server started and connected successfully" + `tools/list` in that log.

## Client certificates (ADR 0070)

### Windows: `schannel: Failed to import cert file …, last error is 0x80092002` / `AcquireCredentialsHandle failed: SEC_E_UNKNOWN_CREDENTIALS` / `InitializeSecurityContext failed: SEC_E_INTERNAL_ERROR` with a client certificate
- **Cause:** Windows' `curl.exe` (Schannel) and a certificate *file*: it reads no PEM (0x80092002), and a `.p12` it
  imports only for the call – EC keys fail with `SEC_E_UNKNOWN_CREDENTIALS`, RSA keys in the handshake with
  `SEC_E_INTERNAL_ERROR` (Windows CI runner 2026-12-19, also with files made by OpenSSL). Not a broken file.
- **Fix:** import the `.p12` / `.pfx` into the certificate store (double-click it, store location *Current User*),
  then Login → Certificate → **From Certificate Store…**. MoleCP no longer offers files on Windows.

### macOS: `LibreSSL/3.3.6: error:1404B41A:SSL routines:ST_CONNECT:tlsv1 alert decode error` with a client certificate
- **Cause:** Apple's `/usr/bin/curl` (LibreSSL 3.3.6) against a TLS 1.3 server built with OpenSSL 4 fails as soon as
  the server asks for a client certificate – also a valid one (macOS CI 2026-12-19: Python 3.15 with OpenSSL 4.1 as
  server; the same certificates work over TLS 1.2, with an OpenSSL curl and against an older server). Without a
  certificate the message is the same or `sslv3 alert handshake failure`.
- **Fix:** none needed since the build of 2026-12-19 – MoleCP tries such a call once more with TLS 1.2 (`tls-max`,
  the error comes before the request is sent). Still failing: the server refuses TLS 1.2 – ask for TLS 1.2 to be
  allowed for client certificates, or install Homebrew `curl` (MoleCP uses `/usr/bin/curl` first).

### Linux / macOS: the request without a certificate fails with `Connection reset by peer` instead of "certificate required"
- **Cause:** TLS 1.3 checks the client certificate after the handshake; a server that closes right after its alert
  is sometimes seen by curl only as a reset (Linux CI 2026-12-19).
- **Fix:** tick **Client certificate** in the module's / check's login and choose one.
