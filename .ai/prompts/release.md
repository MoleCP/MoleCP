# Build and share a new version

Build a new version of MoleCP:

1. Change the version only when I say so: the app shows the stage "Beta" (`RELEASE_STAGE` in
   `rust/crates/app/src/commands/mod.rs`) plus the build time; the package version (`0.12.0`) lives in
   `rust/Cargo.toml` (`workspace.package.version`), `rust/crates/app/tauri.conf.json` and `rust/ui/package.json`.
2. `CHANGELOG.md`: add or extend a section `### Build <date>` under `## Beta` – user-oriented, short, English.
   A new version gets one line at the top of the newest build section: `- **Version <x.y.z>**`, plus "– contains
   this build and the builds of <dates> below." when several builds came since the last release – no "(was …)":
   the previous version is the next such line further down (user, 2026-12-16).
3. Check first: `rust/cargo fmt --check`, `rust/cargo clippy --workspace --all-targets --locked -- -D warnings`,
   `rust/cargo test --locked`, `cd rust/ui && npm run build && npm test`, `tests/regression.sh`.
4. Docs: bring README and `docs/guide/user-guide.md` up to date; after UI changes take the screenshots in
   `docs/guide/img` again from the mock UI (`cd rust/ui && npm run dev`, test data only;
   `node docs/guide/shots.mjs docs/guide/img` takes all of them, dark mode; the README's animated Activity tab:
   `node docs/guide/activity-gif.mjs docs/guide/img/mcp-activity.gif`, needs ffmpeg).
5. Build on the Mac: `rust/build.sh` – full build: macOS universal (`rust/dist/MoleCP.app` + `rust/release/MoleCP.dmg`),
   Linux `.deb` + AppImage for amd64 and arm64 and `SHA256SUMS` in `rust/release/`. Check the
   "Skipped:" line at the end.
6. Check: `MOLECP_BIN="rust/dist/MoleCP.app/Contents/MacOS/molecp-cli" tests/regression.sh`,
   "Beta" + build time (Settings → Version), `codesign --verify --strict --deep`, `codesign -dv` shows
   `flags=0x10002(adhoc,runtime)`, `lipo -archs` (x86_64 arm64) for the app and the helpers, the DMG contains no
   `servers.yaml` / `connections.yaml`, the app starts without a window (`lsappinfo` → UIElement), CPU low.
7. Install the build only when I ask for it (`.ai/rules/10-workflow.md` → Build & install).
8. GitHub release (only when I ask): `CHANGELOG.md` section final (drop "not yet released"), user guide committed,
   then tag `v<version>` (further builds of the same version: `v<version>-beta.<n>`, a pre-release) and push the
   tag. `.github/workflows/release.yml` builds macOS + Linux amd64/arm64 and creates a **draft** release (ADR 0038)
   whose notes are the build sections since the previous version; check its files and notes, I publish it – without
   "Generate release notes" (no "What's Changed … by @…").
   - Cloud sessions can neither push a tag nor create or edit a release (HTTP 403, seen 2026-12-23): give the user the
     `git tag` / `git push` commands with the checked commit of `main`. That way the release starts as a draft.
   - GitHub's release form publishes at once (the tag is only created then), before the packages exist: tick "Set as a
     pre-release" first, and "Set as the latest release" once the files are there. Otherwise the update check offers a
     version without a download and `install-linux.sh` fails meanwhile (0.17.0).
   - The packages are uploaded only after every platform was built. A macOS job that found no runner is repeated by
     `runner-retry.yml`; that can delay the files.
9. Summary: what is new, which files I have to send (`rust/release/MoleCP.dmg` or the Linux packages,
   a link to the user guide + the team export `connections_team_<team>.yaml`), notes for users (Gatekeeper, import),
   what could not be tested.
