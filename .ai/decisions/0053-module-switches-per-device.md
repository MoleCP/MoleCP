# 0053 Modules can be switched on and off per device, like the Connect selection
**Status:** accepted (2026-12-02, extends 0021, 0033)
**Context:** The user (2026-12-02, translated): "I'd like to activate / deactivate modules. Today it only works for
connections. Activating a module is, like for connections, a purely personal setting. Activating / deactivating the
connection activates / deactivates all its modules at the same time. If a module differs from the connection's overall
state, the connection shows a minus instead of a tick (like Connect all). All modules can be switched off by hand – then
the connection is deactivated too." A team file brings modules a colleague never uses (another team's database, a
mount they don't need); switching off the whole connection was the only way to hide them.
**Decision:**
- Device setting `disabledModules` in settings.json: `<server id>/<module key>`, never in connections.yaml or exports.
  Module key = `ModuleKind::device_key`: the name of a named module (database, forward, MCP, folder, named files),
  `:terminal`, `:files`, `:mount` for the single ones – names cannot contain `:`, so a forward named "terminal" stays
  apart.
- Entries exist only for ticked connections (`Settings::set_connect` / `set_module`, one implementation): ticking or
  unticking a connection clears them (= all modules on / all off); a module switched on in an unticked connection ticks
  it with only that module on; switching off its last module unticks it and clears the entries. A connection is
  "mixed" while it is ticked and has entries – the list's checkbox shows the minus (`TriCheckbox` over the module
  states), a click switches all on.
- A switched-off module is **off on this device**, stricter than an unticked connection (which stays usable when the
  user or an assistant names it): no button in Connect / the menu bar / the Linux tray menu (`ModuleFlags`,
  `connectView` in the overview store – Settings keep the full view so your port etc. stay editable), no tunnel
  (`View::forward_port` → `None`, like port 0, also for favorites and `connect_server`), no mount / terminal from a
  favorite (engine guards), not a Data tab source, unknown to MCP (`list_servers`, `find`, remote MCP tools, file
  sources) and not counted in Requirements.
- Only SSH connections have the switches (their Connect checkbox is the parent); connections without a host (MCP by URL,
  local folders, SQLite files on this computer) keep being always available.
**Consequences:** Renaming a module in the editor keeps the old key – the renamed module is on again (the stale entry is
dropped when the connection is ticked / unticked or removed). Removing a connection prunes its entries
(`Catalog::prune_selection`).

**Addendum 2026-12-15 – connections without host get the switches too.** The user (translated): "I found modules
where this is not possible, with others it is" – API modules of a connection by URL had no checkbox, the same API in
an SSH connection had one; MCP servers behaved the same ("partly possible"). API modules (ADR 0060) did not exist when
this was decided.
- Every module of a connection without host (MCP by URL, API, local folder, `SQLite` file on this computer) has the
  checkbox. There is no Connect checkbox as parent: an entry `<connection>/<module key>` in `disabledModules` simply
  means "off" (`Settings::set_local_module`); switching every module off changes nothing else, and the entries are
  kept while the connection exists without host (`Catalog::prune_selection`).
- The guards are the same calls keyed by the connection name: remote MCP tools and Data tab sources, API tools,
  `list_servers` / `find` / `query` and the Data tab for `SQLite` files, file sources (local folders now checked by
  the connection, not only an SSH server), the `SQLite` catalog updater, Requirements (`sqlite3` now counts for
  `SQLite` files on this computer as well – it was missing before).
- The overview sends `localModulesOff` (connection → device keys) for the checkboxes and the dimmed module chips in
  Connections; the `set_module` command decides by the connection's host which rule applies.
