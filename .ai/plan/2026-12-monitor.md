# Monitor – scheduled checks of web pages (ADR 0058)
Status: done (2026-12-08)

## Goal
"An Uptime Robot inside the app" (user, translated): call status and HTML pages on an interval – directly or
through a module tunnel – raise notice / warning / failure / blocker by rules, notify per check, share checks as
their own YAML (never secrets), and let AI assistants ask about them ("which servers have certificate problems?").
Optional, off by default, feels like an integrated plugin. Mockup agreed in the chat on 2026-12-08.

## Decisions
- Built in, not a plugin system (ADR 0058 context). Own file `monitors.yaml` (data folder), own pure module
  `molecp_core::monitor` (model, YAML, rules, visible HTML text, certificate dates, export / import review) and runner
  `molecp_data::monitor` (scheduler thread, curl, notifications through a hook, secrets through `SecretAccess`,
  dependencies through `TunnelInfo`).
- Login kinds: none, bearer token, user + password (basic), OAuth **client credentials** (token URL, client id,
  scope; client secret in the secret store). OAuth with a browser login (authorization code) makes no sense for a
  background check of an HTML page – there is no user to log in every hour.
- Secrets: accounts `monitor <check id>` in `secrets.bin`; read without a prompt (a background check never unlocks)
  – locked secrets show "Locked", not a failure.
- Rule conditions in the first version: unreachable, text contains (any), text missing (one of them), HTTP status
  (`5xx`, `404`, `400-499`), slower than, redirected elsewhere, certificate expires in < N days, page changed.
  Regex left out (no regex crate; the backlog keeps it).
- Dependency stored as connection UUID + module name + the label at save time; import rebinds by label when the
  UUID is unknown. `{port}` in the URL = the module's local port.
- Notifications: a level is confirmed after `after` checks in a row (OK at once); only a confirmed change notifies;
  mute 1 h / 4 h / until tomorrow (memory only). Tag `monitor-<id>`, a click opens the Monitor tab.
- MCP: `monitor_status` (search with `|`, problems only) and `monitor_page` (last visible text, content mode
  only, offset/length) through the control socket like the file tools; listed only while MCP, Monitor and
  "Monitor tools" are on. Page text is wrapped as untrusted data.
- Tabs: Connect ⌘1, Data ⌘2, Monitor ⌘3 (when on), Activity next number.

## Steps
- [x] `core/src/monitor.rs`: model, parse / render, problems, evaluation, visible text, cert date parser, export,
  import review + merge; self-test cases; `molecp-cli --render-monitors`; fixture + regression round trip
- [x] `data/src/monitor.rs`: store (0600, atomic), scheduler (≤ 4 parallel, jitter), curl run (config on stdin,
  body capped, write-out on stderr), OAuth token cache, states + history, notify / change hooks, MCP tool answers
- [x] settings `monitorEnabled` (off), `monitorMcp` (on); control ops `monitorTools` / `monitor`; stdio dispatch;
  MCP log kind; Requirements (curl); Reset title
- [x] app: `commands/servers/monitor.rs` (state, save, delete, toggles, check now, mute, page text, dependencies, test,
  export / import with file dialogs), event `monitor`, notifier, AppCore wiring
- [x] UI: Monitor tab, check editor (searchable dependency picker `SearchSelect`), import review, export, page text,
  General + MCP settings, setup wizard step, panel line, mocks
- [x] Docs: guide section, CHANGELOG, `00-project.md` rows + files, ADR 0058 accepted, backlog
- [x] Checks (fmt, clippy, tests, vue-tsc, regression), Linux build + install

## Verification
Unit + self-test cases for rules, YAML round trip, import review; curl run against a local HTTP server in the test (`fetches_through_curl`)
page (status, text, redirect); certificate parsing against a real https page; UI against the mocks; the installed
AppImage (tab, settings, a check of a public page).

## Open points
- Tray icon colors per level (today: panel line only).
- Uptime history over days (day files like ADR 0040).
