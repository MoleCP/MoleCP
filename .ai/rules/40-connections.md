# connections.yaml (ADR 0033)

```yaml
format: molecp-connections        # first key – files are recognized by content, never by name
version: 1                        # newer versions are rejected (update the app); written as 2 when a module has data rules (ADR 0083)
scope: complete                   # store / "Complete" export; shared files: team | personal
team: sales                       # optional, suffix of a shared file
connections:
  # Jump hosts                    # `# <group>` lines are written per group (free comments are lost on save)
  - id: 7F3A2C1E-…                # stable UUID (generated for hand-written entries on load), never shown
    name: FinanceJump SalesJump   # ssh aliases; the first is the name (settings key)
    group: Jump hosts             # display only
    teams:                        # tags – a team export takes every connection with the tag
      - finance
    host: jump-host.example.com
    port: 2222
    jump-host: yes                # offered as `via` (flag, not a type – jump hosts show up in Connect)
    agent: yes                    # ForwardAgent
    control:
      master: auto
      path: /tmp/jp1-socket-%h:%p
      persist: 1h
    ssh:                          # optional, fixed allowlist (ADR 0056) – unknown keys refuse the file
      address-family: inet        # any | inet | inet6
      compression: yes
      connect-timeout: 20         # seconds 1–300; app default 10 (direct hosts only)
      keepalive: 30               # ServerAliveInterval, seconds 5–300; app default 15
      host-key-algorithms: ssh-rsa  # also pubkey-algorithms, kex-algorithms, ciphers – written as `+…` (only add)
    modules:
      - type: terminal
        teams:                    # optional (ADR 0063): only these teams of the connection – absent = all of them
          - finance
      - type: files
  - id: 91B20D4F-…
    name: reports1
    group: finance
    host: reports1.example.com
    via: FinanceJump              # alias of a connection with jump-host: yes
    hostkey: SHA256:…             # one value or a list (also public key lines)
    modules:
      - type: terminal
      - type: files               # browser over the SSH login; path = start folder (optional)
        protocol: scp             # optional: no SFTP subsystem – AI file access via ssh ls/find + scp (ADR 0037)
        ai: named                 # files, mount, folder: AI file access auto | named | off (files/mount default off)
        hidden-files: yes         # optional: share names starting with "." (default no)
        summaries: never          # optional: never | session | always – overrides AI Assistants → Access
        max-age: 48               # optional: hours – metadata age, overrides AI Assistants → Access
        max-file-size: 25         # optional: MB 1–100 – largest file read_file hands over, overrides AI Assistants → Access
      - type: files               # a further files module (ADR 0048) needs a name; `files` / `mount` are reserved
        name: logs                # own AI source files:reports1/logs, own browser button (`reports1+logs` in the UI)
        path: /var/log/reports
        ai: named
      - type: mount               # sshfs endpoint (`<name>-sftp` alias): remote path + mount point
        path: /mnt/reports
        mount: reports            # name below the mount folder or absolute/~ path
        endpoint:                 # optional: the files live on another host (former `sftp:` block with own host)
          host: sftp-reports.example.com
          port: 2221
          via: FinanceJump        # optional, default direct
          user: docs_reader       # optional – user/key/auth default to the connection's
          hostkey: SHA256:…
      - type: database
        name: mysql               # unique per connection; further databases are `<connection>/<name>` (ADR 0031)
        engine: mysql             # explicit: mysql | mariadb | postgresql | clickhouse | sqlite | mongodb | redis | elasticsearch – never guessed (ADR 0051, 0052, 0054, 0085)
                                  # sqlite: target = file path, process: auto (default: server if sqlite3 ≥ 3.37 there, else a copy) | server | local, cache-hours (no local-port/tls)
        local-port: 33238
        target: /var/run/mysqld/mysqld.sock   # socket or host:port
        data-tab: yes             # default yes
        ai: auto                  # auto | named (former `mcp: explicit`) | off
        exclude:                  # optional (ADR 0083): AI assistants never read these
          - finance.payment_data
          - '*.*.email'           # schema.table or schema.table.column, * = any (sqlite: schema main)
                                  # mongodb: the field at any depth; `shop.fs.files` is also the collection fs.files
                                  # redis: key patterns `session:*` and hash fields `user:*->password` instead
                                  # elasticsearch: index patterns `customers-*` and fields `customers->email`, `*->email`
        new-columns: review       # optional: new tables / columns wait for the user's review (not redis; mongodb: collections)
        tls: require              # optional (ADR 0047): prefer (default) | require | verify (PostgreSQL, host:port);
                                  # elasticsearch: prefer = http, require = https (what version 8 speaks)
        protocol: http            # optional, ClickHouse only (ADR 0052 addendum): native (default) | http – curl to the HTTP port (host:8123)
      - type: forward
        name: grafana
        scope: personal           # module scope: inherited from the connection; only team → personal
        local-port: 48300
        target: 127.0.0.1:3000
        open: http://127.0.0.1:48300/   # http/https only – a shared file never starts commands
      - type: mcp                 # remote MCP server (ADR 0034)
        name: common
        url: http://mcp.example.test:8080/mcp
        local-port: 48980         # set = through a tunnel of this connection; without host = direct only
        auth: oauth               # oauth (the server's own discovery) or any API login kind below (ADR 0034
                                  # addendum 2026-12-15) – values only in Your settings / the secret store
        client-id: shop-assistant # optional: a client registered for MoleCP instead of the dynamic registration
        callback-port: 8765       # optional (oauth, oauth-code, oidc): redirect http://localhost:8765/callback
                                  # (like Claude Code's --callback-port); absent = any free port on 127.0.0.1
      - type: logs                # a server log (ADR 0062), evaluated on the server – never copied whole
        name: access
        format: pattern           # json | logfmt | csv | pattern | text | table
        path: /var/log/nginx/access.log   # absolute; rotated copies (`.1`, `.2.gz`) read too (`rotated: no` = only this file);
                                  # `*` / `?` in the file name only = several logs as one (`/var/log/nginx/*.access.log`)
        pattern: '{remote_addr} - {remote_user} [{time:%d/%b/%Y:%H:%M:%S %z}] "{method} {path} {protocol}" {status} {bytes} {referer:quoted} {user_agent:quoted}'
                                  # csv: `columns` (else the header line), `delimiter` , ; tab |
                                  # table: `database` (a database module of this connection) + `table`, read with SQL
        time-field: time          # optional – else the first field that parses as a time
        ai: named                 # auto | named (default) | off
        mask-ips: yes             # optional: IP addresses masked in AI answers (the Data tab shows them)
        max-transfer: 500         # optional MB / max-time s / max-rows – override AI Assistants → Access → Logs
      - type: api                 # REST API from an OpenAPI / Swagger description (ADR 0060)
        name: billing
        base-url: http://127.0.0.1:8081/v2   # http(s), no query; with local-port through a tunnel of this connection
        local-port: 48991         # optional – without host = direct only
        spec: /v2/openapi.json    # path on the API, an http(s) URL (also another host – no login sent) or `file`
        auth: oauth-client        # none | api-key | bearer | basic | digest | ntlm | negotiate | oauth-client |
                                  # oauth-code | oauth-device | oidc | aws-sigv4 – values only in the secret store
        token-url: https://auth.example.com/oauth/token   # login URLs: https or loopback
        client-id: shop-assistant
        scopes:
          - billing.read
        ai: auto                  # auto | named | off
        exclude:                  # invisible to AI assistants and refused (operationId, METHOD /path, tag:name)
          - DELETE /**
        include:                  # exceptions to exclude
          - getInvoice
        exclude-fields:           # optional (ADR 0083): fields taken out of every answer for AI assistants
          - iban                  # a name at any depth, or the end of a path (customer.email)
```

- Log modules (ADR 0062): every value reaches the server only as a quoted positional parameter of a fixed script
  (`molecp_ssh::log_cmd`); patterns, field names and paths are checked by `molecp_core::log_format` (a path's `*` / `?`
  reach only the listing's `find -name`; every reading script takes concrete files and refuses wildcards)
  (`Connection::problem`). The mode is decided per run from what the server offers (jq ≥ 1.6 full, else reduced,
  no shell → SFTP only). The scripts must run with GNU, BusyBox **and** BSD tools (macOS / FreeBSD
  servers; the macOS CI runs `logs_local` against them): no `find -printf` / `stat -c` without a BSD fallback. Choose
  a tool variant by a probe, never by `variant1 || variant2` on the real command – a command that printed its output
  and still ended with an error (GNU find and one unreadable folder) runs twice (duplicates in "Detect Logs…",
  2026-12-15). The catalog (`catalog/logs-*.json`) holds structure only, never values.

- Teams per module (ADR 0063): a module's `teams` must be tags of its connection, never on a personal module
  (`Connection::problem`). A team export for team T (`sharing::export(…, for_team)`) takes only T's modules and leaves
  out connections without one (jump hosts still travel); importing a file with `team: T` keeps the local modules of
  other teams in their order (`sharing::merge_one`). Keep the `module teams:` self-test cases.

- Modules without a team yet (ADR 0078): `unassigned: yes` on a team module = nobody chose its teams – in no single
  team's export, only in a file without team filter (still marked). Never together with `teams` or `scope: personal`.
  Absent `teams` keeps meaning "all teams of the connection". New modules start unassigned when the connection has two
  or more teams (`emptyModule`). Change a module's teams in the UI only through `setModuleTeam` / `setAllTeams`
  (`stores/connections.ts`): without the last team it is unassigned, never "all". Keep the `unassigned module:` cases.

- Merging two connections (ADR 0086, `molecp_core::merge`): the modules of the connection that stays keep their order (forward
  keys), rules and AI access of a module both had only get stricter, inherited teams are written out. A **new setting keyed by
  connection or module** (settings.json, a file, a secret entry) must be moved in `commands/servers/merge.rs::apply_merge` (and
  `apply_renames` when keyed by name); a new module field needs its place in `merge::essence` / `combine`.

- API modules (ADR 0060): AI assistants read by default; write operations only after the user switches write access
  on for the module (AI Assistants → Sources → APIs) and confirms each call. Every operation is reviewed once (read / write /
  excluded); `exclude` from the file cannot be undone on a device. Device settings (`apiModules`: review, write
  access, client certificate / key / CA file) and login values (`api <connection id>/<module>` in `secrets.bin`)
  never go into the file. `mtls: yes` asks for a client certificate on the device (ADR 0070: a `.p12` / `.pfx` or PEM file, a macOS Keychain
  identity or a Windows store certificate – chosen per device in `TlsFiles`, never in the file).

- `cloud:` (ADR 0047) instead of a network route: `type: aws-ssm`, `region`, optional `profile`; `host` is the
  instance id (`i-…` / `mi-…`), no `via` with it. Rendered as a fixed `ProxyCommand` (`aws ssm start-session …`,
  `CloudProxy::proxy_command`) – a file never contributes a command; region/profile pass only as plain names. Such a
  connection may be a jump host for others (databases behind an SSM instance).
- `type: folder` (`name`, `path` absolute or `~/…`, the AI keys above, `ai` default auto) only in a connection without
  `host` – like an MCP server reached by URL (ADR 0037). A connection without host may hold only those two and SQLite
  database modules (a file on this computer, ADR 0052 – `Catalog::local_databases`, never an ssh entry).
- Login per connection (optional, also on jump hosts): `user`, `key` (IdentityFile + `IdentitiesOnly yes`),
  `auth: password` (`PubkeyAuthentication no` + keyboard-interactive/password). Fallback: the user's default SSH
  identity; a personal identity assigned to the connection wins (ADR 0030). Resolution exists once:
  `molecp_core::config::server_login` / `sftp_login`.
- An SFTP endpoint on another host is the mount module's `endpoint` (one connection with terminal + mount). A login
  that is only for files is a connection with a files module (+ optional mount) and no terminal (preset "SFTP
  account" = files only – browser and AI file access need no mount; one row in Connect).
- Your settings of a files / mount module (ADR 0048, `fileModuleSettings`, key `<server>/<files|name|mount>`): SSH
  identity, path, AI access – device only. A files module whose login differs logs in over `<id>-files[-<name>]`
  (app-internal config only, own master); the mount's identity wins over its endpoint login (`config::sftp_login`).
- `scope: personal` connections cannot contain team modules. Device settings (identity, ports, Connect selection,
  database logins, MCP review / write access) never go into the file; secrets never.
- The runtime works on `ServerEntry`, a projection (`Connection::server`); forwards = database + forward + tunnelled
  mcp modules in module order (forward keys `<id>#<n>` count in that order – keep module order stable).
- **Untrusted input:** shared files come from chat. `Connection::problem` rejects names/`via`/teams outside
  `[letters digits . _ -]` or starting with `-`, control characters / line breaks in any value (a literal block
  `host: |` would add `ProxyCommand` lines), values starting with `-`, a `host` / mount endpoint host outside
  `molecp_core::models::is_safe_host` (`[letters digits . _ - : %]`, no leading `-` – ssh puts `%h` into the jump's
  `ProxyCommand` / `-W [%h]:%p`, which the shell runs; ADR 0073), a `,` in a mount point (sshfs' `-o` list – `volname`
  becomes an option of its own, e.g. `ssh_command`; ADR 0073 addendum), non-http(s) `open`/`url`, duplicate module names,
  team modules in personal connections, MCP-only connections with other modules; `ConnectionsFile::problem` checks
  unique names/ids and that `via` names a jump host. `ServerEntry::unsafe_value_problem` repeats the host check and
  `config::single_line` stays as defense in depth. Keep all of it when adding fields, plus self-test cases.
- Only connections files are read (import, CLI). The former servers.yaml format is gone completely (2026-11-28): no
  import, no reader. Inline test fixtures and self-test cases use `connections::servers_of` (connection items without
  the file header, checked like an import).
- Own parser (`molecp_core::yaml`): block style only – maps, lists, scalars, quotes, comments, literal blocks. Values
  with `: `, ` #`, leading special chars or yes/no-like words are quoted by `yaml::quote`.
- Every format change: round trip (`--render-yaml` twice → identical; `tests/regression.sh` also checks the repo file),
  config comparison per alias (`ssh -G`) against the previous output.
- glossary.yaml (same parser): `term` (required), `topic`, `aliases`, `description`, `instructions`, `always: yes`
  (team rule), `scope` (connection or `connection/module`, one value or a list – ADR 0042), `tables` (`schema.table`
  or `{table, source}` bound to a database), `columns`, `example` (literal blocks, read verbatim). Scope and source
  values are names (`glossary::SourceScope::parse`) – a file with anything else is refused. A file dedicated to a
  connection/database starts with `scope:` and holds its terms under `terms:` (ADR 0044; a term's own scope must lie
  inside it); without `scope` it stays a plain list. Round trip: `--render-glossary` twice.
- Remote MCP over `http://` to another machine without a tunnel is a warning (`connections::is_unencrypted_mcp_url`
  – import review, AI Assistants → Sources, editor); OAuth endpoints from the server's metadata must be https / loopback /
  the MCP host when it is http already (`remote::login_endpoint_allowed`). `control.path` outside `~/`/`%d/` is an
  import risk (ADR 0046).
- Local port conventions: MySQL forwards 33xxx, other services 48xxx, remote MCP 489xx. Avoid
  well-known local ports (5432, 3306).
- Everyone should use the same local ports: per-user port changes exist but are **not documented** for users. For
  "port in use" point to the blocking process (`lsof -nP -iTCP:<port> -sTCP:LISTEN`).
