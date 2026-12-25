## What and why

## Checks
- [ ] `tests/regression.sh` passes
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --locked` (in `rust/`)
- [ ] `npm run build` and `npm test` in `rust/ui` (vue-tsc strict, Playwright)
- [ ] User-visible change: `CHANGELOG.md` (+ `docs/guide/` if the UI changed)
- [ ] Not testable here (security key, PIN, network switch, Linux desktop variant …):

No secrets, real host names or company names in code, tests, fixtures or screenshots (`.ai/rules/50-user-files-and-release.md`).
