# MoleCP

[![CI](https://github.com/MoleCP/MoleCP/actions/workflows/ci.yml/badge.svg)](https://github.com/MoleCP/MoleCP/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/MoleCP/MoleCP?include_prereleases&label=release)](https://github.com/MoleCP/MoleCP/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![macOS | Linux | Windows (preview)](https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows%20(preview)-lightgrey)

<img src="rust/crates/app/icons/logo.svg" width="112" alt="MoleCP logo" align="right">

**Your servers, one click away – for you and, with your approval, for your AI assistant.**

MoleCP is a desktop app that manages the SSH side of your work: tunnels, mounts, files, terminals and a read-only
database browser. It is also an MCP server: Claude, GitHub Copilot, Codex, Gemini CLI and other assistants can use the
same connections to answer questions from your databases, server logs, files and APIs – through your own logins, and
only after you said yes.

[Install](#install) · [Quick start](#quick-start) · [User guide](docs/guide/user-guide.md) ·
[Changelog](CHANGELOG.md) · [Releases](https://github.com/MoleCP/MoleCP/releases)

<p align="center"><img src="docs/guide/img/mcp-activity.gif" width="860" alt="Activity page: live data flow from AI assistants through MoleCP to databases, files and remote MCP servers"></p>
<p align="center"><sub>The <b>Activity</b> page shows every call of your assistants live – what was asked, where it went, how long it took.</sub></p>

## What you get

| For your daily work | For your AI assistant |
|---|---|
| **Tunnels, mounts, terminals, files** – one row per connection, one button per module | **Databases** – finds the right table and reads it, never writes |
| **Favorites** – one click connects everything you need and opens its windows | **Server logs** – searched and counted on the server, only results travel |
| **Data browser** – seven database engines, read-only, several connections in tabs | **Files** – folders on servers or on your computer that you share |
| **Monitor** – checks web pages and certificates on a schedule | **REST APIs** – any OpenAPI / Swagger description becomes tools |
| **Security keys** – YubiKey & co. with PIN and touch | **Team MCP servers** – also behind a jump host, tools reviewed by you |

MoleCP is in **beta**. It runs on macOS and Linux, and on Windows as a preview.

## Quick start

1. **[Install](#install) MoleCP and start it.** It lives in the menu bar / tray; a setup wizard opens the first time.
2. **Add a connection** in *Setup → Connections*: *New…* opens a wizard, *Import from ~/.ssh/config* takes over the
   hosts you have, *Import…* reads a file from your team. Tick **Connect** next to the ones you use.
3. **Connect** with a click on the Connect page or in the menu bar panel.
4. **Set up your assistant** (optional) in *AI Assistants → Access*, then ask it something:
   *“How many subscriptions were cancelled per plan last month?”*

No server at hand? The [test environment](#try-it-without-real-servers) starts some in Docker.

## Your connections, one click away

<table>
  <tr>
    <td width="68%"><img src="docs/guide/img/connect.png" alt="Connect page: favorites, running modules and one row per connection"></td>
    <td><img src="docs/guide/img/panel.png" alt="Menu bar panel with search, problems, Monitor and running assistant calls"></td>
  </tr>
</table>

A **connection** says how to reach a host: directly, through a jump host or through AWS Session Manager. Its
**modules** say what you do there: terminal, files, mount, database, port forward, logs, API or remote MCP server.

- **Running now** – what is up stands on top with its next step: copy the address, open the database, show the mount.
- **Favorites start your work** – a click connects all steps in order, then opens the windows you chose: a database, a
  web page, a mounted folder, a terminal. Build one by dragging modules onto a tile.
- **Menu bar panel** – type part of a name, a port or a table and press Return. A global shortcut opens it from any app.
- **Search and actions** (⌘K / Ctrl+K) – “shop term” opens a terminal on `shop-db1`.
- **Map** – shows which way a login takes, and what else depends on the same jump host.
- **Files** – SFTP browser with upload, download and copy between servers; sshfs mounts that come back after a lost
  connection.
- **Stays connected** – tunnels reconnect after LAN ↔ Wi-Fi switches; dropped ones notify you.
- **Lock and disconnect** – one click forgets the unlocked secrets and ends every connection.
- **Teams** – share connections as a file, per team if you like. An import shows what changes and what to check first.

<p align="center"><img src="docs/guide/img/favorite-edit.png" width="860" alt="Editing a favorite: the steps, what opens after each and when"></p>
<p align="center"><sub>A favorite: what it connects, in which order, and what opens afterwards.</sub></p>

The **Monitor** checks web pages on a schedule – directly or through a tunnel – for text, HTTP status, speed,
redirects, changes and certificate expiry, and notifies you. More: [user guide](docs/guide/user-guide.md#9-monitor-watch-web-pages).

## Your AI assistant, with your approval

```mermaid
flowchart LR
    A["AI assistant<br/>any MCP client"] -- "MCP (stdio)" --> C["molecp-cli --mcp"]
    C -- "local socket" --> M["MoleCP app"]
    M -- "approval dialog" --> U(("you"))
    M -- "SSH tunnel / AWS SSM" --> DB[("databases<br/>read-only")]
    M -- "SFTP / SCP" --> F["files"]
    M -- "jq / grep on the server" --> L["server logs"]
    M -- "HTTP + your login" --> R["REST APIs<br/>remote MCP servers"]
```

For a question about your data, the assistant

1. **finds** the table in your glossary and data catalog – no connection needed,
2. **asks** you for the connections the task needs; you allow them and log in as usual,
3. **reads** with one read-only query.

<p align="center"><img src="docs/guide/img/mcp-approval.png" width="430" alt="Approval dialog: an assistant asks for four connections, three are allowed"></p>
<p align="center"><sub>One dialog for everything a task needs. Switch off what the assistant should not use.</sub></p>

**You choose how often it asks** – in the menu bar panel, in *AI Assistants → Access* or right in the dialog:

| Setting | What it means |
|---|---|
| **Ask once** (default) | A connected tunnel can be used without asking again until you disconnect it |
| **Ask for every task** | The assistant asks again after each of your messages, also for tunnels that are already open |
| **Ask for every task, then disconnect** | The same, and tunnels the assistant opened are closed when it is done; yours stay |

You can refuse a connection for now, for this session or for good. A blocked connection stays closed to assistants even
while you use it yourself ([details](docs/guide/user-guide.md#what-assistants-ask-for-and-how-often)).

### What it can use

| Source | How it works | Guide |
|---|---|---|
| **Databases** | Tables, structure and read-only queries on [seven engines](#databases) | [Data page](docs/guide/user-guide.md#8-data-page) |
| **Glossary and data catalog** | Your business terms and team rules (“exclude test customers”), and where which table lives – structure only, never contents | [Glossary](docs/guide/user-guide.md#glossary) |
| **Server logs** | nginx / Apache, JSON, logfmt, csv or your own pattern, filtered and grouped on the server with `jq` or `grep` | [Logs](docs/guide/user-guide.md#server-logs-for-your-assistant) |
| **Files** | Server folders over SFTP or SCP and local folders, with optional summaries | [Files](docs/guide/user-guide.md#files-for-your-assistant) |
| **REST APIs** | Operations from an OpenAPI 3 / Swagger 2 description; API key, OAuth, OpenID Connect, AWS Signature V4, client certificates, … | [APIs](docs/guide/user-guide.md#apis-for-your-assistant) |
| **Remote MCP servers** | Your team's servers, through a tunnel if needed; you can run their read tools in the Data page too | [Remote MCP](docs/guide/user-guide.md#remote-mcp-servers) |
| **Monitor** | State of your checks and the page text of the last run | [Monitor](docs/guide/user-guide.md#9-monitor-watch-web-pages) |

Your assistant can also **propose** connections, Monitor checks and glossary terms. You see the difference and the
risks, and you decide ([details](docs/guide/user-guide.md#changes-proposed-by-your-assistant), off by default).

<p align="center"><img src="docs/guide/img/data-logs.png" width="860" alt="Data page: an access log grouped by client address, evaluated on the server"></p>
<p align="center"><sub>Logs, databases and MCP tools are open to you too: an access log in the <b>Data</b> page, grouped on the server.</sub></p>

### Set it up

**AI Assistants → Access** sets up Claude Code, Claude Desktop, Codex, VS Code (GitHub Copilot), GitHub Copilot CLI,
Grok Build (formerly Cursor), Antigravity, Gemini CLI, Windsurf and OpenCode: it writes the entry into the config file
or copies the command. Except for Claude Desktop it also adds small hooks that tell MoleCP when a task starts and ends –
never your messages. For Claude Code on a Mac the commands are:

```bash
claude mcp add --scope user MoleCP -- '/Applications/MoleCP.app/Contents/MacOS/molecp-cli' --mcp
'/Applications/MoleCP.app/Contents/MacOS/molecp-cli' --agent-hook claude-code add
```

<details>
<summary><b>Set up any other assistant by hand</b> (LM Studio, Goose, Cline, Zed, …)</summary>

MoleCP is a plain **stdio MCP server**: every assistant that can start a local MCP server works with it. Name it
`MoleCP`, start `molecp-cli` with the argument `--mcp` – no environment variables, no URL, no API key (the app must be
running; it asks you before anything is opened).

| Installed as | Command | Arguments |
|---|---|---|
| macOS app | `/Applications/MoleCP.app/Contents/MacOS/molecp-cli` | `--mcp` |
| Linux `.deb` | `/usr/bin/molecp-cli` | `--mcp` |
| Linux AppImage | the AppImage itself, e.g. `~/Applications/MoleCP.AppImage` | `--mcp` |
| Windows | `%LOCALAPPDATA%\MoleCP\molecp-cli.exe` | `--mcp` |

| Assistant | How to add it |
|---|---|
| **GitHub Copilot** in VS Code | `code --add-mcp '{"name":"MoleCP","command":"<command>","args":["--mcp"]}'` – or *MCP: Open User Configuration* (`mcp.json`, key `servers`) |
| **GitHub Copilot CLI** | `/mcp add` in the CLI (type local / stdio), or `~/.copilot/mcp-config.json` (key `mcpServers`) |
| **OpenAI Codex** – CLI, IDE extension, ChatGPT desktop app | `codex mcp add MoleCP -- <command> --mcp` – or `[mcp_servers.MoleCP]` in `~/.codex/config.toml` |
| **LM Studio** (local models) | Program → Install → *Edit mcp.json*: `{"mcpServers": {"MoleCP": {"command": "<command>", "args": ["--mcp"]}}}` |
| **Goose** (local models via Ollama) | `goose configure` → *Add Extension* → *Command-line Extension* → `<command> --mcp` |
| Others (Cline, Continue, Zed, Cherry Studio, …) | Their MCP settings, "stdio" / "command" server: `<command>` with the argument `--mcp` |

Without the hooks – set up by hand, or in Claude Desktop – access in the two *every task* settings ends 30 minutes after
you allowed it.

ChatGPT in the browser only connects to remote MCP servers over HTTPS and cannot start MoleCP. With local models,
pick one trained for tool calls (e.g. Qwen, Llama 3.1+, Mistral). MoleCP's limits (read-only, your approval) apply to
every assistant alike.

</details>

<details>
<summary><b>All tools your assistant gets</b></summary>

| Tool | What it does |
|---|---|
| `list_servers` | Databases of the connections you ticked for Connect, with tunnel status |
| `find_data` | Keywords → matching glossary terms, tables and the servers that have them |
| `describe_table` | Columns of a table with its glossary notes – keys and foreign keys live when connected |
| `connect_server` | Asks you for one or several connections (one dialog), then waits for your login |
| `query` | One read-only statement (SQL, a MongoDB `find` / `aggregate`, a Redis read command, an Elasticsearch search), row limit |
| `browse_table` | Rows of one table with filter, sort and limit – without writing SQL |
| `refresh_catalog` | Collects the catalog of a connected server again |
| `list_file_sources`, `access_files` | File sources (SFTP / SCP folders of your servers, local folders) and asking for access |
| `find_files`, `list_files`, `file_info` | Search and browse the stored file metadata (names, sizes, SHA-256, summaries) |
| `read_file`, `refresh_files` | Read a file of an accessed source (text, images, binaries up to a limit), read the metadata again |
| `save_file_summary` | Keep a short summary of a file it read (only with your consent, personal data refused) |
| `list_log_sources`, `access_logs` | Log modules of your connections and asking for access |
| `search_logs`, `aggregate_logs`, `tail_log` | Matching lines, counts / sums / time buckets per field, the newest lines – evaluated on the server |
| `api_list`, `api_describe`, `api_call` | Operations of your APIs, their parameters, a call (writing operations only after your switch and a dialog per call) |
| `run_parallel`, `run_parallel_result` | Up to 16 read calls as one batch (e.g. one search across all access logs) |
| `find_tools`, `call_tool` | Tools you added while the assistant runs (e.g. a new MCP server): name them, call them – no restart needed |
| `monitor_status`, `monitor_page` | State of your Monitor checks and the page text their last run saw (when you share them) |
| `read_config`, `propose_config_change` | Read connections, Monitor checks or glossary terms and propose one change – you decide in a dialog (off by default) |
| *tools of remote MCP servers* | Passed on from your team's MCP servers – only the ones you reviewed |

</details>

## Security

- **You approve.** No tunnel opens and no file or log is read for an assistant before you allow it – once or for every
  task, as you choose. Connections can be blocked for assistants for good.
- **What an assistant reads goes to its AI provider** – unless the model runs on your computer. Read-only does not change
  that: [limit what it can reach](docs/guide/user-guide.md#what-leaves-your-computer).
- **Databases are read-only, twice.** The database gets a read-only transaction or mode, and MoleCP checks every
  statement itself. Use a read-only database user anyway: a `SELECT` can still call a function with side effects.
- **Writing is the exception.** Only API operations and tools of remote MCP servers can write – after you reviewed them,
  switched write access on, and confirmed the single call.
- **Secrets stay with MoleCP.** Passwords, passphrases, PINs and API logins are sealed in an encrypted file; its key is
  in the macOS Keychain, the Linux Secret Service or the Windows Credential Manager, or behind your own unlock password.
  An assistant never sees them.
- **OpenSSH does the logins.** No SSH library of its own: your keys, jump hosts and host keys work as you know them.
- **Shared files are not trusted.** Imported connections are checked and cannot contain commands.
- **You see everything.** The Activity page lists every call and can stop it; log files are optional.

The reasons and trade-offs are in the [decision records](.ai/decisions/). Found a problem? See
[`SECURITY.md`](SECURITY.md).

## Databases

The **Data** page works like a browser: each tab has its own connection, and two tabs fit side by side. MongoDB
collections, Redis keys, Elasticsearch indexes, server logs and the tools of remote MCP servers open the same way as SQL tables.

<p align="center"><img src="docs/guide/img/data-tabs.png" width="860" alt="Data page: a MySQL table and a tool of an MCP server side by side in two tabs"></p>

| | Engine | What you can do | Client needed |
|---|---|---|---|
| <img src="docs/img/logos/mysql.svg" width="28" height="28" alt=""> | **MySQL** | Tables, structure, queries with completion | `mysql` |
| <img src="docs/img/logos/mariadb.svg" width="28" height="28" alt=""> | **MariaDB** | Like MySQL | `mariadb` |
| <img src="docs/img/logos/postgresql.svg" width="28" height="28" alt=""> | **PostgreSQL** | Like MySQL, with schemas; TLS with certificate check | `psql` |
| <img src="docs/img/logos/clickhouse.svg" width="28" height="28" alt=""> | **ClickHouse** | Browse, filter, query; native or HTTP protocol | `clickhouse` (HTTP: `curl`) |
| <img src="docs/img/logos/sqlite.svg" width="28" height="28" alt=""> | **SQLite** | A file on the server or on your computer | `sqlite3` |
| <img src="docs/img/logos/mongodb.svg" width="28" height="28" alt=""> | **MongoDB** | Collections as tables, `find` and `aggregate` | `mongosh` |
| <img src="docs/img/logos/redis.svg" width="28" height="28" alt=""> | **Redis** | Keys grouped by prefix, with type, TTL, size and preview | none (TLS: `redis-cli`) |
| <img src="docs/img/logos/elasticsearch.svg" width="28" height="28" alt=""> | **Elasticsearch** 8 | Indexes, aliases and data streams as tables; Lucene or Query DSL filters, searches and aggregations as in Kibana's Dev Tools | `curl` |

## AWS and Azure

Cloud servers, databases and storage are connections like any other:

| You want | How |
|---|---|
| **EC2 without an open SSH port** | *Reached: through AWS Session Manager* – instance id, region, optional profile. Needs the AWS CLI with the Session Manager plugin. |
| **Amazon RDS / Aurora** | A database module on a connection inside the VPC, e.g. the instance above |
| **Azure Database** (MySQL, PostgreSQL) | A database module on an Azure VM with SSH |
| **Azure Blob Storage** | The storage account's SFTP endpoint with a *Files* module |
| **Amazon S3** | An AWS Transfer Family SFTP server with a *Files* module |

Not possible yet: Azure Bastion, databases without any SSH connection, IAM / Entra ID token logins.
Setup and examples: [user guide](docs/guide/user-guide.md#cloud-aws-and-azure).

## Install

Get the file for your system from [GitHub Releases](https://github.com/MoleCP/MoleCP/releases).

### macOS 14 or newer (Apple Silicon and Intel)

Open `MoleCP_<version>_macos_universal.dmg` and drag `MoleCP` onto `Applications`. The app is not notarized, so remove
the download quarantine once (or use System Settings → Privacy & Security → *Open Anyway*):

```bash
xattr -dr com.apple.quarantine "/Applications/MoleCP.app"
```

Security keys need Homebrew's OpenSSH (`brew install openssh`), because Apple's cannot use them. Mounts need sshfs with
macFUSE or FUSE-T.

### Linux (x86_64 and arm64)

Debian, Ubuntu and relatives: install the `.deb`, e.g. `sudo apt install ./MoleCP_<version>_amd64.deb`.
Any other distribution: this command installs the AppImage to `~/Applications/MoleCP.AppImage`, without root. Run it
again to update ([script](packaging/install-linux.sh)).

```bash
curl -fsSL https://github.com/MoleCP/MoleCP/releases/latest/download/install-linux.sh | bash
```

Saved secrets need a Secret Service (GNOME Keyring, KWallet, KeePassXC); the tray icon on GNOME needs the AppIndicator
extension. Notes for Arch / CachyOS: [docs/linux-cachyos-dev.md](docs/linux-cachyos-dev.md).

### Windows 10 22H2 / 11 (x64, preview)

Run `MoleCP_<version>_x64-setup.exe`; no administrator needed. The installer is not signed yet: SmartScreen →
*More info* → *Run anyway*. Each tunnel, terminal and file browser logs in on its own there. The other differences are
in the [user guide](docs/guide/user-guide.md#windows-preview--10-22h2-or-11).

### Tools and updates

Database clients, sshfs and the AWS tools are needed only for the modules you use. **Setup → Requirements** lists
exactly those with their install command. MoleCP looks for new versions once a day and offers the download; it never
installs anything itself.

## The connections file

You can do everything in the app. To share or write connections by hand, use this YAML format:

```yaml
format: molecp-connections
version: 1
connections:
  - name: reports1
    group: finance
    teams:
      - finance
    host: reports1.example.com
    modules:
      - type: terminal
      - type: files
      - type: database
        name: mysql
        engine: mysql
        local-port: 33238
        target: /var/run/mysqld/mysqld.sock   # socket or host:port
        ai: auto                              # auto | named (only when you name it) | off
      - type: logs
        name: app
        format: json
        path: /var/log/reports/app.log
```

<details>
<summary><b>Example:</b> an EC2 instance through AWS Session Manager with an RDS database</summary>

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

</details>

Every key and module type: [format reference](.ai/rules/40-connections.md).

## Try it without real servers

[`testenv/`](testenv/README.md) starts SSH hosts, databases, file servers, a web app and MCP servers with dummy data in
Docker, and writes a `dev-connections.yaml` to import:

```bash
testenv/setup.sh
```

## Development

Rust and Tauri 2 with a Vue 3 frontend. You need rustup, Node.js 24 and, on Linux, the WebKitGTK packages from
[`linux-dev.Dockerfile`](rust/docker/linux-dev.Dockerfile). Run each command from the project root:

```bash
(cd rust/ui && npm ci && npm run build)   # frontend, embedded into the app
rust/cargo test --workspace --locked      # cargo with the build folder outside the project
tests/regression.sh                       # golden files, round trips, self-test
(cd rust/ui && npm run dev)               # the UI in a browser, with mock data
rust/build.sh                             # packages for every platform this machine can build
```

Start with [`CONTRIBUTING.md`](CONTRIBUTING.md). Project rules, plans and decision records are in [`.ai/`](.ai/),
known errors and their fixes in [troubleshooting](.ai/troubleshooting.md).

### Builds for your organization

MoleCP suggests new releases from this repository. If you hand out your own, reviewed builds, leave that out:

```bash
MOLECP_UPDATE_CHECK=off rust/build.sh
```

Such a build never asks GitHub for new versions, and no user setting switches the check back on. Settings → General →
Updates says that updates come from whoever provided the app. Your users then do not hear about security fixes from MoleCP
either: follow the releases yourself (on GitHub **Watch → Custom → Releases**) and hand out new builds.

## License

[MIT](LICENSE) © 2026 Danny Meyer and the MoleCP contributors

Product names and logos are trademarks of their respective owners and are used only to name the supported
databases and cloud services; MoleCP is not affiliated with or endorsed by them. Logo sources:
[docs/img/logos](docs/img/logos/README.md).
