# 0039 Reset: "Clear Cache" and "Clear Cache & Config" instead of an uninstaller
**Status:** accepted (2026-11-28, with the user) – plan `../plan/2026-11-reset.md`.

**Context:** The user asked for a way to remove everything that belongs to the app (cache, data catalog, …), then
turned it into a reset (translated): "clear cache; clear cache & config – afterwards an uninstall can be done without
leftover data". The app writes into several places (data folder, settings folder, `~/.ssh/molecp`, the web view's
folders, the secret store, a login item, the AppImage desktop entry, the SSH export, the MCP config files of AI
clients). Some of them are files the app does not own (`~/.ssh/config`, Claude Desktop's config), and some can only be
removed safely after every connection ended (control sockets, mounts).

**Decision:**
- Two levels, Settings → General → **Reset** and `molecp-cli --reset cache|all [--dry-run]`:
  - **Clear Cache** – rebuilt by themselves: database catalogs, MCP table lists, file catalogs (incl. AI summaries),
    logs (emptied, not deleted – running ssh processes keep appending), the MCP activity log, leftovers of early builds
    (`servers.yaml`, `backup-*`), SCP temp folders of ended runs. The tool caches of remote MCP servers stay (the
    tool review is based on them – same rule as "Clear all" in the MCP tab). The app keeps running.
  - **Clear Cache & Config** – everything the app wrote: the folders (data, settings, `~/.ssh/molecp`, web view
    data, temp folders), the secret store item, the login item, the AppImage desktop entry + icon, the SSH export and
    our MCP entries in Claude Desktop / Cursor. Every connection ends first (tunnels, browsers, file sessions, mounts
    via the mount table, all masters with `-O exit`, waited for), the settings are frozen (no save from then on) and
    the app quits. The app itself stays – the dialog says how to remove it (AppImage file, `sudo apt remove molecp`,
    `MoleCP.app` to the Trash); the app never runs a package manager.
- **Owner checks before every entry:** the SSH export file only with its header marker; from `~/.ssh/config` only the
  block the export added (`# Added by MoleCP` + the Include line), written through a symlink with a content backup, and
  only when nothing else is left in `conf.d`; the desktop entry only with `X-MoleCP-AppImage=true`; an MCP entry only
  when it starts this app's `molecp-cli` (also a former location). Claude Code's `~/.claude.json` is not edited
  (Claude Code rewrites it) – the dialog shows `claude mcp remove --scope user MoleCP` to copy. Claude Desktop must not
  run while its file is written.
- **Never touched:** `~/.ssh/known_hosts`, mount points and the mount folder (no file system call on a mount point), a
  glossary chosen outside the data folder, exported files, the app itself. Folders are removed without following
  symbolic links.
- One implementation: the pure rules in `molecp_core::reset` (with self-test cases), the plan and the file operations
  in `molecp_data::reset` (preview and run share the same steps), used by the app and the CLI. The CLI refuses while
  the app runs (its sockets answer) – two processes must not clean up the same files – and for `all` while a mount of
  the app is still in the mount table.

**Consequences:** a failed step is listed and the rest goes on; after a failed "Clear Cache & Config" the app stays
open with frozen settings and offers Quit. The web view may write its storage once more while closing – the exit
handler removes its folders again after a reset. The secret store item is removed through `Auth::delete_all` (the
macOS Keychain may ask for the password).

**Rejected:** an uninstaller that deletes the app (a running bundle deleting itself is fragile; packages belong to
the package manager); editing `~/.claude.json`; removing every `Include` line or any file named
`generated-servers.conf` (they may be the user's); one big button without a list.
