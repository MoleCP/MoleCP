# Workflow: build, verify, deliver

Commands, toolchain and build variants: `25-rust.md` → Toolchain & build. This file is about the order of work.

## Build & install
- Install a new build only when the user asks or agrees, and never while they have tunnels up (quitting the app drops
  them). macOS: `rust/build.sh --native`, quit the app, replace the bundle with `ditto`, start it with `open -g`.
- Linux AppImage: `MOLECP_LINUX_PLATFORM=amd64 rust/build.sh --linux`,
  quit the app by sending SIGTERM to the **`molecp` process** (`ps -eo pid,args | grep -x '.* molecp'`) – the process
  whose argv is the AppImage path is only the AppImage runtime; killing it left the app running (seen 2026-12-07; a new
  start then only shows the window of the old one – ADR 0064 addendum 2026-12-24). Replace the file atomically (copy to a temp name in the same
  folder + `mv`; running `--mcp` processes keep the old inode), start it detached (`setsid … &`) and check with
  `ss -xlp | grep molecp-` that the new pid serves both sockets.
- Release builds for sharing: `rust/build.sh` = full build of every platform this machine can build (Mac: macOS
  universal disk image (DMG, ADR 0057) + Linux amd64/arm64; Linux host: Linux amd64/arm64 – a foreign architecture is emulated and skipped
  when Docker cannot run it), plus `SHA256SUMS` in `rust/release/` (emptied first). One
  platform: `--macos` / `--linux` (`MOLECP_LINUX_PLATFORM=amd64|arm64` for one architecture); `--windows` = the
  Windows x64 per-user NSIS installer, cross-built in the Linux build container (MinGW + NSIS, ADR 0064 – not part of
  a full build yet; the release workflow runs it as a preview job that never holds back the macOS / Linux release).
- GitHub releases (ADR 0038): a pushed tag `v<version>[-<suffix>]` runs `.github/workflows/release.yml` – one job per
  platform calls `rust/build.sh` (`MOLECP_BUILD_TIME` from the first job, Linux arm64 on the native arm64 runner),
  then a **draft** release with packages, `SHA256SUMS`, a link to the user guide and every `### Build` section of
  `CHANGELOG.md` since the previous version (down to the older `- **Version x.y.z**` line) as notes – never GitHub's
  generated notes ("What's Changed … by @…"; ADR 0038 addendum 2026-12-16): create the release by pushing the tag, not
  in GitHub's release form. Tag or push only when the user asks; publishing the draft is the user's click.
  Keep the workflow a thin caller of `build.sh` – build steps belong in the script, not in YAML.
- `MOLECP_UPDATE_CHECK=off rust/build.sh` = the app without the update check, for organizations with their own builds
  (ADR 0057 addendum 2026-12-27; `commands::update_check_in_build`). Never set it in the release workflow. UI in the browser:
  `/?noupdates#/settings`.
- `rust/build.sh` removes `rust/ui/node_modules` after a successful run (it must not end up in a synced project folder); while
  iterating use `--keep-build`. Cargo's target dir lives outside the project (`~/Library/Caches/molecp-cargo`).
- Version: the app shows the release stage **Beta** plus the build time `MOLECP_BUILD_TIME` in UTC, shown with "UTC" (Settings → Version, panel, diagnostics);
  the semver package version (`0.12.0`) lives in `rust/Cargo.toml`, `rust/crates/app/tauri.conf.json`,
  `rust/ui/package.json` (`25-rust.md` → Toolchain). Change it only when the user asks.
- Every release / user-visible change gets an entry in `CHANGELOG.md` (English, user-oriented) – under the current
  stage (`## Beta`), one `### Build <date>` section per build.
- A `connections.yaml` is **never** bundled into the app; it is shared separately (team export) and imported – the app
  keeps its own store (ADR 0033). `tests/regression.sh` round-trips a real file when `MOLECP_TEAM_CONNECTIONS` names one.
- Icons: `rust/crates/app/icons/render.sh` renders everything (needs Google Chrome + ImageMagick): `app-icon.svg` →
  app icons (bigger mole, no name – readable at Dock size), `logo.svg` (full artwork) → copy in
  `rust/ui/src/assets/` (Settings → General), the app icon + the state badges of `tray-linux.svg` → colored Linux tray pixmaps `tray-linux/*.png`.
  The macOS tray icons `tray/` are SF Symbols templates (Apple platforms only); their `-mcp` variants (MCP sparkle
  bottom left, ADR 0040) are rendered from them. `render.sh --tray` renders only the tray icons – ImageMagick with
  librsvg, runs on Linux too.

## Verify before claiming done
- **Run `tests/regression.sh` after every change** (builds the debug CLI, ≈10 s warm): renders the configs of the
  frozen fixtures (`tests/fixtures/shop.yaml` = synthetic subscription-shop setup covering every module and login
  variant, `edge-cases.yaml` = synthetic fields – fixtures are invented, never derived from a real file)
  and compares them with `tests/golden/`, checks the YAML/glossary round trips, `ssh -G` per host and `--self-test`
  (YAML, PIN error detection, askpass prompt kinds, host keys, known_hosts). After an *intended* output change:
  `tests/regression.sh --update` and review the diff of `tests/golden/`. New pure logic → add cases to the crate's
  `self_test.rs` (same check names in `--self-test`) and unit tests.
- Rust checks before "done": `cargo fmt --check`, clippy with `-D warnings`, `cargo test --locked` (all via
  `rust/cargo`), `npm run build` and `npm test` in `rust/ui` (vue-tsc strict; ADR 0081).
- Frontend tests (ADR 0081, about 30 s): `npm test` in `rust/ui`, one part with `npx playwright test tests/unit`. The first time on a
  computer `npx playwright install chromium` – not in cloud sessions, where the browser is installed: keep
  `@playwright/test` on the version of the preinstalled Playwright there, another one looks for another browser. New
  page → `tests/ui/pages.spec.ts` (it does not compile without it), new pure logic in `lib/` → `tests/unit`.
- Every `--option` the CLI does not know exits with code 2 – an unknown option must never start anything else.
- Prefer headless checks via the CLI:
  - `molecp-cli --print a,b --servers connections.yaml --user t [--app-internal]` → generated config
  - `molecp-cli --render-yaml connections.yaml` → file as Connections would save it (round-trip test)
  - Validate configs with `/opt/homebrew/bin/ssh -G -F <file> <host>`.
- Regression check for config changes: render all servers before and after and `cmp` the outputs.
- UI work: `cd rust/ui && npm run dev` + browser runs the UI against the mocks (`lib/mock*.ts`) – keep the mocks in
  sync with new commands. Real app checks: launch in the background and screenshot the window – **never**
  activate/focus the app (it steals the user's keystrokes): `open -g`, find the window number with
  `CGWindowListCopyWindowInfo` (layer 0, name "MoleCP") and `screencapture -x -o -l <id> <scratchpad>/shot.png`.
  `-R <rect>` captures whatever is on screen there – it took the user's real app window once.
- The window only appears at launch with `"showWindowAtLaunch": true` in `settings.json` (default off); select a tab
  with `ui.mainTab`. Back up the user's settings file before a test and restore it afterwards.
- To show a state that needs clicks, add a **temporary** env-var hook marked `// TEMP-TEST`, run the bundle binary
  with the env var, then remove the hook (`grep -rn TEMP-TEST rust` = 0).
- **Never run a built binary in the same command as the build unless the build succeeded** (`build && run`, never
  `build; run`): a failed build leaves the *old* binary without the TEMP-TEST hook, which then starts as a second
  full app instance. Check with `lsof -U | grep molecp-` that only the installed app holds the sockets.
- The askpass/control servers do nothing when another process answers on the socket and only unlink a socket they
  own – but a *broken* socket (refused) is still taken over. **Never start the app's askpass or control server from a
  test process with the real socket paths**: tests use their own socket folder (see `engine/tests/common`).
- End-to-end askpass tests without a server: `ssh -o 'ProxyCommand=/opt/homebrew/sbin/sshd -i -f <cfg>'` (sshd in
  inetd mode, own host key, `UsePAM no`, `StrictModes no`, `PidFile none`) with `UserKnownHostsFile=/dev/null` →
  host key prompt over the askpass helper. Socket paths must be short (≤ 103 chars) – not in the scratchpad.
  End-to-end ssh tests: own `sshd` as user on 127.0.0.1 (`/opt/homebrew/sbin/sshd -f <config>`), pre-filled
  `UserKnownHostsFile`, an isolated app ssh dir (never the app's runtime/log folders – `EnginePaths::at`).
- Login test on Linux and Windows (ADR 0064 addendum 2026-12-24): `MOLECP_TEST_SSHD=1 rust/cargo test -p molecp-askpass
  --test login_sshd` – real ssh, askpass helper and `sshd` as the user; adds and removes entries of 127.0.0.1 in
  `~/.ssh/known_hosts`. As root (cloud session) `mkdir -p /run/sshd` first.
- A second start of the app only shows the running one (Windows, Linux): for a separate test instance on Linux set an
  own `XDG_RUNTIME_DIR` (and `HOME` / `XDG_*` folders).
- Windows mounts (ADR 0064 addendum 2026-12-23): `crates/engine/tests/windows_mount.rs` with
  `MOLECP_TEST_MOUNT_KEY=<repo>/testenv/keys/id_ed25519_dev` against `testenv`'s `sftp-only` (host key already known).
- MySQL tests: Homebrew `mysqld` is installed – `mysqld --no-defaults --initialize-insecure --datadir=<scratch>`, run
  with `--port=3399 --bind-address=127.0.0.1 --mysqlx=OFF --socket=$TMPDIR/<short>.sock` (socket path ≤ 103 chars –
  the scratchpad path is too long), create a password user, stop it with `kill $(cat pid)` and delete the data dir.
  `rust/crates/data/tests/mysql_e2e.rs` runs against it with `MOLECP_TEST_MYSQL_PORT` / `MOLECP_TEST_MYSQL_PASSWORD`.
  MariaDB (ADR 0051): the same test with `MOLECP_TEST_MYSQL_ENGINE=mariadb` against `mariadbd` (Linux cloud session:
  `apt-get install mariadb-server`, `mariadb-install-db --user=root --datadir=<dir>`, run `mariadbd --user=root` – the
  `mysql` user cannot enter the scratchpad; data: the tables named in the test's header).
- ClickHouse (ADR 0052): `crates/data/tests/clickhouse_e2e.rs` with `MOLECP_TEST_CLICKHOUSE_PORT` / `_PASSWORD` / `_CLIENT`
  against `testenv`'s `db-clickhouse`. Cloud session: start `dockerd` yourself, `docker compose up -d db-clickhouse`
  (dummy values for the other `.env` variables), copy the client out (`docker cp <container>:/usr/bin/clickhouse`) and
  forward the port with `socat TCP-LISTEN:<port>,bind=127.0.0.1,fork TCP:<container ip>:9000` (no `ulimits` in compose
  – the sandbox refuses `nofile`).
- Data rules (ADR 0083): `crates/data/tests/data_rules_e2e.rs` with `MOLECP_TEST_RULES_ENGINE` (`mysql` | `mariadb` | `postgresql`), `_PORT`, `_USER`
  (an administrator without password) against a **throwaway** server – it drops the schemas `shop` and `finance`. Runs every
  usual statement twice with other excluded values in between: a different answer is a leak. ClickHouse, SQLite and Redis:
  `data_rules_engines.rs` with `MOLECP_TEST_RULES_CLICKHOUSE_PORT` (HTTP port, user `default` without password) and
  `MOLECP_TEST_RULES_REDIS_PORT`, MongoDB with `MOLECP_TEST_RULES_MONGO_PORT` (no login) + `MOLECP_TEST_MONGOSH` (about 2 min: every
  allowed operator on whole documents, twice with other excluded values) – throwaway servers too; the SQLite part runs wherever `sqlite3` is installed.
- Elasticsearch (ADR 0085): `crates/data/tests/elastic_e2e.rs` with `MOLECP_TEST_ELASTIC_PORT` / `_PASSWORD` against `testenv`'s `db-elastic`
  (`docker compose up -d --wait db-elastic`, about 30 s; port 9200 forwarded with `socat` like ClickHouse), data rules with
  `MOLECP_TEST_RULES_ELASTIC_PORT` against a **throwaway** `elasticsearch:8.19.0` with `discovery.type=single-node` and
  `xpack.security.enabled=false` (about 20 s: every field in every kind of request, twice with other excluded values).
- MongoDB / Redis (ADR 0054): `crates/data/tests/mongo_e2e.rs` (`MOLECP_TEST_MONGO_PORT` / `_PASSWORD`,
  `MOLECP_TEST_MONGOSH`) and `redis_e2e.rs` (`MOLECP_TEST_REDIS_PORT` / `_PASSWORD` / `_CLI`) against `testenv`'s
  `db-mongo` / `db-redis` (user `dev`, `DEV_DB_PASSWORD`). Cloud session: `docker compose up -d --wait db-mongo db-redis`
  (dummy values for the other variables, exported in the same command), `npm i mongosh@2 tar` into the scratchpad (`tar` is missing in its dependencies),
  `apt-get install socat redis-tools` and forward `127.0.0.1:<port>` to the container IP like ClickHouse.
- **Docker test environment `testenv/`** (README there; names say what a thing is – containers `ssh-*`, `sftp-only`,
  `scp-only`, `db-*`, `mcp-*`, `web-internal`, connections `dev-<target>-<login>`): jump host, MySQL host (socket
  forward), PostgreSQL host, multi-database host with password + passphrase logins (MySQL, PostgreSQL, a second MySQL
  with `auth_socket` only), SFTP-only account (files without mount + mount endpoint), SCP-only host (no SFTP subsystem,
  BusyBox), a login without port forwarding (`ssh-noforward`), a one-time code host (`ssh-otp`: key + TOTP over PAM,
  `setup.sh --otp-code`), internal web app behind a forward, MySQL 8.4, PostgreSQL 17, an OAuth MCP server (tunnel + public) and one
  without login, a local folder (`testenv/local-files`), dummy data, generated `dev-connections.yaml` (team `dev`, pinned host keys, test keys in `testenv/keys`, passwords in `testenv/.env`).
  `testenv/setup.sh` (writes the files, builds and starts the containers, checks every login; `--check` only checks).
  New use case → container + generated connection in `setup.sh` + a check in `check_all` + a README row. Automated end-to-end checks: own ssh config in
  the scratchpad with `UserKnownHostsFile=<scratch>/kh` (never the user's known_hosts) and `IdentityAgent none`;
  passwords/passphrases via an `SSH_ASKPASS` script reading the value from an env var (never argv). The user's app
  store gets the dev connections by importing `testenv/dev-connections.yaml` (team tag `dev`) – export other teams
  with the team filter so dev connections never end up in a shared file. Remote MCP gateway without Docker:
  `rust/crates/data/tests/remote_e2e.rs` against `testenv/mcp/server.py` run locally on 127.0.0.1 (pymysql stubbed,
  `MOLECP_TEST_MCP_URL` / `MOLECP_TEST_MCP_PASSWORD`). PyMySQL needs `cryptography` for caching_sha2_password over TCP – the MCP
  container uses the MySQL socket instead (shared volume `mysql-run`).
- Guide screenshots / the Activity GIF in a Linux container running as root (cloud sessions): Chromium refuses to
  start without `--no-sandbox` – start it yourself (`--headless=new --no-sandbox --remote-debugging-port=9333
  --remote-allow-origins='*'`) and run `shots.mjs` / `activity-gif.mjs` with `MOLECP_DEVTOOLS=1`.
- Cloud sessions run as **root**: ownership and permission checks (`fs::create_owned_private_dir`, `peer::trusted_dir`)
  pass there for folders a normal user does not own (`/tmp`) – a check that ran green as root failed on the GitHub
  runner (2026-12-16). Run such tests as a normal user too (`useradd -m tester`, test binaries copied to its home,
  `TMPDIR` in its home – the sandbox's `/tmp` is 0700 root).
- Linux: `rust/docker/linux.sh cargo test|clippy …` headless; GUI, tray, FUSE and security keys need a real desktop
  (`docs/linux-cachyos-dev.md`).
- Check CPU after UI changes (`ps -o pcpu= -p <pid>`) – event floods and re-render loops show up there first.
- Focus/activation can't be tested while the screen is locked: `lsappinfo info -only name $(lsappinfo front)`
  returns `loginwindow` then. Dock state: `lsappinfo info -only ApplicationType "MoleCP"`.
- Things that need the user's security key, passphrase, PIN or a real network switch cannot be tested – say so
  explicitly and tell the user what to try.
- Test data with non-ASCII text: insert with `mysql --default-character-set=utf8mb4` – the Homebrew client's default
  (latin1) stores double-encoded text ("MÃ¼nchen") that looks like an app bug.

## When a tool call was rejected or interrupted
- Re-check the files before re-running an edit script: a rejected/interrupted call may already have changed some
  files (seen in this project). Edit scripts assert the expected text – if an assertion fails, inspect the current
  state instead of forcing the edit.

## Delivering
- Summaries to the user (chat only, never into the repo): what changed, what was verified (and how), what could not be verified.
- Mention side effects (e.g. "your key has only 5 of 8 PIN attempts left") prominently.
- Release check after `rust/build.sh`: `tests/regression.sh` (also with
  `MOLECP_BIN="rust/dist/MoleCP.app/Contents/MacOS/molecp-cli"`), version + build time in Info.plist,
  `codesign --verify --strict --deep`, `codesign -dv` shows `flags=0x10002(adhoc,runtime)`, `lipo -archs`
  (x86_64 arm64) for `molecp`, `molecp-cli`, `molecp-askpass`, the DMG contains no `servers.yaml` / `connections.yaml` (build.sh checks it), app starts
  (`lsappinfo` → UIElement in menu bar mode), CPU low. Changelog section `### Build <date>` under `## Beta`.
- When diagnosing someone else's problem without logs: name the competing hypotheses and what would distinguish them
  (log lines, `pin retries`), fix what is wrong regardless, and say what stays unconfirmed (no confirmation bias).
- Do not restart/activate the user's app while they are typing; use `open -g`.
