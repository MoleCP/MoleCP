# Rust + Tauri rules (ADR 0001, 0028)

The app is Rust + Tauri 2 for macOS and Linux (ADR 0001), Windows prepared but not built (ADR 0028). Toolchain: rustup from Homebrew
(keg-only – always use `rust/cargo`, it sets PATH and the target dir outside the synced folder) and Node.js. The
general rules in `15-coding.md` apply as well.

## Non-negotiables
- **No built-in SSH library** (`russh`, `ssh2`, libssh, …). The app starts the OpenSSH binaries (`ssh`, `sftp`,
  `sshfs`) with askpass, ControlMaster and ProxyJump – every rule in `30-ssh-security-keys.md`
  stays valid. The own SFTP v3 client speaks over `ssh -s … sftp` pipes (allowed, it is not an SSH library).
- **The safety logic is fixed by its self-test cases**: PIN/passphrase/password/one-time-code rules, askpass peer
  check, `ReadOnlySQL`, `unsafe_value_problem`, `SFTPPath::is_safe_name`, host key pins. Change it only on purpose,
  with an ADR and new cases – never as a side effect of a refactoring.
- **Stable output** of the pure logic (configs, YAML/glossary rendering): `tests/golden/` is the reference;
  `tests/regression.sh` must pass before anything builds on it.
- **Windows must stay addable**: OS code only in `molecp-platform` behind traits; no Unix-only API, path separator,
  signal or socket outside it.

## Architecture (Cargo workspace in `rust/`)
| Crate | Content | Must not |
|---|---|---|
| `molecp-core` | Pure logic: connections.yaml model + sharing (ADR 0033), YAML parser/writer, config generator, text helpers, `Checks` (self-test) | I/O, processes, OS APIs, threads – fully unit-testable |
| `molecp-ssh` | Pure: ssh `-v` output parsing, login phases, askpass prompt kinds, host key pins / known_hosts conflicts, SFTP v3 codec + `SFTPPath` | same as core |
| `molecp-sql` | Pure: `DataQuery` (TableQuery, SQLQuote, lexer, completion, variables, result parsers), `ReadOnlySQL`, value formats, export, SQL function help | same as core |
| `molecp-catalog` | Pure: glossary.yaml model/reader/writer, data catalog model (JSON per server), find_data ranking, favorites model, MCP scope helpers | same as core |
| `molecp-api` | Pure: API modules (ADR 0060) – OpenAPI/Swagger parsing (`saphyr-parser` with limits), rules + review states, request building and checks, MCP tool texts; client certificates (ADR 0070 – `p12-keystore`, `x509-parser`) | same as core |
| `molecp-logs` | Pure: log modules (ADR 0062) – line formats, time layouts, conditions, rows/groups evaluation, the fixed jq program + arguments, catalog model, presets + detection, IP masking | same as core |
| `molecp-platform` | Traits + `macos`/`linux` (later `windows`) impls: `SecretStore`, `SecurityKeyWatcher`, `NetworkWatcher`, `MountTable`, `PeerCheck`, `ProcessTree`, `IpcListener`, `Autostart`, `TerminalLauncher`, `Notifier`, `Paths`, `SessionStrategy` | Business logic |
| `molecp-auth` | Askpass server + coordinator, PIN/password/one-time-code rules (`PassphraseCache`), secret store use, timeout lock, peer check | UI types, Tauri |
| `molecp-engine` | Orchestration: settings, servers/derived state, tunnels, sessions/masters, mounts, SFTP browser, uploads | UI types, Tauri |
| `molecp-data` | Databases: clients, logins, catalog files + updater, Data tab backend, glossary file, MCP control socket, `--mcp` stdio server, MCP registration | UI types, Tauri |
| `molecp-askpass` | Tiny `SSH_ASKPASS` helper bin: forwards the prompt over the IPC socket, prints the answer | Any dependency beyond std + platform IPC (starts on every prompt) |
| `molecp-cli` | Headless bin: `--print`, `--render-yaml`, `--render-glossary`, `--self-test`, `--mcp` | Tauri/web view (fast start, no GUI libs) |
| `molecp-app` | Tauri shell: commands, events, windows, tray | Logic that belongs in core/engine |
| `ui/` | Vue 3 + TypeScript frontend (Vite, Pinia, CodeMirror 6) | Secrets, SQL building, security checks |

- `cfg(target_os = …)` only inside `molecp-platform` (and minimal window tweaks in `molecp-app`). Everything else uses
  the traits; a `windows` impl may start as stubs that return an `Unsupported` error (never `unimplemented!()`).
- `SessionStrategy`: `ControlMaster` (macOS/Linux) and `Direct` (Windows later: every connection logs in itself).
  Code must work with both – never assume a master exists.

## Platform specifics
- **Secrets** (ADR 0043): the values live sealed in `secrets.bin` on every OS; the OS store keeps only the master
  key (account "master-key"; no password manager source – ADR 0043 addendum 2026-11-30). macOS Keychain (`security-framework`), service "MoleCP". Linux: **Freedesktop Secret Service API** over D-Bus (`secret-service` or `oo7`, encrypted session,
  pure-Rust crypto), one item with attributes `application=molecp`, `account=secrets`. Locked
  collection → Secret Service unlock prompt (like the macOS keychain prompt): one read per app run, never write while
  unread (rules from `30-ssh-security-keys.md` → Keychain & lock apply unchanged). No Secret Service running → secrets
  only in memory for the session; **never** a plaintext/fallback file. Settings → Logins & Keychain and diagnostics name the
  provider (`secrets::store_provider`: owner of `org.freedesktop.secrets` → `/proc/<pid>/comm` → KWallet for
  `ksecretd`/`kwalletd*`, GNOME Keyring, KeePassXC) – asking the bus never activates the service or prompts. Remember: on Linux every process of the
  session can read the item (no per-app ACL).
- **Tray**: macOS: Tauri tray + panel window under the icon; the status item shows the state (template
  icons `crates/app/icons/tray/*.png` rendered from SF Symbols – Apple platforms only, never in the Linux
  tray – plus `set_title` "done/target ⚠︎", `tray::status`). Linux: StatusNotifierItem (`ksni`) – left click = the
  panel window (ADR 0032: placed at the click on X11, by the compositor on Wayland, focus via the host's XDG
  activation token), right click = a flat native DBusMenu (see the mapping in the plan), attention icon for touch notices, tooltip for status. No Qt (a second GUI
  toolkit/event loop next to WebKitGTK). GNOME needs the AppIndicator extension → Requirements; the app must be fully
  usable from the main window when no tray exists. Windows (ADR 0064): Tauri tray with the colored Linux icons (the
  SF Symbols PNGs are compiled into the macOS build only), left click = panel at the icon. macOS and Windows: right
  click = a native menu (`tray::native`) built from the Linux tray's `model` – rebuilt only when the model changed (a rebuild closes an open menu).
- **Security key hot-plug**: macOS IOKit matching notification (usage page `0xF1D0`, never open the device); Linux
  udev monitor on `hidraw`, usage page from the report descriptor in sysfs (never open `/dev/hidraw*`).
- **Askpass peer check**: macOS `LOCAL_PEERPID` + `proc_pidpath`; Linux `SO_PEERCRED` + `/proc/<pid>/exe`
  (+ `/proc/<pid>/cmdline` for `LoginContext`). The expected peer is the bundled `molecp-askpass` binary.
- **Sockets**: macOS `$TMPDIR`, Linux `$XDG_RUNTIME_DIR`, else `/run/user/<uid>` when it is the user's 0700 folder
  (Claude Desktop starts MCP servers without `XDG_RUNTIME_DIR`), else `/tmp/molecp-<uid>/` 0700 – `peer::runtime_dir`;
  path limit 103/107 bytes.
- **Mounts**: sshfs `-f` on both; Linux unmount `fusermount3 -u` (fallback `fusermount -u`, then lazy `-z`); mount state
  from `getmntinfo(MNT_NOWAIT)` / `/proc/self/mountinfo` only – never touch the mount point.
  Windows (ADR 0064 addendum 2026-12-14): SSHFS-Win's Cygwin sshfs on WinFsp with `-o slave`, connected by
  two pipes to the app's own Win32 `ssh.exe -s … sftp` (our config + askpass; as `ssh_command` it cannot read the socket
  sshfs gives it – addendum 2026-12-23), the mount point must not exist before, mounted = the folder is a directory
  reparse point (`GetFileAttributesW` only), unmount = end sshfs (no tool). Never `reconnect` there (no master
  → sshfs' ssh would log in again and again): sshfs ending while mounted = lost connection → the app's remount rules.
- **Dialogs**: askpass/approval windows on all Spaces and over full-screen apps on macOS; Linux/Wayland may refuse to
  focus a new window → also send a notification whose action focuses the dialog. No Return/Escape on decisions.
- **Paths**: from `Paths` only (macOS Application Support, Linux XDG). `-F` config path without spaces (ssh passes it
  unquoted to ProxyJump).

## Tauri rules
- Capabilities (Tauri 2 ACL) per window: only the commands that window needs; no `shell`/`fs` plugin access from the
  frontend – the frontend never starts processes or reads files, it calls typed commands. App commands are not in the
  ACL yet: `window_may_call` in `main.rs` limits `dialog-*` windows to `DIALOG_COMMANDS` (ADR 0046) – a new command a
  dialog needs goes there.
- Strict CSP, no remote content, no `eval`; all assets bundled.
- Commands validate their input again (the frontend is not a trust boundary we rely on) and return typed errors.
- **Secrets never go to the frontend.** A dialog may send a typed PIN/password *to* Rust once; Rust never sends saved
  values back (show "saved", not the value). No secrets in events, logs or the web view's storage.
- Long work (ssh, queries, transfers) runs off the main thread; the UI gets progress via events, throttled
  (≤ 10/s) – event floods and re-render loops cost CPU (check CPU after UI changes).
- The tray/panel and the main window are created hidden at start; the app starts without a window (menu bar mode).
- Synchronous Tauri commands run on the main thread: anything that blocks (processes, files, secret store, native
  panels) goes into an `async` command with `tauri::async_runtime::spawn_blocking`.
- A command that may create a window is `async`: a synchronous command runs on the main thread, and building a web
  view there deadlocks on Windows (WebView2 – "Open Connect" in the setup did nothing, 2026-12-13). Internal callers
  use a plain helper (`commands::open_main`).
- Tauri cannot tell a missing argument from `null` for `Option<T>` parameters – where the contract distinguishes them
  ("unchanged" vs "default"), read the raw payload.
- Engine event handlers must not call back into the engine synchronously (it may emit while holding its lock) –
  signal a worker thread instead.

## Toolchain & build
- Commands (all from the project root):
  - `rust/cargo build|test|clippy …` – wrapper: PATH for the keg-only rustup, target dir `~/Library/Caches/molecp-cargo`.
  - `MOLECP_BIN=$HOME/Library/Caches/molecp-cargo/debug/molecp-cli tests/regression.sh` – the regression suite (default:
    the debug CLI; must stay green, also with the bundled `rust/dist/MoleCP.app/Contents/MacOS/molecp-cli`).
  - `cd rust/ui && npm run build` (vue-tsc strict + vite); `npm run dev` + browser = UI against the mocks.
  - `rust/build.sh` – full build: every platform this machine can build + `SHA256SUMS` in `rust/release/`
    (the steps below; skipped platforms are listed at the end). Unknown options exit 2.
  - `rust/build.sh --macos` – universal release app → `rust/dist/MoleCP.app` + `rust/release/MoleCP.dmg` (`hdiutil create`, ADR 0057)
    (helpers `molecp-askpass`, `molecp-cli` in `Contents/MacOS`, ad-hoc + hardened runtime via Tauri's signer).
    Tauri's externalBin needs the helpers under `crates/app/binaries/<name>-<triple>` for **each** slice plus
    `-universal-apple-darwin` (the script copies them).
  - `rust/build.sh --native` – for installing on this Mac: its architecture, thin LTO / 16 codegen units
    (env overrides of the release profile), own target dir `~/Library/Caches/molecp-cargo-native`, no DMG. The full
    build spends ≈2 min per architecture in fat LTO – use it only for disk images that are shared.
  - `--clean` (with a macOS build) empties that variant's cargo cache first; never the default (every crate compiles again).
  - `rust/build.sh --linux` – deb + AppImage for amd64 and arm64 (frontend built from a copy inside the container:
    `ui/node_modules` is a symlink to the Mac's cache and must not be replaced by Linux packages). The host's own
    architecture uses the plain image/volumes; the other one `MOLECP_LINUX_PLATFORM` (emulated, own image/volumes
    `…-<arch>`) – Docker Desktop on the Mac emulates out of the box, a Linux host needs QEMU user emulation
    (`qemu-user-static` + binfmt). `MOLECP_LINUX_PLATFORM=amd64|arm64` builds only that one. Most Linux desktops
    (CachyOS, Ubuntu) are x86_64. Dev install guide for CachyOS: `docs/linux-cachyos-dev.md`.
  - `rust/build.sh --windows` – Windows x64 (ADR 0064): `x86_64-pc-windows-gnu` in the Linux build container (MinGW
    links it – MSVC would need Microsoft's SDK downloaded into the build), Tauri's NSIS bundler with the system
    `makensis` → `rust/release/MoleCP_<version>_x64-setup.exe` (per user, `tauri.windows.conf.json`). arm64 later.
  - Windows cross-check from Linux (ADR 0064; the CI job `Windows (clippy, tests)` is the real check):
    `rustup target add x86_64-pc-windows-gnu`, `apt-get install gcc-mingw-w64-x86-64 binutils-mingw-w64-x86-64`
    (Tauri's resource step needs `windres` + `gcc`), an existing `ui/dist` (`mkdir -p ui/dist` is enough), then
    `cargo clippy --target x86_64-pc-windows-gnu --workspace --all-targets -- -D warnings`. Only compiles – tests run
    on the Windows runner / the test PC.
    On the Windows PC itself use the MSVC toolchain: the GNU one fails with "dlltool.exe not found" (`windows-sys`
    links with `raw-dylib`) unless MinGW's binutils are on `PATH`.
  - `rust/docker/linux.sh cargo test|clippy …` – headless Linux checks.
  - macOS type check from Linux (cloud sessions; found 2026-12-22 – PRs have no macOS CI job): `rustup target add
    aarch64-apple-darwin`, then `cargo clippy -p molecp-app --target aarch64-apple-darwin -- -D warnings` with
    `CC_…`, `CXX_…` and `AR_aarch64_apple_darwin` pointing to stub scripts outside the repo that only create the
    requested output file. Checks types and lints of `cfg(target_os = "macos")` code; nothing links or runs.
- Arch / CachyOS (checked in an `archlinux` container): Requirements shows `pacman -S --needed …` (`Distro::Pacman`);
  only MariaDB's client exists (`mariadb-clients`) – it reads MySQL 8.4 with the app's arguments; invoked as `mysql`
  it prints a deprecation line to stderr, so `/usr/bin/mariadb` comes first in the client candidates. pacman in an
  emulated container needs `--disable-sandbox`, and an old image needs `-Syu` (partial upgrades break).
- MCP clients run `…/Contents/MacOS/molecp-cli --mcp` (registered from AI Assistants → Access, server name `MoleCP` –
  `molecp_data::registration::NAME`; an entry pointing to another app location counts as outdated and is replaced
  when setting up).
- While another instance serves the sockets, the app logs "askpass socket is served by another instance" and has no
  askpass/MCP – expected.
- `rust-toolchain.toml` pins an exact stable version (`clippy`, `rustfmt`; targets `aarch64-apple-darwin`,
  `x86_64-apple-darwin`, later `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`). `edition = "2024"`,
  `rust-version` set, `Cargo.lock` + `package-lock.json` committed, builds with `--locked` / `npm ci`.
- `CARGO_TARGET_DIR` **outside** the synced project folder (`~/Library/Caches/molecp-cargo`, set by `rust/cargo`).
  `rust/ui/node_modules` cannot be moved out: npm 11 replaces a symlinked `node_modules` with a real folder on every
  install – `rust/build.sh` removes it after a successful build (`--keep-build` keeps it while iterating).
- macOS: `MACOSX_DEPLOYMENT_TARGET=14.0`, universal build, helper bins inside the bundle, sign inside-out (helpers,
  then app) ad-hoc with `--options runtime`, no `--deep`; bundle id `local.molecp`.
- Linux: `.deb` + AppImage; no Flatpak/Snap (sandbox breaks ssh/sshfs/FUSE/sockets).
- Release profile: `lto = true`, `codegen-units = 1`, `strip = "symbols"`; proc macros and build scripts unstripped
  (`build-override`) – macOS 27 does not load stripped ones (`.ai/troubleshooting.md`).
- Version: the UI shows the release stage **Beta** (`RELEASE_STAGE` / `display_version()` in
  `crates/app/src/commands/mod.rs`) plus the build time `MOLECP_BUILD_TIME` set by `rust/build.sh` (UTC, the value ends in " UTC"). The package
  version stays semver (`0.12.0`) in three places – `rust/Cargo.toml` (`workspace.package.version`),
  `rust/crates/app/tauri.conf.json`, `rust/ui/package.json` (+ the `molecp-*` entries in `Cargo.lock` and the root of
  `package-lock.json`). Change stage or version only when the user asks.

## Dependencies
- Standard library first; each crate needs a reason (comment in `Cargo.toml`). Prefer pure-Rust crates (no OpenSSL /
  C builds – cross builds). Async (tokio, which Tauri brings) only in `molecp-app`/`molecp-engine`; `molecp-core` stays
  sync and dependency-light, `molecp-askpass` std only.
- `cargo audit` / `cargo deny check` before releases (the `security-check` skill covers cargo and npm).
- Removing a dependency only counts when it leaves the build: a crate Tauri pulls in anyway stays (check
  `rust/cargo tree -i <crate> --target all`; ADR 0001 addendum 2026-12-06). Never own code for cryptography or OS
  bindings.
- **MSRV-aware resolver holds back security fixes:** a plain `cargo update` keeps every crate whose newer version
  needs a newer Rust than the workspace `rust-version` (seen 2026-11-27 with 1.85: fixes in `time`,
  `plist`/`quick-xml`, `serde_with` stayed behind although Tauri itself already needed 1.90). `rust-version` is
  therefore 1.94 (what Tauri's plugins need since 2.13; the toolchain is pinned to the same minor) – raise it with Tauri,
  together with the direct `gtk` dependency of `molecp-app`: another `gtk` than Tauri's holds all of Tauri back. Every crate inherits it
  (`rust-version.workspace = true`): the resolver uses the lowest value in the workspace, so one crate with an own,
  lower value holds everything back. For an advisory:
  `rust/cargo update -p <crate> --ignore-rust-version`; `--verbose` lists what is held back and why.
- Raising `rust-version` switches on clippy lints for newer language features (1.88: let chains →
  `collapsible_if`); apply them with `rust/cargo clippy --fix --allow-no-vcs` + `cargo fmt` and review the diff.
- **Feature unification:** one crate's features apply to the whole build. `ksni`'s default `tokio` feature switched
  zbus to tokio – its blocking API then panicked on Tauri async workers ("Cannot start a runtime from within a
  runtime", Linux tray dead). `ksni` runs with `async-io`; after dependency changes check
  `rust/cargo tree --target x86_64-unknown-linux-gnu -e features -i zbus` (no `tokio`). Blocking D-Bus calls
  (Secret Service, notifications) only on the blocking pool / own threads.
- Linux-only code (`cfg(target_os = "linux")`, the tray) does not compile on the Mac: run
  `rust/docker/linux.sh cargo clippy --workspace --all-targets -- -D warnings` after touching it or shared modules.

## Code style
- `cargo fmt` with `rustfmt.toml` `max_width = 120`; `cargo clippy --workspace --all-targets --locked -- -D warnings`.
- Lints in the workspace `Cargo.toml`:
  ```toml
  [workspace.lints.rust]
  unsafe_code = "deny"            # not "forbid": forbid cannot be allowed again in the ffi modules
  missing_debug_implementations = "warn"
  [workspace.lints.clippy]
  pedantic = { level = "warn", priority = -1 }
  unwrap_used = "deny"
  expect_used = "deny"
  panic = "deny"
  dbg_macro = "deny"
  print_stdout = "deny"           # only the CLI/askpass/MCP output module may write stdout (protocol)
  ```
  Tests may `#[allow(clippy::unwrap_used, clippy::expect_used)]`.
- Errors: `thiserror` enums per module, `?` with context (path, server id); `main` returns `ExitCode` – `0` ok, `1`
  error, `2` unknown option/usage.
- Types over primitives: `ServerId`, `Port(u16)`, enums instead of bool/string flags, `Option` instead of sentinels;
  parse into validated types at the boundary.
- Doc comments (`///`) explain why and keep the incident notes ("froze after LAN ↔ WLAN");
  `// SAFETY:` above every `unsafe` block; `unsafe` only in `molecp-platform`'s `ffi` modules.

## Safety rules
- Secrets: never in argv, logs, panics or `Debug` – wrapper type printing `***`, zeroed on drop; to children only via
  environment/stdin.
- Untrusted input (connections files, remote names, remote MCP answers, server output, IPC/MCP requests, frontend commands): validate at the
  boundary, reject instead of sanitizing silently.
- Processes: `Command` with `.arg()`s, never `sh -c` with formatted strings; read stdout/stderr concurrently; no
  `wait_with_output` when children may keep a pipe open; processes that outlive the app log to files
  (`append(true)`), masters/sshfs are not tied to app pipes.
- SIGPIPE is ignored by Rust → `println!` panics on a closed pipe: write via a locked stdout with `writeln!`, treat
  `BrokenPipe` as "peer gone".
- Files `0600` / folders `0700`, atomic writes (temp + rename), write through symlinks of user files.
- No panic crosses a process or IPC boundary; the app treats an unexpected helper exit / invalid message as an error.

## Tests
- Fake `ssh` processes in tests need their own binary (e.g. an `examples/fake_ssh.rs` copied to a file named `ssh`):
  copies of Apple platform binaries (`/bin/bash`, `/bin/sleep`) are killed with SIGKILL by macOS.
- Tests that create an executable and start it right away must not write it in the test process: test threads run
  in parallel, and a thread that forks while another one writes inherits the write handle until its child execs –
  starting the file in that window fails on Linux with `ExecutableFileBusy` ("Text file busy"; seen 2026-11-27 in
  `molecp-askpass` `tests/end_to_end.rs`, other tests each run). Copy with `cp` in a child process
  (`copy_executable` there); the engine tests write their fake scripts the same way (`common::script`).
  `cargo test` stops at the first failing test binary: use `--no-fail-fast` to see the crates after it.
- A file descriptor number is free again the moment it is closed, and test threads run in parallel: a path like
  `/proc/<pid>/fd/<n>` may already name another thread's file right after the drop. Check "no longer this file"
  (device + inode), never "the path is gone" (`memfile` test, flaky on the Linux CI 2026-12-19/20).
- Windows treats an executable without a manifest whose name contains `update`, `setup`, `install` or `patch` as an
  installer and asks for elevation – the test binary `tests/updater.rs` never ran on the test PC (os error 740; the
  CI runner is an administrator). Keep those words out of test and binary names (ADR 0064 addendum 2).
- Windows sockets reset a connection closed with unread data – a test HTTP server must read the whole request
  before answering, or curl loses the answer. Windows' curl writes stderr in text mode (`\n` → `\r\n`): parsers of
  tool output split lines tolerantly (`monitor::parse_write_out`, seen 2026-12-13 on the Windows runner).
- The macOS runner's tools are old or Apple's own: `openssl` 1.1.1 (no `req -CA` – sign with `x509 -req`; `-addext` doubles its default extensions – pass an own `-config`),
  `/usr/bin/curl` with LibreSSL 3.3.6 (no `.p12` with a non-ASCII passphrase), but `python3` with OpenSSL 4 – a test
  server there speaks TLS 1.3 that LibreSSL partly fails (ADR 0070 addendum 2026-12-19).
- Tests that read a child's argv (`procs::arguments`) start `/bin/bash`, never `/bin/sh`: on macOS `/bin/sh` is a
  trampoline that execs the selected shell, and an argv read during that exec returns nothing (seen 2026-11-30 on
  macOS CI in `mcp_sessions`). Right after `spawn` the argv can also still be the parent's – poll until it is the child's.
- macOS: `set_read_timeout` on a unix socket fails with `InvalidInput` (EINVAL) once the other side closed it, although
  its answer still waits in the buffer (`platform/src/instance.rs`, macOS CI 2026-12-25) – set it once before the
  request, or go on reading on that error. PRs have no macOS job: this shows only after the merge.
- An "is the socket served?" probe leaves a connection in the listen backlog – the next `accept` returns that closed
  connection (peer pid unknown). Servers must tolerate it (skip, don't treat it as an attack or crash).
- The Docker volumes (`molecp-linux-target`, cargo registry) are shared by **every worktree** – each mounts itself
  at `/src`, so cargo sees the same paths. After a build in another checkout, files with older mtimes look fresh and
  cargo links stale crates (seen 2026-11-29: `delete_item` "not a member of trait" right after a merge). Before
  checking or building a worktree another checkout built in between: `find rust/crates -name '*.rs' -exec touch {} +`.
  Compare `date -u` inside and outside first: the clock of Docker Desktop's VM was 57 minutes ahead (2026-12-23), so an
  edited file looked older than the last build even after a `touch` – then `cargo clean -p <crate>` in the container.
- Docker helper `rust/docker/linux.sh <cmd>` runs Linux builds/tests headless (Ubuntu 24.04);
  `rust/docker/secret-service-test.sh` runs the Secret Service round trip against a throwaway gnome-keyring. GUI,
  tray, FUSE, uevents and security keys still need a real Linux desktop.
- "This number must not appear" (a port in a log) is checked without the times, ids and process ids of the text: a Unix
  time that happened to end in the port failed the run (`control_mcp`, Windows CI 2026-12-24).
- Every self-test case (`<crate>/src/self_test.rs`) also runs under `cargo test`; golden-file tests read `tests/fixtures` /
  `tests/golden`; `tests/regression.sh` runs `cargo test --locked` and the CLI checks.
- Platform impls: integration tests per OS (Linux in the VM); end-to-end ssh tests against a local `sshd`.
- Before "done": `cargo fmt --check`, clippy, `cargo test --locked`, `npm run check`/lint, regression script, release
  build + `lipo -archs`, `codesign --verify --strict --deep`. Name what could not be tested (security key, PIN,
  network switch, Linux desktop variants).

## Lessons from the field (platform behavior, any language)
- **AppImage environment:** the AppImage runs the app with `LD_LIBRARY_PATH`, `XDG_DATA_DIRS`, `GTK_PATH`, … into its
  mount (`APPDIR=/tmp/.mount_…`). Children inherited it – ssh started the user's shell for ProxyJump and
  `/bin/fish` loaded the bundled `libpcre2`. External tools are created with `molecp_platform::command::command`,
  which drops those paths (the app keeps them – WebKitGTK's processes need them).
- **Never touch a mount point** (stat, canonicalize, `exists`, `metadata`, …), least of all on the main/UI thread: on a
  mount with a dead connection every file system call blocks (FUSE-T = NFS, hard). That froze the app after
  LAN ↔ WLAN – and sshfs could not reconnect because its PIN request needed the frozen app (deadlock). Mount state =
  mount table only; resolve only the parent folder. Diagnose hangs with a spindump / Activity Monitor "Sample".
- Processes that may **outlive the app** (sshfs, ssh ControlMaster) write to a **file** (`O_APPEND`), never a pipe –
  after the app quits a pipe breaks. When reading a pipe of a process whose children stay alive, never read to EOF
  in one call – stream it.
- Tunnels (`ssh -N`) die with the app only on a normal quit. After a crash they stay alive and keep the ports –
  `end_orphaned_tunnels` ends them at launch (exact tunnel argv + a parent that is no MoleCP app, never the children
  of a running instance). The parent is pid 1 on macOS, but on Linux with systemd the child subreaper
  `systemd --user` adopts orphans (2026-11-28) – never test only for ppid 1. Keep its argument match in sync with
  the tunnel start.
- Pass secrets via the child's environment (askpass value mode), **never on the command line** (visible in `ps`).
- macOS ignores activation requests from background helper processes (since macOS 14) → dialogs are shown by the
  app itself, never by the askpass helper while the app runs.
- Menu bar panel: a panel window sized to its content collapses when a scroll area has no ideal height – measure the
  content and set the height explicitly; test the panel at its real size, a big window hides layout bugs.
- Dock icon in menu bar mode: accessory policy while no titled window is open, regular while one is (verify with
  `lsappinfo info -only ApplicationType "MoleCP"` → Foreground / UIElement). Actions in the panel that open a window
  close the panel first; switches/terminal/mount keep it open.
- Since macOS 26 menu bar items are drawn by Control Center: they don't show up as windows of the app in
  `CGWindowList` – verify with a screenshot of the menu bar region instead.
- Finder drags out of the file browser need file promises (the file is created on drop) – a plain URL drag of a
  not-yet-downloaded file is ignored by the Finder.
- Timers that must tick during modal dialogs need a run loop mode that modal sessions also run.
- When a system prompt closes (Keychain via SecurityAgent, Touch ID), macOS does **not** return the focus to the
  asking app: WindowServer logs `BringNextToFront` and the browser comes to the front – the open MoleCP window looked
  minimized/closed (2026-11-26). Secret store accesses and the owner authentication run through
  `molecp-app` `focus::keep` (`FocusKeepingStore`, `Presenter::system_prompt`): the window that had the focus gets
  it back, nothing is shown/opened. New code that triggers a system prompt goes through it. Diagnose focus issues
  with `/usr/bin/log show --predicate "process == 'WindowServer' AND eventMessage CONTAINS 'SetFrontProcessWithInfo'"`
  (zsh has a `log` builtin – use the full path).
- Window sizes on macOS: `setSize` on a (non-resizable) dialog went to the frame, a title bar too short, and
  `innerSize()` read right after still returned the old size – a correction based on it never happened. Measuring the
  root with `height: auto` collapsed the flex body (155 instead of 204 px, MCP approval cut off, 2026-11-27).
  `DialogView` measures body (`flex: none`) + buttons and corrects by what `window.innerHeight` shows after the
  resize event. Verify sizes in the real window (CGWindowList height, `screencapture -l`), not in the browser mock.
- **WebKitGTK (Linux) look**: a native `<select>` takes the GTK theme's minimum height and clipped its value in the
  22 px fields → `html[data-os="linux"] select` is drawn by the app (`appearance: none`, CSS-gradient arrow – no
  image under the CSP). Font stacks must name `system-ui` before Linux font names: Cantarell (GNOME) is often
  installed on KDE too and was picked instead of the desktop font. Flex columns with `min-height: 0` (`.d-col`) let a
  header shrink under a long list (File Sources, 2026-11-28) – headers above a scrolling list get `flex: none`.
- **Hidden windows keep their web view**: the main window was only hidden on close and its WebKit process
  (`tauri://localhost` in Activity Monitor) grew to 2.17 GB after days in the menu bar (2026-12-09; the panel next to
  it stayed at 44 MB). Closing now destroys it (`"create": false` in `tauri.conf.json`, `commands::show_main` builds
  it on demand); events meant for it while it does not exist wait in the backend (`data_main_pending`). Hidden
  windows that stay (the panel) skip work while `document.visibilityState` is hidden.
- Light/dark: CSS tokens under `:root` / `:root[data-theme="dark"]` only – never `@media (prefers-color-scheme)` in
  components (it ignores Settings → General → Appearance); `lib/theme.ts` sets `data-theme`.
- Wayland ignores the icon a window sets: the compositor shows the `Icon=` of the desktop entry named after the app
  id (`molecp`). The .deb ships one; an AppImage has none → KDE showed a generic "W" – `molecp_platform::desktop`
  writes a hidden user entry + icon when `$APPIMAGE` is set (effective from the next window/start).

