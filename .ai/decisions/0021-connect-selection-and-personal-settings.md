# 0021 Connect selection separate from the SSH export; personal server settings in the Servers tab
**Status:** accepted (2026-11-06, extends 0011 and 0019)
**Context:** The app connects with its own config (`connections.conf`, all servers) – the SSH Config tab
(`generated-servers.conf`) is only for `ssh <name>` outside the app. Its selection also decided which servers the
Connect tab and the menu bar showed, so users had to "export" to use the app. The database login (MCP) was hidden in
MCP → Data Catalog.
**Decision:** Two selections in the settings file: `connectServers` (Connect tab + menu bar panel) and `selectedServers`
(export). Migration: without `connectServers` it starts as a copy of `selectedServers`. The Connect selection is
ticked in the Servers tab list ("Connect" checkbox per server and per department) and in the server form. The export
became a section of the Servers tab (segmented "Servers | SSH Export", `serversSection`), with "Use Connect Servers" to
copy the selection; tabs are Connect ⌘1, Servers ⌘2, MCP ⌘3 (old `mainTab=generate` opens Servers → SSH Export).
Per-server personal settings (Connect, database login) are a section "Personal settings" at the top of the server
form: applied immediately (not part of the draft/Save), only for saved servers, never written to servers.yaml or
Export…. The data catalog only shows the login with "Change in Servers Tab…". Renames migrate both selections and the
login assignment; resetting the drafts keeps the selected server (drafts get new ids).
**Consequences:** Users who never used the export see their Connect servers unchanged after the update.
**Rejected:** one selection for both (export and Connect have different purposes); removing the export (colleagues use
`ssh <name>` and IDE/database tools with it); database login in both places (one place to look).
