# MoleCP – instructions for AI coding agents

This file is for AI tools that read `AGENTS.md` (Codex, Grok Build (Cursor), Copilot, …). Claude Code reads `CLAUDE.md`,
which imports the same files.

Before working on this repository, read these files – they are the project rules:

1. `.ai/rules/00-project.md` – what the app is, layout, communication (everything in the repo English)
2. `.ai/rules/10-workflow.md` – build, verify (CLI mode, ssh -G, background screenshots), deliver
3. `.ai/rules/15-coding.md` – language-independent coding rules: untrusted input, secrets, pure core, style, scripts
4. `.ai/rules/25-rust.md` – Rust + Tauri for macOS + Linux (ADR 0001, 0028): crate layout, platform traits, Secret Service,
   tray, no built-in SSH library, Windows kept addable, lessons from the field
5. `.ai/rules/30-ssh-security-keys.md` – Homebrew OpenSSH, askpass, **PIN safety rules**, Keychain, network changes,
   read-only SQL
6. `.ai/rules/40-connections.md` – connections.yaml format, sharing, untrusted input
7. `.ai/rules/50-user-files-and-release.md` – user files (symlinks!), privacy, release/Gatekeeper

Further context:
- `.ai/troubleshooting.md` – known error messages, causes and fixes
- `testenv/` – Docker test servers with dummy data and `dev-connections.yaml` (see `testenv/README.md`)
- `.ai/decisions/` – why things are built the way they are (read before changing a decided topic)
- `.ai/prompts/` – reusable task descriptions (release, analyze log, …)
- `.ai/plan/` – plans (template, history, backlog)
- `CLAUDE.local.md` – personal preferences and machine-specific steps, not in git (may be missing)
- `CHANGELOG.md` – user-facing changes (Alpha / Beta, one section per build); add an entry for every release
- `docs/guide/user-guide.md` – English user guide (Markdown + mock-UI screenshots in `docs/guide/img`); update it
  with user-visible changes.

Golden rules (short version):
- Build with `rust/cargo` / `rust/build.sh`; run `tests/regression.sh`, `cargo fmt --check`, clippy `-D warnings`,
  `cargo test`, `npm run build` and `npm test` (rust/ui) before claiming done.
- Verify before claiming done; say clearly what could not be tested (key, PIN, network switch).
- Never send a security-key PIN automatically more than once if it may be wrong; no time-based heuristics;
  `invalid format` is a key error, not a wrong PIN (ADR 0014).
- Never activate/focus the app during tests (`open -g`); never replace a symlinked `~/.ssh/config`.
- Never start the app's askpass/control server on the real socket paths from a test process and never run an unchecked build (`build && run`) –
  a second instance takes over the running app's sockets.
- Connections files, remote file names, server output and remote MCP answers are untrusted input; secrets never in argv or logs.
- SQL from the Data tab / MCP is read-only: read-only transaction + `ReadOnlySQL`, the check is always the last step.
- No new dependencies, tools or languages without the user's OK and an ADR (`25-rust.md` → Dependencies).
- Menu bar panel: test it at its real size, check CPU after UI changes (endless update loops happened).
