# 0064 Windows support: Win32-OpenSSH with Direct logins, named pipes, Credential Manager
**Status:** accepted (2026-12-13, with the user) – plan `../plan/2026-12-windows.md`. Extends 0028 ("Windows
prepared, not built"); 0001 (no SSH library), 0022 (peer check), 0043/0059 (secrets) apply unchanged in meaning.
Phase 0 (everything compiles for Windows, CI job) done 2026-12-13; the points marked *spike* are confirmed or
replaced by an addendum after the first test on a real Windows PC.

**Context:** The user wants the app on Windows too, with the tray like on macOS/Linux (2026-11-29). 2026-12-13
(translated): "I'm building a general app, so the features are needed", "Windows 10 22H2 and later should be enough –
we should not go back to LTSC 2019", mounts "add later", "I'll test with Windows OpenSSH first. Maybe we need an
alternative later." A Windows PC for tests exists; Claude Code runs there too.

**Decision:**
- **Versions:** Windows 10 22H2 (build 19045) and later, x64 first, arm64 later. Older builds are refused by the
  installer.
- **SSH:** the Win32-OpenSSH of Windows, or a newer one (`winget install Microsoft.OpenSSH.Preview`, preferred by
  `Tools::detect`). No ControlMaster → `SessionStrategy::Direct` (ADR 0028): every tunnel module, terminal, browser,
  file and log session logs in on its own. ssh < 8.4 (Windows 10's 8.1) is flagged by Requirements and its logins
  are refused (ADR 0046 needs the `(user@host)` prefix). Security keys go through Windows' WebAuthn: Windows asks PIN
  and touch, MoleCP never sees or saves a key PIN. *Spike:* `SSH_ASKPASS_REQUIRE=force` reaches our helper; `-F`
  with spaces through `ProxyJump`; AWS SSM `ProxyCommand`; Windows Hello error lines; Win32-OpenSSH's permission
  check of our files. If askpass does not work, the alternative (an MSYS2/Cygwin OpenSSH, or a pinned newer
  Win32-OpenSSH) gets its own addendum – still no SSH library.
- **Files:** everything below `%LOCALAPPDATA%\MoleCP\` (`Data`, `Logs`, `Run`) – never roaming `%APPDATA%` (a
  roaming `secrets.bin` would meet a Credential Manager without its key). `~` is `%USERPROFILE%`. Private files get a
  DACL for this user only (`fs`, phase 1); atomic replace via `MoveFileExW`.
- **IPC:** named pipes `\\.\pipe\molecp-<name>-<SID>` (`molecp-platform` `pipe.rs`, same `LocalListener` /
  `LocalStream` API as the unix sockets) with a DACL for this user, `PIPE_REJECT_REMOTE_CLIENTS`,
  `FILE_FLAG_FIRST_PIPE_INSTANCE`; peer check with `GetNamedPipeClientProcessId` → image path / parent / argv, the
  same rules as ADR 0022; same user = the client token's SID. The askpass helper answers CANCEL when no app answers
  (no fallback dialogs: with a Job Object nothing ssh-like outlives the app on Windows).
- **Processes:** `CREATE_NO_WINDOW`, one Job Object with `KILL_ON_JOB_CLOSE`, `TerminateProcess` for SIGTERM.
- **Secrets:** `secrets.bin` as everywhere; the master key as a generic credential in Credential Manager. Unlock after
  the lock: Windows Hello, else the own dialog / the unlock password.
- **All modules stay** (user): no official Windows `clickhouse-client` / `redis-cli` → ClickHouse over its HTTP
  interface with curl and `readonly=1`, Redis over an own RESP client behind the unchanged command allowlist – both
  confirmed in an addendum before phase 1 ends, because they change those modules on every OS. Mounts come later
  (own plan).
- **Tray:** Tauri's tray like Linux (ADR 0032): left click panel at the icon, right click the shared native menu.
- **Build:** NSIS per-user installer cross-built from Linux (`cargo-xwin`), CI job `Windows (clippy, tests)` on
  `windows-latest`. Windows API through `windows-sys`, already in the build via Tauri (no new crate, ADR 0001
  addendum 2026-12-06). Until a feature's Windows impl exists it answers `Unsupported` – never a fake success.

**Consequences:**
- One login (one touch with a security key) per module on Windows; documented in the guide.
- Every process of the user can read the Credential Manager item (like Linux's Secret Service) – the timeout lock and
  the unlock password matter as on Linux.
- Unsigned installer → SmartScreen warning until a code signing certificate exists (same topic as the Developer ID).
- `tests/regression.sh` stays zsh (Linux/macOS); Windows output must not change the golden files.
- Local cross-check on Linux: `rustup target add x86_64-pc-windows-gnu`, MinGW `gcc` + `windres` for Tauri's
  resource step, then `cargo clippy --target x86_64-pc-windows-gnu --workspace --all-targets -- -D warnings`
  (`25-rust.md`).

**Rejected:** Cygwin/MSYS2 OpenSSH as the first choice (second ssh stack, own paths, no Windows Hello keys – kept as
the fallback above); `russh` (no SSH library); AF_UNIX sockets on Windows (no std support, no documented peer pid);
roaming `%APPDATA%`; MSI via WiX (needs a Windows build host); Windows versions before 10 22H2.

## Addendum 2026-12-13 – askpass spike: go for Win32-OpenSSH

Spike item (1) on the user's test PC (Windows 11 25H2, the built-in `OpenSSH_for_Windows_9.5p2`, a test helper in
place of `molecp-askpass`):
- With `SSH_ASKPASS` + `SSH_ASKPASS_REQUIRE=force` the host key prompt and the key passphrase prompt reach the helper;
  "no" / an empty answer are honored like on Unix, and ssh asks the same process again after a rejection.
- The helper's parent is `ssh.exe`, its full command line is readable – the peer check (ADR 0022) and `LoginContext`
  can work as on Unix once the pipe server reads the client pid.
- `ssh-keygen -y` with the askpass value mode works (local passphrase check).
- Without `SSH_ASKPASS_REQUIRE=force` ssh asks on the console and hangs without one: the variable is mandatory –
  `Auth::child_env` sets it for every child already (`auth` tests check it).

Decision: **stay with Win32-OpenSSH**; the MSYS2/Cygwin alternative is not needed for now.

Fixed from the findings: the helper has no fallback on Windows – no own dialogs, no `%TEMP%\molecp-askpass.lock`; a
request without app answers CANCEL with a line on stderr, a touch notice ends at once (the Unix notice waits for the
parent ssh to end, which std cannot read on Windows – it looped forever). `ssh_pid` stays 0 on Windows: the app takes
the pipe client's pid and its parent from the process list.

Still open from the spike: password and keyboard-interactive prompts, security keys (Windows Hello lines), items
(2)–(6), `Microsoft.OpenSSH.Preview`, Windows 10's ssh 8.1. An end-to-end test on Windows can run without admin
rights: `sshd.exe -i -f <cfg>` as `ProxyCommand` (as on macOS/Linux, `10-workflow.md`).

Dev note: the GNU toolchain on Windows needs MinGW's `dlltool.exe` on `PATH` (`windows-sys` links with
`raw-dylib`) – on the test PC use the MSVC toolchain (the CI runner's default).

## Addendum 2026-12-13 (2) – spike items 1–6, consequences

Second run on the test PC (Windows 11 25H2, `OpenSSH_for_Windows_9.5p2`, MSVC toolchain, own `sshd.exe -i` as
`ProxyCommand` and a user-level `sshd.exe -D` as jump target – no admin rights):
- **Passwords** reach askpass like on Unix: `user@alias's password: `, empty `SSH_ASKPASS_PROMPT`, ssh asks the same
  pid again after a rejection – the "at most once per ssh pid" rule and the cancel rule hold unchanged.
  Keyboard-interactive could not be triggered (Win32 `sshd` has no kbdint devices) – open, needs a PAM server.
- **`-F` with a space breaks ProxyJump** exactly as on Unix (the child gets the path unquoted). Decision: every
  external tool starts in the app's run folder (`command::command`, Windows only) and ssh gets the bare name
  `connections.conf` when the full path has a space; any other config path its 8.3 short form
  (`paths::ssh_config_arg`). `%LOCALAPPDATA%\MoleCP\Run` has a space whenever the user name has one.
- **Paths** `~/…`, `%d/…`, `C:/…`, `C:\…` (quoted, with spaces) all work in `IdentityFile` / `UserKnownHostsFile`;
  `~` is the profile of the user's token – ssh ignores `USERPROFILE` / `HOME`.
- **Permissions:** a `-F` file is never checked. Key files are refused when anyone but the user (+ SYSTEM) can read
  them (`Load key "…": bad permissions` – match that line, the account names are localized). The private DACL is
  user + SYSTEM, protected (`fs::set_private_file`, `create_private_dir`).
- **Process start:** console programs started by a process without a console opened a window / Windows Terminal tab
  each – `CREATE_NO_WINDOW` for every external tool, children inherit the hidden console.
- **Tests:** a test binary whose name contains `update` / `setup` / `install` / `patch` needs elevation (UAC
  installer detection) and never ran without admin – `data/tests/updater.rs` is now `catalog_refresh.rs`; keep such
  words out of binary and test names.

Implemented with it (phase 1): named pipes with a user-only DACL, `PIPE_REJECT_REMOTE_CLIENTS` and
`FILE_FLAG_FIRST_PIPE_INSTANCE`; clients check that the server runs as this user (the pipe name is predictable) and
open with `SECURITY_IDENTIFICATION`; servers take the client's pid and SID. The askpass helper uses the pipe client
of `molecp-platform` on Windows (its only dependency beyond std there) and finds its parent ssh from the process
list; the peer check accepts `ssh.exe` in any letter case (`askpass::is_ssh_program`, self-test cases). The app joins
a Job Object with `KILL_ON_JOB_CLOSE` at start, so every child ends with it (`BREAKAWAY_OK` for the terminal).
To check on the PC: WebView2's processes inside that job, pipes under load.

Also phase 1: the master key is a generic credential `MoleCP/master-key` in the Credential Manager
(`CRED_PERSIST_LOCAL_MACHINE` – it never roams, like `secrets.bin` in `%LOCALAPPDATA%`). Program locations live in
`platform::tools` (`ssh.exe` of the Win32-OpenSSH package before the one Windows ships; database clients in the
installers' version folders, winget's `Links`, `PATH`). Terminals: Windows Terminal or a new console window, started
with an argument array (no script file) and outside the job, so they stay open when the app quits. Requirements copy
`winget install --exact --id …` commands joined with `;` (Windows `PowerShell` 5.1 has no `&&`). Mounts report "not
available on Windows yet"; ClickHouse and Redis have no Windows client until their own protocol clients exist.

Phase 3 (watchers): the network signature comes from `GetAdaptersAddresses` (adapters that are up; virtual switches
of Hyper-V / WSL, VirtualBox, VMware and loopback left out), the security key watcher reads the device manager's
present HID devices and their compatible ids (`HID_DEVICE_UP:F1D0`) – both polled every 2 s, no device is opened.
"Open at login" is the `MoleCP` value of `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (Task Manager lists it
under Startup apps); Reset removes it.

Phase 4 (packaging): `build.sh --windows` cross-builds `x86_64-pc-windows-gnu` in the Linux build container (MinGW
links it; `windows-sys`' raw-dylib imports need MinGW's `dlltool`) and runs Tauri's NSIS bundler with the system
`makensis`, instead of `cargo-xwin` + MSVC as first planned: that route downloads Microsoft's CRT and SDK into the
build under Microsoft's license on every fresh image. The GNU build links `WebView2Loader.dll` dynamically; the
bundler puts it beside `molecp.exe` in the installer (checked 2026-12-13 with `objdump -p` and the generated
`installer.nsi`). Tauri's bundler downloads its NSIS plugin (`nsis-tauri-utils`, hash-checked) from GitHub on the
first run – the one network access of this build. The installer is per user (`tauri.windows.conf.json`: `installMode: currentUser`, WebView2
bootstrapper when missing); the release workflow runs it as "Windows x64 (preview)", which never holds back the
macOS / Linux release. The CI job `Windows (clippy, tests)` keeps the MSVC toolchain, so both ABIs compile.

## Addendum 2026-12-14 – ClickHouse, Redis and mounts
- **ClickHouse** over its HTTP interface with curl (`protocol: http`, ADR 0052 addendum 2026-12-14) and **Redis** over
  an own RESP client (ADR 0054 addendum 2026-12-14), as proposed in the plan – both on every OS (user's OK
  2026-12-14). On Windows a native ClickHouse module asks to switch to HTTP; Redis needs `redis-cli` only with TLS.
- **Mounts** with SSHFS-Win (Cygwin sshfs on WinFsp, both from winget) – not "later" any more (user 2026-12-14):
  sshfs runs with `ssh_command=<Win32 ssh.exe>` (8.3 short path when the path has a blank, `/` separators), so the
  login is the app's own: our `-F` config, askpass with saved values and dialogs, host key pins – the worry that
  SSHFS-Win's own Cygwin ssh bypasses all of that does not apply. Without ControlMaster (`SessionStrategy::Direct`)
  sshfs' ssh logs in itself (one login per mount, like a tunnel).
  - The mount point must not exist: WinFsp creates it as a directory reparse point (`prepare_mount_point` removes an
    empty folder left over, refuses a non-empty one). Mounted = `GetFileAttributesW` shows directory + reparse
    point (`platform::mounts::is_mounted`) – no file system call on the mount's contents.
  - Options `idmap=user,uid=-1,gid=-1,umask=0077,volname=<name>` (`platform::mounts::sshfs_options`).
  - No unmount tool: ending sshfs unmounts (the engine's force path; the Job Object ends sshfs with the app, so
    mounts never outlive it on Windows – no orphaned mounts at launch).
  - **No `reconnect`** (`mounts::without_reconnect`, also dropped from options a settings file carries; Windows
    default options are empty): without a master, sshfs' `reconnect` would log in on its own after every lost
    connection – the dialog / touch / server penalty loop `MUX_ONLY` prevents on macOS / Linux. Instead sshfs ends,
    and the app treats sshfs ending on its own while mounted as the lost connection (`mounts_lost`, the twin of a
    lost master): the same "Lost mount" rules – `autoRemount`, attempts, pause, at most 3 runs per 10 minutes, a new
    attempt only while the server does not answer (`login_failed_server_down` on sshfs' own log), a rejected or
    cancelled login stops the run.
  - **To verify on the PC:** Cygwin sshfs passes `ssh_command` and the `-F` path as expected; askpass reaches the app
    from ssh.exe under sshfs; the reparse-point check and the folder's removal after the kill; the options above;
    File Explorer shows the volume name; quitting ends every mount; sshfs ends (not hangs) when the connection drops
    and the app mounts again.

## Addendum 2026-12-23 – 0.17.0 on the test PC (YubiKey, `testenv` containers)
Fixed (each one alone made the feature unusable on Windows):
- **Askpass peer check:** `canonicalize` returns `\\?\C:\…`, the process lookup `C:\…` – the app refused its own helper,
  so every host key, passphrase, password and code prompt failed. Resolve paths only with `platform::fs::resolve`.
- **`control:` of a connection** (`ControlMaster` …) broke every login through it ("getsockname failed: Not a socket"):
  `GlobalOptions::no_multiplexing` leaves it out, also in the SSH export.
- **`mysql.exe` / `psql.exe`** write `\r\n`: the last column kept a `\r`, the catalog stayed empty
  (`tools::TEXT_MODE_OUTPUT`, `client::undo_text_mode`). `sqlite3`, `mongosh` and curl are not affected.
- **Security key detection:** the usage page is in the *hardware* ids; a YubiKey 5 has no compatible ids.

Verified: host key mismatch dialog, password / passphrase with a wrong first try, one-time codes
(keyboard-interactive works), cancel, remembered values, two touches through a jump host, file browser, logs in all
modes with the live view, terminal, the MCP server and its tests over named pipes.

**Mounts – changed way** (replaces `ssh_command` of the 2026-12-14 addendum; user's OK 2026-12-23): SSHFS-Win gives
`ssh_command` an overlapped socket as stdin, which Win32 programs cannot read (`read: Connection reset by peer`; a plain
relay fails with os error 87) – no mount ever worked. Without a master (`SessionStrategy::Direct`) the engine now starts
`ssh -s <alias> sftp` itself (`sftp_ssh_args`: app config, askpass) and connects it by two pipes to `sshfs -o slave`
(`slave_args`, `process::spawn_connected`; 3.5.2 has no `passive`). The mount's process is that ssh (PIN / cancel rules
go by its pid); when one of the two ends, the app ends the other (`wait_for_pair`) and a lost connection is mounted again
under the usual rules. ssh options among the user's sshfs options have no effect on Windows. "Show in file manager"
starts Explorer (it was `xdg-open`).

Test: `engine/tests/windows_mount.rs` with `MOLECP_TEST_MOUNT_KEY` against `testenv`'s `sftp-only` (files both ways,
umlauts, killed ssh → mounted again, unmount leaves no process); `mount_master.rs` has the pair with fake programs. In the app: three
mounts at once (two through the jump host), passphrase dialog cancelled / answered, 20 MB, server stopped for 13 s →
mounted again on attempt 2 (`is_server_down` now knows Win32-OpenSSH's "banner exchange: … Connection refused"), quit
with a mount up leaves no process and no folder. Not tested: a mount with a security key login.

**Connect timeout:** `GlobalOptions::win32_openssh` also leaves the app's own `ConnectTimeout` out for host *names*:
with it Win32-OpenSSH takes a refused address for connected and never tries the next one (`localhost` → `::1`). IP
addresses keep the 10 s, a timeout set in the connection stays as it is. **Claude Desktop** as a package keeps its
`%APPDATA%` copy in `Packages\Claude_pzs8sxrjxfjjc\LocalCache\Roaming` (`registration::claude_store_config`).
**Unlock:** `Auth::open_unlocked` handles one request at a time on every OS; who waited takes the first answer.

## Addendum 2026-12-24 – one running app, a login test in CI
**One app per user.** Nothing prevented a second start on Windows – nor on Linux (seen there 2026-12-07); only macOS'
`LaunchServices` does. A second app shared the settings file and had neither askpass nor MCP sockets. Now the first app
serves the endpoint `instance` (`molecp_platform::instance`, same pipe / socket layer and same-user checks as askpass –
no new dependency, not `tauri-plugin-single-instance`); a later start asks it to show its window and ends before it
touches settings, sockets, tray or web view (`app/src/instance.rs`, called first in `main`).
- **Who is first:** Windows `FILE_FLAG_FIRST_PIPE_INSTANCE` (atomic, gone with the process); Linux a lock file
  `<socket>.lock` (released by the kernel, also after a crash) – probing and replacing a stale socket file is not atomic.
- **Starting:** requests wait until the running app is up. **Quitting** (Reset, update, slow tunnels): it says so, the
  new start waits for the end of that process and then runs itself. **Crashed:** the connection ends, the new start
  takes over.
- **Hanging:** "shown" is answered only after the main thread got to it. No answer within 20 s → a question (system
  message box / GTK dialog, "No" preselected): end it and start again. Only the user decides, and only a process of
  the same program is ended. The time limit decides nothing about security.
- **Check impossible** (no private runtime folder, name taken by another user): the app starts as before, never refused.
- **Open at login** starts with `--autostart`: beside a running app it does nothing – no window, no question. Entries
  written before are updated once, only when they are exactly ours.
- The foreground right of the click is passed on (`AllowSetForegroundWindow`). One app per *user*, not per session: a
  second Windows session of the same user (Terminal Server) gets no app of its own – like the askpass pipe before.
- A development build started beside the installed app hands over to it too: quit that one, or on Linux use an own
  `XDG_RUNTIME_DIR`.

**Login test in CI:** `askpass/tests/login_sshd.rs` (`MOLECP_TEST_SSHD=1`, Windows and Linux jobs) – engine → real `ssh`
→ real `molecp-askpass` → pipe / socket with peer check → two real `sshd` run as the user: pinned host keys, wrong / right /
remembered passphrase, jump host, tunnel, Test Login, wrong pin, cancelled dialog. `sshd -D` on a port instead of
`sshd -i`: the engine renders no free `ProxyCommand`. The workflow fails when `sshd.exe` is missing. Not covered:
server passwords, one-time codes, security keys, mounts, the app's dialog windows.
