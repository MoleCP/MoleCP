# Terminal on a login without a shell
Status: done (2026-12-02)

## Goal
User (2026-12-02, translated): "Should MoleCP show a hint when a terminal session ends right away?" – a login whose
shell is `/sbin/nologin` / `/bin/false` (or `ForceCommand`, `command=` in `authorized_keys`) logs in fine, the master
is up and the row shows the terminal as connected, but the window shows only `This account is currently not
available.` and ends – or closes at once (most Linux terminals), so nothing is seen at all. MoleCP itself says
nothing and keeps the master open.

## Decisions
- **What happens today** (`engine/src/sessions.rs` `open_terminal`): master `ssh -N` (no shell → succeeds), then
  the script `clear; exec ssh … <alias>` (mux client) in the terminal app. The app never sees the window's output or
  exit status; `session-<alias>.log` holds only the successful login.
- **A – check before opening the window (chosen, ControlMaster only):** after the master is ready run
  `ssh -T -o ClearAllForwardings=yes <alias> -- exit 0` as a mux client (no new login, no touch). Exit 0 → open the
  terminal as today. Exit 255 → ssh error (existing failed-terminal path). Any other exit status → the server runs no
  shell for this login: no window, the row shows "The server allows no shell for this login" + the server's first
  output line (untrusted: one line, control characters dropped, length capped), the terminal is not marked
  (`terminals`), so `session_release` ends the master when nothing else uses it. Decision on facts (exit status of
  the remote command), no time heuristic (`15-coding.md`).
  - Precedent: Test Login already runs `exit` on the server the same way.
  - Cost: one round trip over the existing master before the window opens.
  - `SessionStrategy::Direct` (Windows later): skipped – it would be a second login (second touch); B covers it.
- **B – keep the window open on failure (chosen, all strategies):** the script drops `exec` and, when ssh ends with a
  status ≠ 0, prints a MoleCP line ("Session ended with exit status N – press Return to close") and waits for
  Return. Without it the server's message is invisible on terminals that close the window when the script ends.
  A normal session whose last command failed also ends ≠ 0 – then only one extra Return; acceptable.
- **C – Test Login note (chosen):** the `exit` run already has the exit status. Authenticated + status ≠ 0/255 →
  extra step "Login works, but the server allows no shell – remove the terminal module" (not a failure of the login).
- Rejected: parsing the nologin text (localized, varies per system, server output is untrusted); probing at every
  connect (costs a round trip for connections nobody opens a terminal on).
- Classification is pure logic → `molecp-ssh` (`ssh_output`, e.g. `RemoteShell::{Ok, Refused{message}, SshError}`
  from exit status + output) with self-test cases. Not safety logic – no ADR needed; record the decision in
  `.ai/troubleshooting.md` and here.

## Steps
- [x] `ssh/src/ssh_output.rs`: classify the shell check (exit status + output → enum, server line sanitized);
      cases in `ssh/src/self_test.rs` + unit tests.
- [x] `engine/src/sessions.rs` `open_terminal`: shell check over the master (ControlMaster only), on refusal
      `SessionStatus::Failed { message, hint }` / `failed_terminals`, no window, terminal not marked.
- [x] `platform/src/terminal.rs` `script_body` / `open_terminal` command: no `exec`, exit-status line + wait for
      Return; update the `script_body_and_file` test.
- [x] `engine/src/login_test.rs`: extra step for "authenticated, no shell".
- [x] UI: the Connect row shows "Terminal: <message – hint>" through the existing failed-terminal path (no new command,
      mocks unchanged).
- [x] `testenv`: container `ssh-nologin` (shell `/usr/sbin/nologin`, forwards allowed, `internal-sftp`) +
      connection `dev-nologin` with terminal, files, forward modules; check in `check_all`; README row.
- [x] Docs: `.ai/troubleshooting.md` entry ("This account is currently not available" / terminal closes at once),
      `CHANGELOG.md`, user guide (terminal section), this plan's status.

## Verification
- `tests/regression.sh`, fmt, clippy, `cargo test --locked`, `npm run build`.
- testenv `dev-nologin`: terminal click → no window, message in the row, master ended; tunnel, file browser and
  Test Login still work (Test Login shows the no-shell note). `dev-sftp-only` (ForceCommand internal-sftp) behaves
  the same way or is documented if not (see open points). A normal key login still opens the terminal at once.
- Linux terminal (Konsole/GNOME Terminal) via `rust/docker/linux.sh` is not enough – needs a real desktop: the
  window stays open with the exit line (user/colleague test).

## Open points
- Resolved 2026-12-02: `ForceCommand internal-sftp` ends `exit 0` with status 1 ("This service allows sftp connections
  only.") – detected like nologin (engine e2e test `terminal_refused_without_shell` uses it; testenv `dev-web-nologin`
  the real `/sbin/nologin`). The `sftp-server` binary on a nologin login breaks SFTP as well (troubleshooting).
- `command="…"` in `authorized_keys` runs that command for the check too – same as Test Login; accepted.
- The panel (menu bar) shows no failed terminal message (unchanged, also before) – the Connect row does.
- Hint for team connections: removing the terminal module is the team admin's job; a local "hide module" device
  setting does not exist (backlog idea if colleagues ask).
