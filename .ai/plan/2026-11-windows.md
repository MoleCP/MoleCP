# Windows support (with tray)
Status: superseded by `2026-12-windows.md` (2026-12-13) – kept as the record of the first analysis.
Former status: on hold (2026-11-29, user: the secrets question first – `2026-11-secret-vault.md`) – extends ADR 0028
("Windows prepared, not built"); a new ADR records the decisions below when phase 0 starts.

## Goal
"Make the app run on Windows as well. There too I'd like – if possible – the tray menu like on Linux and macOS."
(translated) Same code base and UI, OS code only in `molecp-platform` (ADR 0028), Windows 10 22H2+ / 11, x86_64
(arm64 later).

## Starting point (inventory 2026-11-29)
- `molecp-platform` has **no** `windows` code: modules are `cfg(target_os = "macos")` / `"linux"` / `unix` with
  `not(any(macos, linux))` stubs in some places (`fido`, `mounts`, `net`, `notify`, `procs`, `secrets`), missing ones
  in others (`peer`, `fs`, `terminal`, `autostart`, `paths` treats everything non-macOS as XDG).
- Unix APIs **outside** the platform crate (must move behind platform helpers, ADR 0028 rule):
  `askpass/src/client.rs` (`UnixStream`, `parent_id`), `askpass/src/dialog.rs`, `askpass/src/fallback.rs`
  (`OpenOptionsExt` mode), `auth/src/coordinator.rs` (`ExitStatusExt`, SIGTERM), `app/.../settings.rs`
  (`UnixStream::connect` probe of the control socket), `PermissionsExt` 0600/0700 in `data/src/db.rs`,
  `data/src/catalog_store.rs`, `engine/src/config.rs`, `engine/src/logs.rs`, `engine/src/browser.rs`,
  `app/.../diagnostics.rs`, `app/.../ssh_export.rs`; Unix paths in `engine/src/config.rs` (`/bin/curl`) and
  `app/.../requirements.rs`. Tests use `/bin/sh`, `/bin/sleep`, `symlink` – they get `cfg(unix)` or a Windows twin.
- Already prepared: `SessionStrategy::Direct` (`engine/src/config.rs`, chosen with `cfg!(windows)`) and its branches in
  `engine/src/sessions.rs`; the pure tray parts `placement::place` and `model` in `app/src/tray.rs` are
  `cfg(any(linux, test))`; Tauri's `tray-icon` feature is on.

## Decisions (proposed – confirm before phase 0)
- **SSH:** the Win32-OpenSSH that ships with Windows (`C:\Windows\System32\OpenSSH\ssh.exe`, 8.6+; a newer one from
  `winget install Microsoft.OpenSSH.Beta` first in `Tools::detect`). No ControlMaster → `SessionStrategy::Direct`
  (ADR 0028, user decision): every tunnel module, terminal, browser and file session logs in on its own. With a
  security key that means one touch per login – documented, not worked around.
- **Security keys:** Win32-OpenSSH talks to FIDO keys through Windows' WebAuthn API (`webauthn.dll`); **Windows**
  shows PIN and touch dialogs, ssh never asks the askpass helper for the PIN. Consequence: the PIN rules
  (`30-ssh-security-keys.md`) don't apply on Windows, MoleCP never sees or saves a key PIN; passphrases of normal
  keys, server passwords, one-time codes and host key prompts still go through askpass. Touch notices: none from ssh
  – the tray only shows "logging in". To verify early (phase 1): does `SSH_ASKPASS_REQUIRE=force` work with
  `ssh.exe`, and what does `ssh -v` print for a cancelled Windows Hello dialog (`ssh_output` cases).
- **Askpass / MCP control IPC:** named pipes `\\.\pipe\molecp-askpass-<SID>` / `molecp-control-<SID>` with a DACL for
  the current user only (`PIPE_REJECT_REMOTE_CLIENTS`). Server in `molecp-platform::peer` (ffi `CreateNamedPipeW`);
  the helper side stays std-only: a pipe opens with `std::fs::OpenOptions`. Peer check (ADR 0022) unchanged in
  meaning: `GetNamedPipeClientProcessId` → `QueryFullProcessImageNameW` (= bundled `molecp-askpass.exe`), parent pid
  via Toolhelp snapshot, parent image `ssh.exe`, argv for `LoginContext` from the PEB (`NtQueryInformationProcess`).
  The `IpcListener` trait hides socket vs pipe from `molecp-auth` / `molecp-data`.
- **Secrets (settled by ADR 0043):** the values live in the sealed `secrets.bin` on every OS – Windows only stores
  the 32-byte master key (Credential Manager item, well below its 2560-byte limit) or reads it from a password
  manager. The analysis before ADR 0043: `SecretStore` impl on Windows Credential Manager (`CredWriteW`/`CredReadW`, target "MoleCP/secrets",
  `CRED_PERSIST_LOCAL_MACHINE`). Limit: a credential blob holds at most 2560 bytes – the JSON item can exceed that
  (many logins). Proposal: keep the **one** JSON item, encrypted with DPAPI (`CryptProtectData`, user scope), in
  `%LOCALAPPDATA%\MoleCP\secrets.bin` (atomic write, same read-once / never-write-while-unread rules). Not a plaintext
  file; like Linux, every process of the user can decrypt it (documented). Alternative: Credential Manager in chunks
  (loses the atomic single write) – rejected unless the user prefers it.
- **Unlock after the timeout lock:** Windows Hello (`UserConsentVerifier`, WinRT) where available, else the own
  password-less "Unlock" dialog like Linux.
- **Tray (the user's wish):** Tauri's own tray works fully on Windows (click events with position + icon rect,
  native menus). Same behavior as Linux (ADR 0032):
  - **left click** → the panel window (frameless, always on top, skip task bar, hides on focus loss), placed with
    the existing `placement::place` at the icon rect – above it for a bottom task bar (default), below for a top one;
  - **right click** → the flat native menu from the existing `model` (favorites n/m, active servers with actions,
    groups one level deep, Open Window / Settings… / Quit) built with Tauri `Menu`; `model`/`placement` become
    `cfg(any(linux, windows, test))`;
  - icon: the colored `tray-linux/*.png` state icons (Windows has no template icons), status text "done/target ⚠︎"
    in the tooltip (no tray title on Windows), attention icon + toast for prompts;
  - Windows 11 puts new icons into the overflow ("^") – the guide says how to pin it; the app stays fully usable
    from the main window.
- **Mounts:** not in the first Windows release. SSHFS-Win (WinFsp) brings its own Cygwin ssh that does not use our
  config, askpass or pins. The mount module shows "not available on Windows" (Connect + panel hide the switch); the
  file browser and AI file access (own SFTP client over `ssh -s … sftp`) cover the use case. Revisit later.
- **Processes:** `molecp_platform::command` adds `CREATE_NO_WINDOW` (otherwise every ssh flashes a console window).
  Tunnels/clients go into a Job Object with `KILL_ON_JOB_CLOSE` – they end with the app even after a crash, so
  `end_orphaned_tunnels` has nothing to do on Windows. SIGTERM → `TerminateProcess` (no graceful stop exists for
  `ssh.exe`; the coordinator's "cancel login" path uses it).
- **Paths:** settings + `connections.yaml` + glossary + catalog `%APPDATA%\MoleCP\`, logs `%LOCALAPPDATA%\MoleCP\Logs\`,
  runtime folder `%LOCALAPPDATA%\MoleCP\Run\` (`connections.conf`, test-login files). User names with spaces are
  common on Windows and ssh passes `-F` unquoted to ProxyJump (`30-ssh-security-keys.md`) → the `-F` path uses the
  8.3 short form (`GetShortPathNameW`) or the app refuses with a clear message if 8.3 names are off. 0600/0700 →
  a user-only DACL on our folders (`molecp-platform::fs`), atomic writes via `MoveFileExW(REPLACE_EXISTING)`.
- **Other platform traits:** network watcher `NotifyIpInterfaceChange` (+ 3 s debounce, same signature logic);
  security key watcher via `CM_Register_Notification` on the HID interface class + usage page from the device
  properties (never open the device – Windows blocks raw FIDO HID access without admin anyway); mount table: none;
  autostart `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`; notifications as WinRT toasts (click = action);
  terminal: Windows Terminal (`wt.exe new-tab -- ssh.exe -F … <alias>`), fallback `conhost` – argument arrays, no
  `.cmd` scripts; database clients `mysql.exe` / `psql.exe` from PATH.
- **Requirements tab:** `winget` commands (OpenSSH Beta optional, MySQL Shell/client, PostgreSQL client, Windows
  Terminal); WebView2 is preinstalled on Windows 10/11 (the installer bootstraps it otherwise).
- **MCP registration:** Claude Desktop `%APPDATA%\Claude\claude_desktop_config.json`, Claude Code / Cursor in the
  user profile; command `…\molecp-cli.exe --mcp`.
- **Build & release:** `rust/build.sh --windows` cross-builds in Docker (`cargo-xwin` for the MSVC target + Tauri's
  NSIS bundler, which runs on Linux) → per-user NSIS installer (no admin) + portable ZIP in `rust/release/`.
  CI: a `windows-latest` job runs fmt/clippy/tests natively; the release workflow (ADR 0038) gets a Windows job that
  calls `build.sh --windows` on Linux. Unsigned → SmartScreen "unknown publisher" (like Gatekeeper; a code signing
  certificate is a later topic).
- Rejected: Cygwin/MSYS2 OpenSSH to keep ControlMaster (second ssh stack, own paths, no Windows Hello keys);
  `russh` (ADR 0001/`25-rust.md`: no SSH library); AF_UNIX sockets on Windows (Rust std has no support, peer pid
  lookup is undocumented there).

## Steps
### Phase 0 – compiles and is tested on Windows (no features yet)
- [ ] ADR "Windows support" with the decisions above; update ADR 0028 status ("Windows: see <that ADR>").
- [ ] Docker cross-check: `rust/docker/windows.sh cargo clippy --target x86_64-pc-windows-msvc` (cargo-xwin).
- [ ] Move the Unix APIs listed in "Starting point" behind `molecp-platform` helpers (`fs::set_private`,
      `procs::parent_id`, `procs::terminate`, `peer::is_served`, `ExitStatus` → `procs::exit_reason`).
- [ ] `windows` impls as stubs returning `Unsupported` for every platform module (never `unimplemented!()`).
- [ ] Tests: Unix-only ones `cfg(unix)`, Windows twins where the logic matters (paths, ACL, atomic write).
- [ ] CI job `Windows (clippy, tests)` on `windows-latest` (`.github/workflows/ci.yml`).
### Phase 1 – core features
- [ ] `paths` (APPDATA/LOCALAPPDATA, 8.3 `-F` path), `fs` (DACL, atomic replace), `command` (`CREATE_NO_WINDOW`,
      Job Object), `procs` (Toolhelp, image path, PEB argv, terminate).
- [ ] `Tools::detect` for `ssh.exe`/`sftp.exe`/`ssh-keygen.exe`; `connections.conf` rendering checked with
      `ssh.exe -G` (Windows paths in `IdentityFile`, `UserKnownHostsFile`).
- [ ] Named-pipe `IpcListener` + peer check; askpass helper client over the pipe; fallback dialog lock file.
- [ ] Master key item in Credential Manager (ADR 0043), lock + unlock dialog.
- [ ] Tunnels, Test Login, file browser, uploads, AI file sessions with `SessionStrategy::Direct` end to end
      against `testenv/` (Docker Desktop on the Windows test machine or the Linux host over the LAN).
- [ ] Terminal launcher, Data tab (MySQL/PostgreSQL clients), MCP control pipe + `--mcp` + registration paths.
- [ ] Mount module disabled on Windows (UI shows why), Requirements tab with winget entries.
### Phase 2 – tray like macOS/Linux
- [ ] `tray::install` for Windows: Tauri `TrayIconBuilder`, colored icons, tooltip status, `show_menu_on_left_click(false)`.
- [ ] Left click → panel window at the icon rect (`placement::place`, bottom anchor for growing panels).
- [ ] Right click → native menu from `model` (shared with Linux), rebuilt on state changes (debounced like `status::watch`).
- [ ] Attention icon + toast for askpass prompts; panel focus handling (`panel_hid_just_now`) checked on Windows.
### Phase 3 – watchers and polish
- [ ] Network watcher, security key watcher (removal → disconnect/lock), Windows Hello unlock, toasts with actions,
      autostart, dark/light task bar icon choice.
- [ ] Windows Hello security key login: `ssh_output` cases for its error lines, touch/PIN cancel = "Login cancelled".
### Phase 4 – packaging and docs
- [ ] `rust/build.sh --windows` (NSIS installer + ZIP), `SHA256SUMS`, release workflow job, `25-rust.md` /
      `10-workflow.md` toolchain sections, Reset (ADR 0039) covers the Windows files.
- [ ] User guide chapter "Windows" (install, SmartScreen, tray overflow, one login per module, no mounts), CHANGELOG.

## Verification
- Every phase: `cargo fmt --check`, clippy `-D warnings` for macOS, Linux (Docker) **and** Windows (cross + CI),
  `cargo test --locked`, `tests/regression.sh` (unchanged golden files – Windows must not change macOS/Linux output).
- Phase 1/2 need a real Windows 11 machine or VM (VirtualBox/QEMU/UTM) with the `testenv/` servers reachable:
  tunnels, Data tab, file browser, MCP from Claude Desktop, tray left/right click, panel position with the task bar
  at the bottom and at the top, high DPI (150 %).
- Cannot be tested automatically: Windows Hello with a YubiKey, network switch, toasts – the user tests them.

## Open points
- Is there a Windows machine/VM for testing, and do colleagues use Windows at all (priority of phase 3/4)?
- Mounts on Windows: drop for good, or later SSHFS-Win with its own login?
- arm64 Windows builds (Snapdragon laptops) – later, cargo-xwin supports `aarch64-pc-windows-msvc`.
- Code signing certificate (SmartScreen) – same topic as the macOS Developer ID.
