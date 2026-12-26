# MoleCP – AI instructions

Read and follow the project rules below before working on this repository. They contain what was learned while
building the app (toolchain, SSH/security-key pitfalls, verification workflow, file formats).

@.ai/rules/00-project.md
@.ai/rules/10-workflow.md
@.ai/rules/15-coding.md
@.ai/rules/25-rust.md
@.ai/rules/30-ssh-security-keys.md
@.ai/rules/40-connections.md
@.ai/rules/50-user-files-and-release.md

## Further context (read when relevant)
- `.ai/troubleshooting.md` – known error messages → cause → fix. Check it first when the user pastes a log.
- `testenv/` – Docker test servers (SSH, MySQL, PostgreSQL, SFTP, SCP, web app, MCP) with dummy data and `dev-connections.yaml`;
  see `testenv/README.md`. Use it instead of production servers for end-to-end tests.
- `.ai/decisions/` – why things are built the way they are (ADRs). Read the matching record before changing a
  decided topic; supersede instead of rewriting.
- `.ai/prompts/` – reusable tasks (release, analyze log, feature, update AI docs).
  If the user asks to run `.ai/prompts/<name>.md` (in any language), follow that file.
- `.ai/plan/` – plans: template (`README.md`), history (`2026-10-molecp.md`), ideas (`backlog.md` –
  check before proposing new features).
- `CHANGELOG.md` – user-facing changes (English); add an entry for every release.
- `docs/guide/user-guide.md` – English user guide (Markdown + mock-UI screenshots in `docs/guide/img`); update it
  with user-visible changes.
- `CLAUDE.local.md` – personal preferences and machine-specific steps, not in git (may be missing).
- `AGENTS.md` – the same pointers for other AI tools; keep both files in sync.

## Keeping this up to date
When you learn something non-obvious, write it down instead of only mentioning it in the chat:
pitfall / project convention → `.ai/rules/`, personal preference → `CLAUDE.local.md`, decision → `.ai/decisions/`, error message → `.ai/troubleshooting.md`,
idea / limitation → `.ai/plan/backlog.md`, user-visible change → `CHANGELOG.md`
(see `.ai/prompts/update-ai-docs.md`).
