# MoleCP

[![CI](https://github.com/MoleCP/MoleCP/actions/workflows/ci.yml/badge.svg)](https://github.com/MoleCP/MoleCP/actions/workflows/ci.yml)

<img src="rust/crates/app/icons/logo.svg" width="112" alt="MoleCP logo" align="right">

**Give your AI assistant safe, read-only access to your databases, server files and team MCP servers – through your
own SSH logins.**

MoleCP is a desktop app for macOS and Linux. It is an MCP server for any AI assistant that speaks MCP – Claude,
Grok Build (formerly Cursor), GitHub Copilot, Codex, LM Studio with local models and more. It finds the right table, asks you before it
opens a tunnel and runs read-only queries – and it is also the place where you manage the SSH side of your daily work:
port forwards, SFTP mounts, a file browser, terminals and a read-only SQL browser. Built with Rust and Tauri 2. OpenSSH does the logins (security keys such as YubiKey included).

<p align="center"><img src="docs/guide/img/mcp-activity.gif" width="860" alt="Activity tab: live data flow from AI assistants through MoleCP to databases, files and remote MCP servers"></p>
<p align="center"><sub>The <b>Activity</b> tab: every tool call of your AI assistants, live – from the assistant through MoleCP to your servers.</sub></p>

## MCP: your AI assistant meets your servers

Ask *“How many orders did VIP customers place last month?”* and the assistant can answer it on its own: it searches
your **glossary** and **data catalog** for the right table, finds the server that has it, asks you to open the
tunnel, and runs one read-only `SELECT`. It never sees a password, never opens a connection without your click and
cannot write.

```mermaid
flowchart LR
    A["AI assistant<br/>any MCP client"] -- "MCP (stdio)" --> C["molecp-cli --mcp"]
    C -- "local socket" --> M["MoleCP app"]
    M -- "approval dialog" --> U(("you"))
    M -- "SSH tunnel<br/>your login, your key" --> DB[("MySQL / MariaDB / PostgreSQL / ClickHouse / MongoDB / Redis")]
    M -- "SFTP / SCP" --> F["server files"]
    M -- "HTTP + OAuth" --> R["remote MCP servers"]
```

1. **Find** – `find_data` and `describe_table` search the glossary (business terms → tables) and your data catalog
   (databases, tables, columns – collected with your database login, never table contents). No tunnel needed.
2. **Ask** – `connect_server` shows you a dialog. You allow it and log in as usual (PIN + touch with a security key).
3. **Read** – `query` runs one read-only statement inside a read-only transaction.

<p align="center"><img src="docs/guide/img/mcp-approval.png" width="430" alt="Approval dialog before a tunnel opens"></p>

### Tools your assistant gets

| Tool | What it does |
|---|---|
| `list_servers` | Servers with a MySQL / MariaDB / PostgreSQL module that you ticked for Connect, with tunnel status |
| `find_data` | Keywords → matching glossary terms, tables and the servers that have them |
| `describe_table` | Columns of a table with its glossary notes and the servers that have it – no tunnel |
| `connect_server` | Asks you to open a tunnel (dialog), then waits for your login |
| `query` | One read-only statement (`SELECT`, `WITH … SELECT`, `SHOW`, `DESCRIBE`, `EXPLAIN`), row limit |
| `list_file_sources`, `access_files` | File sources (SFTP / SCP folders of your servers, local folders) and asking for access |
| `find_files`, `list_files`, `file_info` | Search and browse the stored file metadata (names, sizes, SHA-256, summaries) |
| `read_file`, `refresh_files` | Read a text file of an accessed source, read the metadata again |
| `save_file_summary` | Keep a short summary of a file it read (only with your consent, personal data refused) |
| *tools of remote MCP servers* | Passed on from your team's MCP servers – only the ones you reviewed |

### Safe by design

- **Read-only, twice.** Every statement runs in a read-only transaction *and* passes MoleCP's own SQL check (single
  statement, read-only, string and comment aware). Use a read-only database user anyway – a `SELECT` can still call a
  function with side effects.
- **You approve.** No tunnel opens without your click; logins stay yours (askpass dialogs in the app, security-key
  touch). Only connections you ticked for Connect are offered; a database module can be *only when named* or off.
- **Secrets stay local.** Passwords, passphrases and PINs live in the macOS Keychain / Linux Secret Service, never in
  argv, logs, the web view or an MCP answer.
- **Reviewed tools only.** Tools of remote MCP servers are offered after you reviewed them (read by default). A tool
  that changed is blocked until you look again; writing tools need an extra switch and a dialog per call.
- **Files on request.** Nothing is listed or read before you allow access. Hidden files (`.env`, `.ssh`) stay out,
  remote folders are read over SFTP – never through a mount.

### Glossary and data catalog

The **glossary** (`glossary.yaml`, shareable via a team folder or git) explains your business terms: what “active
customer” means, which table holds it, which columns matter, example SQL – and **team rules** that come with every
answer (“always exclude test customers”). The **data catalog** is collected automatically from every server you can
log in to, so the assistant knows where data lives without opening tunnels. Both live in the **Data tab** (sections
*Glossary* and *Data Catalog*), right next to the databases they describe.

<p align="center"><img src="docs/guide/img/mcp-glossary.png" width="860" alt="Data tab → Glossary: business terms, instructions for AI assistants and team rules"></p>
<p align="center"><img src="docs/guide/img/mcp-catalog.png" width="860" alt="Data tab → Data Catalog: what your assistant searches"></p>

### Remote MCP servers

Your team runs its own MCP server behind a jump host? Add it as an `mcp` module of a connection: MoleCP opens the
tunnel, does the OAuth login in your browser and passes the tools on to your assistant – after you reviewed them
(Settings → MCP → *Remote Servers*).

<p align="center"><img src="docs/guide/img/mcp-remote.png" width="860" alt="Remote MCP servers with tool review"></p>

### Files for your assistant

Folders of your servers (SFTP, or SCP-only servers) and local folders such as a Dropbox folder become **file
sources**. The assistant searches the stored metadata, asks for access, reads text files and can keep short
summaries – everything visible in Settings → MCP → *File Sources*.

<p align="center"><img src="docs/guide/img/mcp-files.png" width="860" alt="File sources with metadata and AI summaries"></p>

### See what your assistant does

The **Activity** tab is always live while AI assistants are allowed: which tools your assistant calls, the SQL it
sends, what it searches and reads – drawn as a data flow from your assistants through MoleCP to your servers, with a
pulsing badge on the tab and in the menu bar while a call runs. Requests only, never the answers, kept in memory.
**Log files** are optional (Settings → MCP → *Write log files*, off by default): one file per day, kept as long as
you choose, so you can look back at older days.

<p align="center"><img src="docs/guide/img/mcp-activity.png" width="860" alt="Activity tab: live data flow and the calls of an AI assistant"></p>

### MCP servers in the Data tab

The tools you confirmed for reading also power the **Data tab**: table list, structure and queries through the remote
server, plus a **Tools** pane that calls any tool with a form built from its input schema.

<p align="center"><img src="docs/guide/img/data-mcp-tools.png" width="860" alt="Data tab: tools of a remote MCP server"></p>

### Set up in one minute

Settings → **MCP** registers MoleCP with your assistant: *Copy Command* for Claude Code, *Add to Claude Desktop*,
*Add to Grok Build* (formerly Cursor) and *Add to OpenCode* (shown when they are installed). For Claude Code the command looks like this:

```bash
claude mcp add --scope user MoleCP -- '/Applications/MoleCP.app/Contents/MacOS/molecp-cli' --mcp
```

#### Other assistants

MoleCP is a plain **stdio MCP server**: every assistant that can start a local MCP server works with it. Name it
`MoleCP`, start `molecp-cli` with the argument `--mcp` – no environment variables, no URL, no API key (the app must be
running; it asks you before anything is opened). The command (the part after `--` of *Copy Command*) is:

| Installed as | Command | Arguments |
|---|---|---|
| macOS app | `/Applications/MoleCP.app/Contents/MacOS/molecp-cli` | `--mcp` |
| Linux `.deb` | `/usr/bin/molecp-cli` | `--mcp` |
| Linux AppImage | the AppImage itself, e.g. `~/Applications/MoleCP.AppImage` | `--mcp` |

| Assistant | How to add it |
|---|---|
| **GitHub Copilot** in VS Code | `code --add-mcp '{"name":"MoleCP","command":"<command>","args":["--mcp"]}'` – or *MCP: Open User Configuration* (`mcp.json`, key `servers`) |
| **GitHub Copilot CLI** | `/mcp add` in the CLI (type local / stdio), or `~/.copilot/mcp-config.json` (key `mcpServers`) |
| **OpenAI Codex** – CLI, IDE extension, ChatGPT desktop app (one shared config) | `codex mcp add MoleCP -- <command> --mcp` – or `[mcp_servers.MoleCP]` in `~/.codex/config.toml` |
| **LM Studio** (local models) | Program → Install → *Edit mcp.json*: `{"mcpServers": {"MoleCP": {"command": "<command>", "args": ["--mcp"]}}}` |
| **Goose** (local models via Ollama) | `goose configure` → *Add Extension* → *Command-line Extension* → `<command> --mcp` |
| Others (Cline, Continue, Zed, Cherry Studio, …) | Their MCP settings, "stdio" / "command" server: `<command>` with the argument `--mcp` |

ChatGPT in the browser (chatgpt.com) only connects to remote MCP servers over HTTPS and cannot start MoleCP. With
local models, pick one that is trained for tool calls (e.g. Qwen, Llama 3.1+, Mistral) – small models often call
tools badly; MoleCP's limits (read-only, your approval) apply to every assistant alike.

Queries need the `mysql` or `psql` client (Settings → Requirements shows what is missing and copies the install
command). Database logins are set per database module (Settings → Connections → module → *Your settings*).

<p align="center"><img src="docs/guide/img/settings-mcp.png" width="720" alt="Settings → MCP"></p>

## More than MCP

<table>
  <tr>
    <td width="68%"><img src="docs/guide/img/connect.png" alt="Connect tab"></td>
    <td><img src="docs/guide/img/panel.png" alt="Menu bar panel"></td>
  </tr>
</table>

- **Three tabs for daily work** – *Connect*, *Data* and *Activity*. Everything you set up once (connections, MCP,
  SSH identities, secrets) is in **Settings** (⌘,).
- **Connect tab and menu bar** – one row per connection, one button per module: port forwards (one `ssh -N` tunnel
  per module), SFTP mounts, file browser, terminal. Favorites connect with one click (“2/3 connected”); the menu bar /
  tray panel has search, favorites, active connections and a team filter.
- **Security keys** – FIDO2 keys (YubiKey) with PIN and touch handled by the app: one login per key operation, at most
  one failed automatic PIN attempt, touch notices that name the host, disconnect when the key is pulled.
- **Mounts and files** – sshfs mounts over the shared login, an own SFTP file browser (upload, download, copy between
  servers) – no FUSE needed for browsing.
- **Data tab** – a read-only browser for MySQL, MariaDB, PostgreSQL, ClickHouse, SQLite, MongoDB and Redis: data
  with filter and sort, structure, query tabs with completion, export (CSV, JSON, SQL, Markdown) – every statement read-only. Next to it the glossary and the data
  catalog your AI assistant uses.
- **Connections with modules** – a connection says how to reach a host (optionally via a jump host); its modules say
  what to do there: terminal, files, mount, database, port forward, remote MCP server. Team and personal parts,
  import with review (shared files are treated as untrusted), export per team, optional SSH config export – all in
  Settings → Connections.
- **Robust in daily use** – reconnect after LAN ↔ Wi-Fi switches, notifications for dropped tunnels, pinned host keys,
  diagnostics without secrets, light and dark appearance.

The [user guide](docs/MoleCP-User-Guide.pdf) explains every tab with screenshots.

## Install

Downloads: [GitHub Releases](https://github.com/MoleCP/MoleCP/releases).

**macOS 14+** (Apple Silicon and Intel): unzip `MoleCP_<version>_macos_universal.zip` and move `MoleCP.app` to `/Applications`. The app is
ad-hoc signed but not notarized, so remove the download quarantine once:

```bash
xattr -dr com.apple.quarantine "/Applications/MoleCP.app"
```

(or System Settings → Privacy & Security → *Open Anyway*). Logins with a security key need OpenSSH from Homebrew
(`brew install openssh`) – Apple's ssh cannot use them; mounts need sshfs with macFUSE or FUSE-T.

**Linux** (x86_64, arm64): install the `.deb` (`sudo apt install ./MoleCP_<version>_amd64.deb`) or run the AppImage
– saved as `~/Applications/MoleCP.AppImage` (made executable with `chmod +x`): "Open at login" and the MCP setup store
its path, so an update replaces the file under the same name.
It needs `openssh-client`, a Secret Service (GNOME Keyring, KWallet) for saved secrets and on GNOME the AppIndicator
extension for the tray icon. `testenv/setup-linux.sh` checks and – after asking – installs the packages
(pacman / apt / dnf); Arch / CachyOS notes: [docs/linux-cachyos-dev.md](docs/linux-cachyos-dev.md).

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
      - type: database
        name: mysql
        engine: mysql
        local-port: 33238
        target: /var/run/mysqld/mysqld.sock
        ai: auto                       # auto | named | off – what AI assistants may use
      - type: mcp
        name: common
        url: http://mcp.example.test:8080/mcp
        local-port: 48980              # reached through this connection's tunnel
        auth: oauth
```

## Try it without real servers

[`testenv/`](testenv/README.md) starts SSH hosts, MySQL, PostgreSQL, SFTP / SCP accounts and two MCP servers with
dummy data in Docker and writes a matching `dev-connections.yaml` to import:

```bash
testenv/setup.sh
```

## Build and develop

Requirements: rustup (pinned toolchain in `rust/rust-toolchain.toml`), Node.js 22, on Linux the WebKitGTK dev
packages (see `rust/docker/linux-dev.Dockerfile`).

```bash
cd rust/ui && npm ci && npm run build && cd ../..   # frontend (embedded into the app)
rust/cargo test --workspace --locked                # rust/cargo = cargo with the build folder outside the project
tests/regression.sh                                 # golden files, round trips, self-test
cd rust/ui && npm run dev                           # UI in the browser against mocks
rust/build.sh                                       # full build: every platform this machine can build → rust/release/
rust/build.sh --macos                               # macOS app + ZIP only (--native: this Mac's architecture)
rust/build.sh --linux                               # .deb + AppImage (amd64, arm64) via Docker
git tag v0.10.0 && git push origin v0.10.0         # GitHub builds all platforms → draft release (ADR 0038)
```

Project rules (toolchain, coding, SSH and security-key pitfalls), decision records and plans live in
[`.ai/`](.ai/) – they are written for humans and AI assistants alike. Start with
[`CONTRIBUTING.md`](CONTRIBUTING.md); security reports via [`SECURITY.md`](SECURITY.md).

## Documentation

- [User guide (PDF)](docs/MoleCP-User-Guide.pdf) – source `docs/guide/user-guide.html`, screenshots from the mock UI
  (`docs/guide/shots.mjs`)
- [CHANGELOG.md](CHANGELOG.md) – changes per build
- [Troubleshooting](.ai/troubleshooting.md) – error messages → cause → fix
- [Decision records](.ai/decisions/) – why things are built the way they are

## License

[MIT](LICENSE) © 2026 Danny Meyer and the MoleCP contributors
