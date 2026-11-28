# Connections & modules (Servers tab redesign)
Status: phases 1–5 implemented (2026-11-24, ADR 0033 / 0034) – not yet installed or tested in the real app; the Data
tab tool browser and MCP servers as Data tab sources followed on 2026-11-25 (ADR 0036); phase 6 is open (see Open
points).

## Goal
"Basically these are connectors … a step-by-step config … You press 'New Server' … then it asks what kind it is"
(2026-11-24, translated). The Servers tab becomes **Connections**: a connection says *how* to reach
something, its **modules** say *what* to do there. Creating goes through a short wizard, the list shows finished
connections compactly (module chips, details as hover tooltip). It must stay universal – the app is meant for a broad
audience later, not only the current team setup.

## Model
- **Connection** – stable `id` (generated, never shown), `name` + aliases (ssh host aliases), `group` (display
  only; former "department"), `teams` (tags, a connection may belong to several), `scope` (team | personal).
  Transport:
  - SSH: `host`, `port`, `user`, `key`, `auth`, `hostkey`, `via` (former `proxy`, any connection with
    `jump-host: yes`), control options. `jump-host: yes` = offered as jump host to others; it is a flag, not an
    exclusive type – a jump host shows up in Connect with terminal + files like any host.
  - Direct (no SSH): `url` / `host:port` – e.g. a remote MCP server behind a domain.
- **Modules** (list on the connection; scope inherited from the connection, switchable team → personal only):
  | Type | Fields (sketch) | Shows up as |
  |---|---|---|
  | `terminal` | – (`shell: no` for sftp-only accounts = module absent) | terminal button |
  | `files` | `path` | file browser |
  | `mount` | `path`, `mount` | mount switch |
  | `database` | `name`, `engine` (explicit, no guessing), `local-port`, `target`, `data-tab`, `ai` (auto/named/off) | tunnel, Data tab, MCP |
  | `forward` | `name`, `local-port`, `target`, `open` (http/https URL only) | tunnel + "Open" |
  | `mcp` | `url` or `local-port`/`target`, `auth` (none/oauth) | MCP gateway, Data tab source, catalog |
  | `folder` (later, own session) | local path or a `mount` module of an SSH connection | Data tab source, catalog |
- An SFTP endpoint on another host becomes its own connection (SFTP account preset: files + mount, no terminal).
- **Device settings** stay in `settings.json` and are never exported: SSH identity / key path, port overrides,
  Connect selection, database logins, MCP write access. Secrets only in the secret store, never in any file.

## File format
One format for the app's store and for shared files (own YAML parser, block style only – no flow lists):

```yaml
format: molecp-connections
version: 1
scope: team            # shared files only: team | personal | complete
team: sales            # shared team files only
connections:
  - id: 7f3a2c1e-…
    name: finance-jump
    group: Jump hosts
    teams:
      - finance
      - sales
    host: jump-host.example.com
    port: 2222
    jump-host: yes
    modules:
      - type: terminal
      - type: files
  - id: 91b20d4f-…
    name: reports1
    group: finance
    teams:
      - finance
    host: reports1.example.com
    via: finance-jump
    modules:
      - type: database
        name: mysql
        engine: mysql
        local-port: 33238
        target: /var/run/mysqld/mysqld.sock
        data-tab: yes
        ai: auto
      - type: forward
        name: grafana
        scope: personal
        local-port: 48300
        target: 127.0.0.1:3000
        open: http://127.0.0.1:48300/
```

- App store: `connections.yaml` in the data folder (0600), team + personal entries together (`scope` per entry).
- Shared files: `connections_team[_<suffix>].yaml`, `connections_personal[_<suffix>].yaml`,
  `connections_complete[_<suffix>].yaml`. The app recognizes a file by its header, never by its name (names change on
  the way: "… (1).yaml").
- No in-app converter (app not published; nobody built an own `servers.yaml`): the repo `servers.yaml`, the test
  fixtures and `testenv/dev-servers.yaml` are converted once; reading the old format is removed.

## Decisions (user, 2026-11-24)
- Wizard only for creating (step 1 type preset: Server, Jump host, Database, SFTP account, MCP server, Import;
  2 connection + Test Login with "pin this host key"; 3 modules; 4 name, group, teams, scope). Editing = flat form.
- Generic `forward` module with an action so users extend it themselves. Actions from shared files open **URLs
  only** (http/https) – a shared file must never start commands; commands at most as a device setting.
- Team first, personal possible: editing a team connection is a team change; personal = whole connection or extra
  modules; a personal connection cannot contain team modules. Passwords never in a connections file.
- Teams are tags; "Department" → "Group". Several team files; export per team.
- Sharing: select connections, buttons with icons **Personal / Team / Complete**, file name prefilled
  (`connections_team.yaml`), suffix field with live preview. Kept apart from the SSH config export ("SSH Config").
  A personal module is always exported with its parent connection.
- Import: dialog "My file – import" / "Foreign file – review". Review highlights risky parts (URLs to open, external
  MCP domains, `via` targets, missing host key pins, MCP write hints, connections that would be overwritten – with a
  diff) and allows editing blocks before importing. Validation runs in both paths (the review is UX, not the guard).
  A module whose connection is missing: notice with "Skip" / "Take over connection" (as a personal copy), icons.
- Remote MCP via **gateway**: Claude talks to `molecp-cli --mcp`, MoleCP forwards the remote tools, opens the tunnel
  when needed and routes via the data catalog. Read access by default; write access optional, device-local, with a
  warning when enabled.
- Names: "Connections" / "Modules". Icons wherever they help (rule in `rules/00-project.md`).
- Stable ids instead of "first alias = id": renames no longer migrate favorites, selections, logins, catalogs.

## Steps
Before starting: ask the user for a snapshot (`../_OLD/`, rules/15 – large refactoring).

Phase 1 – model, format, conversion (no UI change yet)
Approach (2026-11-24): strangler – the new `Connection` model and `connections.yaml` replace servers.yaml as the
stored format, the runtime keeps `ServerEntry` as a **projection** of the connections (engine, data, ssh, config
rendering unchanged in phase 1); consumers move to modules in phase 3. Ids live in the file from the start (import
merge, personal modules), settings stay keyed by name until phase 3 (the existing rename migration covers renames).
An own SFTP host stays part of its server as the mount module's `endpoint` (first built as an own connection
`<server>-sftp`, merged back on the user's request on 2026-11-24 – ADR 0033). Golden configs are byte-identical.
The Servers tab editor keeps its drafts in phase 1 and saves through the connections writer (ids kept by
`originalID`); phase 2 replaces it.
- [x] ADR: connections format, stable ids, scopes/teams, device settings (supersedes parts of 0010, 0011, 0021,
      0031 naming; `rules/40-connections.md` → `40-connections.md`).
- [x] `molecp-core`: new model (`Connection`, `Module` enum, `Scope`, `Transport`), reader/writer on `yaml.rs`,
      validation (extend `unsafe_value_problem` to every field; `open` http/https only; `via` must name a
      jump-host connection; module names unique per connection), id generation (UUID like `data/src/ids.rs` – move
      to core if needed).
- [x] Port consumers from `ServerEntry` (config rendering, `server_login`/`sftp_login`, engine `servers.rs`,
      `DatabaseSource`, catalog `categories`/`favorites`, data `control`/`updater`, ssh `host_keys`/`login_context`,
      app commands, CLI `--print`/`--render-yaml`).
- [x] One-time conversion (temporary helper, removed afterwards): repo `servers.yaml`, `tests/fixtures/*.yaml`,
      `testenv/setup.sh` output. **Golden ssh configs must stay byte-identical** after the conversion.
- [x] Remove the external servers file: `serversPath` setting, "set as servers file" in the Servers tab, reload
      on file change – data only via import / export (decided 2026-11-24).
- [x] Settings migration at load: keys by server name → connection id (`connectServers`, `selectedServers`,
      `favoriteGroups.serverIDs`, `identityAssignments`, `databaseLoginAssignments`, port/mount/user overrides);
      catalog files `catalog/<name>[@<forward>].json` → by id. Colleagues' beta settings must survive.

Phase 2 – Connections tab
- [x] List: groups, one row per connection (type icon, name, "via …", module chips/icons, personal marker, team
      tags), hover tooltip with module details, filter by team. Icons added to `components/ui/Icon.vue`.
- [x] Wizard (4 steps above) incl. Test Login and host key pinning from the test login's `Server host key:` line;
      optional module detection after the test login (later step, read-only, on click).
- [x] Edit form: connection section + one block per module (scope switch per module, add/remove module).
- [x] Group management (rename of `DepartmentManager`), device settings section reworked (user OK to apply own UI
      ideas directly).

Phase 3 – Connect tab and menu bar panel
- [x] Logins without a terminal (`PermitTTY no`, `no-pty`, `restrict` – existing team servers) work for tunnels,
      master, Test Login, browser and mounts (checked 2026-11-24); they just get no `terminal` module.
- [x] Rows per connection with one action per module (multi-line where a connection has several databases or
      forwards); jump hosts with terminal + files; `forward` "Open" action.
- [x] Data tab: database sources from `database` modules with `data-tab: yes`; MCP scope from `ai`.

Phase 4 – share and import
- [x] Export dialog: connection selection, Personal / Team / Complete, team suffix with live file name preview.
- [x] Import dialog: mine / foreign; review with risk list and editable blocks; merge by id with diff; missing parent
      → Skip / Take over. Pure merge/risk logic in a pure crate with self-tests.

Phase 5 – remote MCP gateway (own ADR first)
- [x] ADR: new dependencies (HTTP client, TLS via rustls, OAuth 2.1 PKCE + loopback redirect, dynamic client
      registration), tokens in the secret store, gateway write access (extends ADR 0015/0025).
- [x] Transport: direct URL or through a tunnel of the connection; streamable HTTP client.
- [x] Gateway in `molecp-data::mcp_stdio`: list remote tools (prefixed per connection), forward calls, read-only by
      default, write tools only when enabled on this device + approval per call in the app.
- [x] Catalog from `tools/list` / `resources/list`; `find_data` routes to remote tools; Data tab "tool browser"
      (form from the input schema, JSON rows as a table).

Phase 6 – later, separate session: `folder` module (local folder, Dropbox, mounted SFTP folder – mounts it first),
filling the catalog from files.

Every phase: CHANGELOG entry, layout table in rules/00, rules/40 rewrite, testenv README, AGENTS.md/CLAUDE.md
pointers in sync.

## Verification
- `tests/regression.sh`: converted fixtures render the same ssh configs as before (golden unchanged), new
  round-trip golden for the connections format (`--render-yaml` twice → identical), self-tests for validation,
  scope rules, merge/risk logic.
- Settings migration: copy of the user's `settings.json` + converted file → favorites, selections, logins,
  catalogs still assigned (back up / restore per rules/10).
- UI with `npm run dev` + mocks (mocks updated), real app screenshots per rules/10.
- End-to-end against `testenv/`: jump host terminal/files, mounts, databases, the OAuth "common" MCP server through
  the gateway.
- Not testable by me: security key / PIN flows on colleagues' machines, Linux desktops – name them at delivery.

## Decided open points (user, 2026-11-24, fourth round)
- No external servers file any more (`serversPath` goes away): the app keeps its own store; data only gets in and out
  via import / export.
- Favorites point to connection + module (a whole connection = all its modules); "n/m" counts modules.
- A jump host may carry every module type – the flag only offers it as `via`.
- Remote MCP tools: the server's `readOnlyHint` is only a suggestion. On first connect the user confirms / corrects
  the classification (stored on the device); a changed tool list (new tool, changed description or schema) blocks
  the affected tools until confirmed again; write tools stay blocked while write access is off.
- Direct database connections without SSH: later (after phase 5); until then the wizard offers databases over SSH
  only.
- Shared personal files are named `connections_personal[_<suffix>].yaml`.

## Open points
- Done 2026-11-25 (ADR 0036): remote MCP servers are Data tab sources (table list / structure / query through the
  reviewed tools) with a Tools pane (form from the input schema, answers as grid / JSON / text). Verified end to end
  against `testenv/mcp/server.py` (`data/tests/remote_e2e.rs::data_tab_through_mcp`); not yet tried in the installed
  app.
- Remote tools in the catalog are a tool cache (`catalog/mcp-*.json`) matched by keywords; no ranking with the
  glossary yet.
- Not verified in the real app (needs an install with the user's OK): wizard + Test Login against real hosts, import of
  the converted team file, Connect rows of jump hosts, OAuth login through a tunnel (http URL → 127.0.0.1:<port>),
  write approval dialog. The gateway itself is verified end to end with `data/tests/remote_e2e.rs` against
  `testenv/mcp/server.py` (local, direct URL).
- Phase 6 (local folders as data source) – separate session.
