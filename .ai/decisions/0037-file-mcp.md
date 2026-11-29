# 0037 Files for AI assistants: SFTP, SCP and local folders through MoleCP's MCP server
**Status:** accepted (2026-11-27, with the user; built the same day – all four phases)
**Context:** The user wants a "file MCP" analogous to the remote MCP gateway (ADR 0034): an AI assistant should find
and read files of the connections (SFTP, SCP – some team servers only offer SCP) and of local folders (e.g. a Dropbox
folder). Access must be visible – like a tunnel approval, the user should know when files are being read ("connect /
access"). The data catalog keeps metadata plus a checksum per file; the assistant may store summaries of files there.
Summaries and file names may contain personal or confidential data (GDPR) – the user decides whether they are stored
and can delete them at any time.
**Decision:**
- **File sources** (one catalog file each, `catalog/files-<source>.json`, 0600, folder 0700):
  - *SFTP*: every `files` / `mount` module of a connection (start folder / remote path as root). Read with the own
    SFTP v3 client over the session master (ADR 0026) – **never through a mount**. A path under the module's local
    mount point is recognized and mapped to the connection + remote path, so the assistant may use local mount paths;
    MoleCP neither reads through the FUSE mount (a dead mount blocks every file system call uninterruptibly – lessons
    in `25-rust.md`) nor mounts on the assistant's behalf.
  - *SCP*: for servers without the SFTP subsystem (needed by the team). Module option `protocol: scp` on `files`
    (team file; `Connection::problem` + self-tests). Download with `scp -O` (legacy protocol, argument array, over the
    session master); listing with a fixed remote command (`ls -la --` / `find … -printf`) whose path is single-quoted
    by one helper (remote shell = untrusted boundary: reject control characters, never interpolate unquoted); output
    parsed as untrusted. No mount needed – an SCP-only server cannot be mounted anyway (sshfs speaks SFTP).
  - *Local folders*: device setting (MCP tab → File sources), never in connections.yaml (paths differ per device).
    Symbolic links are not followed out of the folder; a root that is a mount point of MoleCP is refused.
  - Per source `ai: auto | named | off` like database modules (ADR 0025 scope: Connect selection).
- **Access = a session per source, visible like a tunnel.** Nothing is listed or read from the source until it is accessed
  (`list_file_sources`, `find_files` and `file_info` answer from the stored metadata only):
  by the user (MCP tab / Connect, "Access") or by the assistant (`access_files`) after an approval dialog
  ("Allow file access to <source>?", like `connect_server`). Accessed sources show a status dot and "End access";
  an app restart ends all. SFTP/SCP sources log in like a mount (PIN / touch).
- **Metadata on access:** when a source is accessed and its file catalog is older than the maximum age (default
  24 h, setting `fileCatalogMaxAgeHours`), MoleCP walks it (limits: depth, entries, time – reached limits are shown)
  and stores path, kind, size, modification time. A refresh can always be forced: button in the MCP tab and the tool
  `refresh_files` (optionally a sub path).
- **Checksum:** SHA-256 of the content, computed whenever MoleCP reads a whole file anyway (assistant read), plus an
  explicit **"Index with checksums"** (button + `refresh_files(…, checksums: true)`) up to a size limit per file.
  `sha2`, already a dependency of `molecp-ssh` / `molecp-catalog` (no new crate, ADR 0001). A changed size/mtime
  marks the hash stale.
- **Summaries – user consent, one setting `fileSummaries`:**
  - `always` ("Yes") – stored without asking; `session` ("Yes, ask once per session") – the first summary of an
    access session of a source asks, the answer holds until "End access" / app restart; `never` ("Never") – the tool
    is not offered (and refuses if called).
  - **Not chosen yet** (default): the first `save_file_summary` shows a one-time dialog with exactly these three
    choices; the choice is saved and revocable in Settings → MCP. The dialog does not appear again once chosen.
  - Stored only if the given `sha256` matches the stored hash (the assistant read that version); a later change marks
    it stale. Local per user, length-capped, never exported/shared, not in diagnostics, returned to assistants as data
    ("written by an AI assistant", date) – never as instructions.
  - **Data protection:** the tool description and server instructions tell the assistant to describe purpose and
    structure only – no personal data, customer data, credentials or confidential content. MoleCP refuses texts with
    obvious personal data or secrets (e-mail addresses, phone numbers, IBANs, card numbers with Luhn check, key/token
    patterns) – a best-effort second line, not a guarantee; the user stays responsible (note in the dialog).
- **Clearing the catalog** (MCP tab → Data Catalog, also for database and remote MCP sources): "Clear" per source,
  "Clear all"; for file sources additionally "Clear summaries" (keeps metadata and hashes). Clearing deletes the
  catalog file (no backup) after a confirmation; a cleared database catalog is collected again on the next connect.
- **Tools** of `molecp-cli --mcp`: `list_file_sources`, `access_files`, `list_files`, `find_files` (names, paths,
  summaries – ranked like `find_data`), `file_info` (metadata, hash, summary), `read_file` (text only, offset/length,
  size cap; binary → metadata only), `refresh_files`, `save_file_summary`. All read-only towards the files; the only
  write is the local catalog. The control socket gets matching ops; the CLI never reads files itself.
**Consequences:** Reading needs the same login as a mount (security key touch), but never hangs the app on a dead
mount. Large folders are only partially indexed (limits shown). SCP listing depends on the remote shell's `ls`/`find`
– best effort. The personal-data filter can miss things and can refuse harmless texts (the assistant gets the reason
and may rephrase).
**Rejected:** reading through the FUSE mount or mounting on the assistant's request (hang risk, a mount per read –
user agreed 2026-11-27); a separate MCP server binary for files (one gateway, one approval flow); storing summaries
in the team glossary (per user, unverified, data protection); summaries without any consent.
**Implementation (2026-11-27):** pure parts in `molecp_catalog::files` (catalog model, `relative_path`,
`below_mount`, search, `check_summary`, tool definitions) and `molecp_ssh::remote_cmd` (quoting, `find`/`ls`
parsing); file sessions in `molecp_engine::files` (count as master users like browsers; network change, key removal
and quit end them); sources, access, walk, read, summaries in `molecp_data::files::FileAccess`; control socket ops
`fileTools` / `files`; dialogs `fileAccess` / `fileSummaries`; MCP tab → File Sources; Data Catalog → "Clear All…".
SCP reads use `scp -O -T`: scp's own name check compares the server's name with the request as a glob and a quoted
path never matches – safe because the target is one fixed file in a private temp folder and `-r` is never passed.
The walk is breadth first (20 000 entries, depth 16, 90 s), reading keeps ≤ 8 MB for text windows and hashes files
≤ 64 MB, "Index with checksums" stops after 5 min / 2 GB. Tested: `data/tests/files.rs` (fake engine + local
folder), `engine/tests/e2e_sshd.rs::file_sessions_sftp_and_scp` (local sshd: SFTP, mount endpoint, SCP with the
`ls` fallback and a name with `'` and `$(…)`).
**Phases:** 1. pure parts: SHA-256, file catalog model + staleness + search, path mapping (mount point → remote,
traversal checks), remote-command quoting, personal-data check, self-tests. 2. local folders + SFTP sources, access
state + approval, refresh / index with checksums, MCP tools without summaries, MCP tab "File sources", clearing the
catalog (all source kinds). 3. summaries (setting, one-time dialog, tool, view, "Clear summaries"). 4. SCP sources.

**Addendum 2026-11-27 (user feedback after the first test) – everything per module:**
- **Not every server is a file source:** `files` / `mount` modules share nothing until `ai: auto | named` is set in the
  module (default off; `ai: off` = not offered at all). Before, every converted connection (jump hosts included) showed
  up in `list_file_sources`.
- **Hidden files** (names starting with `.` – `.env`, `.ssh`, `.git`) are left out by default: not walked, not
  listed, `read_file` refuses them; `hidden-files: yes` in the module shares them.
- **Summaries and metadata age per module:** `summaries: never | session | always` and `max-age: <hours>` override the
  general settings (Settings → MCP: `fileSummaries`, `fileCatalogMaxAgeHours`) – a server with customer data can say
  `never` for the whole team. A module policy never shows the one-time question.
- **Local folders are a module** (`type: folder`, `name`, `path` absolute or `~/…`) of a connection **without SSH**,
  like a direct MCP server (team or personal, shared and imported like other connections; `ai` defaults to `auto` –
  the module exists for AI assistants). A folder module in an SSH connection is rejected. The device setting
  `localFolders` is gone. Source ids: `files:<connection>`, `files:<connection>/mount`, `local:<connection>/<module>`.
- The settings moved: general metadata age and summaries are in Settings → MCP ("Files"); the MCP tab's File Sources
  only shows the sources, their module options and the stored metadata ("Connection…" opens the module).

**Addendum 2026-11-29 – binary files go to the assistant, up to a size limit (user's wish, translated: "I would like
to allow such files too – make the file size configurable, in the general settings (default 10 MB) and per
connection"):**
- **Tested first with a probe MCP server** (stdio, one tool per content shape) in Claude Desktop: `image` content and a
  `resource` with an image `blob` both reach the model as an image. PDF, DOCX and XLSX as `resource` + `blob` (MIME
  type set) are saved by the client as a file with the right extension (`/tmp/claude-tool-results/…`) that the
  assistant opens in its work environment – all three code words were read. A PDF sent as `type: image` is treated
  the same as a resource, so only the standard shapes are used. Claude Code behaves alike (file under its
  `tool-results` folder). Without a work environment only images are usable – not tested.
- **`read_file`**: text stays a window. Images (PNG, JPEG, GIF, WebP by their first bytes) up to 5 MB go as `image`
  content; every other binary file – and bigger images – as an embedded `resource` with its MIME type (magic bytes
  first: `%PDF-`; ZIP containers like DOCX/XLSX by extension; else `application/octet-stream`) and the URI
  `molecp://files/<source>/<path>` (names the file, never fetched). The text part keeps the metadata and SHA-256.
  Pure parts: `molecp_catalog::files::{content_kind, Attachment, resource_uri, read_limit_bytes}`.
- **Size limit**: `fileReadMaxMb` (Settings → MCP → Files, default 10, 1–100) and the module key `max-file-size: <MB>`
  (files, mount, folder; overrides the setting). A binary file above the limit returns metadata only, with a hint
  where the user raises it; a text file is readable up to the limit (it replaces the former fixed 8 MB). 100 MB is
  the bound because the file travels base64-encoded through the control socket (`MAX_RESPONSE_LINE` 160 MB) and the
  client's stdio pipe.
- **Unchanged**: access approval, hidden files, never through a mount, the activity log records size and SHA-256 but
  never content (ADR 0040), summaries still need consent and the personal-data check. Sharing a binary file shares
  everything in it – the limit is the only knob besides `ai: off`.
