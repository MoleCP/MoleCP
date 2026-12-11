# MoleCP

[![CI](https://github.com/MoleCP/MoleCP/actions/workflows/ci.yml/badge.svg)](https://github.com/MoleCP/MoleCP/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/MoleCP/MoleCP?include_prereleases&label=release)](https://github.com/MoleCP/MoleCP/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![macOS | Linux](https://img.shields.io/badge/platform-macOS%20%7C%20Linux-lightgrey)

<img src="rust/crates/app/icons/logo.svg" width="112" alt="MoleCP logo" align="right">

**Give your AI assistant safe, read-only access to your databases, server files and team MCP servers – through your
own SSH logins.**

MoleCP is a desktop app for macOS and Linux and an MCP server for every AI assistant that speaks MCP – Claude, Grok
Build (formerly Cursor), GitHub Copilot, Codex, OpenCode, LM Studio with local models and more. The assistant finds
the right table, asks you before a tunnel opens and reads – never writes. At the same time MoleCP is the place where
you manage the SSH side of your daily work: port forwards, SFTP mounts, a file browser, terminals and a read-only data
browser. Built with Rust and Tauri 2; OpenSSH does the logins (security keys such as YubiKey included).

<p align="center"><img src="docs/guide/img/mcp-activity.gif" width="860" alt="Activity tab: live data flow from AI assistants through MoleCP to databases, files and remote MCP servers"></p>
<p align="center"><sub>The <b>Activity</b> tab: every tool call of your AI assistants, live – from the assistant through MoleCP to your servers.</sub></p>

## Highlights

- **Seven database engines, one read-only browser** – MySQL, MariaDB, PostgreSQL, ClickHouse, SQLite, MongoDB and
  Redis, in the Data tab and for your AI assistant.
- **Cloud ready** – EC2 instances through **AWS Session Manager** (no open SSH port, no bastion), Amazon RDS / Aurora
  and Azure Database with enforced TLS, Azure Blob Storage and Amazon S3 over SFTP.
- **You approve, the assistant reads** – no tunnel without your click, every statement checked twice, secrets never
  leave your machine.
- **Files for AI assistants** – server folders (SFTP or SCP-only) and local folders as searchable file sources, with
  your consent per access.
- **Remote MCP gateway** – your team's MCP servers behind a jump host, OAuth login included, tools passed on only
  after you reviewed them.
- **Everything visible** – the Activity tab draws each call live; optional daily log files.
- **SSH done right** – one tunnel per module, sshfs mounts, terminals, FIDO2 security keys with PIN and touch,
  reconnect after LAN ↔ Wi-Fi switches.

## Supported databases

Every database is a **module** of a connection and is reached through its own SSH tunnel (or read in place for
SQLite). The Data tab and the AI tools are the same for all of them – read-only by construction.

<p align="center">
  <img src="docs/img/logos/mysql.svg" width="56" height="56" alt="MySQL" title="MySQL">
  <img src="docs/img/logos/mariadb.svg" width="56" height="56" alt="MariaDB" title="MariaDB">
  <img src="docs/img/logos/postgresql.svg" width="56" height="56" alt="PostgreSQL" title="PostgreSQL">
  <img src="docs/img/logos/clickhouse.svg" width="56" height="56" alt="ClickHouse" title="ClickHouse">
  <img src="docs/img/logos/sqlite.svg" width="56" height="56" alt="SQLite" title="SQLite">
  <img src="docs/img/logos/mongodb.svg" width="56" height="56" alt="MongoDB" title="MongoDB">
  <img src="docs/img/logos/redis.svg" width="56" height="56" alt="Redis" title="Redis">
</p>

| Engine | `engine:` | Data tab & AI access | Client on your computer |
|---|---|---|---|
| <img src="docs/img/logos/mysql.svg" width="28" height="28" alt="" align="absmiddle"> **MySQL** | `mysql` | Tables, structure, query tabs with completion, catalog | `mysql` |
| <img src="docs/img/logos/mariadb.svg" width="28" height="28" alt="" align="absmiddle"> **MariaDB** | `mariadb` | Like MySQL, with MariaDB's own client | `mariadb` |
| <img src="docs/img/logos/postgresql.svg" width="28" height="28" alt="" align="absmiddle"> **PostgreSQL** | `postgresql` | Tables, schemas, structure, queries; TLS *required* or *required + certificate checked* | `psql` |
| <img src="docs/img/logos/clickhouse.svg" width="28" height="28" alt="" align="absmiddle"> **ClickHouse** | `clickhouse` | Browse, filter, query – the server itself refuses writes (`readonly`) | `clickhouse` |
| <img src="docs/img/logos/sqlite.svg" width="28" height="28" alt="" align="absmiddle"> **SQLite** | `sqlite` | A file on the server (read there, or as an encrypted cached copy) or on this computer – `-readonly -safe` | `sqlite3` |
| <img src="docs/img/logos/mongodb.svg" width="28" height="28" alt="" align="absmiddle"> **MongoDB** | `mongodb` | Collections as tables, filter documents (`{status: "paid"}`), `find` / `aggregate`, sampled fields and indexes | `mongosh` |
| <img src="docs/img/logos/redis.svg" width="28" height="28" alt="" align="absmiddle"> **Redis** | `redis` | Key browser grouped by prefix (`user:*`) with type, TTL, size and preview; single read commands | `redis-cli` |

How read-only is enforced: SQL runs inside a read-only transaction **and** passes MoleCP's own statement check;
MongoDB requests are parsed and refused when they write or carry JavaScript (`$where`, `$out`, `$merge`, …); Redis
commands must be on a read allowlist (no `KEYS`, no scripts). MoleCP → Requirements shows the client a module
needs and copies its install command – MoleCP never runs a package manager itself.

<p align="center"><img src="docs/guide/img/data-table.png" width="860" alt="Data tab: a MySQL table with filter, sorting and paging"></p>
<p align="center"><sub>The <b>Data</b> tab – tables, structure and query tabs. Glossary and data catalog sit right next to the databases.</sub></p>

## Cloud: AWS and Azure

<p>
  <img src="docs/img/logos/aws.svg" width="48" alt="Amazon Web Services" align="left" hspace="6">
  <img src="docs/img/logos/azure.svg" width="48" alt="Microsoft Azure" align="left" hspace="6">
  Cloud servers, databases and file storage are connections like any other – with the same modules, the same
  approvals and the same read-only rules.
</p>
<br clear="left">

| You want | How |
|---|---|
| **EC2 instance without an open SSH port** | Connection → *Reached: through AWS Session Manager*. Host = instance id (`i-0123456789abcdef0` / `mi-…`), plus region and optional profile. Terminal, files, mounts and tunnels work as usual. Needs the AWS CLI + Session Manager plugin and your AWS login (`aws sso login`). |
| **Amazon RDS / Aurora** | A database module on a connection inside the VPC – e.g. the Session Manager instance above, marked as jump host. Target = the RDS endpoint, TLS *required*. |
| **Azure Database for MySQL / PostgreSQL** | A database module on an Azure VM with SSH (as jump host). TLS *required*; PostgreSQL can also check the certificate against the host name. |
| **Azure Blob Storage** | Turn on the storage account's SFTP endpoint: host `<account>.blob.core.windows.net`, user `<account>.<container>.<user>`, a *Files* module (and a *Mount* if you want it in the Finder). |
| **Amazon S3** | Through an AWS Transfer Family SFTP server: a connection with a *Files* module. |

```yaml
  - name: billing-aws
    host: i-0123456789abcdef0
    user: ec2-user
    cloud:
      type: aws-ssm
      region: eu-central-1
      profile: shop-finance            # optional
    jump-host: yes                     # databases in the VPC can go through it
    modules:
      - type: terminal
      - type: database
        name: billing
        engine: postgresql
        local-port: 48543
        target: billing.c1a2b3.eu-central-1.rds.amazonaws.com:5432
        tls: verify                    # prefer (default) | require | verify
```

The Session Manager command is fixed by MoleCP (`aws ssm start-session …`) – a shared file only contributes plain
region and profile names, never a command. Not possible yet: Azure Bastion (use an Azure VM with SSH as jump host),
databases without any SSH connection, IAM / Entra ID token logins.

<p align="center"><img src="docs/guide/img/connection-aws.png" width="860" alt="Connections: a connection reached through AWS Session Manager with an RDS PostgreSQL module"></p>

## MCP: your AI assistant meets your servers

Ask *“How many subscriptions were cancelled per plan last month?”* and the assistant answers it on its own: it
searches your **glossary** and **data catalog** for the right table, finds the server that has it, asks you to open
the tunnel and runs one read-only query. It never sees a password, never opens a connection without your click and
cannot write.

```mermaid
flowchart LR
    A["AI assistant<br/>any MCP client"] -- "MCP (stdio)" --> C["molecp-cli --mcp"]
    C -- "local socket" --> M["MoleCP app"]
    M -- "approval dialog" --> U(("you"))
    M -- "SSH tunnel / AWS SSM<br/>your login, your key" --> DB[("MySQL · MariaDB · PostgreSQL<br/>ClickHouse · SQLite · MongoDB · Redis")]
    M -- "SFTP / SCP" --> F["server files"]
    M -- "HTTP + OAuth" --> R["remote MCP servers"]
```

1. **Find** – `find_data` and `describe_table` search the glossary (business terms → tables) and your data catalog
   (databases, tables, collections, key groups, columns – never contents). No tunnel needed.
2. **Ask** – `connect_server` shows you a dialog. You allow it and log in as usual (PIN + touch with a security key).
3. **Read** – `query` or `browse_table` reads inside a read-only transaction.

<p align="center"><img src="docs/guide/img/mcp-approval.png" width="430" alt="Approval dialog before a tunnel opens"></p>

### Tools your assistant gets

| Tool | What it does |
|---|---|
| `list_servers` | Databases of the connections you ticked for Connect, with tunnel status |
| `find_data` | Keywords → matching glossary terms, tables and the servers that have them |
| `describe_table` | Columns of a table with its glossary notes – keys and foreign keys live when connected |
| `connect_server` | Asks you to open a tunnel (dialog), then waits for your login |
| `query` | One read-only statement (SQL, a MongoDB `find` / `aggregate`, a Redis read command), row limit |
| `browse_table` | Rows of one table with filter, sort and limit – without writing SQL |
| `refresh_catalog` | Collects the catalog of a connected server again |
| `list_file_sources`, `access_files` | File sources (SFTP / SCP folders of your servers, local folders) and asking for access |
| `find_files`, `list_files`, `file_info` | Search and browse the stored file metadata (names, sizes, SHA-256, summaries) |
| `read_file`, `refresh_files` | Read a file of an accessed source (text, images, binaries up to a limit), read the metadata again |
| `save_file_summary` | Keep a short summary of a file it read (only with your consent, personal data refused) |
| *tools of remote MCP servers* | Passed on from your team's MCP servers – only the ones you reviewed |

### Safe by design

- **Read-only, twice.** Every statement runs in a read-only transaction *and* passes MoleCP's own check (single
  statement, read-only, string and comment aware). Use a read-only database user anyway – a `SELECT` can still call a
  function with side effects.
- **You approve.** No tunnel opens without your click; logins stay yours (askpass dialogs in the app, security-key
  touch). Only connections and modules you switched on are offered; a database can be *only when named* or off.
- **Secrets stay local.** Passwords, passphrases and PINs are sealed in an encrypted file whose key lives in the macOS
  Keychain / Linux Secret Service – never in argv, logs, the web view or an MCP answer.
- **Reviewed tools only.** Tools of remote MCP servers are offered after you reviewed them (read by default). A tool
  that changed is blocked until you look again; writing tools need an extra switch and a dialog per call.
- **Files on request.** Nothing is listed or read before you allow access. Hidden files (`.env`, `.ssh`) stay out,
  remote folders are read over SFTP / SCP – never through a mount.

### Glossary and data catalog

The **glossary** (`glossary.yaml`, shareable via a team folder or git, one file per database if you like) explains
your business terms: what “active customer” means, which table holds it, which columns matter, example SQL – and
**team rules** that come with every answer (“always exclude test customers”). The **data catalog** is collected
automatically from every server you can log in to, so the assistant knows where data lives without opening tunnels.

<p align="center"><img src="docs/guide/img/mcp-glossary.png" width="860" alt="AI Assistants → Glossary: business terms, instructions for AI assistants and team rules"></p>
<p align="center"><img src="docs/guide/img/mcp-catalog.png" width="860" alt="AI Assistants → Data Catalog: what your assistant searches"></p>

### Remote MCP servers

Your team runs its own MCP server behind a jump host? Add it as an `mcp` module of a connection: MoleCP opens the
tunnel, does the OAuth login in your browser and passes the tools on to your assistant – after you reviewed them
(AI Assistants → Sources → *Remote Servers*). The reviewed read tools also power the Data tab: table list, structure, queries
and a **Tools** pane with a form built from each tool's input schema.

<p align="center"><img src="docs/guide/img/mcp-remote.png" width="860" alt="Remote MCP servers with tool review"></p>
<p align="center"><img src="docs/guide/img/data-mcp-tools.png" width="860" alt="Data tab: tools of a remote MCP server"></p>

### Files for your assistant

Folders of your servers (SFTP, or SCP-only servers) and local folders such as a Dropbox folder become **file
sources**. A connection can have several files modules – e.g. just `/var/log/app` for the assistant, with your own
login for that module. The assistant searches the stored metadata, asks for access, reads files and can keep short
summaries – everything visible in AI Assistants → Sources → *File Sources*.

<p align="center"><img src="docs/guide/img/mcp-files.png" width="860" alt="File sources with metadata and AI summaries"></p>

### See what your assistant does

The **Activity** tab is live while AI assistants are allowed: which tools are called, the SQL sent, what is searched
and read – drawn as a data flow, with a pulsing badge on the tab and in the menu bar while a call runs. *Open in
Query* / *Open in Data* repeats a call in the Data tab. Requests only, never the answers. **Log files** are optional
(AI Assistants → Access → *Write log files*, off by default): one file per day, kept as long as you choose.

<p align="center"><img src="docs/guide/img/mcp-activity.png" width="860" alt="Activity tab: live data flow and the calls of an AI assistant"></p>

### Set up in one minute

Settings → **MCP** registers MoleCP with your assistant: *Copy Command* for Claude Code, *Add to Claude Desktop*,
*Add to Grok Build* (formerly Cursor) and *Add to OpenCode* (shown when they are installed); *Other assistants*
copies the path or a ready `mcpServers` entry. For Claude Code the command looks like this:

```bash
claude mcp add --scope user MoleCP -- '/Applications/MoleCP.app/Contents/MacOS/molecp-cli' --mcp
```

<details>
<summary><b>Other assistants</b> (GitHub Copilot, Codex, LM Studio, Goose, …)</summary>

MoleCP is a plain **stdio MCP server**: every assistant that can start a local MCP server works with it. Name it
`MoleCP`, start `molecp-cli` with the argument `--mcp` – no environment variables, no URL, no API key (the app must be
running; it asks you before anything is opened).

| Installed as | Command | Arguments |
|---|---|---|
| macOS app | `/Applications/MoleCP.app/Contents/MacOS/molecp-cli` | `--mcp` |
| Linux `.deb` | `/usr/bin/molecp-cli` | `--mcp` |
| Linux AppImage | the AppImage itself, e.g. `~/Applications/MoleCP.AppImage` | `--mcp` |

| Assistant | How to add it |
|---|---|
| **GitHub Copilot** in VS Code | `code --add-mcp '{"name":"MoleCP","command":"<command>","args":["--mcp"]}'` – or *MCP: Open User Configuration* (`mcp.json`, key `servers`) |
| **GitHub Copilot CLI** | `/mcp add` in the CLI (type local / stdio), or `~/.copilot/mcp-config.json` (key `mcpServers`) |
| **OpenAI Codex** – CLI, IDE extension, ChatGPT desktop app | `codex mcp add MoleCP -- <command> --mcp` – or `[mcp_servers.MoleCP]` in `~/.codex/config.toml` |
| **LM Studio** (local models) | Program → Install → *Edit mcp.json*: `{"mcpServers": {"MoleCP": {"command": "<command>", "args": ["--mcp"]}}}` |
| **Goose** (local models via Ollama) | `goose configure` → *Add Extension* → *Command-line Extension* → `<command> --mcp` |
| Others (Cline, Continue, Zed, Cherry Studio, …) | Their MCP settings, "stdio" / "command" server: `<command>` with the argument `--mcp` |

ChatGPT in the browser only connects to remote MCP servers over HTTPS and cannot start MoleCP. With local models,
pick one trained for tool calls (e.g. Qwen, Llama 3.1+, Mistral). MoleCP's limits (read-only, your approval) apply to
every assistant alike.

</details>

<p align="center"><img src="docs/guide/img/settings-mcp.png" width="720" alt="AI Assistants → Access"></p>

## More than MCP

<table>
  <tr>
    <td width="68%"><img src="docs/guide/img/connect.png" alt="Connect tab"></td>
    <td><img src="docs/guide/img/panel.png" alt="Menu bar panel"></td>
  </tr>
</table>

- **Three tabs for daily work** – *Connect*, *Data* and *Activity*. Everything you set up once (connections, MCP,
  SSH identities, secrets) lives in **Settings** (⌘,).
- **Connect tab and menu bar** – one row per connection, one button per module: port forwards (one `ssh -N` tunnel
  per module), SFTP mounts, file browser, terminal. Favorites connect with one click (“2/3 connected”); the menu bar /
  tray panel has search, favorites, active connections and a team filter.
- **Connections with modules** – a connection says how to reach a host (directly, via a jump host or through AWS
  Session Manager); its modules say what to do there: terminal, files, mount, database, port forward, remote MCP
  server, local folder. Switch single modules on or off per device.
- **Teams** – team and personal parts, export per team, import with review (shared files are untrusted input:
  names, hosts and commands are checked), pinned host keys, optional SSH config export.
- **Security keys** – FIDO2 keys (YubiKey) with PIN and touch handled by the app: one login per key operation, at most
  one failed automatic PIN attempt, touch notices that name the host, disconnect when the key is pulled.
- **Mounts and files** – sshfs mounts over the shared login, an own SFTP file browser (upload, download, copy between
  servers) – no FUSE needed for browsing.
- **Robust in daily use** – reconnect after LAN ↔ Wi-Fi switches, notifications for dropped tunnels, a terminal check
  for logins without a shell, diagnostics without secrets, light and dark appearance.

<p align="center"><img src="docs/guide/img/connections.png" width="860" alt="Connections: connections with their modules"></p>

The [user guide](docs/MoleCP-User-Guide.pdf) explains every tab with screenshots.

## Install

Downloads: [GitHub Releases](https://github.com/MoleCP/MoleCP/releases).

**macOS 14+** (Apple Silicon and Intel): open `MoleCP_<version>_macos_universal.dmg` and drag `MoleCP` onto
`Applications`. The app is ad-hoc signed but not notarized, so remove the download quarantine once:

```bash
xattr -dr com.apple.quarantine "/Applications/MoleCP.app"
```

(or System Settings → Privacy & Security → *Open Anyway*). Logins with a security key need OpenSSH from Homebrew
(`brew install openssh`) – Apple's ssh cannot use them; mounts need sshfs with macFUSE or FUSE-T.

**Linux** (x86_64, arm64): install the `.deb` (`sudo apt install ./MoleCP_<version>_amd64.deb`) or run the AppImage
– saved as `~/Applications/MoleCP.AppImage` (made executable with `chmod +x`): "Open at login" and the MCP setup store
its path, so an update replaces the file under the same name. It needs `openssh-client`, a Secret Service (GNOME
Keyring, KWallet, KeePassXC) for saved secrets and on GNOME the AppIndicator extension for the tray icon.
`testenv/setup-linux.sh` checks and – after asking – installs the packages (pacman / apt / dnf); Arch / CachyOS
notes: [docs/linux-cachyos-dev.md](docs/linux-cachyos-dev.md).

**Updates:** MoleCP checks GitHub for a newer release at launch and once a day (Settings → General → Updates, on by
default) and offers the download for exactly your system – it never installs anything itself.

Database clients, sshfs and the AWS tools are only needed for the modules you use – Settings → **Requirements** lists
exactly those.

## Your connections

The app ships without a connection list. Create connections in Settings → **Connections** (*New…* opens a wizard) or
import a file your team shares (*Import…* → *My file – import* or *Foreign file – review*). The format
([full reference](.ai/rules/40-connections.md)):

```yaml
format: molecp-connections
version: 1
connections:
  - name: reports1
    group: finance
    teams:
      - finance
    host: reports1.example.com
    via: FinanceJump                   # a connection with `jump-host: yes`
    hostkey: SHA256:uOaHsoK0cQyqkD11…  # optional pinned host key
    modules:
      - type: terminal
      - type: files
      - type: files                    # a further files module needs a name
        name: logs
        path: /var/log/reports
        ai: named                      # auto | named | off – what AI assistants may use
      - type: database
        name: mysql
        engine: mysql                  # mysql | mariadb | postgresql | clickhouse | sqlite | mongodb | redis
        local-port: 33238
        target: /var/run/mysqld/mysqld.sock
        ai: auto
      - type: database
        name: sessions
        engine: redis
        local-port: 48379
        target: 127.0.0.1:6379
      - type: mcp
        name: common
        url: http://mcp.example.test:8080/mcp
        local-port: 48980              # reached through this connection's tunnel
        auth: oauth
```

## Try it without real servers

[`testenv/`](testenv/README.md) starts SSH hosts, MySQL, PostgreSQL, SQLite, ClickHouse, MongoDB, Redis, SFTP / SCP
accounts and two MCP servers with dummy data in Docker and writes a matching `dev-connections.yaml` to import:

```bash
testenv/setup.sh
```

## Build and develop

Requirements: rustup (pinned toolchain in `rust/rust-toolchain.toml`), Node.js 24, on Linux the WebKitGTK dev
packages (see `rust/docker/linux-dev.Dockerfile`).

```bash
cd rust/ui && npm ci && npm run build && cd ../..   # frontend (embedded into the app)
rust/cargo test --workspace --locked                # rust/cargo = cargo with the build folder outside the project
tests/regression.sh                                 # golden files, round trips, self-test
cd rust/ui && npm run dev                           # UI in the browser against mocks
rust/build.sh                                       # full build: every platform this machine can build → rust/release/
rust/build.sh --macos                               # macOS app + disk image only (--native: this Mac's architecture)
rust/build.sh --linux                               # .deb + AppImage (amd64, arm64) via Docker
rust/build.sh --native                              # quick build for this machine only (Mac app or Linux AppImage)
git tag v0.12.0 && git push origin v0.12.0         # GitHub builds all platforms → draft release (ADR 0038)
```

Project rules (toolchain, coding, SSH and security-key pitfalls), decision records and plans live in
[`.ai/`](.ai/) – they are written for humans and AI assistants alike. Start with
[`CONTRIBUTING.md`](CONTRIBUTING.md); security reports via [`SECURITY.md`](SECURITY.md).

## Documentation

- [User guide (PDF)](docs/MoleCP-User-Guide.pdf) – source `docs/guide/user-guide.html`, dark-mode screenshots from the
  mock UI (`docs/guide/shots.mjs`)
- [CHANGELOG.md](CHANGELOG.md) – changes per build
- [Troubleshooting](.ai/troubleshooting.md) – error messages → cause → fix
- [Decision records](.ai/decisions/) – why things are built the way they are

## License

[MIT](LICENSE) © 2026 Danny Meyer and the MoleCP contributors

Product names and logos are trademarks of their respective owners and are used only to name the supported
databases and cloud services; MoleCP is not affiliated with or endorsed by them. Logo sources:
[docs/img/logos](docs/img/logos/README.md).
