# Update notice with "What's new"
Status: done in code 2026-12-10 (ADR 0057 addendum; mockup `mockups/update-notice.html`) – real-app checks open, see Verification

## Goal
"Is there also a small popup saying an update is available, with the changelog?" – and, on the question of when:
"Would a popup at app start or after unlocking the computer be possible? Inputs are surely not covered then"
(user, 2026-12-10, translated). Today an update shows only in Settings → General → Updates and as the "Update x" link
in the panel header (ADR 0057); the changes are only on the GitHub release page.

## Decisions
- **A small What's new window that opens on its own – without focus.** This is a deliberate exception to "the
  window should rarely appear on its own" (rule 00, ADR 0057), chosen by the user 2026-12-10. The risk that rule
  guards against is stolen keystrokes, not the window itself: the window is created **unfocused** (Tauri
  `focused(false)`), the app is not activated and the Dock policy does not switch to regular for it – typing goes on
  in the app the user is in; the window just lies on top until it is closed or used.
- **When: at app start only** (user, 2026-12-10: "app start is enough – not tied to unlocking"). Never at the moment
  a check finds the version: a found version is *pending* and the window shows at the next app start, a few seconds
  after launch. The app has no lock/unlock watcher today, and none is added for this. A machine that is never
  restarted still sees the update in the panel and Settings.
- **Once per version, persisted**: `updateShown` (version whose window was shown) in `settings.json`. Nothing is
  pending across runs: the window opens after the **first successful automatic check of a run** (launch + 30 s) – a
  version found later in the run waits for the next start, where that first check finds it again. The app starts at every login – an in-memory flag would show it every
  morning. A newer version shows again. Reset removes both with the settings file.
- **Switching it off**: the window itself has a checkbox **"Don't show update notices in a popup"** (user's wish,
  2026-12-10, translated; applies immediately like every setting – no OK needed). The same setting is in Settings →
  General → Updates as "Show new versions in a popup" (`updatePopup`, default on, disabled while "Check for new
  versions" is off) – the place to switch it back on. The panel link and the Settings row stay either way. "Check
  Now" never opens the window by itself – the result shows in the row, with a "What's new" link.
- **The window** (`#/update`, small fixed size like the dialogs, ≈ 460 × 540, not resizable, on the current Space):
  header "MoleCP 0.15.0 is available – you have 0.14.0", the release notes of **every release newer than this build**
  (newest first – someone who skipped two versions sees both), the install hint, then the checkbox and the buttons
  **Release Notes** (link to the GitHub page), **Close** and the primary **Download Update** (user, 2026-12-10;
  the existing `open_update("download")` – the browser downloads the file for this computer, tooltip names it; a
  release without such a file shows **Open Release Page** instead). No Return/Escape on the buttons (the user may
  still be typing elsewhere; dialog rule). Also opened by the user from the panel's "Update x" link and the
  "What's new" link in Settings – then with focus as usual.
- **Release notes are untrusted input**:
  - Read from the API's `body` field in `parse_releases`, capped (≤ 16 KB per release, ≤ 5 releases; longer text is
    cut with "… more on the release page").
  - Only the part before `## Install` is shown (the workflow appends the install table and steps; the app already
    knows the right file and hint).
  - Turned into **plain blocks in Rust** (`molecp_core::update`, pure, self-test cases): headings (`#…`), bullet
    items (`- `, nested by indent), paragraphs; inline only **bold** and `code` spans. Everything else stays literal
    text – no HTML, images or tables. Links are shown as text, never clickable (the release page button is the one
    link, built from the tag as today). Control characters dropped.
  - The web view renders the blocks with text interpolation only – no `v-html`, no markdown library (ADR 0001).
- Nothing new reaches GitHub: the notes come with the daily request that already happens.

Rejected: a system notification as the notice (macOS notifications through `osascript` cannot be clicked, and the
user wants the changes visible); a focused popup (steals keystrokes – the reason for rule 00); showing the window
the moment the check finds a version (any time of day – it interrupts work); showing it after the computer was
unlocked (needs a new lock/unlock watcher per OS – the user finds app start enough, 2026-12-10); a banner in the main window (usually closed); bundling CHANGELOG.md (an old
build cannot know the new version's changes); a markdown library in the web view.

## Steps
- [x] `molecp_core::update`: `Release.notes`, notes → `Vec<NoteBlock>` (cut at `## Install`, caps, inline spans),
      `Offer.notes` = releases newer than `current`, newest first; self-test cases (`## Install` cut, HTML stays
      text, `[x](javascript:…)` stays text, long text cut, control characters).
- [x] `molecp_data::app_update`: read `body` / `published_at`; `Available.notes`; `set_on_found` hook after the first
      successful automatic check of a run.
- [x] `molecp-engine` settings: `updatePopup` (default on), `updateShown`.
- [x] `molecp-app`: at start with a pending version and `updatePopup` on → create window `update`
      unfocused without activating the app (macOS: check that the activation policy stays accessory); commands
      `open_update_window` (focused, user action); the window's capabilities (`update_state`, `open_update`, close).
- [x] UI: `views/UpdateView.vue` (blocks → headings / lists / spans, the "Don't show …" checkbox), panel link and
      Settings "What's new" open it, the new Settings toggle; `lib/api.ts` types; mock with two releases of notes.
- [x] Docs: ADR 0057 addendum (notice window without focus, the rule 00 exception, release notes as untrusted
      text), rule 00 (name the exception next to the setup wizard), CHANGELOG, user guide (Updates section text),
      `00-project.md` (settings keys).
- [ ] User guide screenshot of the window (needs `docs/guide/shots.mjs` + Chrome) and the PDF render – with the next
      release build.
- [ ] Real-app check that the window takes no focus (macOS + KDE/GNOME) – see Verification.

## Verification
- `--self-test` / unit tests for the notes parser (the untrusted cases above); `tests/regression.sh`.
- Mock UI: the window with two releases, panel link, Settings row – screenshots light and dark.
- Real app with a `// TEMP-TEST` env var that feeds a local release JSON (removed afterwards):
  - macOS: type in another app while the app starts and the window appears – keystrokes stay there; `lsappinfo`
    shows the frontmost app unchanged and MoleCP still UIElement; a second start → no window for that version; the
    checkbox → no window for the next version either, Settings shows the toggle off.
  - Linux: KDE (Wayland + X11) and GNOME – no focus taken (GNOME may only show "is ready").
- What the user has to try: a real login with "Open at login" on the Mac, a colleague's Linux desktop.

## Open points
- Panel "Update x" link: kept as the one-click download (quick actions over overviews, rule 00); Settings has the
  "What's new" link. Change if the user prefers the window there.
- **Skip this version**? Proposal: no – the window shows only once per version anyway, the checkbox switches it off
  completely, and skipping would hide security fixes from the panel.
