# Data page: tabs with several connections in one window
Status: done 2026-12-23 (not tested in the real macOS app)
## Goal
User (translated, 2026-12-22): "Data: tabs, make several connections in one window possible. Several windows must stay
possible." Mockup: design canvas "MoleCP – Data tabs", variant 1 ("tabs in tabs") with the ideas *Recent*, *Use as Table
List* and *jump from a value to a tool* – all confirmed.
## Decisions (ADR 0075)
- **Outer tabs** in every Data window; each has its own connection and content, the sidebar follows the active tab.
  The Query pane keeps its own row of query tabs (they belong to the database, the outer tab does not).
- **The server pull-down moves into the tab**: only the arrow opens the choice (shown in the active tab and on hover),
  a click anywhere else activates the tab.
- **Changing a tab's connection loads nothing**: "Choose a table"; the table of the previous connection is offered as a
  button when it exists here too.
- **Restored tabs** (main window, `ui.dataTabs`) never connect and start only when they are shown. Stored: connection,
  table, pane, query tab, tool – never filters, arguments or results.
- **MCP servers**: their tools are in the sidebar, grouped by what they may do (Tools / Waiting for your review / Write
  tools / Excluded). A server without a table list shows only them – no red error, no empty Data / Structure panes.
- **Tools run only by Run** – also after a jump from a value, from Recent, or in a reopened tab.
- **Recent arguments** live in the app's memory until it quits (they are personal data), never on disk.
- **Use as Table List / Query Tool**: a choice per MCP module on this device (`mcpRemote.<key>.roles`), only for tools
  confirmed for read. The table list is tried first; an answer that is no list changes nothing.
- Rejected: dragging tabs between windows (a web view cannot hand its state over – "Move to New Window" does it).
## Steps
- [x] Rust: tab start values for new windows (`TabStart`), tool roles, recent arguments, tests
- [x] `stores/dataTabs.ts`: open / close / reopen / duplicate / split / move, restore
- [x] `DataView` = tab strip + sidebars + bodies; `DataTabStrip`, `DataTabBody`, `ConnectionPicker`
- [x] Sidebar: state line instead of the pull-down, open in a new tab (+, ⌘-click, middle click), MCP tools
- [x] Tools pane: review in place, Recent, roles, jump from a value
- [x] Mocks, ADR, rules, changelog, user guide with screenshots, backlog
## Verification
`cargo test`, clippy, `tests/regression.sh`, `npm run build`; the flows clicked through in Chromium against the mocks.
To test by the user: ⌘W / ⌘T in the real app on macOS, a real MCP server without a table list.
## Open points
- Activity → "Open in Query" still opens an extra window while the main window shows another database (ADR 0027
  addendum, user 2026-12-01) – a new tab would be possible now.
- Sorting tabs by dragging.
