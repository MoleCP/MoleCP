# Coding rules (language independent)

These apply to every language in this repo (Rust, TypeScript/Vue, zsh scripts – see `25-rust.md`). They are
distilled from the existing code and from bugs that happened.

## Principles
- **Security first.** The app handles PINs, passphrases, passwords, Keychain items and database access of colleagues.
  When convenience and safety conflict, safety wins and the trade-off is written into an ADR.
- **Untrusted input** – validate before it reaches a config, a shell, a file name or a SQL statement:
  `connections.yaml` / `glossary.yaml` (passed around in chats), remote file names (SFTP), server output (ssh `-v`,
  psql/mysql results), MCP requests, askpass socket peers, environment variables. Reject instead of "fixing up"
  silently; keep a second line of defense where an ADR asks for it (`molecp_core::config::single_line`, read-only
  transaction + `ReadOnlySQL`).
- **One implementation per rule.** Security-relevant logic (PIN handling, `ReadOnlySQL`, `unsafe_value_problem`,
  `SFTPPath::is_safe_name`, `AskpassPeer`) exists exactly once. Reuse it (e.g. the Data tab and MCP share the
  `molecp-sql` building blocks), never copy it into another file or language.
- **Pure core, thin I/O.** Parsing, rendering, classification and query building live in side-effect-free types
  (the pure crates `molecp-core`, `-ssh`, `-sql`, `-catalog`) that the CLI and
  `--self-test` can run headless. Managers/views only orchestrate. New pure logic gets self-test cases.
- **No new dependencies** (ADR 0001): only the crates in the workspace, the OS frameworks and the system/Homebrew
  tools listed in MoleCP → Requirements. A new external tool needs a Requirements entry; a new library or language needs an ADR and the user's OK.
- **No time-based heuristics** for security decisions ("asked again within N s = wrong PIN"). Decide on facts
  (process ids, log lines, exit status); if the outcome is unclear, stop automatic behavior and ask the user.
- **Read the user's setup only on request** (ADR 0055): `~/.ssh` keys, `~/.ssh/config` + includes and anything on a
  server beyond what the user started are read only after a click that says what is read – every time, no
  remembered consent, never while a window or payload just loads.
- **Fail visibly, never destructively.** Unknown state → show it ("unreadable", "locked", "unclear"), don't delete
  or overwrite user data/secrets on a guess (Keychain read failure, PIN rejection by a key error).

## Style
- Identifiers, comments, UI texts, logs, docs, `.ai/` files, changelog in **English** (repository language);
  talk to the user in German.
- Doc comments (`///`) explain **why** and the edge case that forced the code ("seen 2026-11-12", "froze after
  LAN ↔ WLAN"), not what the next line does. Reference ADRs by number (`ADR 0026`). Keep them when refactoring.
- Line length ≈120 columns (soft), 4 spaces, no tabs. Match the surrounding file instead of reformatting it.
- Small, named types instead of flags/strings: enums for states and kinds (`kind: passphrase | pin | password | code`),
  structs for results. No sentinel values (`-1`, `""`) where an optional/enum fits.
- No force operations on data from outside (`unwrap()`/`expect()`, TypeScript `!`/`as` on untrusted data); the
  workspace lints deny `unwrap_used`/`expect_used`/`panic` outside tests – keep it that way.
- Errors shown to users name the cause and the next step ("Port 33238 is in use by …", "re-plug the key"), never a
  raw errno or a misleading generic message ("no password" while only locked).
- Edits stay minimal and on topic: no drive-by renames or reformatting of unrelated code (small diffs are easy to
  review).
- Temporary test hooks are marked `// TEMP-TEST` and removed before delivery (`grep -rn TEMP-TEST rust` = 0).

## Processes, files, secrets (all languages)
- Start external programs with an argument array, never through a shell with interpolated values. In Rust create them
  with `molecp_platform::command::command` (not `Command::new`): an AppImage's `LD_LIBRARY_PATH` & co. must not reach
  ssh, the user's shell or the database clients.
- Secrets go to child processes via environment or stdin, never via argv (visible in `ps`) and never into logs,
  diagnostics, crash output or `Debug`/`description` strings.
- Folders with a name others can guess (a fixed name, a pid, a time) never go into a folder other users share
  (`/tmp` on Linux): use `paths::temp_work_dir` / the app runtime folder and create them with
  `fs::create_owned_private_dir` – an existing folder of another user or a link is refused (audit 2026-12-15:
  `/tmp/molecp-drag` and `/tmp/molecp-<uid>` could be created first by another user, who then reads or swaps
  downloaded files and `connections.conf`).
- Files the app writes: `0600`, folders `0700`; write atomically (temp file in the same folder + rename); write
  through symlinks of user files (`~/.ssh/config`), never replace the link.
- Never touch mount points with file system calls (see `25-rust.md` → Lessons from the field) – any language.
- Unix socket paths ≤ 103 bytes; tests never bind or unlink the app's sockets (`$TMPDIR/molecp-*.sock`).
- Child processes that may outlive the app log to files (`O_APPEND`), not pipes.

## Shell scripts (`rust/build.sh`, `rust/cargo`, `tests/regression.sh`, helpers)
- `#!/bin/zsh`, `set -euo pipefail` (test scripts that collect failures: `set -uo pipefail` + explicit `FAILED`),
  `cd "${0:A:h}"` to be location independent, a header comment with usage and options.
- Quote every expansion, flags in arrays (`BUILD_FLAGS=(…)`, `"${BUILD_FLAGS[@]}"`), temp dirs with `mktemp -d` +
  `trap 'rm -rf …' EXIT`.
- Never chain a run after a build with `;` – use `&&` (a failed build leaves an old binary, see `10-workflow.md`).
- Scripts must run with only the Command Line Tools + Homebrew tools from Requirements; no network access in builds.

## Git and snapshots
- The project is a git repository (GitHub `MoleCP/MoleCP` = `origin`, prepared since 2026-11-28; CI in
  `.github/workflows/ci.yml`). Commit, push or open pull requests only when the user asks. Generated and personal
  files stay out of git (`.gitignore`: `testenv/.env`, `testenv/keys/`, `testenv/dev-connections.yaml`, build output,
  team exports) – check `git status` for anything private before a commit.
- **`main` changes only through pull requests** (user, 2026-11-29; the repository is public since then): work on a
  branch (`fix/…`, `feat/…`, `docs/…`, `ci/…`), push it, open a PR; the CI jobs `Linux (fmt, clippy, tests,
  regression)` and `Windows (clippy, tests)` must pass. `macOS (clippy, tests)` runs only on `main` (user, 2026-12-14
  – skipped on PRs); macOS-only code (`cfg(target_os = "macos")`) is therefore first checked after the merge – watch
  that run. A macOS job "cancelled" without any step ("The job was not acquired by Runner of type hosted") is
  GitHub's arm64 runner capacity, not the code: `.github/workflows/runner-retry.yml` re-runs it once on its own
  (CI only while the commit is main's head; Release too) – re-run it by hand if it is cancelled again. Only the user merges – never merge a PR, never push to `main`,
  never force-push. The branch ruleset on `main` enforces PR + status checks and blocks deletion / force pushes.
  Release tags (`v<version>[-<suffix>]`) go on a commit of `main` after its PR was merged.
- Everything in the repo, its history, PR texts and commit messages is public: no hints at the employer or real
  systems (`50-user-files-and-release.md`). Commit identity (author and committer) is the maintainer's GitHub noreply
  address, never a personal mail address. It is not written into the repo: locally it comes from the user's git
  config, in cloud sessions from the environment variables `GIT_AUTHOR_NAME`, `GIT_AUTHOR_EMAIL`,
  `GIT_COMMITTER_NAME`, `GIT_COMMITTER_EMAIL` (user, 2026-12-01) – they win over the container's own git config. If
  they are missing in a cloud session, ask before committing instead of guessing an identity.
- No chat session links in commit messages, PR texts or PR comments (user, 2026-12-15): leave out `Claude-Session:`
  lines and `https://claude.ai/code/session_…` URLs, even when a tool or the environment suggests them. A
  `Co-Authored-By:` trailer is fine.
- Branch names say what the change is: `feat/…`, `fix/…`, `docs/…`, `ci/…` with a short topic
  (`feat/activity-log-calls`) – not a generated session name.
  Cloud sessions: push to a `fix/…` / `feat/…` branch instead of the generated `claude/…` branch – this is the
  user's standing permission (user, 2026-12-20).
- Older states: dated copies in `../_OLD/MoleCP_<YYYYMMDD-HHMM>/` (older ones may carry a former folder name) – never
  edit them, and exclude them from searches (`grep -r` in `..` finds old code).
