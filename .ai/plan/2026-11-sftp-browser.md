# SFTP file browser (variant A+)
Status: done (2026-11-20). Code: `molecp-engine` (`browser.rs`, `sftp_client.rs`), codec in `molecp-ssh`
(`sftp.rs`), UI in `rust/ui/src/components/browser`.

## Goal
"Transfer files via SCP … a view like FileZilla, local on the left, remote on the right, drag & drop" (2026-11-20,
translated).
Agreed variant A+: one **remote** browser window per SFTP endpoint; the Finder is the local side. Browse, upload,
download, rename, new folder, delete, progress + cancel, overwrite dialog. Works **without FUSE** (macFUSE/FUSE-T
only stay needed for mounts).

## Decisions
- **SFTP, not SCP:** the SCP protocol cannot list directories, and sftp-only accounts (`docs_reader`) cannot run
  commands. FileZilla/Cyberduck/Transmit don't handle our `*_sk` keys + ProxyJump setup → own browser.
- **Own SFTP v3 client** (no dependency) over
  `ssh -F connections.conf <mux options of the master> -s <alias> sftp` with stdin/stdout pipes. Rejected:
  - `sftp -b` per action: `ls -l` output differs per server (fragile parsing), one process per click, no progress.
  - sshfs mount + list via file system: needs FUSE and file system calls on a mount can hang (`25-rust.md` → Lessons from the field).
  Pipes are fine here: the browser connection ends with the app (unlike mounts/masters, `25-rust.md` → Lessons from the field).
- **Login over the existing session master** (`with_session(mount_master)`, ADR 0020):
  one PIN/touch shared with terminal and mount; started from the app process → askpass peer check passes (ADR 0022).
  Security key missing → wait like mounts (`SecurityKeyWatcher`).
- **Finder as the local side** (no own local pane): less code, users know the Finder, fits "quick actions over
  overviews" (rules/00).
- Progress + cancel: the backlog decided against them for the row upload (2026-11-17, files are small). The
  browser also downloads (whole folders, logs, dumps) – A+ includes them (confirmed by the user 2026-11-20).
- Existing row upload (drop on SFTP row, Upload…, `sftp -b`) stays unchanged for now (see open points).
- Recorded as ADR 0026.

## Steps
- [x] SFTP client: packet codec (uint32/uint64/string, attrs v3), INIT/VERSION, REALPATH, OPENDIR/READDIR,
      LSTAT/STAT, OPEN/READ/WRITE/CLOSE, MKDIR, RMDIR, REMOVE, RENAME; request ids, async API (reads off the main
      thread), several READ/WRITE requests in flight (≈ 16 × 32 KB) for speed;
      status codes → readable errors ("Permission denied", "No such file").
- [x] Browser manager: one connection per server, state
      (connecting / waiting for key / ready / failed), current path, listing, hidden-files toggle; closed on
      network change and key removal (next to tearing down the mounts), "Reconnect" button.
- [x] Transfer queue per server: one transfer at a time, folders recursive, progress (bytes/total, current file),
      cancel (closes handle, removes partial **local** file / partial remote file after asking), overwrite dialog
      Replace / Skip / Replace All / Cancel. Downloads go to a temp file next to the target, then rename.
- [x] Browser window: own window, opened only by the user;
      toolbar: back, up, breadcrumb, refresh, new folder, Upload…, Download…; list with name, size, modified,
      permissions; double-click folder = open; context menu: Download…, Rename, Delete (confirmation, folders with
      item count), Copy Path; drop from Finder = upload into the current folder; drag rows to Finder:
      dropped (see open points); status line with progress + cancel.
- [x] Entry points: "Browse…" on the SFTP row (Connect tab), in the menu bar panel (closes the panel first,
      `25-rust.md`) and in the favorites' SFTP context menu. Start folder = `sftp.path`, else REALPATH `.`.
- [x] Safety: remote names are untrusted – reject on download `.`, `..`, `/`, NUL, control characters (shown as
      skipped); never follow remote symlinks on recursive download (LSTAT, skip with note); don't copy remote mode
      bits (no setuid/exec surprises); local files with control characters → message instead of upload;
      deletions only after confirmation, recursive delete lists first.
- [x] Self-tests: packet encode/decode round trips, attrs parsing, remote path join/normalize, name sanitizer,
      overwrite decision logic.
- [x] Diagnostics: browser connection states; logs `browse-<id>.log` (0600, log janitor).
- [x] Requirements tab: SFTP browser needs only Homebrew openssh – no change, mention "no FUSE needed" next to sshfs.
- [x] Docs: CHANGELOG (German), `.ai/rules` (pitfalls found), ADR 0026, layout table in rules/00, backlog cleanup.

## Verification
- `tests/regression.sh` (configs unchanged, new self-tests).
- End-to-end against an own `sshd` on 127.0.0.1 (`Subsystem sftp internal-sftp`, rules/10) via a TEMP-TEST hook:
  list, navigate, upload/download file + nested folder, 200 MB file (progress, speed, cancel), rename, mkdir, delete,
  overwrite dialog, names with spaces/umlauts/newline/`..`, symlink loop on the remote side, permission denied.
- Login over a master: master already open → no askpass; no master → one login, then browser + terminal share it.
- Screenshots of the window (open -g, no focus steal), CPU check.
- **Cannot be tested here:** YubiKey PIN/touch + real jump host, LAN ↔ WLAN switch while transferring – user tests
  with a real SFTP server and with a colleague without FUSE.

## Open points
- Drag to the Finder: not offered – "Download…" instead (ADR 0026 update 2026-11-22); only a native file promise
  (download on drop) would be acceptable. Copy between servers (drag between two browsers) is done.
- Implemented differently: uploads are not written to a temporary remote name (upload-only accounts may not rename);
  a new file is removed after a failure, a replaced file is overwritten like `sftp put`.
- Follow-up (same day, user request): browser for every server, Files tab, toolbar tabs – see ADR 0026 update.
  Entry points: transfer icon in every server row (Connect tab, menu bar panel, "Browse Files…"), Files tab.
- Later: move the row upload (`sftp -b`) onto the own SFTP client (progress/cancel for the row drop, one code path).
- Resume of aborted transfers, editing remote files in place: not planned.
