# Plans

One file per larger change: `YYYY-MM-<topic>.md`. Write it before implementing (or afterwards as a record),
keep it short and update the status while working.

Template:

```markdown
# <Title>
Status: planned | in progress | done
## Goal
What the user wants, in one or two sentences (quote the request if useful).
## Decisions
Options considered and why the chosen one (link rules in ../rules if a decision became a rule).
## Steps
- [ ] concrete, verifiable steps (files touched)
## Verification
How it is checked (CLI round trip, ssh -G, screenshot, what the user has to test).
## Open points
```

Files:
- `2026-10-molecp.md` – retrospective plan of the first builds (Alpha, 2026-10-07 … 2026-10-20).
- `2026-11-sftp-browser.md`, `2026-11-data-browser.md` – SFTP file browser, Data tab.
- `2026-11-linux.md` – Linux support with (almost) the same feature set, Windows prepared (ADR 0028).
- `2026-11-connections.md` – Servers tab → Connections with modules, team/personal sharing, remote MCP gateway (planned).
- `2026-11-reset.md` – Reset: Clear Cache / Clear Cache & Config (all app files, secrets and foreign entries; done, ADR 0039).
- `2026-11-windows.md` – first Windows analysis (superseded by `2026-12-windows.md`).
- `2026-11-secret-vault.md` – encrypted secrets file with a master key in the OS store (ADR 0043; the password manager source was removed again 2026-11-30).
- `2026-11-mcp-log.md` – MCP activity log with live list and data flow view (opt-in, retention; done, ADR 0040).
- `2026-12-terminal-no-shell.md` – terminal on a login without a shell (nologin): check before opening, window stays open on failure (done).
- `2026-12-setup-wizards.md` – first-start setup wizard, per-type connection wizard, ssh config import, AI clients in one place, consent before reading the user's setup (planned; mockup `mockups/setup-wizards.html`).
- `2026-12-connection-map.md` – graphical map of server chains (this computer → jump hosts → servers → targets) with live status and dependency highlight in the Connect tab (done in code 2026-12-07; mockup `mockups/connection-map.html`).
- `2026-12-monitor.md` – Monitor: scheduled checks of web pages, rules → notice/warning/failure/blocker, export/import, MCP tools (done, ADR 0058).
- `2026-12-unlock-password.md` – optional unlock password as a second key slot of the secrets file: Keychain only / Keychain or password / password only, also in the setup wizard (done 2026-12-09, ADR 0059; mockup `mockups/unlock-password.html`).
- `2026-12-api-modules.md` – API modules: REST APIs from an OpenAPI / Swagger description (upload or URL) as MCP tools, many login kinds, read by default, excluded operations invisible to the AI (done in code 2026-12-10, ADR 0060; mockup `mockups/api-modules.html`).
- `2026-12-update-notice.md` – small "What's new" window with the release notes, shown once per version without focus at app start, switch-off checkbox, "Download Update" button (done in code 2026-12-10; extends ADR 0057, exception to rule 00; mockup `mockups/update-notice.html`).
- `2026-12-sidebar-navigation.md` – main window with a sidebar (Work · AI Assistants · Setup), command palette ⌘K, connections edited in the window, Settings with four tabs for app behavior (ADR 0061; mockup: design canvas "MoleCP – 3 menu proposals", proposal 2).
- `2026-12-log-modules.md` – log modules: any server log in generic formats with presets, evaluated on the server (jq, fallback POSIX tools / SFTP), complete evaluations, structure in the Data Catalog, MCP tools and a Data tab source (in progress, ADR 0062; mockup `mockups/log-modules.html`).
- `2026-12-module-teams.md` – teams per module: a module can be assigned to some of its connection's teams; team export and import filter and keep modules per team (done in code 2026-12-13, ADR 0063; mockup `mockups/module-teams.html`).
- `2026-12-ai-config-changes.md` – AI assistants propose changes to connections, Monitor checks and glossary terms over MCP; MoleCP checks each proposal like an import and asks in a dialog with the differences (add / extend / change), opt-in per area (implemented 2026-12-14, ADR 0065; mockup `mockups/ai-config-changes.html`).
- `2026-12-windows.md` – Windows version: Win32-OpenSSH with Direct logins, named-pipe askpass, Credential Manager master key, tray like Linux, Windows 10 22H2 and later, mounts later, ClickHouse over HTTP + own Redis client, NSIS cross-build (planned).
- `2026-12-client-certificates.md` – client certificates for MCP / API modules without converting: `.p12` / `.pfx` files, macOS Keychain identities, Windows certificate store; PKCS#12 rewritten per call, PEM passed through; Monitor checks get the same logins as API modules (built 2026-12-19, ADR 0070; mockup `mockups/client-certificates.html`).
- `2026-12-ai-connect-requests.md` – connection requests of AI assistants collected in one dialog with a switch per connection, block for AI, three modes for how often assistants ask (once / every task / every task, then disconnect) (implemented 2026-12-23, ADR 0076; mockup `mockups/ai-connect-requests.html`).
- `2026-12-data-tabs.md` – Data page with tabs: several connections in one window, side by side, MCP tools in the sidebar, recent arguments (ADR 0075; mockup: design canvas "MoleCP – Data tabs").
- `2026-12-team-matrix.md` – team matrix over all connections and in the wizard, a plain team list in the module editor; modules without a team yet; rename a team (done in code 2026-12-24, ADR 0078).
- `2026-12-ai-data-rules.md` – tables, columns and API fields excluded for AI assistants, checked before every statement; new columns wait for a review when an excluded one has disappeared (done in code 2026-12-26, ADR 0083; mockup `mockups/ai-data-rules.html`).
- `2026-12-elasticsearch.md` – Elasticsearch 8 as a database engine with data rules, Docker test server (done in code 2026-12-27, ADR 0085).
- `2026-12-merge-connections.md` – hint for connections to a server that already has one, merging two connections (done in code 2026-12-29, ADR 0086; mockup `mockups/merge-connections.html`).
- `2026-12-activity-page.md` – Activity page: quick filters, calls by task, actions on a call, overview of a day, undo of applied AI changes (done in code 2026-12-29, ADR 0087; mockup `mockups/activity-page.html`).
- `backlog.md` – ideas and known gaps not implemented yet.
