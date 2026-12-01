# 0048 Several files modules per connection; your own login, path and AI access per files / mount module
**Status:** accepted (2026-12-01, extends 0033, 0035 and 0037)
**Context:** The user wanted assistants to read log folders on a server without opening the shared folder up to
everything: "link log files into a home folder so MCP can read them" (translated). Following links stays refused
(ADR 0046 – a link leads out of the shared folder, and on a shared server anyone with write access to the folder can
plant or swap one). The clean way is a source whose root *is* the log folder – but a connection had one `files`
module only. Second wish (translated): "allow a completely different personal configuration for the module – today
you cannot override the password / key of the login personally". A connection's identity (ADR 0030) already replaces
its login, but not per module, and a mount endpoint with its own `user`/`key`/`auth` could not be changed at all
(only the SFTP user).
**Decision:**
- **Several `files` modules:** one may stay unnamed (the former single module – unchanged ids and settings); every
  further one needs a `name` (unique among the connection's module names, `[letters digits . _ -]`, no leading `-`;
  `files` and `mount` are reserved – keys of the unnamed module and of the mount's file source). Each is its own AI
  file source `files:<connection>/<name>` with its own path, `ai`, hidden-files / summaries / limits, and its own
  browser button in Connect (tooltip = the name), panel menu item and Linux tray item. UI references address it as
  `<connection>+<name>` (the module separator of tunnel keys; connection names never contain it), so the browser
  commands kept their `{server, sftp}` shape. A personal module (`scope: personal`) can be added to a team
  connection like any other module and survives team imports (ADR 0033).
- **Your settings of files and mount modules** (`fileModuleSettings` in settings.json, key `<server>/<module key>` –
  `files`, the name or `mount`; renames follow): an **SSH identity** as the module's login (user + key or
  password, ADR 0030), a **path** (start folder / the mount's remote path – also the AI root) and the **AI access**
  (`auto | named | off`, switches a module on or off as a source on this device; every access still needs the
  user's approval). Never written to connections.yaml or exports.
- **Own login = own host alias:** a files module whose resolved login differs from the connection's logs in through
  `<id>-files` / `<id>-files-<name>` (only in the app-internal config, like tunnel aliases) – its own ControlMaster,
  its own PIN / touch; the same login keeps sharing the connection's master (no extra touch). The mount endpoint keeps
  `<id>-sftp`; your identity there wins over the endpoint's `user`/`key`/`auth` (the SFTP user override still wins
  for the user) and gives the mount its own master. `uses_security_key`, key removal and network change know the new
  aliases (unknown aliases count as "uses the key" – the safe side).
- Paths are validated like the other personal fields (one line, no leading `-`); remote paths still reach a shell only
  through `remote_cmd::quote` (SCP) and sshfs as `<alias>:<path>`.
**Consequences:** "Logs only" is a second files module with `path: /var/log/app` and `ai: named` – no links, no
widening of the existing source. A colleague with another account on the same server assigns an identity to the
module instead of copying the connection. Reading stays read-only: the file tools have no write operation
(`RemoteFiles` = open / list / stat / read; SFTP files are opened read-only).
**Rejected:** following symbolic links (see Context); a login (`user`/`key`/`auth`) inside the shared files module
(key paths differ per device, and logins are personal – identities already exist); several mount modules (one mount
point per connection keeps the Connect row and the `-sftp` alias simple – not asked for).
