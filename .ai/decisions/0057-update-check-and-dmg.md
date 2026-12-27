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

## Addendum 2026-12-10: What's new window at app start
**Context:** "Is there also a small popup saying an update is available, with the changelog?" – and "app start is
enough, not tied to unlocking" (user, 2026-12-10, translated). A system notification was rejected: on macOS
(`osascript`) it cannot be clicked, and the user wants the changes visible.

**Decision:**
- After the **first successful automatic check of an app run** (launch + 30 s) that finds a newer version, a small
  What's new window (`#/update`, label `update`) opens – once per version (`updateShown` in `settings.json`; the app
  starts at every login). A version found later in the run, or by "Check Now", never opens it; the next start does.
- It is the second exception to "no window unasked" (rule 00): created **unfocused** (`focused(false)`), the app is
  not activated and gets no Dock icon (the window is left out of the titled windows like the dialogs) – the user's
  keystrokes stay where they are. No Return/Escape on its buttons.
- Content: the release notes of every regular release newer than this build (newest first, at most five), the install
  hint, "Don't show update notices in a popup" (setting `updatePopup`, default on; also in Settings → General →
  Updates), **Download Update** (the existing `open_update("download")`; "Open Release Page" when the release has no
  file for this computer), Release Notes, Close. Settings → General gets a "What's new" link that opens it with focus.
  The panel's "Update x" link stays a one-click download.
- Release notes are untrusted text: `molecp_core::update::note_blocks` keeps only the part before `## Install` (the
  part `release.yml` appends), caps it (16 KB, 200 blocks per release), drops control characters and turns it into
  headings / list items / paragraphs with bold and code spans; link targets are dropped, HTML stays text. The web view
  renders the blocks with text interpolation only (no `v-html`, no Markdown library – ADR 0001). Self-test cases
  "update notes: …".
- The window may call only `update_state`, `open_update`, `update_popup_get`, `update_popup_set` and `app_info`
  (`UPDATE_COMMANDS` in `main.rs`) – not `settings_patch`.

**Consequences:** the release notes now reach the app with the daily request (nothing more is sent). A machine that is
never restarted sees the update in the panel and Settings only, until the next start.

## Addendum 2026-12-11: quarantine command
The What's new window and Settings → General → Updates show, on macOS, the Terminal command that takes the new
version out of quarantine (`xattr -dr com.apple.quarantine <bundle>`, copy button + *Open Terminal*; user,
translated: "show the command to get the new version out of quarantine via the console"). The path is the bundle the
running app was started from (`update::app_bundle` of the executable), else `/Applications/MoleCP.app`; it is quoted
for the shell (`shell_word`) because the user pastes it. The app never runs the command itself – it only shows it.

## Addendum 2026-12-27: builds without the update check
**Context:** Companies that build MoleCP themselves do not want an updater to suggest a version they have not reviewed
(user, 2026-12-27, translated). The user setting is not enough: it is per person, on by default, and "Check Now" works
with it off.

**Decision:**
- `MOLECP_UPDATE_CHECK=off` at build time (`rust/build.sh`, every platform; also a plain `cargo build`) leaves the check
  out. Default `on`; any other value stops the build (`build.sh` and `crates/app/build.rs`) – a typo must not ship a
  build that still suggests the public releases.
- Enforced in Rust, not only in the UI: `AppUpdate` starts no worker and ignores requests, so nothing is sent to GitHub
  and no What's new window opens. The stored `updateCheck` setting is neither used nor changed.
- Settings → General → Updates shows one sentence instead of the switches (`UpdateView.offInBuild`), diagnostics name it,
  Requirements does not list curl for it.
- The release workflow does not set the variable: published releases keep the check.

**Consequences:** users of such a build do not hear about security fixes from the app – whoever builds it follows the
releases (README → Builds for your organization). It prevents the suggestion, not the installation of a public release.

**Rejected:** an own update source per build (user, 2026-12-27): too many kinds of hosting, and companies often
distribute software with their own tools anyway.
