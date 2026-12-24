# Windows version
Status: in progress (2026-12-13: phase 0 – compiles, CI job; ADR 0064) – supersedes `2026-11-windows.md` (on hold since 2026-11-29; the secrets question it
waited for is settled by ADR 0043/0059). Extends ADR 0028 ("Windows prepared, not built"); a new ADR records the
decisions below when phase 0 starts. The user has a Windows PC for testing and runs Claude Code on it too.

User answers 2026-12-13 (translated): "I'm building a general app, so the features are needed" – every module works
on Windows, no feature is dropped for good; "ideally all Windows versions still supported"; mounts "add later";
"I'll test with Windows OpenSSH first. Maybe we need an alternative later." 

## Goal
"Make the app run on Windows as well. There too I'd like – if possible – the tray menu like on Linux and macOS."
(translated, 2026-11-29). Same code base and UI, OS code only in `molecp-platform` (ADR 0028).

**Supported Windows: Windows 10 22H2 (build 19045) and later** (user, 2026-12-13: "Windows 10 22H2 and later
should be enough – we should not go back to LTSC 2019", translated) – Windows 11 23H2 / 24H2 / 25H2 and LTSC 2024
included; older builds (LTSC 2019 / 2021) are not a target. The installer refuses older builds with a clear message.
x64 first, arm64 (Windows 11 on Snapdragon) in phase 4. Consequences:
- Windows 10 22H2 ships Win32-OpenSSH **8.1** (Windows 11: 8.6 … 9.5) – no FIDO keys (need ≥ 8.9) and no
  `(user@host)` prefix on server prompts (ADR 0046 needs ≥ 8.4). Requirements flags ssh < 8.4 as today and shows
  `winget install Microsoft.OpenSSH.Preview` (winget ships with Windows 10 22H2 via App Installer); `Tools::detect`
  prefers that install. Logins with an older ssh are refused with that hint.
- WebView2 is preinstalled on both; the NSIS installer still bootstraps it if it was removed.
- Windows Hello, toasts, `NotifyIpInterfaceChange`, `CM_Register_Notification`, named pipes, Job Objects exist on
  both; the phase checklists run on Windows 11 (test PC) and Windows 10 22H2 (VM on the test PC).

## Starting point (inventory 2026-12-13, main `aef53f7`)
- `cargo check --target x86_64-pc-windows-gnu` (this session, Linux host): the **six pure crates** (`molecp-core`,
  `-ssh`, `-sql`, `-catalog`, `-api`, `-logs`) **compile for Windows including their tests**. The first blocker is
  `molecp-platform` (`ffi.rs`: `localtime_r`, `getuid`; `peer.rs`: `std::os::unix`); everything above it is blocked
  behind it, so the full error list appears only after phase 0 step 2.
- `molecp-platform` has no `windows` code. Stubs for non-macOS/Linux exist in `fido`, `mounts`, `net`, `notify`,
  `procs`, `secrets`, `memfile`, `localauth`, `terminal`; missing or Unix-only: `peer`, `fs`, `ffi`, `autostart`
  (`cfg(any(macos, linux))`), `paths` (everything non-macOS is XDG), `desktop` (AppImage only, fine).
- Unix APIs / paths **outside** the platform crate (move behind platform helpers – ADR 0028 rule):
  - permissions `PermissionsExt` 0600/0700: `engine/src/config.rs`, `engine/src/logs.rs`, `engine/src/browser.rs`,
    `app/…/connect/diagnostics.rs`, `app/…/servers/ssh_export.rs` → `molecp_platform::fs::set_private`.
  - signals / exit status: `auth/src/coordinator.rs` (`ExitStatusExt`, SIGTERM), `engine/src/process.rs`,
    `engine/src/tunnels.rs` → `procs::terminate`, `procs::exit_reason`.
  - fixed Unix tool paths: `engine/src/config.rs` (`ssh`, `curl`, `sshfs`, `aws`, `session-manager-plugin`, the
    `/usr/bin/env PATH=…` wrapper of the AWS SSM `ProxyCommand`), `app/src/auth_setup.rs` (`ssh-keygen`),
    `app/…/pin_retries.rs` (`fido2-token`), `app/…/diagnostics.rs` (`uname`, `sw_vers`), `app/…/settings.rs`
    (terminal picker in `/usr/bin`, `/usr/bin/open`), `engine/src/mounts.rs` (`/usr/bin/open`),
    `app/…/requirements.rs` (apt/dnf/pacman/brew, fusermount), `data/src/registration.rs` (client detection paths)
    → `Tools::detect` per OS, `molecp_platform::open_path`.
  - askpass helper: `askpass/src/client.rs` (`UnixStream`), `askpass/src/fallback.rs` (lock file mode),
    `askpass/src/dialog.rs` (osascript / zenity / kdialog).
  - tests: `/bin/sh`, `/bin/sleep`, `symlink` in engine/app/ssh tests (`ssh/src/log_cmd.rs` runs the server scripts
    locally) → `cfg(unix)`, Windows twins only where the logic matters (paths, ACL, atomic replace).
- Already prepared: `SessionStrategy::Direct` (`engine/src/config.rs`, `cfg!(windows)`) with its branches in
  `engine/src/sessions.rs`; tray `placement::place` + `model` are `cfg(any(linux, test))`; Tauri's `tray-icon`
  feature; `core::update::Package::detect` returns `None` for Windows (links the release page only).
- Windows API crates are **already in `Cargo.lock`** through Tauri: `windows` 0.62, `windows-sys` 0.61,
  `windows-core`, `webview2-com`, `winreg`. Using them in `molecp-platform` adds nothing to the build (rule
  `25-rust.md` → Dependencies, ADR 0001 addendum 2026-12-06) – still named in the ADR.
- Features added since the former plan that need a Windows answer: sealed secrets + unlock password (ADR 0043/0059),
  update check + What's new window (ADR 0057), setup wizard + ssh config import (ADR 0055), AWS SSM (ADR 0047),
  ClickHouse / SQLite / MongoDB / Redis (ADR 0052/0054), Monitor (ADR 0058), API modules with curl logins incl.
  NTLM / Negotiate / mTLS (ADR 0060), log modules (ADR 0062), sidebar + command palette (ADR 0061).

## Decisions (proposed – confirm before phase 0)
### SSH
- **Win32-OpenSSH** that ships with Windows (`C:\Windows\System32\OpenSSH\ssh.exe`, 9.5p1 on Windows 11 24H2); a
  newer one from `winget install Microsoft.OpenSSH.Preview` (`C:\Program Files\OpenSSH\`) first in `Tools::detect`.
  Same binaries for `sftp.exe`, `ssh-keygen.exe`. No ControlMaster → `SessionStrategy::Direct` (ADR 0028, user
  decision): every tunnel module, terminal, browser, file and log session logs in on its own. With a security key that
  is one touch per login – documented, not worked around.
- **Security keys:** Win32-OpenSSH uses Windows' WebAuthn API; **Windows** shows PIN and touch dialogs, ssh never asks
  askpass for the PIN. The PIN rules of `30-ssh-security-keys.md` don't apply on Windows: MoleCP never sees or saves
  a key PIN, `fido2-token` / PIN retries are hidden. Passphrases of normal keys, server passwords, one-time codes and
  host key prompts still go through askpass.
- **Phase 1 spike – go/no-go before more work** (the user tests Windows OpenSSH first): with the real `ssh.exe` on the test PC check (1) `SSH_ASKPASS` +
  `SSH_ASKPASS_REQUIRE=force` reach our helper for passphrase, password, keyboard-interactive and host key prompts;
  (2) `-F <path>` with a space in it survives `ProxyJump` (ssh passes it unquoted on Unix); (3) `ProxyCommand` of
  AWS SSM without `/usr/bin/env`; (4) `ssh -v` lines for a cancelled Windows Hello dialog (new `ssh_output` cases);
  (5) `~/.ssh/...` and `C:/…` in `IdentityFile` / `UserKnownHostsFile`; (6) the "Bad permissions" check of
  Win32-OpenSSH on our `connections.conf` with the ACL from `fs::set_private`. If (1) fails, the plan stops there
  (no way to show dialogs, pins and saved values).
- **Alternative if Win32-OpenSSH fails the spike or proves too limited later** (decided then, own ADR): a bundled or
  required OpenSSH built on MSYS2/Cygwin (as in Git for Windows) – real `SSH_ASKPASS`, possibly ControlMaster over
  emulated unix sockets, but its own paths (`/c/Users/…`), no Windows Hello security keys and a second ssh stack;
  or a newer Win32-OpenSSH release pinned by Requirements. No SSH library (`25-rust.md`) either way.

### Files, paths, permissions
- **Everything under `%LOCALAPPDATA%\MoleCP\`** – `Data\` (connections.yaml, settings.json, glossary, catalog,
  monitors.yaml, secrets.bin), `Logs\`, `Run\` (connections.conf, test-login files, SQLite cache, mongosh home).
  Not `%APPDATA%` (roaming): a roaming `secrets.bin` would reach a PC whose Credential Manager has no master key.
- `-F` path: if spike (2) shows the space problem, the 8.3 short form (`GetShortPathNameW`) or a clear error when
  8.3 names are off on the volume.
- 0600/0700 → a protected DACL with only the current user (+ SYSTEM) on our folders/files (`fs::set_private`,
  also what Win32-OpenSSH expects for config and key files); atomic writes via `MoveFileExW(REPLACE_EXISTING |
  WRITE_THROUGH)`; writing through symlinks of `~/.ssh/config` stays (rare on Windows).
- SSH export: `%USERPROFILE%\.ssh\conf.d\generated-servers.conf` + `Include` in `%USERPROFILE%\.ssh\config`
  (Win32-OpenSSH supports `Include` with globs – checked in the spike).
- Paths in a shared connections.yaml stay as today (`~/…`, absolute Unix paths on servers). Local paths of folder
  modules and local SQLite files accept `C:\…` / `C:/…` on Windows (`Connection::problem` per OS rule in core, with
  self-test cases); a team file with a Unix local path shows "path not found" on Windows, not a refusal.

### Secrets and unlock (ADR 0043/0059 unchanged)
- `secrets.bin` as on every OS; the 32-byte master key as a generic credential in **Credential Manager**
  (`CredWriteW`/`CredReadW`, target `MoleCP/master-key`, `CRED_PERSIST_LOCAL_MACHINE`). Same rules: read once per run,
  never write while unread, never a new key while an unreadable file exists. Like Linux, every process of the user
  can read the credential – documented.
- Unlock password modes work unchanged (pure logic). Unlock after the timeout lock: **Windows Hello**
  (`UserConsentVerifier`, WinRT through the `windows` crate) where available, else the own password-less "Unlock"
  dialog like Linux; with a password slot the password (as `secretLockPassword`).

### IPC (askpass, MCP control)
- Named pipes `\\.\pipe\molecp-askpass-<SID>` / `molecp-control-<SID>`, DACL current user only,
  `PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE` (no hijack by an earlier pipe of another process).
  Server in `molecp-platform::peer` behind the existing listener abstraction; the helper side stays std-only (a pipe
  opens with `std::fs::OpenOptions`).
- Peer check (ADR 0022) unchanged in meaning: `GetNamedPipeClientProcessId` → `QueryFullProcessImageNameW`
  (= bundled `molecp-askpass.exe`), parent pid via Toolhelp snapshot, parent image `ssh.exe`, argv for `LoginContext`
  from the PEB (`NtQueryInformationProcess`). Same-user check for the control pipe via the client's token SID.
- **No fallback dialogs in the helper on Windows:** nothing ssh-like outlives the app there (no mounts, Job Object
  below), so the helper answers CANCEL with a stderr line when the app is not reachable (no lock file, no dialog).

### Processes
- `molecp_platform::command` adds `CREATE_NO_WINDOW` (else every ssh/curl/psql flashes a console) and puts children
  into one Job Object with `KILL_ON_JOB_CLOSE`: they end with the app even after a crash → `end_orphaned_tunnels`
  has nothing to do on Windows. SIGTERM → `TerminateProcess` (no graceful stop for `ssh.exe`; the coordinator's
  "cancel login" uses it).

### External tools (Requirements with `winget` commands)
- `curl.exe` ships with Windows (Schannel): Monitor, remote MCP, API modules, update check. NTLM / Negotiate work
  through SSPI. **To verify:** Schannel takes client certificates as PFX/P12 or from the certificate store, not a PEM
  pair → API module mTLS on Windows asks for a `.p12` (or names curl with OpenSSL from winget as requirement);
  `curl -V` features decide, a module shows the problem instead of failing in the call.
- Database clients: `mysql.exe` (MySQL / MariaDB), `psql.exe`, `mongosh.exe`, `sqlite3.exe` from winget.
  **No official Windows builds** of `clickhouse-client` and `redis-cli`, but every module is needed (user) →
  proposal, decided in the ADR before phase 1 ends:
  - **ClickHouse over its HTTP interface** (`8123`, through the module's tunnel) with the system curl: query in the
    body, `readonly=1` as a URL setting (the server refuses writes – same role as the read-only transaction),
    `molecp_sql::read_only::check` stays the second line, `FORMAT TabSeparatedWithNamesAndTypes` → the existing
    tabular parser. Needs the HTTP port as module target (connections.yaml: optional `http-port`, or a second
    target) – usable on every OS, not a Windows special case.
  - **Redis:** an own minimal RESP2/RESP3 client in `molecp-data` over the tunnel's TCP port (protocol only, no new
    crate), the existing command allowlist (`molecp_sql::redis`) unchanged in front of it; the codec is pure and gets
    self-test cases. Alternative: community `redis-cli.exe` builds (Memurai / unofficial ports) via Requirements –
    rejected as primary (unofficial binaries the app would recommend).
- AWS SSM: `aws.exe` + `session-manager-plugin.exe` (official Windows installers).
- Terminal: Windows Terminal (`wt.exe new-tab -- ssh.exe -F … <alias>`), fallback `conhost.exe ssh.exe …` –
  argument arrays, no `.cmd` scripts; the no-shell check (`2026-12-terminal-no-shell.md`) runs before as today.
- SQLite memory file (`memfile`): a temp file with `FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE` and the
  private DACL (no memfd on Windows).

### Features added later
- **Mounts** (sshfs) – done 2026-12-14 (ADR 0064 addendum): SSHFS-Win/WinFsp with the Win32 ssh as `ssh_command`,
  so our config, askpass and pins apply.
- PIN retries: not applicable – Windows manages the key's PIN (no `fido2-token`); the row is hidden.
- File browser drag out to Explorer: delayed-render `IDataObject` (the Windows twin of file promises) in phase 3;
  until then Download + "Show in Explorer".

### Tray, windows, UI (the user's wish)
- Tauri's own tray works fully on Windows (click events with position + icon rect, native menus). Same behavior as
  Linux (ADR 0032): **left click** → the panel window (frameless, always on top, skip task bar, hides on focus loss)
  at the icon rect via `placement::place` (above for a bottom task bar, below for a top one); **right click** → the
  flat native menu from the shared `model`; `model`/`placement` become `cfg(any(linux, windows, test))`.
- Icons: the colored `tray-linux/*.png` state icons (no template icons on Windows), status "done/target ⚠︎" in the
  tooltip, attention icon + toast for prompts. Windows 11 puts new icons into the overflow ("^") – the guide says how
  to pin it; the app stays fully usable from the main window.
- Rule 00 windows: the setup wizard at a real first start; the What's new window **without activation**
  (`focused(false)` + `SW_SHOWNOACTIVATE`; Windows' foreground lock helps) – checked on the test PC.
- Web view: WebView2 (preinstalled on Windows 10/11, the installer bootstraps it otherwise). `data-os="windows"` for
  font (`system-ui` → Segoe UI Variable) and field look; shortcuts show Ctrl (as on Linux).
- Notifications: WinRT toasts with a click action (needs the AppUserModelID the installer registers).
- Autostart: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `MoleCP`.
- Network watcher `NotifyIpInterfaceChange` (same signature + 3 s debounce); security key watcher
  `CM_Register_Notification` on the HID interface class, usage page `0xF1D0` from the device properties – never
  opening the device.

### AI clients, update check, reset
- `data/src/registration.rs`: Windows config paths and detection per client in the one `Client` table (Claude Desktop
  `%APPDATA%\Claude\claude_desktop_config.json`, Claude Code `%USERPROFILE%\.claude.json`, VS Code
  `%APPDATA%\Code\User\mcp.json`, Codex `%USERPROFILE%\.codex\config.toml`, …), command `…\molecp-cli.exe --mcp`.
- Update check: `Package::WindowsSetup(Arch)` → `MoleCP_<version>_windows_x64-setup.exe` (still only a link –
  never downloads, ADR 0057).
- Reset (ADR 0039): Windows list – data/log/run folders, the Credential Manager item, the Run value, SSH export and
  MCP entries; the Start menu entry belongs to the uninstaller.

### Build, CI, release
- `rust/build.sh --windows` (reserved today) cross-builds on Linux/macOS in Docker: `cargo-xwin` for
  `x86_64-pc-windows-msvc` + Tauri's NSIS bundler (supported from Linux) → **per-user NSIS installer** (no admin) +
  portable ZIP + `SHA256SUMS` in `rust/release/`. Keeps the rule "workflow = thin caller of `build.sh`".
- CI: new job `Windows (clippy, tests)` on `windows-latest`, native cargo (`fmt`, clippy `-D warnings`,
  `cargo test --locked`); `tests/regression.sh` stays Linux/macOS (zsh) – golden output must not change by Windows
  work. Release workflow (ADR 0038): a Windows job calling `build.sh --windows` on `ubuntu-24.04`.
- Unsigned → SmartScreen "Windows protected your PC" → "More info" → "Run anyway" (guide). A code signing certificate
  is the same open topic as the macOS Developer ID.
- **Rejected:** Cygwin/MSYS2 OpenSSH to keep ControlMaster (second ssh stack, own paths, no Windows Hello keys);
  `russh` (no SSH library – `25-rust.md`); AF_UNIX sockets on Windows (no std support, no documented peer pid);
  `%APPDATA%` roaming (see Files); MSI via WiX (needs a Windows host to build; NSIS cross-builds).

## Steps
### Phase 0 – compiles and is tested on Windows (no features yet)
- [x] ADR 0064 "Windows support" with the decisions above; ADR 0028 status → "Windows: see ADR 0064".
- [x] Local cross-check `cargo clippy --target x86_64-pc-windows-gnu` (MinGW for Tauri's resource step, `25-rust.md`)
      instead of a Docker helper; `cargo-xwin` (MSVC) stays for the release build in phase 4.
- [x] `molecp-platform`: `ffi/windows.rs` (SID, local time), `pipe.rs` (pipe types, `Unsupported` until phase 1),
      paths below `%LOCALAPPDATA%\MoleCP`, `ids::user_key`; the other modules already had non-Unix stubs
      (`Unsupported` / none) – never `unimplemented!()`.
- [ ] Move the Unix APIs of "Starting point" behind platform helpers – done: `fs::is_executable` (was in four
      crates), `fs::set_private_file`, `ids::user_key`; the rest compiles on Windows already (`cfg(unix)` with a
      fallback) and moves with its Windows impl in phase 1 (`procs::terminate`, tool paths in `Tools::detect`).
- [ ] Tests: Unix-only ones `cfg(unix)` with the reason in the code (fake ssh shell scripts, `/bin/sh` server
      scripts, unix sockets) – done; Windows twins so far for pipe names, process lookups, `Include` paths; ACL,
      atomic replace and the pipe peer check come with their phase 1 code.
- [x] Found by the first Windows CI run and fixed for every OS: random bytes (`BCryptGenRandom`, the secrets file
      and SQLite cache needed `/dev/urandom`), `Include` detection with `\` / `/` and quoted paths with spaces
      (`ssh_config::tokenize` reused), drive paths `C:\…` for local folders / local SQLite files (core + self-test),
      Windows process lookups (Toolhelp, image path, alive, `TerminateProcess` – argv in phase 1).
- [ ] CI job `Windows (clippy, tests)` in `.github/workflows/ci.yml`; branch ruleset gets it as a required check
      (the user's click).
### Phase 1 – spike, then core features
- [ ] **Spike on the test PC** (see SSH): askpass, `-F` with spaces, ProxyJump, ProxyCommand, Windows Hello lines,
      permissions – result into the ADR; stop and re-plan if askpass does not work.
  - [x] (1) askpass with Win32-OpenSSH 9.5 on Windows 11: go (ADR 0064 addendum 2026-12-13); helper without
        fallback on Windows (CANCEL, no lock file, notice ends at once).
  - [x] (1) passwords, (2) `-F` with a space (fixed: run folder + bare name / 8.3 path), (5) paths, (6) permissions
        – ADR 0064 addendum 2.
  - [ ] keyboard-interactive (needs a PAM server), (3) AWS SSM `ProxyCommand`, (4) Windows Hello cancel lines (needs
        a key), Windows 10's ssh 8.1, OpenSSH.Preview.
- [x] `paths`, `fs` (protected DACL user + SYSTEM on new folders / private files; std's rename already replaces
      atomically), `command` (`CREATE_NO_WINDOW`, run folder as working folder), Job Object with
      `KILL_ON_JOB_CLOSE` joined at app start, `procs` (Toolhelp, image path, argv via
      `ProcessCommandLineInformation`, terminate).
- [x] `Tools::detect` for `ssh.exe` / `sftp.exe` / `ssh-keygen.exe` / `curl.exe` / AWS CLI (`platform::tools`:
      `%ProgramFiles%\OpenSSH` before `System32\OpenSSH`); database clients below Program Files, winget's links and
      `PATH` (`tools::windows_client_candidates`); `ProcessEntry::program_name` drops `.exe`.
- [ ] `connections.conf` checked with `ssh.exe -G` per alias (on the PC).
- [x] Named-pipe listener + peer check; askpass helper over the pipe, CANCEL when the app is gone (unit tests for
      round trip, second bind, timeout and shutdown run on the Windows CI job; end to end on the PC still open).
- [x] Master key in Credential Manager (generic credential `MoleCP/master-key`, `CRED_PERSIST_LOCAL_MACHINE`; round
      trip test on the Windows CI job). Timeout lock and the unlock password work as on Linux (own dialog, no system
      prompt) until Windows Hello (phase 3).
- [ ] Tunnels, Test Login, file browser, uploads, AI file and log sessions with `SessionStrategy::Direct`, end to end
      against `testenv/`.
- [x] Terminal launcher: Windows Terminal (`wt.exe -w new new-tab --title … -d … -- ssh …`, `;` escaped) or a new
      console window – an argument array, no script file; "Open Shell" = `PowerShell`.
- [x] Registration paths: Claude Desktop / VS Code below `%APPDATA%`, installed checks below `%LOCALAPPDATA%`, the
      copied `claude mcp add` command quoted for `PowerShell`, `molecp-cli.exe` counts as ours.
- [ ] Data tab (MySQL/MariaDB, PostgreSQL, SQLite, MongoDB), Monitor, API modules, remote MCP, MCP control pipe +
      `--mcp` end to end on the PC.
- [x] Mount module "not available on Windows yet" (`mount_blocker` with `SessionStrategy::Direct`); Requirements
      with winget commands (`;`-joined for Windows `PowerShell`), no udev / Secret Service / AppIndicator / sshfs rows.
- [x] ClickHouse over HTTP + curl (`protocol: http`), Redis over the own RESP client (both with e2e tests against
      `testenv/`, on every OS – user's OK 2026-12-14, ADR 0064 addendum 2026-12-14); on the PC still to check.
- [x] Mounts with SSHFS-Win + WinFsp and the Win32 ssh as `ssh_command` (ADR 0064 addendum 2026-12-14); on the PC
      still to check (list in the addendum).
### Phase 2 – tray like macOS/Linux
- [x] `tray::install` for Windows: `TrayIconBuilder`, the colored Linux tray icons (32 px; the SF Symbols templates
      are built into the macOS app only), tooltip status (≤ 127 characters), `show_menu_on_left_click(false)`.
- [x] Left click → panel at the icon rect (`placement::place`: above a bottom task bar, growing upwards); right click
      → native menu from `model` (ids `<action>:<argument>`, `&` doubled), rebuilt on state changes (only when the
      model changed – a rebuild closes an open menu). Attention icon while a touch waits; `panel_hid_just_now`.
- [ ] Toast for askpass prompts (WinRT `ToastNotification` over the `windows` crate Tauri already builds – needs the
      AppUserModelID of the installer's shortcut, phase 4); dialog focus against the foreground lock, What's new
      window without activation, setup wizard at first start – all on the PC.
### Phase 3 – watchers and polish
- [x] Network watcher: `GetAdaptersAddresses` polled every 2 s (adapters that are up, their addresses and default
      gateways; Hyper-V / WSL / VirtualBox / VMware switches and loopback left out), same signature + debounce.
- [x] Security key watcher: the device manager's present HID devices (SetupAPI), FIDO by the compatible id
      `HID_DEVICE_UP:F1D0`, polled every 2 s – never opened; a failed scan changes nothing.
- [x] Autostart: the `MoleCP` value of `HKCU\…\CurrentVersion\Run` (quoted command line); Reset removes it.
- [ ] Windows Hello unlock (`UserConsentVerifier`) and toasts with actions – WinRT, i.e. the `windows` crate that
      Tauri already builds as a direct dependency of `molecp-platform`: needs the user's OK (ADR 0001); light/dark
      task bar icon.
- [ ] Windows Hello security key login: `ssh_output` cases, cancel = "Login cancelled" (never a PIN rejection).
- [ ] WebView2 look (`data-os="windows"`), high DPI (150 %), file browser drag out to Explorer.
### Phase 4 – packaging and docs
- [x] `rust/build.sh --windows`: x64 per-user NSIS installer, cross-built with the GNU target in the Linux build
      container (MinGW + NSIS – the MSVC route needs Microsoft's SDK downloaded into the build), WebView2 bootstrapper
      when missing; release workflow job "Windows x64 (preview)" that never holds back the macOS / Linux release;
      `Package::WindowsSetup(Arch)` (`MoleCP_<version>_x64-setup.exe`) for the update check.
- [ ] arm64 installer (`aarch64-pc-windows-gnullvm` needs llvm-mingw), portable ZIP.
- [ ] Reset covers the Windows files; `00-project.md` (files the app writes), `10-workflow.md`, `25-rust.md` toolchain.
- [ ] Guide chapter "Windows" (install, SmartScreen, tray overflow, one login per module, what is missing),
      mock screenshots, CHANGELOG.

## Out of the preview (proposal, 2026-12-23)
The preview label is ours: README (badge, "beta" paragraph, install section), guide chapter, release workflow (job name,
notes table, and `release` does not wait for `windows`). Removing it means Windows blocks a release like macOS / Linux.
Must:
- [ ] The fixes of 2026-12-23 in a release – 0.17.0 cannot log in with any prompt, find a security key or mount.
- [ ] One instance: starting MoleCP again (desktop icon, start menu) opened a second app without askpass / MCP sockets
      that shares the settings file (2026-12-23). Built 2026-12-24 (ADR 0064 addendum), tested with the app on Linux
      only – on the PC: start it again with the window closed, open, minimized and behind another app (it must come to
      the front); "Open at login" while it runs opens nothing; start it right after Quit, after Reset and after an
      update; end `molecp.exe` in the Task Manager and start it; suspend it (Resource Monitor) and start it → question.
- [ ] The installer itself (GNU cross-build) tested on the PC: the tests so far ran on an MSVC debug build. Install,
      update over a running app, uninstall, first start with the setup wizard, "Open at login", Reset.
- [ ] Real use with a security key: PIN retries, cancel, key removed, mount login; network change, sleep / wake.
- [ ] In the app: Data tab with MySQL / PostgreSQL / SQLite, OAuth logins, Monitor, access dialogs of AI assistants.
- [ ] Windows 10 22H2 (built-in ssh 8.1 → Requirements, `OpenSSH.Preview`) – or name Windows 11 only.
- [ ] An automated end-to-end login on the CI runner (own `sshd.exe`, askpass, pinned key): unit tests were green
      while no login worked. Written 2026-12-24 (`askpass/tests/login_sshd.rs`), green on Linux – tick it after the first
      green Windows job.
- [ ] Release workflow: `needs.windows.result == 'success'`, job and notes without "preview".
Should (decide, can also be named as a limit):
- [ ] Notifications (WinRT, `windows` crate as a direct dependency – needs the user's OK, ADR 0001).
- [ ] Signed installer (SmartScreen) – macOS is not notarized either and is no preview.
- [ ] High DPI, panel with the task bar at the top, guide screenshots.
Later: Windows Hello unlock, arm64, shared logins (Win32-OpenSSH has no multiplexing).

## Verification
- Every phase: `cargo fmt --check`, clippy `-D warnings` for macOS, Linux (Docker) **and** Windows (cross + CI),
  `cargo test --locked`, `tests/regression.sh` with unchanged `tests/golden/`.
- On the user's Windows PC: `testenv/` servers either in Docker Desktop (WSL2) on the PC or on the Linux/Mac dev
  machine over the LAN. Checklist per phase: tunnels, Test Login, Data tab, file browser, log modules, Monitor, API
  module, MCP from Claude Desktop / Claude Code, tray left/right click, panel with the task bar at the bottom and at
  the top, 100 % / 150 % scaling, light/dark.
- Windows versions: Windows 11 (test PC) and a Windows 10 22H2 VM – there also with the built-in ssh 8.1 for the
  Requirements hint and the refused login.
- Faster loop: Claude Code on the Windows PC (the user installs it) runs the spike, `cargo test` / clippy natively
  and starts the app between iterations; cloud sessions keep doing the cross-checks.
- Only the user can test: Windows Hello with a YubiKey, a real network switch, toasts and SmartScreen.

## Open points
- ~~After the spike: stay with Win32-OpenSSH or switch to the alternative above.~~ Stay (addendum 2026-12-13).
- ~~ClickHouse HTTP / own Redis client: confirm in the ADR.~~ Done (ADR 0052 / 0054 / 0064 addenda 2026-12-14).
- Code signing certificate (SmartScreen) – same topic as the macOS Developer ID.
