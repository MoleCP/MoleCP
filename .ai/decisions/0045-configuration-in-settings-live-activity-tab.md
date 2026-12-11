# 0045 Connections and MCP configuration in Settings; Data tab holds glossary and catalog; Activity always live
**Status:** accepted (2026-11-30); the window placement is superseded by 0061 (2026-12-11) – changes the UI places named in 0021, 0033, 0034, 0037, 0040 (their decisions stay)

**Context:** The main window had five tabs: Connect, Data, Connections, MCP, Activity. The user (translated): "Does it
make sense to move the Connections and MCP tabs into the Settings? They are configuration and not needed that often.
I would build MCP Activity out more prominently, so that it always shows how the data moves. Its config only decides
whether log files are written and how long they are kept." Glossary and data catalog are content people maintain
next to the data (CodeMirror, list + form) – the user chose the Data tab for them over a bigger Settings window.

**Decision:**
- **Main window:** Connect ⌘1 · Data ⌘2 · Activity ⌘3 (Activity while MCP access is on). Old `ui.mainTab` values
  (`servers`, `mcp`) fall back to Connect.
- **Settings → Connections** (between Databases and MCP): the former Connections tab unchanged (Connections | SSH
  Export, personal settings per connection). The editor keeps its explicit Save; closing the Settings window with
  unsaved connections asks Save / Discard / Cancel (`guardWindowClose`, needs `core:window:allow-destroy`) – the
  main window only hid, the Settings window is destroyed. Footer text says "saved with Save" on that tab.
- **Settings → MCP** has sections General (the former Settings → MCP page) | Remote Servers | File Sources. Jumps
  between a connection's MCP / files module and these sections stay inside the Settings window (`navigation.ts`).
- **Data tab** sections Databases | Glossary | Data Catalog (the last two only while MCP is on, `ui.dataSection`). The
  database browser stays mounted while another section shows. "Open in Query" from Activity switches to Databases.
- **Routes:** `#/settings/<tab>[/<section>]`, `open_settings(tab, section)` with fixed names checked in Rust
  (`check_settings_section`); `open_main_window(tab, section)` only knows `connect|data|activity` and the Data
  sections. The Settings window opens at 980×660 (min 720×480) so the editor's list + form fit.
- **Activity always live** (ADR 0040 addendum of the same day): see there.

**Consequences:** the menu bar panel shows Connect / Data (+ Activity); Connections and MCP are reached through its
Settings link. User-facing texts say "Settings → Connections", "Settings → MCP → File Sources", "Data tab →
Glossary". The guide screenshots (`docs/guide/shots.mjs`) use the new routes.

**Rejected:** a bigger, resizable Settings window holding glossary and catalog too (they are content, edited next to
the data); keeping Connections as a main tab (needed mainly for import and edits – Connect has every daily action).
