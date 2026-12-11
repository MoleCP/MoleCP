# Main window with a sidebar, command palette ⌘K, slim Settings
Status: done (2026-12-11) – ADR 0061 (supersedes the window placement of ADR 0045)

## Goal
The user asked for proposals to rework the menu (translated: "where what is reachable is completely free – new
pages, merged pages, Settings pages into the main menu or back") and chose proposal 2 of three ("one window with a
sidebar") plus the command palette ⌘K of proposal 3 (user, 2026-12-11, translated: "Take proposal 2 with ⌘K … think
of Linux and the future Windows version too"). Mockup: the design canvas "MoleCP – 3 menu proposals" (claude.ai
artifact, private to the user).

Problems of the layout before (ADR 0045): everything about AI assistants was spread over three places (Data tab →
Glossary / Data Catalog, Activity tab, Settings → MCP with four sections); a connection was used in the main window
and edited in the Settings window; tabs appeared and disappeared with switches (Monitor, Activity, Mounts,
Databases), so shortcuts moved; Settings mixed app behavior, content (connections) and reviews (tools, API
operations).

## Decisions
- **Main window = sidebar + page** (`views/MainView.vue`, `components/nav/Sidebar.vue`). Three groups:
  - *Work*: Connect ⌘1, Data ⌘2, Monitor ⌘3 (while Monitor is on, as before).
  - *AI Assistants*: Activity ⌘4, Glossary, Data Catalog, Sources (Remote Servers | APIs | File Sources), Access
    (the former Settings → MCP → General). While MCP access is off only "Access" shows – the switch lives there.
  - *Setup*: Connections ⌘5, SSH Export, Requirements (orange warning while a needed tool is missing).
  - Footer: Settings ⌘, (opens the Settings window), collapse button.
  Page ids (`MainPage` in api.ts, `ui.mainTab` keeps its key): `connect data monitor activity glossary catalog sources
  access connections export requirements`. Shortcuts are fixed per page (no renumbering when a page hides).
- **Sidebar badges** instead of tab badges: Connect = active tunnels + mounts, Monitor = worst state's color and the
  number of failing checks, Activity = running / new calls (the former tab badge), Connections = dot while unsaved,
  Requirements = warning icon.
- **Collapsed sidebar**: icons only (tooltip + `aria-label` per rule 00), by the toggle (`ui.sidebarCollapsed`) and
  automatically below 900 px window width – the Data tab needs the room.
- **Connections editor in the main window** again (ADR 0045 had moved it to Settings): "Edit connection" from Connect
  and "Open in Connect" from the editor stay in one window. Unsaved changes survive switching pages (the store lives
  as long as the window); closing the main window with unsaved changes asks Save / Discard / Cancel (moved from the
  Settings window). Host key pins (ADR 0050) open the main window on Connections (`#/?tab=connections&connection=…`).
- **Data page = database browser only.** It stays mounted (`v-show`) once opened, so query tabs, scroll positions
  and the chosen server survive visits to other pages (before, switching to Connect dropped them).
- **Settings window = app behavior only**, four fixed tabs: General · Logins & Keychain (Linux: Logins & Secrets) ·
  Network & Mounts · Tools. Panes are split by a `part` prop instead of being rewritten:
  - Logins & Keychain: SSH identities, security key (SshPane `logins`), the Keychain/Secrets pane, database logins
    (DatabasesPane `logins`).
  - Network & Mounts: network change, dropped tunnel, lost mount (SshPane `network`), mount folder + sshfs options
    (SftpPane `mounts`, only with mount modules).
  - Tools: sshfs path (SftpPane `tools`), database clients (DatabasesPane `tools`), link to the Requirements page.
  - Terminal app stays in General. Old stored tab ids (`ssh`, `secrets`, `databases` → logins; `sftp` → network;
    `connections`, `mcp`, `requirements` → general) are mapped, never an error. The window opens smaller (760×560).
- **Command palette ⌘K** (`components/nav/CommandPalette.vue`, entries built in `lib/commands.ts`): pages, Settings
  tabs, per connection the actions of its Connect row (connect / disconnect each forward module, open a forward's
  address, terminal, file browser, mount / unmount, edit connection) and favorite groups. Search with
  `lib/search.ts` `wordsQuery` (`|` alternatives – rule 00), ↑/↓, Return runs, Escape closes, click runs. Opened by
  ⌘K / Ctrl+K (`primaryMod`, so Linux and Windows get Ctrl) and the search field at the top of the sidebar.
  Nothing new in Rust: every entry calls a command the window already uses.
- **Menu bar panel**: the open buttons gain no new pages; a new "Attention" block lists what needs a click –
  failing Monitor checks and missing requirements – and stays hidden when there is nothing. Reviews waiting in
  Sources are not counted yet (no cheap summary in the overview – backlog).
- **Linux tray menu** (ksni): "Open Window", "Activity", "Settings" stay; nothing points at removed Settings tabs.
- **Windows (ADR 0028)**: no OS code in the frontend beyond what exists – shortcuts through `primaryMod`/`keys()`,
  colors through the theme tokens, no `cfg` outside `molecp-platform`; the sidebar does not depend on a native title
  bar style (works with decorated windows on all three systems).
- **User texts** name the new places: "Connections" (the window's page), "AI Assistants → Sources → Remote Servers",
  "AI Assistants → Access", "Requirements", "Settings → Logins & Keychain", "Settings → Tools", "Settings → Network
  & Mounts" – in the UI, the Rust error/hint texts, the rules and the user guide.

Rejected: a "Preferences" rename (macOS calls it Settings since 13, Linux desktops too – no gain for the churn);
numbering shortcuts by visible order (moves when Monitor/MCP switch); a palette in the menu bar panel (the panel's
search already connects with Return).

## Steps
- [x] Plan + ADR 0061
- [x] Rust: `open_main_window` page/section names, host key pin → main window, Settings tab list
      (`connect/windows.rs`, `commands/mod.rs`), tests; hint texts in the crates
- [x] UI types + routes: `MainPage`, `SettingsTab`, sources sections (`lib/api.ts`, `lib/route.ts`), mocks
- [x] Sidebar + MainView (pages, shortcuts, badges, collapse, unsaved-connections guard, host key pin)
- [x] Pages: Data (browser only), Glossary / Data Catalog page, Sources (from McpSettings), Access, Connections,
      SSH Export, Requirements; remove `ServersTab.vue`
- [x] Settings window: four tabs, panes with `part`
- [x] Navigation helpers (`stores/navigation.ts`) and every caller of `openSettings` / `setUi("dataSection")`
- [x] Command palette ⌘K
- [x] Panel: Attention block, open buttons
- [x] Texts "Settings → …" in UI, Rust, rules, AGENTS.md / CLAUDE.md, user guide (+ `shots.mjs` routes)
- [x] CHANGELOG, 00-project.md layout rows

## Verification
- `npm run build` (vue-tsc strict), `cargo fmt --check`, clippy `-D warnings`, `cargo test --locked`,
  `tests/regression.sh`.
- `npm run dev` + headless Chromium against the mocks: every page, collapsed sidebar, ⌘K with a search, Settings
  tabs, light and dark – screenshots.
- Not testable here: the real macOS window (title bar, Dock icon), Linux tray/Wayland, Windows. The user checks: ⌘K
  inside the Data tab's query editor (CodeMirror keeps its own keys), closing the window with unsaved connections,
  a refused host key opening Connections.

## Open points
- Count of reviews waiting (Sources) for the sidebar and the panel's Attention block.
- Remember the last Sources section per page visit vs. globally (today: `ui.mcpSection`, global).

## Follow-up 2026-12-11 (same branch, ADR 0061 addendum)
Done: page windows (right click on a sidebar item), drag sorting (favorite groups, Monitor checks, connections in a
group), ignorable Requirements, the quarantine command in the update window and Settings (ADR 0057 addendum).
- Not testable here: pointer capture during a drag in the real WebKit / WebKitGTK windows, the page window's title
  bar and Dock icon, the quarantine command on a real Mac.
- Open: sorting Data tab sources and query tabs, file sources, remote MCP servers – only when asked; groups
  themselves (order of `# <group>` blocks) are still alphabetical / file order.
