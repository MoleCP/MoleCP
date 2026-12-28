# Contributing

Thanks for helping! MoleCP is a Rust + Tauri 2 desktop app (macOS, Linux) with a Vue 3 frontend.

## Where things are

- `rust/` – Cargo workspace (crates `molecp-*`), `rust/ui/` – frontend, `tests/` – regression suite (golden files),
  `testenv/` – Docker test servers with dummy data, `docs/guide/` – user guide.
- The project rules live in [`.ai/rules/`](.ai/rules/) (toolchain, coding rules, SSH / security-key pitfalls,
  verification) and the decisions in [`.ai/decisions/`](.ai/decisions/) (ADRs). Read the matching ADR before changing a
  decided topic; supersede it instead of rewriting it. `CLAUDE.md` / `AGENTS.md` point AI tools to the same files.

## Build and check

```bash
cd rust/ui && npm ci && npm run build && cd ../..      # frontend (the app embeds rust/ui/dist)
rust/cargo fmt --all --check
rust/cargo clippy --workspace --all-targets --locked -- -D warnings
rust/cargo test --workspace --locked
testenv/setup.sh --no-start && tests/regression.sh     # golden files, round trips, self-test
cd rust/ui && npm run dev                              # UI in the browser against mocks
```

`rust/cargo` is a thin wrapper (keg-only rustup on macOS, build folder outside the project). Release builds:
`rust/build.sh` (full build of every platform this machine can build), `rust/build.sh --macos` / `--linux` for one
platform; `MOLECP_UPDATE_CHECK=off` builds the app without the update check. Releases on GitHub: push a tag `v<version>` – `.github/workflows/release.yml` builds every platform with
`rust/build.sh` and creates a draft release (ADR 0038). End-to-end tests: `testenv/` (see its README).

## Pull requests

`main` changes only through pull requests: branch off `main`, push, open a PR (the template lists the checks). The CI
jobs `Linux (fmt, clippy, tests, regression)` and `Windows (clippy, tests)` must pass (`macOS (clippy, tests)` runs
only on `main`); the maintainer reviews and merges. Workflow runs of first-time contributors start after the maintainer's approval.

## Rules that matter most

- **Security first** – shared files, server output, MCP requests and remote file names are untrusted input; secrets
  never go to argv, logs or the frontend. The safety logic is fixed by its self-test cases: change it only on
  purpose, with an ADR and new cases.
- **No new dependencies** without an issue first (ADR 0001); no built-in SSH library – the app runs OpenSSH.
- **No company names, real host names or personal data** anywhere in the repo – fixtures use `example.com` / `.test`
  and fictional names (`.ai/rules/50-user-files-and-release.md`).
- Repository language is English. User-visible changes get a `CHANGELOG.md` entry.
- Say what you could not test (security key, PIN, network switch, Linux desktop variants).
