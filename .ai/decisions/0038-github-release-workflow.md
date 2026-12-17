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

**Addendum 2026-12-16 (notes since the previous version, never GitHub's generated notes):** the notes are every
`### Build` section of `CHANGELOG.md` since the previous version – from the newest section down to the one whose
`- **Version x.y.z**` line names an older version (that one belongs to the previous release). 0.16.0 spans five builds;
with only the newest section the release page and the app's What's new window (ADR 0057, which reads the release
notes) missed four of them. Releases 0.11.0–0.15.0 were created by hand on GitHub with "Generate release notes"
("What's Changed … by @…", "Full Changelog") – the workflow then only uploaded the files. It now writes the changelog
notes into an existing release too, so a release created by hand (or a re-run) ends with the changelog notes. Create
releases by pushing the tag, not in the web form. The app reads up to 64 KB of notes per release
(`update::NOTES_MAX_BYTES`, was 16 KB – 0.16.0's notes are 16.8 KB).

**Addendum 2026-12-17 (Linux AppImage installer):** the release carries `install-linux.sh` (from
`packaging/install-linux.sh`, copied in by the release job, listed in `SHA256SUMS`). Installing the AppImage by hand
– download, `~/Applications`, rename without version, `chmod +x`, start once for the start menu entry – was too much
for normal users on Arch / CachyOS (user, translated: "installing AppImages on Arch is a bit complicated for normal
users"). `curl -fsSL …/releases/latest/download/install-linux.sh | bash` does those steps for the user, without root:
it picks this processor's AppImage from the newest release's `SHA256SUMS`, checks the checksum and the AppImage
header, replaces `~/Applications/MoleCP.AppImage` by a rename (a running app keeps its file and is never stopped –
tunnels), names the FUSE package when `fusermount3` / `fusermount` is missing and starts the app once. Run again it
updates; given a downloaded file it installs that one (checked against a `SHA256SUMS` next to it). The app itself
still never downloads or installs (ADR 0057). The AppImage runtime Tauri bundles is static – `fuse2` / libfuse2 is not
needed (checked on the 0.16.0 AppImage), only the `fusermount` tool of `fuse3`.
Rejected for now: an AUR package (`molecp-bin`) – the Arch-native way with updates through `yay` / `paru`, but it
needs an AUR account and a maintained PKGBUILD per release (backlog); a pacman package in the release (a fourth
Linux format for `build.sh` and the update check).
