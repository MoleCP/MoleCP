# 0073 Security-check hardening (2026-12-22)

**Status:** accepted (2026-12-22, with the user). The user asked for a full security check – packages, weak spots
where an attacker could read data or run something on a server, and unnecessary code duplication. This records the
fixes made; it changes the fixed safety logic of `molecp_sql::read_only` on purpose (25-rust.md), with new self-test
cases.

**Context:** `connections.yaml` and MCP requests are untrusted (they travel through chats and AI assistants). Two
confirmed problems let a crafted input do more than intended; a few smaller ones were hardened as defense in depth.
Each confirmed finding was reproduced against the real code (a small harness on `read_only::check`, and `ssh -v`
for the host case) before and after the fix.

## Decision

### 1. Read-only SQL scanner follows PostgreSQL's identifier rule (critical)
`read_only::check` is the second line of defense (a read-only transaction is the first) and must never read code as a
string – a hidden `;` would otherwise start a second statement. PostgreSQL's lexer treats **every non-ASCII byte** as
an identifier character, while the scanner used `char::is_alphabetic`/`is_numeric`. A dollar-quote tag with a
non-ASCII, non-letter character (`$€$ … $€$`) was therefore read as code, and the string content – including a
`;` – slipped past the one-statement check. Reproduced: `SELECT $€$ ' $€$ AS x; COMMIT; BEGIN; INSERT …; COMMIT; --'`
passed `check` and, through the MCP `query` tool, wrote rows despite `default_transaction_read_only=on` (the injected
`COMMIT; BEGIN READ WRITE` leaves the read-only transaction). `is_identifier` and the dollar-quote tag loop now accept
any non-ASCII character, so `$€$…$€$` is read as a string here exactly as on the server and the `;` becomes visible.
This is the real fix: a multi-statement payload defeats the read-only transaction, so the scanner's one-statement rule
is what stops it.

### 2. ClickHouse external table functions refused (defense in depth)
`readonly=2` still allows `url()`, `remote()`, `file()`, `s3()`, … which read from another host or a file on the DB
server (SSRF / local file disclosure *on the server*). `check` now refuses these table functions for ClickHouse
(`CLICKHOUSE_EXTERNAL_FUNCTIONS`, matched as `name(` on a word boundary in the string-free code). Analogous to the
documented PostgreSQL limit (`dblink`, `lo_export` with a superuser login – SECURITY.md): a read-only DB user stays
the real protection.

### 3. A host with shell metacharacters is refused (critical)
ssh substitutes `%h` into the `ProxyCommand` / `-W [%h]:%p` it runs for a jump host, and that line is run by the
user's shell. `host` was checked only for control characters and a leading `-`, so a `'` in `host` broke out of the
`-W '[…]'` quoting (reproduced with `ssh -v`), and `$(…)` / backticks would run a command the moment an imported
connection is used. `molecp_core::models::is_safe_host` now allows only hostname characters (letters, digits, `.`,
`-`, `_`, `:` for IPv6, `%` for a zone id, never a leading `-`); it is checked at both boundaries – `Connection::problem`
(file / import) and `ServerEntry::unsafe_value_problem` (config rendering), for the connection host and every mount
endpoint host. A cloud instance id (`i-…`) still fits.

### 4. Monitor follows redirects only for anonymous checks (medium)
`monitor::fetch` followed redirects (`location`) and added the check's login (e.g. an `X-Api-Key` header). curl drops
`Authorization` and `Cookie` across hosts but keeps a custom header, and `proto-redir` allowed a downgrade to http –
so a redirect to another host could capture the key. Redirects are now followed only when the request carries no
login (no header / option / query from the login); a credentialed check reports the redirect (status + final URL)
instead of following it. Safety over convenience (15-coding.md); the user can point the check at the final URL.

### 5. Write-approval dialog shows query parameters and marks a cut body (medium)
`control.rs` showed only method + path for an API write and cut the body / arguments at 2000 characters silently, so
the user could approve something other than what is sent. The dialog now shows the full relative target including the
query parameters (operation arguments – the login is added later in `send`, so no secret is shown), and a cut body /
arguments carries a visible note (`shortened`).

### 6. Unique SCP temp file name (medium)
`files_read` named the SCP download `read-<unix seconds>` in one folder per process; two reads in the same second
(parallel MCP calls, ADR 0068) shared the file, so content could be mixed up or deleted. The name now uses a UUID.

### 7. `mysql --local-infile=0` (defense in depth)
A MySQL server (or a MITM) can ask the client to upload a local file for `LOAD DATA LOCAL INFILE` even without a LOAD
statement. The client now refuses it, so a rogue server cannot read files off the user's computer. Independent of the
read-only transaction.

## Not changed on purpose
- **ClickHouse smart-quote bypass** (a 2026-12-22 note claimed one): not reproducible. The scanner reads `'`, `"` and
  `` ` `` as the only quotes and treats the Unicode look-alikes as code, so a `;` after them is seen and the statement
  is refused. No fix for behaviour that does not exist.
- **Remote file sources follow symlinks:** not a privilege boundary. AI file access reads over the user's own SSH
  login; a symlink on the server points only to files that login can already read. This differs from a **local**
  source, where `no_symlink_below` (ADR 0046) protects a real confinement boundary (a link out of a shared folder).
- **Scanner char rules exist in `read_only.rs` and `lexer.rs`:** `check_select` runs `check` first, so the lexer pass
  only ever sees a single, already-approved statement; aligning the two is a maintainability item, not a safety one,
  and the lexer drives syntax highlighting / completion (regression risk). Left as is.
- **Trivial helper duplication** (`locked<T>` per crate, the shell/sftp/yaml quoters, two percent encoders, two
  base64 variants): not security logic (the "one implementation per rule" rule is for the safety checks). The quoters
  are for different targets (POSIX shell, sftp batch, ssh config, YAML) and must not be merged. Left as is to keep this
  change reviewable.

## Packages
`npm audit`: 0. `cargo audit` (614 crates): 0 vulnerabilities, 6 warnings – unmaintained `chrono`, `proc-macro-error`,
`zbus_names`, `zvariant*` and unsound `glib 0.18` (fixed in ≥ 0.20), all pulled in through Tauri / zbus; no fixed
upgrade for the unmaintained ones. Tracked in `.ai/plan/backlog.md`.

## Addendum 2026-12-22 (re-check)
A second, independent pass over the merged fixes and the remaining attack surface found three more problems, each
reproduced before the fix and re-run after it.

### 8. sshfs option injection through the mount name (critical, macOS / Windows)
`platform::mounts::sshfs_options` adds `volname=<file name of the mount point>` to sshfs' comma-separated `-o` list,
and a mount point from a shared connections file was only checked for control characters and a leading `-`. A
`mount: "x,ssh_command=sh -c …"` therefore added an option of its own; sshfs runs the **last** `ssh_command`
(checked with sshfs 3.7.3: a second `ssh_command=touch marker` was run instead of the first), so the first mount of
such an imported connection ran a command on the user's computer. Linux was not affected (FUSE refuses `volname`,
the app does not add it there). Fixed at both ends: the connections check (`Connection::problem`,
`ServerEntry::unsafe_value_problem`) refuses a `,` in a mount point, and `sshfs_options` turns `,` and `\` (the
list's escape character) in the label into `_` whatever the path's origin – the name is only what Finder / Explorer
shows.

### 9. Remote shell quoting portable to fish (high)
`molecp_ssh::remote_cmd::quote` – the only quoting of values in remote commands (log scripts, SCP sources, the
server-side SQLite run) – used POSIX single quotes (`'` → `'\''`). ssh hands the command to the user's **login
shell**, and fish reads `\'` and `\\` inside single quotes as escapes: a value `\';id;#` ended the quote and ran `id`
(reproduced with fish 3.7; sh / bash / dash printed it literally). Such values come from AI assistants
(`search_logs` words, file paths) – prompt injection could run a command on a server whose login user has fish as
shell. `quote` now writes every backslash outside the quotes as `'\\'`, so no backslash ever stands inside a quoted
part; that means the same in sh, bash, zsh, dash, `BusyBox` ash, fish and csh/tcsh (36 round trips of hostile values
through sh, bash, dash and fish arrived unchanged). Not covered: Windows servers whose OpenSSH default shell is
`cmd.exe` or PowerShell – their quoting is different and was not examined (backlog).

### 10. ClickHouse table functions: quoted names and families (medium, item 2 was bypassable)
Item 2 matched only bare names: `` `url`(…) `` and `"url"(…)` (quoted identifiers, which `ClickHouse` accepts as
function names) and functions missing from the list (`gcs`, `executable`, `fileCluster`, `icebergS3`, …) passed.
The scanner now keeps a third view of the statement (`names`: like `code`, but quoted identifiers in plain text),
splits it into calls (`word(`) and refuses exact names plus whole families by prefix (`s3*`, `iceberg*`,
`deltalake*`, `azureblobstorage*`, `remote*`, …; `url` stays exact because of `URLHierarchy`). A list stays
incomplete by nature: `SECURITY.md` now names the real protection – a `ClickHouse` user without the `SOURCES`
privileges (`URL`, `REMOTE`, `FILE`, `S3`, …).

### Checked again, no change needed
psql / mysql / sqlite3 client commands (`\!`, `system`, `.shell` are refused by the check, mysql runs with
`--binary-mode`), the terminal scripts (every value through `shell_quote`, fixed interpreter), cloud `ProxyCommand`
and `ProxyJump` (names and instance ids only), curl configs on stdin (quoted; no body that starts with `@` – API
bodies are JSON or form-encoded, Monitor sends none), Monitor URLs (http / https only), API path parameters (`.` /
`..` refused), the web view (one `v-html`, escaped, fixed colors; no `:href` from data).
