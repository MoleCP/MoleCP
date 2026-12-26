# Update the AI docs

Go through this session and update:
- `.ai/rules/*` – new rules, pitfalls, project conventions (in the matching file, briefly); personal preferences go to
  `CLAUDE.local.md`
- `.ai/decisions/` – new or changed decisions as a new file (mark old ones as superseded)
- `.ai/troubleshooting.md` – new error messages with cause and fix
- `.ai/plan/backlog.md` – new ideas / known limits; remove what is done
- `CHANGELOG.md` – user-relevant changes (English)
Then check that `CLAUDE.md` and `AGENTS.md` point to every file in `.ai/rules/` and that the layout table of the
Rust crates in `.ai/rules/00-project.md` contains every module under `rust/crates/*/src/` (one row per crate module;
the check command is there).
Everything written into the repo is English (`.ai/rules/00-project.md` → Communication).
