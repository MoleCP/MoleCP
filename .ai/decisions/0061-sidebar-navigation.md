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

## Addendum 2026-12-11: page windows, drag sorting, ignorable Requirements
Asked by the user on the same branch (translated: "menu items → right click → open in own window", "sorting for
several pages via drag and drop", "ignore requirements, e.g. when I don't need MCP in VS Code").
- **Page windows:** right click on a sidebar item → *Open in New Window*. Data and Activity keep their existing
  windows; every other page opens in `page-<page>` (`page_window_open`, page id checked in Rust, one window per page,
  shown again when it exists) with route `#/page/<page>` – the same `PageBody` the main window renders, without the
  sidebar. A link to another page from such a window opens the main window there. The window closes with an unsaved
  connections draft only after Save / Discard, like the main window.
- **Drag sorting** with pointer events (`lib/dragSort.ts`), not HTML5 drag and drop: WebView2 (a later Windows
  build) and Tauri's file-drop handling intercept HTML5 drags, and pointer capture behaves the same in WebKit,
  WebKitGTK and WebView2. A grip handle appears on hover / focus; ↑/↓ on the focused handle moves one step, Escape
  cancels. Sorting is offered only while no filter is active (a filtered list has no well-defined position).
  Favorite groups (`favorite_order`) and Monitor checks (`monitor_order`) are saved at once; connections within a
  group change the draft (explicit Save, 0045). The backend takes the full new id order and applies it only when it
  is an exact permutation of the current list (`molecp_core::order::reorder`) – a list that changed meanwhile is
  refused, never half applied.
- **Ignorable Requirements:** a missing tool can be ignored (`ignoredRequirements` in `settings.json`); it then stays
  listed as "ignored" with its install command hidden and no longer raises the sidebar badge or the panel's Attention
  block. An installed tool is never shown as ignored; the entry stays so a later removal stays quiet.

## Addendum 2026-12-19: Connect toolbar in one line, Sources → To Review
Asked by the user from a list of navigation proposals (translated: "implement the active bar and the review inbox").
- **Connect toolbar:** filter, List / Map, ⓘ (the former footer text, with the ticked count), then the panel's chips
  per kind that is up (ADR 0071 – one implementation in `lib/activeKinds.ts`, used by both). A chip filters the list to
  the connections with that kind (favorite groups hidden, folded groups open, switches to List); it drops when the
  kind goes down. The four bulk buttons became one **End…** menu with counts plus **End everything** (AI access,
  tunnels, mounts, terminals – one after another, like the single items). **Clear errors** is an icon button. Reason:
  two toolbar rows with up to five buttons; the panel already had the compact form.
- **To Review:** a Sources section, shown while reviews wait (or while it is open – no jump after Confirm), listing only
  the waiting tools / operations of the sources the badge counts, with one Confirm that sends one review per source
  through the existing commands. Which sources count exists once in Rust (`reviews::remote_counted` /
  `api_counted`, shipped as `counted` on the views); what Confirm sends exists once in the UI (`lib/review.ts`, also
  used by the cards). The panel's Attention line opens it. Rejected: a review queue across sources in the backend (new
  commands, a second review path).

## Addendum 2026-12-19 (2): Connect rows with module chips
Designed with the user over three rounds of a clickable mockup (`.ai/plan/mockups/connect-rows.html`; translated
feedback: "symbols of the same kind in the same column", "host names on hover", "chips in the row", "icons on hover
by default, a saved button shows them always", "drop Copy address", "show buttons a connection never has, but
differently", "don't lose per-module favorites or several file browser targets", "a full border around chip and ▾").
- **One row per connection** in one grid (`.cgrid` in `style.css`): ☆ · status · name with status lines · module chips
  · terminal · file browser · Finder · upload · main button · "…". The former module rows (several forwards), the SFTP
  row under a server and the AI rows / fold rows are gone (`ConnectRow.vue`).
- **Module chips** (`ForwardChip`, `MountChip`, `AiChip`): a click acts on that module only (ADR 0033 – one tunnel per
  module); the ▾ / right click holds what had its own button before – Open, copy items, local port (a sheet with the
  existing `ForwardPortField`), favorites, the module's log; the mount's user and mount point moved into a sheet.
  AI access is one chip per kind with a switch per source (the fold state `connectAiOpen` is no longer used).
- **☆ list** per connection (`lib/favorites.ts`, the former `FavoriteMenu` logic): every entry a group can hold,
  toggled on its own, with a group choice when there are several; the backend still replaces overlapping entries.
- **Button looks:** accent = usable, green = running, disabled = not yet (Finder before the mount), `.na-btn` (faint,
  dashed, reason in the tooltip) = the connection has no such module. View options under the eye button, saved in
  `ui` (`connectButtons`, `connectHosts`, `connectUnavailable`); default: buttons and hosts on hover, unavailable shown.
- Menus gained section headers, a grey `meta` and items that keep the menu open (`MenuButton`, context menus).
- Rejected: the "Copy address" column (copy lives in the chip menu); AI sources as sub-rows (kept only in the menu bar
  panel); a detail view per connection.

Superseded in part by ADR 0072 (2026-12-22): buttons always visible, details pane, filter bar, favorites as tiles.

## Addendum 2026-12-24: palette with Recent, tables and saved queries
Asked by the user from a list of proposals (backlog → Navigation).
- **Recent:** an empty palette starts with the up to 6 entries used last in it. `ui.paletteRecent` holds up to 20 entry
  ids, newest first – never a search text. Entries that end or lock something (`PaletteEntry.ends`: Disconnect,
  Unmount, Lock Now, Lock and disconnect) are neither remembered nor listed there: Return runs the first row right after
  ⌘K. An id whose connection, favorite, table or query is gone is not shown and leaves the list at the next use.
- **Ranking** (`lib/paletteSearch.ts`): typed name = entry (or its connection, a table without its schema) → every word
  starts a word of the title → all words in the title → only in host, group, port. "Used last" decides only inside
  one of these levels. The group of the best match comes first; every group is capped ("12 of 340").
- **Tables and saved queries** come from the search of the Data page's picker (`lib/dataSearch.ts`, `loadSearch`), only
  for its sources (ticked for Connect or active). A connection's name alone does not list its tables. They are read
  when a text is typed or Recent holds one – files of this computer, no login, no secret store, no connection. Tables
  of remote MCP servers are not in that index. Rows that arrive while the user types never change the chosen entry.
- **Opening** goes through `openTabRequest` (like `openRequest` / `openTableRequest`): the tab that shows the table or
  query already, else a new one. A query is shown, never run; a table is read as if chosen in the picker – with its
  tunnel down the page asks to connect.
- **Prefixes** `>` actions, `#` tables and queries, `/` pages, named in the palette's foot. No `@` for connections: a
  connection's name finds its actions first anyway.
- Rejected: a new backend command for the search (the index of the picker is enough: 20,000 tables rank in ≤ 25 ms in
  the web view); sharing the ranking with the menu bar panel, which lists connections as rows of their own.
