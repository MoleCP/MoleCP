# 0038 Releases are built by GitHub Actions as a draft, with the same build script
**Status:** accepted (2026-11-28) – extends 0028.

**Context:** Release packages were built on the developer's Mac (`rust/build.sh`) and sent by hand. With the
repository on GitHub (`MoleCP/MoleCP`) colleagues and other users should download them from GitHub Releases. There is
no Apple Developer ID yet, so the macOS app cannot be notarized.

**Decision:**
- `.github/workflows/release.yml` runs on a pushed tag `v<version>` or `v<version>-<suffix>` (the version must match
  `rust/Cargo.toml`, `tauri.conf.json`, `ui/package.json`; a suffix marks a pre-release – the package version only
  changes when the user asks, further builds of one version get a suffix like `-beta.2`). Run by hand it only builds
  (workflow artifacts, 7 days).
- Every platform job calls `rust/build.sh` (`--macos`, `--linux` with `MOLECP_LINUX_PLATFORM`) – no second build
  recipe in YAML. One build time for all jobs (`MOLECP_BUILD_TIME`, UTC like every build).
- Linux arm64 builds on GitHub's native arm64 runner, not emulated (free for public repositories).
- The workflow creates a **draft** release (packages, guide PDF, `SHA256SUMS`, notes = newest `### Build` section of
  `CHANGELOG.md` + install notes). Publishing stays a manual click on GitHub.
- macOS stays ad-hoc signed with hardened runtime (as local builds); no signing secrets in the repository.

**Consequences:**
- Before tagging: `CHANGELOG.md` section final (no "not yet released"), guide PDF rendered and committed – the
  workflow takes both from the tagged commit.
- The release's macOS ZIP is named `MoleCP_<version>_macos_universal.zip` (local builds keep `MoleCP.zip`).
- Notarization later: Developer ID certificate + App Store Connect API key as repository secrets, a signing step in
  the macOS job (`APPLE_SIGNING_IDENTITY`, `notarytool`) – a new ADR then.

**Rejected:** building with plain cargo/tauri steps in the workflow (a second recipe that drifts from `build.sh`);
publishing automatically (a wrong tag would ship at once); QEMU-emulated arm64 (≈5× slower).

**Addendum 2026-12-08 (ADR 0057):** macOS ships as a disk image `MoleCP_<version>_macos_universal.dmg` (local builds
`release/MoleCP.dmg`), no ZIP any more. The release notes start with a "which file do I need" table; the app's update
check links the file for the user's computer by its exact name.

**Addendum 2026-12-13:** the user guide is Markdown (`docs/guide/user-guide.md`, screenshots in `docs/guide/img`),
no PDF any more – GitHub renders it, nothing has to be rendered or committed before a tag, and the release has no
guide file. The release notes link the guide at the tagged commit. (User, translated: "we can probably drop the PDF
guide. A Markdown file is enough.")
