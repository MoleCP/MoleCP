# Test environment (Docker)

Small Docker setup with SSH hosts, file accounts, MySQL, PostgreSQL, MCP servers and an internal web app, filled with
dummy data, so the app can be tested without production servers – on macOS and on a Linux desktop. About 1.5 GB RAM (1 GB of it Elasticsearch).

Names say what a thing is. Containers: `ssh-*` = SSH hosts, `sftp-only` / `scp-only` = file accounts, `db-*` =
databases, `mcp-*` = MCP servers, `api-*` = REST test API, `web-internal` = a web app only reachable inside the
network. Connections:
`dev-<target>-<login>` (e.g. `dev-mysql-key` = the MySQL host with the test key, `dev-mysql-yubikey` = the same host with
your security key).

```
            127.0.0.1 (BIND)                              internal network "backend" (no ports, no internet)
  ┌─────────────────────────────────────┐        ┌───────────────────────────────────────────────────────────────┐
  │ ssh-jump         :42122 key/sec. key│─jump─▶ │ ssh-mysql.molecp.test ── socket ──▶ db-mysql (MySQL 8.4)        │
  │ ssh-multidb      :42124 password,   │        │ ssh-postgres.molecp.test ── tcp ──▶ db-postgres (PostgreSQL 17) │
  │                         passphrase  │        │ mcp-oauth.molecp.test:8080  common MCP (OAuth) ─▶ db-mysql       │
  │ sftp-only        :42125 SFTP only   │        │ web-internal.molecp.test:8080  internal web app (static page)   │
  │ api-rest.molecp.test:8080  REST test API (bearer, via jump)     │
  │ scp-only         :42126 no SFTP     │        │ ssh-multidb ── tcp ──▶ db-mysql, db-postgres;                    │
  │ ssh-noforward    :42127 no forwards │        │             ── socket ──▶ db-mysql-authsocket (auth_socket only) │
  │ ssh-otp          :42128 key + code  │        │ ssh-noforward ── (every forward refused) ✕ web-internal         │
  │ ssh-nologin      :42129 nologin     │        │ ssh-nologin ── tcp ──▶ web-internal                             │
  │ ssh-logs         :42130 logs + jq   │        │                                                               │
  │ ssh-logs-nojq    :42131 logs, no jq │        │                                                               │
  │ mcp-oauth-public :42180 MCP (OAuth) │        └───────────────────────────────────────────────────────────────┘
  │ mcp-open-public  :42181 MCP, no auth│
  │ api-rest-public  :42190 REST API    │
  └─────────────────────────────────────┘
  local folder: testenv/local-files (dev-local-folder, no container)
```

## Start

```bash
testenv/setup.sh                       # everything: keys, .env, dev-connections.yaml, containers, login check
testenv/setup.sh --credentials         # print again what to enter in the app
testenv/setup.sh --check               # only check the running containers
```

`setup.sh` writes the files, recreates the containers with the current `.env` (a plain `docker compose restart` keeps
the old environment – the password did not match after a new `.env`, Linux test 2026-11-25), resets the database
volumes (dummy data; users and passwords are created only on a fresh volume) and then logs in to every test server
the way the app does. "All checks passed" = the servers work; what it prints at the end is all that has to be entered
in the app. `--keep-data` keeps the database volumes, `--no-start` only writes the files (Docker on another machine).

The containers have no restart policy: they do not come back when Docker starts. Start them when you need them and
stop them afterwards (data and keys stay):

```bash
cd testenv && docker compose up -d     # start (after the first setup.sh)
cd testenv && docker compose stop      # stop
```

Linux desktop: `testenv/setup-linux.sh` first – it checks and (after asking) installs OpenSSH/libfido2, sshfs,
database clients, Docker (service + group) and checks Secret Service, tray host and security key.

Your **security key**: `setup.sh` allows the public key in `keys/security-key.pub` (or `~/.ssh/*_sk.pub`) on every
SSH host. A passphrase-protected key file has no `.pub` – create it once and rerun the setup:

```bash
ssh-keygen -y -f ~/.ssh/id_ed25519_sk > testenv/keys/security-key.pub
```

**Use the servers in the app**

- **Dev Mac / any machine**: Settings → Connections → *Import…* → `testenv/dev-connections.yaml` (*My file – import*). All
  dev connections carry the team tag `dev` and fixed ids (a re-import updates them). Export your real team with the
  team filter, so the dev connections never reach colleagues or the team's `connections.yaml`.
- Glossary for the MCP tests: Data tab → Glossary → choose `testenv/dev-glossary.yaml`.

Passwords are test values in `testenv/.env` (0600). `docker compose down -v` deletes the data (it is recreated on
the next `up`); keys and `.env` stay.

## What can be tested

| Connection (group) | Login | Tests |
|---|---|---|
| `dev-jump-yubikey` + `dev-mysql-yubikey` (dev-yubikey) | security key (default identity, Settings → SSH), jump host 1/2 + server 2/2 | PIN/touch/cancel per hop, touch banner + hand icon, key removal → disconnect, MySQL **over the socket** (`/var/run/mysqld/mysqld.sock`), common MCP through a tunnel, mount of **another host** (`sftp-only`, mount module with `endpoint`, sshfs `molecp-dev-sftp-only`) |
| `dev-jump-key` + `dev-mysql-key`, `dev-postgres-key` (dev-key) | test key `keys/id_ed25519_dev` | the same without a security key (colleagues, Linux), PostgreSQL over host:port (databases `webstats`, `crm` → catalog `database.schema.table`), **SQLite** (`~/files/data/shop.db` on `ssh-postgres`: module `shop-sqlite` read on the server, `shop-sqlite-copy` as an encrypted local copy, 1 h cache), **ClickHouse** (`db-clickhouse`, module `clickhouse`, local port 48902, database `analytics`, login `dev` / `DEV_DB_PASSWORD` with write grants – `readonly` must refuse writes; module `clickhouse-http`, local port 48905: the same over the HTTP interface with curl, `protocol: http` – no clickhouse-client needed, e.g. on Windows), **MongoDB** (`db-mongo`, module `mongodb`, local port 48903, database `shop` with collections `customers`, `orders`, view `paid_orders`; login `dev` / `DEV_DB_PASSWORD`, database `admin`, readWrite on purpose – the request check must refuse writes), **Redis** (`db-redis`, module `redis`, local port 48904, keys of the shop in db 0 (hashes, strings with TTL, list, set, sorted set, stream) and db 1; ACL login `dev` / `DEV_DB_PASSWORD` with every command on purpose – the allowlist must refuse writes; read with MoleCP's own RESP client, no redis-cli needed), **Elasticsearch 8** (`db-elastic`, module `elasticsearch`, local port 48906, `tls: require`: HTTPS with a self-signed certificate like a new installation; index `customers`, alias `orders` over two numbered indexes, data stream `app-events`; login `dev` / `DEV_DB_PASSWORD` with every right on the indexes on purpose – the request check must refuse writes; `reader` with the same password may only read; about 1 GB of memory), SFTP / sshfs on the server itself via the jump host, file browser; **AI file access**: `dev-mysql-key` files `ai: auto` + mount `ai: named` (read over SFTP, never through the mount), `dev-postgres-key` files `ai: named`, `hidden-files: yes`, `max-age: 1` |
| `dev-multidb-password` (dev-password) | password `DEV_SSH_PASSWORD`, user `pwuser` | password dialog, "Remember in Keychain", wrong password → removed + asked again, `ai: named` (left out of find_data); **multi-database host** (ADR 0031): `mysql` (MySQL over host:port, password login), `postgres` (PostgreSQL, password login), `mysql-socket` (second MySQL, only over its socket with `auth_socket` – no login, the SSH user is the database user) → Data tab shows `dev-multidb-password`, `· postgres`, `· mysql-socket`, each with its own login picker |
| `dev-mysql-passphrase` (dev-password) | key with passphrase `DEV_KEY_PASSPHRASE` | passphrase dialog, local verification (`ssh-keygen -y`), Keychain auto-fill, file browser |
| `dev-sftp-only` (dev-files) | test key, user `upload` (chroot, no shell) | **SFTP account without a mount**: only a files module – file browser and AI file access over SFTP, no sshfs/FUSE; `summaries: session` (asked once per session) |
| `dev-scp-only` (dev-files) | test key | **server without SFTP subsystem**: files module with `protocol: scp` – AI file access lists with `find`/`stat` (BusyBox, no `find -printf`) and reads with `scp -O`; `summaries: never`. The file browser cannot work here (it needs SFTP): Connect shows its button greyed out with the reason |
| `dev-local-folder` (dev-files) | none | **local folder** module (`testenv/local-files`, no SSH): access dialog, metadata, hidden `.private/` and `.env.sample` stay out, `max-age: 72` |
| `dev-mcp-oauth-direct` (dev-mcp) | OAuth in the browser, user `dev`, password `DEV_MCP_PASSWORD` | MCP-only connection **without SSH**: the common MCP server once more as `mcp-oauth-public`, reachable by domain at `http://mcp.molecp.localhost:42180/mcp` (`*.localhost` = 127.0.0.1 without `/etc/hosts`; with `--host` the given address) – OAuth login, tool review, Data tab and MCP gateway without a tunnel |
| `dev-mcp-open-direct` (dev-mcp) | none | MCP server **without login** (`auth: none`, `mcp-open-public`, port 42181): Connect works without a browser page |
| `dev-api-direct` (dev-api) | per module – `DEV_API_PASSWORD` (key, token, password, client secret, AWS secret; key id `AKIDMOLECPTEST`), browser / device pages: user `dev` | **API modules** (ADR 0060) without SSH: `api-rest-public` at `http://api.molecp.localhost:42190` – one module per login kind (`open` none, `key` header, `basic`, `digest`, `client` OAuth client credentials, `code` OAuth code + PKCE, `device` device code, `oidc` discovery, `aws` Signature V4), descriptions loaded from the API (OpenAPI 3.0 JSON, 3.1 YAML), `open` with `exclude: deleteCustomer` (invisible to the AI, calls refused, "Excluded" in the Activity tab). Writes (`refundInvoice`, `deleteCustomer`) only after write access + approval |
| `dev-api-tunnel` (dev-api) | test key + bearer token `DEV_API_PASSWORD` | API module **through its own tunnel** (jump host → `api-rest.molecp.test:8080`, local port 48995), Swagger 2.0 description |
| `dev-web-forward` (dev-forward) | test key | **forward module** with `open:` – connection without terminal; Connect, then "Open" shows the `web-internal` page on `http://127.0.0.1:48310/` |
| `dev-web-noforward` (dev-forward) | test key | **login without port forwarding** (`ssh-noforward`, `AllowTcpForwarding no`): the tunnel logs in and listens; "Open" (or any connection to `127.0.0.1:48311`) is refused by the server (`open failed: administratively prohibited`) → the app ends the tunnel with "Port forwarding not allowed for this login". The terminal works |
| `dev-web-nologin` (dev-forward) | test key | **login shell `/sbin/nologin`** (`ssh-nologin`): tunnel ("Open" on `127.0.0.1:48312`), file browser and Test Login work; the terminal is checked over the master before a window opens → no window, the row shows "The server allows no shell for this login" with the server's message, Test Login adds the same note. Variant: `SFTP_SUBSYSTEM=external` on the container (sftp-server binary started through the login shell) – then SFTP fails too |
| `dev-otp-code` (dev-otp) | test key **and** a one-time code | **one-time code** (`ssh-otp`, PAM with `pam_google_authenticator`, TOTP): after the key the server asks "Verification code" → askpass kind `code` (ADR 0024): the dialog has no "Remember", the code is never saved or sent automatically – every login asks again. Current code: `testenv/setup.sh --otp-code` (or the secret `DEV_OTP_SECRET` from `.env` in an authenticator app) |
| `dev-logs-jq-key` (dev-logs) | test key | **log modules** (ADR 0062), full mode (jq on the server): dummy logs in `/var/log` (readable through the group `adm`, generated around the container's start) – `access` (nginx Combined Log Format, `access.log.1` + `access.log.2.gz`, scanner hits from 198.51.100.x on `/.env` / `/wp-login.php`, `ai: auto`, `mask-ips`), `errors` (nginx error log, pattern), `events` (JSON lines with nested `user.plan`, `client.ip`), `audit` (csv with `;` and a header), `jobs` (logfmt). `/var/log/secure.log` is root's 0600 file – the access must fail with a clear message. "Detect Logs…" in the module editor finds all of them |
| `dev-logs-nojq-key` (dev-logs) | test key | the same logs on a server **without jq** (`ssh-logs-nojq`): reduced mode – `grep -F` + `gzip` there, the exact check in the app; the counts must match the full mode |
| `dev-logs-sftp-key` (dev-logs) | test key, user `upload` (chroot) | the same logs on the **SFTP-only** account (`sftp-only`, `/upload/logs`): minimal mode – only the newest part of the current file is read over SFTP and evaluated in the app (answers say "partial") |
| `dev-wrong-hostkey` (dev-hostkey) | test key | pinned host key mismatch → critical alert with only "Reject" |

All hosts have pinned host keys (`hostkey:`), so the first connect needs no host key dialog – except the wrong one.
The key users have sample files in `~/files` (`upload` of `sftp-only`: `/upload/files`) – 40 CSVs, a 5 MB binary,
nested folders, umlauts and spaces, two Markdown documents for AI summaries (`docs/`), hidden names (`.hidden-notes.txt`,
`.config/`), a symlink inside and one pointing outside the home folder – for the file browser, upload, download, drag
between browsers and AI file access. AI file access is off by default; the connections above turn it on per module
(Settings → MCP → File Sources shows them, "Access" before anything is listed).

**Databases** – the database user `dev` has no password (MySQL: empty password, PostgreSQL: `trust`), so the key
servers work in the Data tab right after the import without a database login. `pwuser` (the databases of
`dev-multidb-password`) needs a database login – that is where the login feature is tested (Settings → Databases → Add Login,
user `pwuser`, password `DEV_DB_PASSWORD`; assigned in Settings → Connections → module → Your settings → Login). Exception:
`mysql-socket` of `dev-multidb-password` needs no login (`auth_socket`; `pwuser` and `dev` exist there with the same uids as
in the `ssh-multidb` container – a login with a password is refused).

- MySQL `shop_dev`: customers (2 500), contracts (6 000), leads (9 000), payments (12 000), view
  `v_active_contracts`; `finance_dev`: bank statements, bookings, cost centers, `export 2026-11`. Types for
  the grid colors/tooltips: ENUM, SET, JSON (with 2⁵³+ integers), DECIMAL, BINARY(16) UUIDs, TEXT with line breaks,
  NULLs, FKs, a FULLTEXT index, comments. Test rows (team rule): `is_test`, `@example.com`, "Max Mustermann",
  `spam_reason_id`.
- `dev` may INSERT/UPDATE/DELETE in `shop_dev` on purpose: the app's read-only transaction and `ReadOnlySQL` must stop
  writes, not the grants. PostgreSQL users are read-only.
- PostgreSQL `webstats`: `tracking.events` (20 000, jsonb), `tracking.sessions` (uuid, inet), `reporting.daily_kpis`,
  view `reporting.monthly_revenue`; `crm`: `tickets` (text[], multi-line text), `agents`.
- MySQL `db-mysql-authsocket` (`mysql-socket` module of `dev-multidb-password`): `inventory_dev.warehouses`, `stock` (600 rows).

**Common MCP** (`mcp-oauth`, stands in for a team-wide MCP server, not the app's own MCP mode): module `common` of
`dev-mysql-yubikey` (local port 48980) or `dev-mysql-key` (48981). Streamable HTTP, OAuth 2.1 with dynamic client registration and
PKCE; login user `dev`, password `DEV_MCP_PASSWORD`. Tools: `list_tables`, `describe_table`, `query` (read-only),
`customer_lookup` (JSON answer, form with text / boolean / integer / enum arguments) and `server_info`
(`structuredContent`) – all with `readOnlyHint`.

**Data tab over MCP** (ADR 0036): `dev-mysql-key · common` appears in the Data tab's server list (badge MCP). Log in and
confirm the tools for reading (Settings → MCP → Remote Servers, or the Data tab's **Tools** pane), then the sidebar shows
`shop_dev` / `finance_dev` from `list_tables`, Data / Structure / Query run through `describe_table` and `query`, and
the Tools pane calls any tool with a form. After the schema rename of 2026-11-25 run `testenv/setup.sh` once (it rebuilds the containers and volumes). Headless check of the same path without Docker:
`data/tests/remote_e2e.rs::data_tab_through_mcp` with `MOLECP_TEST_MCP_DATA_URL` (server.py with `MCP_AUTH=none`).

```bash
# after connecting the tunnel in the app:
claude mcp add --transport http dev-common-mcp http://127.0.0.1:48980/mcp    # Claude Code opens the login page
```

**Without SSH**: `dev-mcp-oauth-direct · common` is the same server published on port 42180 (`mcp-oauth-public`) – no
tunnel to connect, the login and the tools work right away. `dev-mcp-open-direct · open` (port 42181,
`mcp-open-public`) needs no login at all. Headless: `remote_e2e.rs::oauth_login_tools_and_review` with
`MOLECP_TEST_MCP_URL=http://mcp.molecp.localhost:42180/mcp` and `MOLECP_TEST_MCP_PASSWORD` from `.env`.

```bash
claude mcp add --transport http dev-direct-mcp http://mcp.molecp.localhost:42180/mcp    # no tunnel needed
```

`MCP_AUTH=none` in `.env` (then `docker compose up -d`) switches OAuth off (`mcp-oauth`, `mcp-oauth-public`). Tokens live in memory – after a
container restart the client logs in again.

## REST test API (API modules)

`api/server.py` (Python standard library) serves one billing API under a path prefix per login kind – `none`,
`apikey`, `apikey-query`, `apikey-cookie`, `bearer`, `basic`, `digest`, `oauth`, `aws` – with OAuth endpoints under
`/oauth2/` (client credentials, code + PKCE with a login form, device code with `/oauth2/activate`, refresh tokens),
OIDC discovery and the descriptions under `/spec/` (`openapi-3.0.json`, `openapi-3.1.yaml`, `swagger-2.0.json`). Hostile
descriptions for the parser limits: `hostile-aliases.yaml` (alias bomb), `hostile-deep.json` (nesting),
`hostile-big.yaml` (≈ 25 MB), `hostile-ref-loop.json` (`$ref` cycle), `hostile-text.yaml` (texts that try to instruct the
assistant – upload it to see how the answers are wrapped). Limits: `GET /<prefix>/invoices?count=100000` passes the
2 MB answer cap, `GET /<prefix>/slow?seconds=N` answers late. NTLM and Kerberos (`negotiate`) and client certificates
(`mtls`) are not covered here – they need a Windows domain / a TLS server.

The server runs without Docker as well (one test value for everything):

```bash
P=test-secret; API_PASSWORD=$P API_KEY=$P API_TOKEN=$P API_CLIENT_SECRET=$P API_AWS_SECRET=$P python3 testenv/api/server.py
MOLECP_TEST_API_URL=http://127.0.0.1:8080 MOLECP_TEST_API_PASSWORD=$P rust/cargo test -p molecp-data --test api_e2e
```

## Log hosts (log modules)

`sshd/entrypoint.sh` writes the dummy logs with BusyBox `awk` when `LOG_SAMPLES=yes` (`JQ=no` removes jq). The end to
end test runs the engine's file sessions against the three hosts and compares the modes:

```bash
MOLECP_TEST_LOGS_KEY=testenv/keys/id_ed25519_dev MOLECP_TEST_LOGS_KNOWN_HOSTS=<known_hosts with the hosts' keys> \
  rust/cargo test -p molecp-data --test logs_e2e
```

`MOLECP_TEST_LOGS_TARGETS` (default `full=dev@42130:/var/log reduced=dev@42131:/var/log minimal=upload@42125:/upload/logs`)
points it at other hosts – e.g. local `sshd`s with a `ForceCommand` that runs commands with a BusyBox-only `PATH` when
Docker cannot build the Alpine image.

## Linux desktop in a VM, Docker on the Mac

```bash
testenv/setup.sh --bind 0.0.0.0 --host <Mac LAN address> && (cd testenv && docker compose up -d)
```

Then copy the `testenv` folder (with `keys/` and `.env`) to the VM and run `testenv/setup.sh --host <Mac LAN address>`
there: it keeps the keys and passwords and writes `dev-connections.yaml` with the VM's key paths. `--bind 0.0.0.0` makes
the password host reachable from your network. On a Linux machine that runs Docker itself, the plain start above is
enough.

## Not covered

Real network/VPN conditions, LAN ↔ WLAN switches (pull the
cable while a tunnel is up to test that).
