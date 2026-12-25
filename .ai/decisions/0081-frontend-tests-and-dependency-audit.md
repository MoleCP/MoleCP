# 0081 Frontend tests with Playwright, scheduled dependency audit
**Status:** accepted (2026-12-24). Adds a development dependency under ADR 0001.

**Context:** The web view had only the type check: no test noticed a page that no longer opens, a broken search order or
a restore that drops unsaved edits. Known holes in the dependencies were looked up by hand before releases. The user
chose both from a list of proposals (2026-12-24) that named the new development dependency.

**Decision:**
- **One tool, `@playwright/test`** (exact version), for both kinds: `tests/unit` runs pure `src/lib` modules without a
  browser, `tests/ui` opens the UI against the mocks in Chromium. No second test runner (Vitest) and no DOM imitation.
  It is a development dependency: nothing of it reaches the bundle or the app.
- **Every page and window opens** in light and dark; the list is typed by `MainPage` / `SettingsTab`, so a new page
  without a test does not compile. Every UI test also fails on an uncaught error, a console error, a Vue warning or a request
  that leaves the computer. The tests run a build of their own (development mode, for the Vue warnings), so they work beside
  `npm run dev`.
- **No retries, no fixed waits, no screenshot comparison** – a flaky test is fixed, not repeated.
- The tests are a step of the CI's Linux job, which is a required check already.
- **`audit.yml`:** `cargo audit` and `npm audit` every Monday and when a lock file changes. It fails on vulnerabilities, not
  on unmaintained crates (first run: none / five unmaintained and one unsound, all without a simple fix, most through Tauri
  and zbus). Not a required check.

**Limits:** The mocks are written by hand: the tests say nothing about the Rust commands behind them, and Chromium is
not the app's web view (WebKit, WebView2). The real app is still checked by hand.
