# 0057 Update check: suggest a newer release with a direct link, never install; macOS ships as a disk image
**Status:** accepted (2026-12-08) – extends 0038 (release files), 0034 (curl as the HTTP transport).

**Context:** Colleagues did not notice new versions, and the release page lists seven files – it is not obvious
which one fits ("which version do I need?", user, translated). A self-updater (`tauri-plugin-updater`) was
considered and dropped for now (user, 2026-12-08): a new HTTP/TLS stack in the binary (ADR 0001), a signing key to
guard, macOS builds are ad-hoc signed (every new build is a "different" app for the Keychain), `.deb` needs root,
and a restart drops tunnels and mounts.

**Decision:**
- The app asks `api.github.com/repos/MoleCP/MoleCP/releases` over the system `curl` (`molecp_data::remote::send`,
  request on stdin, no proxy, no login) 30 s after launch and then once a day (wall clock; a failed check retries
  after an hour). Settings → General → Updates: "Check for new versions" (`updateCheck`, **default on**, user
  2026-12-08) and "Check Now" (works with the setting off – the user asked).
- Only **regular** releases count: drafts, pre-releases and tags with a suffix (`v0.13.0-beta.2`) are never offered
  (user, 2026-12-08). Newer = higher semver than this build's package version; a further build of the same version
  is not offered.
- The file for this computer is chosen in `molecp_core::update` (pure, self-test cases): macOS → the universal disk
  image, Linux → AppImage when `$APPIMAGE` is set, else `.deb`, by architecture. The answer is untrusted: a download
  link is used only when it equals `https://github.com/MoleCP/MoleCP/releases/download/<tag>/<expected name>`; the
  release page is always built from the tag. The URLs stay in Rust – the web view asks to open "download" or
  "release" (`open_update`), it never hands a URL back.
- It only suggests: Settings → General shows "Version x is available – Download for macOS · Release Notes" plus a
  one-line install hint, the panel header a small "Update x" link. The browser downloads; the app never downloads,
  replaces or restarts itself. No window opens for it (rule 00).
- macOS releases are a **disk image** (`MoleCP_<version>_macos_universal.dmg`, local builds `release/MoleCP.dmg`)
  instead of a ZIP: `hdiutil create` (UDZO, HFS+) from the signed app plus an `Applications` link. Not Tauri's DMG
  bundler – it scripts the Finder with AppleScript, which hangs on headless CI runners. No ZIP any more (one file,
  no choice).
- The release notes start with a table "which file do I need".
- curl is listed in Settings → Requirements while the check is on (or a remote MCP server is active).

**Consequences:**
- The asset names are a contract between `release.yml`, Tauri's Linux bundle names and `Package::file_name` – rename
  them together.
- GitHub sees the user's IP address once a day; the request carries the user agent `MoleCP` and nothing about the
  user, system or version. The unauthenticated API allows 60 requests per hour and address – far above one a day.
- Gatekeeper is unchanged by the disk image: the app is still not notarized (quarantine removal / Open Anyway).
- No state on disk (the result lives in memory) – nothing for Reset to remove.

**Rejected:** `tauri-plugin-updater` (see context); a self-installing AppImage updater with `ssh-keygen -Y` signatures
(postponed, backlog); `releases/latest` (404 while only pre-releases exist); comparing build times (the published
time is always later than the build's own).
