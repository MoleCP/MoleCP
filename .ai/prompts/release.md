# Build and share a new version

Build a new version of MoleCP:

1. Change the version only when I say so: the app shows the stage "Beta" (`RELEASE_STAGE` in
   `rust/crates/app/src/commands/mod.rs`) plus the build time; the package version (`0.12.0`) lives in
   `rust/Cargo.toml` (`workspace.package.version`), `rust/crates/app/tauri.conf.json` and `rust/ui/package.json`.
2. `CHANGELOG.md`: add or extend a section `### Build <date>` under `## Beta` – user-oriented, short, English.
3. Check first: `rust/cargo fmt --check`, `rust/cargo clippy --workspace --all-targets --locked -- -D warnings`,
   `rust/cargo test --locked`, `cd rust/ui && npm run build`, `tests/regression.sh`.
4. Docs: bring README and `docs/guide/user-guide.html` up to date; after UI changes take the screenshots in
   `docs/guide/img` again from the mock UI (`cd rust/ui && npm run dev`, test data only;
   `node docs/guide/shots.mjs docs/guide/img` takes all of them, dark mode; the README's animated Activity tab:
   `node docs/guide/activity-gif.mjs docs/guide/img/mcp-activity.gif`, needs ffmpeg), then
   `docs/guide/render.sh` → `docs/MoleCP-User-Guide.pdf` and a copy to `rust/release/`.
5. Build on the Mac: `rust/build.sh` – full build: macOS universal (`rust/dist/MoleCP.app` + `rust/release/MoleCP.zip`),
   Linux `.deb` + AppImage for amd64 and arm64, the guide PDF and `SHA256SUMS` in `rust/release/`. Check the
   "Skipped:" line at the end.
6. Check: `MOLECP_BIN="rust/dist/MoleCP.app/Contents/MacOS/molecp-cli" tests/regression.sh`,
   "Beta" + build time (Settings → Version), `codesign --verify --strict --deep`, `codesign -dv` shows
   `flags=0x10002(adhoc,runtime)`, `lipo -archs` (x86_64 arm64) for the app and the helpers, the ZIP contains no
   `servers.yaml` / `connections.yaml`, the app starts without a window (`lsappinfo` → UIElement), CPU low.
7. Install on my Mac only when I ask for it (quit the app, replace it, `open -g`).
8. GitHub release (only when I ask): `CHANGELOG.md` section final (drop "not yet released"), guide PDF committed,
   then tag `v<version>` (further builds of the same version: `v<version>-beta.<n>`, a pre-release) and push the
   tag. `.github/workflows/release.yml` builds macOS + Linux amd64/arm64 and creates a **draft** release (ADR 0038);
   check its files and notes, I publish it.
9. Summary: what is new, which files I have to send (`rust/release/MoleCP.zip` or the Linux packages,
   `MoleCP-User-Guide.pdf` + the team export `connections_team_<team>.yaml`), notes for users (Gatekeeper, import),
   what could not be tested.
