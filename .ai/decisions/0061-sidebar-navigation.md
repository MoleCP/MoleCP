# 0061 Main window with a sidebar: AI assistants and connections in the window, Settings for app behavior only
**Status:** accepted (2026-12-11, with the user – proposal 2 of three, plus the command palette of proposal 3) – plan
`2026-12-sidebar-navigation.md`. Supersedes the window placement of 0045 (Connections and MCP configuration in
Settings, glossary and catalog in the Data tab); its other decisions (explicit Save of the connections editor, Activity
always live) stay.

**Context:** After 0045 the main window had toolbar tabs Connect / Data / Monitor / Activity and the Settings window
eight tabs. Everything about AI assistants lived in three places, a connection was used in one window and edited in
another, and tabs appeared and disappeared with switches, so their shortcuts moved. The user asked for a free
rework of the menu and chose "one window with a sidebar" with a command palette (translated, 2026-12-11).

**Decision:**
- The main window has a sidebar in three groups – *Work* (Connect, Data, Monitor), *AI Assistants* (Activity,
  Glossary, Data Catalog, Sources = Remote Servers | APIs | File Sources, Access = the MCP settings) and *Setup*
  (Connections, SSH Export, Requirements) – and Settings at its foot. Page ids are fixed names checked in Rust
  (`open_main_window`); shortcuts are fixed per page (⌘1 Connect, ⌘2 Data, ⌘3 Monitor, ⌘4 Activity, ⌘5
  Connections, ⌘K palette, ⌘, Settings). Badges sit on the sidebar items.
- The Settings window keeps app behavior only: General, Logins & Keychain (Linux: Logins & Secrets), Network &
  Mounts, Tools – always these four. Old tab ids are mapped, never refused by the UI.
- Closing the main window with unsaved connections asks Save / Discard / Cancel; switching pages keeps the draft.
- A command palette (⌘K / Ctrl+K) lists pages, Settings tabs, favorite groups and the actions of every connection's
  Connect row; it only calls commands the window uses already and filters with the shared search rule (`|`).
- No OS-specific code for any of it: shortcuts through `primaryMod`, colors through the theme tokens – Linux and a
  later Windows build get the same window.

**Consequences:** user texts and Rust hints say "Connections", "AI Assistants → Sources → …", "AI Assistants →
Access", "Requirements", "Settings → Logins & Keychain / Network & Mounts / Tools". `open_settings` knows only the
four tabs; host key pins (0050) open the main window. The main window opens wider (1100×720) and collapses the sidebar
to icons below 900 px. The Data page stays mounted once opened (query tabs survive other pages).

**Rejected:** keeping toolbar tabs and adding an AI tab (proposal 1 – the window/Settings split for connections
stays); one page per connection with everything about it (proposal 3 – the biggest rework, databases across
connections harder to reach); renaming Settings to Preferences.
