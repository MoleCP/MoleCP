# Setup wizards, ssh config import, AI clients in one place
Status: done in code (2026-12-03) – real app and guide screenshots not checked yet

## Goal
User (2026-12-03, translated): mockups for a setup wizard – one for the general setup, one for new connections
(`mockups/setup-wizards.html`). Follow-ups from the review of the mockup:
- Never scan the user's computer or a server without their consent / without them noticing – reading keys in
  `~/.ssh`, the ssh config and looking for databases on a server happen only on an explicit click.
- "Import servers from ~/.ssh/config" as a function, following `Include`; every imported host can be marked
  Team/Personal and get team tags.
- Beginners need explanations (Security step, AI auto/named/off, Group vs Team).
- More AI clients (Codex, Copilot, Antigravity, …), maintained in **one** place instead of many files; activity log
  retention as a dropdown, default 1 day, still off.
- New connections work differently per type (a local folder has no host); every local path can be picked with the
  Finder / file manager.

## Decisions (user, 2026-12-03)
- **Consent before reading (new ADR 0055):** the app lists or reads nothing of the user's own setup (`~/.ssh` keys,
  `~/.ssh/config` + includes) and probes nothing on a server unless the user clicked for exactly that – and it asks
  **every time** (no remembered consent). Applies to the wizards and to the existing places:
  - Key menu (`KeyFileField`, Settings → Identities, connection editor): today `ssh_state::private_keys` runs on every
    load of the settings / editor payload → removed from the payloads; the menu shows "Choose key file…" and
    "Show keys in ~/.ssh" (lists on that click only, names with a `.pub` next to them, private keys never read).
  - Database detection on a server ("Look for databases") is **dropped**.
  - Test Login stays (it is a click; it already runs `exit` on the server).
- **ssh config reader follows `Include`** like ssh: global and inside `Host` blocks, glob patterns, relative paths
  from `~/.ssh`, nested with ssh's depth limit (16), files read through symlinks. Today `Engine::ssh_state` reads
  `~/.ssh/config` + every `~/.ssh/conf.d/*.conf` (also when not included) and never follows other includes → the
  export conflict check (foreign `Host` patterns) uses the same reader afterwards. Parsing is pure (`molecp-core`,
  file loading passed in), self-test cases.
- **Import from ~/.ssh/config:** list concrete `Host` aliases (no wildcards / negations), per row: checkbox,
  Team / Personal, team tags, group. Taken over: `HostName`, `Port`, `User`, `IdentityFile`, `ProxyJump` (→ `via`;
  the jump host is imported too and flagged `jump-host`, or an existing connection with that name is used),
  `ForwardAgent`, `LocalForward` (→ forward module). Never taken over: `ProxyCommand`, `LocalCommand`,
  `PermitLocalCommand`, `Match` blocks, `Host *` defaults, `RemoteCommand` – a file must not contribute commands
  (ADR 0033); shown as "not taken over". Result runs through `Connection::problem` / the import review like a file.
  Hosts that look like no server login (`github.com`, `gitlab.*`) are unticked by default. Modules: terminal + files.
- **Name check:** today only the first name of a connection is checked across connections; every alias (and the
  derived `<id>-sftp` / `<id>-files-<name>` / `<id>+<module>`) must be unique → `ConnectionsFile::problem` + cases.
- **AI clients in one place:** one descriptor table in `molecp-data::registration` (id, display name, detection,
  config path per OS, format, setup kind: *copy command* when the client has a CLI, else *edit file on click*,
  running-check) – Settings → MCP, the setup wizard, requirements, reset, diagnostics and the guide's list read it;
  the frontend renders the rows from the status list instead of one hand-written row per client.
  New clients (formats/paths verified before implementing):
  - Codex (CLI, IDE extension, ChatGPT desktop share `~/.codex/config.toml`, TOML → **copy command**
    `codex mcp add MoleCP -- '<binary>' --mcp`, no TOML writer; status by a line-based read of `[mcp_servers.MoleCP]`).
  - GitHub Copilot CLI (`~/.copilot/mcp-config.json`, `mcpServers`, `COPILOT_HOME`) – edit on click.
  - VS Code / GitHub Copilot in VS Code (user `mcp.json`, top-level `servers` → new `ConfigFormat`; check whether
    `code --add-mcp` exists in the installed version → copy command instead).
  - Antigravity (`~/.gemini/config/mcp_config.json`, `mcpServers`; older builds used another folder – verify).
  - Gemini CLI (`~/.gemini/settings.json` `mcpServers` / `gemini mcp add`) and Windsurf
    (`~/.codeium/windsurf/mcp_config.json`) – same mechanism, cheap to add.
- **Activity log retention:** dropdown 1 / 3 / 7 / 14 / 30 days, default **1**, logging stays off by default. Settings
  → MCP and the wizard use the same values; an existing stored value stays (also one not in the list).
- **Setup wizard:** shown only on a real first start (no `connections.yaml`, no `settings.json` – also after a full
  Reset) + "Run Setup Again" in Settings → General. Steps: Welcome, Requirements, SSH identity, Connections (import
  file / import from ~/.ssh/config / create / later, Connect selection per group), Security, App (appearance applies
  live), AI assistants (optional), Done.
- **Explanations:** one always-visible sentence in plain language per option + an ⓘ tooltip (`v-tip`) with the
  details. Covers the Security step ("Remember", auto-fill, lock), AI access auto/named/off, Group (only how
  Connect groups rows) vs Team (tags that decide which connections a team export contains), Scope.
- **New connection wizard per type** (presets as today):
  - Server / Jump host / SFTP account: name, host, port, via, login (your identity / own key / password), Test Login,
    pin host key → modules → sharing.
  - Database: first "On a server (via SSH)" or "Local SQLite file"; the local file needs no host or login.
  - Local folder: name, path (Choose…), AI access – no host, no login, no modules step.
  - MCP server: URL first, SSH only for a tunnel.
  - Import from ~/.ssh/config as a further entry (see above).
  - Dropped: "Add to favorites", "Connect now", database detection. Kept: "Show in Connect" (default on).
- **Local paths always with a picker** ("Choose…"): key files, folder, SQLite file (exist), **mount point** (new),
  glossary (exists); the wizards reuse the same commands (`choose_key_file`, `choose_folder`, `choose_database_file`).

## Steps
- [x] Mockup: apply the decisions (explanations + ⓘ, live appearance, client list, log dropdown, per-type flows,
      no favorites / connect now / DB detection, import with Team/Personal + tags).
- [x] ADR 0055 "Read the user's setup only on request"; rule line in `15-coding.md`.
- [x] Keys on request: drop `available_keys` from the settings/editor payloads, command `list_ssh_keys`, `KeyFileField`
      + Identities button; mocks.
- [x] `molecp-core` ssh config reader (Host blocks, Include resolution with injected loader, unsupported keywords)
      + self-test cases; `Engine::ssh_state` foreign patterns through it (golden output unchanged).
- [x] Import from ~/.ssh/config: command (read on click), mapping to connections, import dialog rows with
      Team/Personal, tags, group; review + validation; connection wizard entry.
- [x] Unique aliases: the editor already checked every alias across connections (`ConnectionDraft::problems`);
      added: an alias twice in one connection, and a name clashing with a mount's `<name>-sftp`. Kept out of
      `ConnectionsFile::problem` on purpose – a stricter load check would make existing stores unreadable.
- [x] AI client table in `registration.rs`; status list + generic setup command; `McpPane.vue` rows from the list;
      reset / requirements / diagnostics from the table; new clients; `mcp_log` retention values + default 1.
- [x] Connection wizard: per-type steps, explanations, mount point picker, sharing step without favorites.
- [x] Setup wizard window (first start detection, "Run Setup Again"), steps as above.
- [ ] Guide (wizards, import, client list – mock screenshots), CHANGELOG, `00-project.md` layout rows.

## Verification
- `tests/regression.sh`, cargo fmt/clippy/test, `npm run build`; self-test cases for the config reader (includes:
  globs, relative, nested, loop/depth limit, `Include` inside `Host`), import mapping (refused keywords) and
  aliases.
- No file access before a click: test that loading settings/editor payloads does not list `~/.ssh` (isolated home).
- Registration per client against a temp home (write, status, outdated entry, reset removes it).
- UI against the mocks (light/dark, macOS/Linux); real app: first start with an empty data folder (backup of the
  user's files first), Run Setup Again.
- Not testable here: the clients' own behavior after registration (each client must be started once by the user).

## Open points
- Settings → SSH Export reads `~/.ssh/config` when the section opens (Include check, foreign patterns): keep as part
  of the export the user opened, or also behind a click?
- VS Code: copy command (`code --add-mcp`) or edit the user `mcp.json`; Copilot CLI key `mcpServers` vs `servers`.
- Order: suggestion – ADR + keys on request + config reader first (small, independent), then AI clients, then the
  two wizards.
