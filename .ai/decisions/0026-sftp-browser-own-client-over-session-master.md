# 0026 SFTP file browser: own SFTP v3 client over the session master, Finder as the local side
**Status:** accepted (2026-11-20)
**Context:** Users asked for a FileZilla-like way to copy files (local left, remote right, drag & drop). Mounts need
FUSE (macFUSE/FUSE-T), which not every colleague has, and file system calls on a dead mount hang. FileZilla, Cyberduck
or Transmit do not handle our `*_sk` security keys + ProxyJump setup. The row upload (`sftp -b`) has no listing, no
download and no progress.
**Decision:** A browser window per server (`molecp-engine` `browser.rs`, UI `rust/ui/src/components/browser`) shows only the
**remote** side; the Finder is the local side (drop to upload, "Download…"). It speaks SFTP v3
itself (`molecp-engine` `sftp_client.rs`, codec in `molecp-ssh` `sftp.rs`, no dependency) over `ssh -v -F
connections.conf -o ControlMaster=no -o ControlPath=<cm of mount_master> -s <id>-sftp sftp` with stdin/stdout pipes,
after `with_session(mount_master)` – one login (PIN/touch) shared with terminal and mount; ssh is started by the app
process, so the askpass peer check passes (ADR 0022). Transfers run one after another with progress (bytes polled by a
timer) and cancel; 32 KB × 32 requests in flight. Downloads go to `.<name>.molecp-download` next to the target and are
renamed when complete. Remote names are untrusted (`SFTPPath::is_safe_name`), symbolic links inside folders are never
followed (up- and download), remote mode bits are not copied. Network change / key removal disconnect the browsers
("Reconnect" button); "Close terminal" only stops a master a browser uses (`-O stop`).
**Consequences:** Works without FUSE (only Homebrew openssh). Pipes are fine because the browser connection ends with
the app (unlike masters/mounts). SCP is not used: it cannot list folders and sftp-only accounts cannot run commands.
Tested end to end against a local sshd (internal-sftp). Self-tests: `sftp:` checks.
**Update (2026-11-20):** the browser works for **every** server, not only ones with `sftp:` – most ssh servers offer
the sftp subsystem. Endpoint (`molecp-engine` `browser.rs`): with `sftp:` the SFTP endpoint as before (start folder
`sftp.path`), else the server alias with its normal login and master (= terminal), start in the home folder. Entry
points: transfer icon in every server row (Connect tab, menu bar panel, "Browse Files…") and the **Files tab** (Connect
servers left, browser right; a remembered server only logs in after a click – PIN/touch must never come unasked).
The main window got toolbar tabs like Settings (Connect ⌘1, Files ⌘2, Servers ⌘3, MCP ⌘4).
**Update 2026-11-20 (server to server):** dropping rows of another browser copies **server to server** through a
temporary local folder (download with the source browser's connection, upload with the target's; removed afterwards),
also via the context menu "Copy to". Transfer buttons are green while a browser of the server is connected
(per server state). No direct server-to-server transfer: the servers usually cannot reach each other
(different jump hosts) and the user's keys stay on the Mac.
**Rejected:** two-pane UI with an own local side (a worse Finder, twice the work); `sftp -b` per action (`ls -l`
output differs per server, one process per click, no progress); listing through an sshfs mount (needs FUSE, hangs);
upload to a temporary remote name + rename (some upload-only SFTP accounts may not rename) – a new file is removed
after a failed upload instead, a replaced one is overwritten like `sftp put`.

**Update 2026-11-20 (feedback):** the Files tab selects on click and logs in only via "Connect" / double-click (a
login can ask for PIN and touch). A master a browser logged in is ended (`-O exit`) when the last browser on it
disconnects – unless a terminal was opened on it (masters found at launch count as terminal) or a mount uses it.
Before, the master stayed for `ControlPersist` (3 min) and looked like an open terminal.

**Update 2026-11-20 (Files tab removed):** the Files tab was unintuitive (user feedback) – removed again, the browser
opens from the arrow buttons (own windows). Browsers are keyed by endpoint alias: the server row opens the server's
own SSH login (`server_endpoint`, home folder), an SFTP row opens the `sftp:` endpoint – both
can be open at once. The terminal icon / "Terminal connection open" use `terminal_ready` (`sessions.rs`) (master ready
**and** a terminal was opened on it) – a master that only a browser or mount uses is not a terminal.

**Update 2026-11-22 (drag out):** no drag from the browser to the Finder / file manager. A drag that downloads into a
temporary folder left files there unnoticed; "Download…" (save panel) is the way to get files. A native file promise
(download only when dropped) would be the only acceptable way to bring it back. Dragging rows between browsers
(server to server) stays.
