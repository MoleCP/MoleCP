# MoleCP – User Guide

Connections to your servers, databases, files and team MCP servers – from the menu bar.

Beta · macOS, Linux and Windows (preview). Screenshots show demo data in dark mode.

1. [What MoleCP does](#1-what-molecp-does)
2. [Install](#2-install)
3. [First start: import your team's connections](#3-first-start-import-your-teams-connections)
4. [Connect page and menu bar](#4-connect-page-and-menu-bar)
5. [Connections and modules](#5-connections-and-modules)
6. [Creating a connection (wizard)](#6-creating-a-connection-wizard)
7. [Team, personal and sharing](#7-team-personal-and-sharing)
8. [Data page](#8-data-page)
9. [Monitor: watch web pages](#9-monitor-watch-web-pages)
10. [AI assistants (MCP)](#10-ai-assistants-mcp)
11. [Security](#11-security)
12. [Troubleshooting](#12-troubleshooting)

## 1. What MoleCP does

MoleCP starts and watches your SSH connections: port forwards to databases and web tools, SFTP mounts, a file browser, terminal sessions and read-only database access – also for AI assistants that speak MCP (Claude, Grok Build (formerly Cursor), GitHub Copilot, Codex, LM Studio, …). It uses the OpenSSH you already have (security keys such as a YubiKey work), asks for passphrases, PINs and passwords in its own dialogs and can keep them in the Keychain.

Everything is organized as **connections**: a connection says *how* you reach something (a host, maybe through a jump host), its **modules** say *what* you do there – terminal, files, mount, database, port forward, logs, API or a remote MCP server.

The main window has a **sidebar** with three groups. **Work**: Connect (⌘1), Data (⌘2) and Monitor (⌘3, while switched on). **AI Assistants** (while AI assistants are allowed): Activity (⌘4), Glossary, Data Catalog, Sources (remote MCP servers, APIs, file sources) and Access (what assistants may do, where they are set up). **Setup**: Connections (⌘5 – your connection list, import and export), SSH Export and Requirements. Badges show what needs a look: active tunnels, failing Monitor checks, running assistant calls, tools and API operations waiting for your review (Sources – the same numbers on its **To Review**, Remote Servers and APIs buttons), unsaved connections, a missing tool. On Linux and Windows every shortcut uses Ctrl instead of ⌘. The button at the bottom of the sidebar shows icons only; a narrow window does that by itself. Right click a sidebar item → **Open in New Window** to keep a page in a window of its own, e.g. Monitor next to the Connect page.

**Sorting**: favorites (the tiles themselves), Monitor checks and connections within a group can be dragged into another order. Point at a row and grab the handle (⋮⋮) at its left; with the keyboard, focus the handle (Tab) and press ↑/↓. Sorting is off while a filter is active. A new order of connections is part of your unsaved changes – click **Save**.

**Search and actions** (⌘K, or the search field at the top of the sidebar) finds pages, settings, favorites, connections, tables and saved queries and runs their actions directly: “shop term” opens a terminal on shop-db1, “grafana” opens its forward, “orders” opens the table in a tab of the Data page. A saved query is opened, not run. The empty search starts with what you used last. Start with `>` for actions only, `#` for tables and queries, `/` for pages and settings. ↑/↓ choose, Return runs, Esc closes.

![Search and actions](img/command-palette.png)

*Search and actions: one field for pages, settings, tables, saved queries and the actions of your connections.*

**Settings** (⌘, or the gear at the bottom of the sidebar) keeps only how this computer behaves, in four tabs: **General**, **Logins & Keychain** (SSH identities, security key, saved secrets, database logins; called “Logins & Secrets” on Linux), **Network & Mounts** (network changes, dropped tunnels, lost mounts, the mount folder) and **Tools** (paths of sshfs and the database clients).

## 2. Install

### macOS (14 or newer)

1.  Open the disk image `MoleCP_<version>_macos_universal.dmg` and drag `MoleCP` onto `Applications`.

2.  The app is not notarized. On the first start macOS says it “cannot verify” the app – open **System Settings → Privacy & Security → Open Anyway**, or run once:

        xattr -dr com.apple.quarantine /Applications/MoleCP.app

3.  MoleCP lives in the menu bar (mole icon). It starts at login and opens no window on its own.

### Linux

Debian, Ubuntu and their relatives: install the `.deb` package (`sudo apt install ./MoleCP_<version>_amd64.deb`).

Any other distribution (Arch, CachyOS, Manjaro, Fedora, …): open a terminal and run

    curl -fsSL https://github.com/MoleCP/MoleCP/releases/latest/download/install-linux.sh | bash

It needs no administrator password: it downloads the AppImage for your processor from the newest release, checks it against the release's checksums, saves it as `~/Applications/MoleCP.AppImage`, makes it executable and starts MoleCP – which adds itself to the start menu. To update, run the same command again (quit MoleCP first, or restart it afterwards – the script never stops a running MoleCP). Already downloaded the AppImage? `bash install-linux.sh MoleCP_<version>_amd64.AppImage` installs that file. If FUSE is missing, the script names the package to install (`fuse3`).

By hand: save the AppImage without the version in its name, as `~/Applications/MoleCP.AppImage`, and make it executable (`chmod +x`): “Open at login” and the AI assistants’ setup store its path, so replace the file under the same name when you update.

GNOME needs the AppIndicator extension for the tray icon; without a tray everything works from the main window.

### Windows (preview – 10 22H2 or 11)

Run `MoleCP_<version>_x64-setup.exe`. It installs for your user only – no administrator needed. The installer is not signed yet: when SmartScreen says “Windows protected your PC”, choose **More info → Run anyway**. MoleCP lives in the notification area next to the clock (Windows may put a new icon in the overflow **^** – drag it onto the task bar to keep it visible): a left click opens the panel, a right click the menu.

What differs from macOS and Linux:

- **One login per module.** Windows' OpenSSH cannot share one login between connections, so every tunnel, file browser and terminal logs in on its own – with a security key that is one touch each.
- **Mounts** need WinFsp and SSHFS-Win (Requirements shows the `winget` commands). A mount appears in File Explorer at its mount folder and logs in with MoleCP's own login; it ends when MoleCP quits. When the connection drops, MoleCP mounts it again under the **Lost mount** settings (Settings → Network & Mounts), like on macOS and Linux.
- **OpenSSH**: Windows 10 ships OpenSSH 8.1, which cannot use security keys and is older than MoleCP needs – Requirements offers `winget install --exact --id Microsoft.OpenSSH.Preview` (Windows 11 ships a current one).
- **ClickHouse** has no Windows client: set the database module's **Protocol** to **HTTP** (target usually `host:8123`) – curl, which Windows ships, reads it. **Redis** needs no client (MoleCP has its own), except for a module with TLS.
- Saved passwords and PINs are sealed like on the other systems; their key is in the **Windows Credential Manager** (generic credential `MoleCP/master-key`). Terminals open in Windows Terminal (else a console window).

### Requirements

**MoleCP → Requirements** lists only what the connections you use need – a connection ticked for Connect, with the module switched on. A missing tool shows its install command like in a terminal: copy it, click **Open Terminal** and paste it there (MoleCP never runs it itself). With no such connection the list is empty; MoleCP then needs nothing else (e.g. when it only serves remote MCP servers or local folders). A missing tool you don't need (e.g. the MCP setup of an AI client you don't use) can be **ignored**: it stays in the list as “ignored” but no longer raises the badge or the panel's Attention block; **Don't Ignore** brings the warning back.

| Tool                                                                                                                                             | Needed for                                                                                |
|--------------------------------------------------------------------------------------------------------------------------------------------------|-------------------------------------------------------------------------------------------|
| OpenSSH client (Linux) / OpenSSH from Homebrew (macOS)                                                                                           | any SSH connection / logins with a security key – Apple's ssh can't use them              |
| libfido2 (Linux)                                                                                                                                 | logins with a security key                                                                |
| sshfs + macFUSE or FUSE-T (Linux: FUSE 3; Windows: SSHFS-Win + WinFsp)                                                                           | a mount module                                                                            |
| `mysql` (or `mariadb`) / `psql` / `clickhouse-client`                                                                                            | a MySQL / MariaDB / PostgreSQL / ClickHouse database module (Data page and AI assistants) |
| `mongosh` / `redis-cli`                                                                                                                          | a MongoDB / a Redis module with TLS (Data page and AI assistants)                         |
| `curl`                                                                                                                                           | remote MCP servers, Elasticsearch, ClickHouse over HTTP, the update check (macOS has it)   |
| AWS CLI + Session Manager plugin                                                                                                                 | connections through AWS Session Manager                                                   |
| MCP in Claude Code, Claude Desktop, Codex, VS Code (GitHub Copilot), GitHub Copilot CLI, Grok Build, Antigravity, Gemini CLI, Windsurf, OpenCode | shown while AI access is on and that assistant is installed                               |

### Updates

MoleCP asks GitHub for new versions at launch and once a day (**Settings → General → Updates → Check for new versions**, on by default; **Check Now** asks right away). When a newer version is published it shows **Version … is available** with a **Download** link for exactly the file your computer needs – the disk image on a Mac, the AppImage or the `.deb` on Linux, for your processor – plus a link to the release notes. The panel shows a small **Update …** link next to the version. MoleCP never downloads or installs anything itself: your browser downloads the file, you quit MoleCP and replace the app as described above (Linux AppImage: run the install command again). Beta builds and pre-releases are not offered.

If Settings says **This build does not check for new versions**, your organization built MoleCP itself and left the check out: you get new versions from there. (For whoever builds it: `MOLECP_UPDATE_CHECK=off rust/build.sh`, see the README.)

Once per new version, shortly after MoleCP starts, a small **Update Available** window shows what changed in every version newer than yours, with **Download Update** and **Release Notes**. It does not take the keyboard – you can keep typing in the app you are in – and it does not come back for the same version. Tick **Don't show update notices in a popup** in it (or untick **Show new versions in a popup at app start** in Settings) to switch it off; the link in the panel and Settings stay. **What's new** in Settings opens the window any time.

On a Mac the window and Settings also show the Terminal command that removes the quarantine flag from the new version (`xattr -dr com.apple.quarantine …`, with the path of your installed app) – copy it, click **Open Terminal** and paste it after you replaced the app. MoleCP never runs it itself.

On Windows and Linux MoleCP runs once per user: starting it again shows the window of the running MoleCP.

### Reset and uninstall

**Settings → General → Reset** shows a list (with sizes) before anything is removed:

- **Clear Cache…** – data catalogs, file catalogs and AI summaries, logs and leftovers of early builds. MoleCP collects them again when needed; your connections, settings and saved passwords stay, tunnels stay connected.
- **Clear Cache & Config…** – everything MoleCP wrote on this computer: connections, settings, saved passwords and PINs, logs, the login item, the SSH export and its entries in the AI assistants' config files (Claude Desktop, VS Code, Grok Build, OpenCode, …). Every connection ends, then MoleCP quits. Export your connections first if you want to keep them (Connections → Export… → Complete). Claude Code keeps its own list – the dialog shows the command to remove MoleCP there.

Afterwards delete the app itself: move `MoleCP.app` to the Trash, delete the AppImage, `sudo apt remove molecp`, or on Windows uninstall it in **Settings → Apps**. Not touched: `~/.ssh/known_hosts`, your mount folder, a glossary file you chose elsewhere and exported files. If the app does not start any more: `molecp-cli --reset all` (add `--dry-run` to only see the list).

## 3. First start: import your team's connections

At the very first start MoleCP opens a **setup wizard**: requirements, your SSH login, your connections (import a file, take over servers from `~/.ssh/config` (Windows: `%USERPROFILE%\.ssh\config`), create one or later; **Show in Connect** picks the groups for the Connect page, **All** ticks or clears every connection), security, how the app runs and AI assistants. Every option is explained in a sentence (the **(i)** icon has the details) and applies right away; **Skip setup** keeps the defaults. **Settings → General → Run Setup Again** opens it again later.

Without connections the Connect page offers **Open Connections…** – it opens **Connections**. Click **Import…** and choose the file you got from your team (for example `connections_team_sales.yaml`). MoleCP asks how to treat it:

- **My file – import**: your own export (e.g. from your other Mac) – imported right away.
- **Foreign file – review**: from a colleague or chat – you see every connection with what is new, what changes and what to look at before anything is imported.

**Replace all connections** (a checkbox in the import) makes the file the complete list: connections that are not in it are removed. Missing team connections are listed and removed; your personal ones are listed with a checkbox each – none is ticked, **Select all** ticks them all – and only the ticked ones are removed.

![Import review](img/import-review.png)

*Review of a foreign file: new and changed connections, points to check (missing host keys, jump hosts, addresses that are opened), and a connection that only carries personal modules – skip it or take it over as your own copy. The document icon opens a connection as YAML to adjust it before importing.*

Then tick **Connect** next to the connections you use – they appear in the Connect page and in the menu bar. Each module tile of a connection has a checkbox of its own: untick a module you don't use (another team's database, a mount you don't need) and it disappears from Connect and the menu bar, opens no tunnel and is not offered to AI assistants – only for you on this computer. A connection with some modules off shows a minus; a click on it switches all its modules on again, and unticking every module unticks the connection. Connections without SSH (MCP servers and APIs by URL, local folders, SQLite files on this computer) have no Connect checkbox – their modules are switched one by one; a module switched off there is not offered to AI assistants and not shown in the Data tab. Your SSH user and key are set once in **Settings → Logins & Keychain** (identities). Light or dark windows: **Settings → General → Appearance** (System follows your Mac or desktop).

## 4. Connect page and menu bar

![Connect page](img/connect.png)

*Connect page: favorites, what runs right now with its next step, recent modules, then one row per connection by group – ☆, status, name, a chip per module, terminal, file browser, Finder, upload in fixed columns and one main button.*

- **Running now**: one line per module that is up or on its way. A tunnel shows its local address (click copies it) with **Open in Data** for a database or **Open in Browser** for a web forward; a mount its folder with **Show in Finder** and **Upload…** (or drop files on it); a terminal connection **Open Terminal** and **Close**; AI access **End Access**. A login that waits shows what for, with **Show Log** and **Cancel**. **…** at a line is the module's menu, **…** at the name the connection's. A running connection shows only here – a group whose connections all run is hidden meanwhile. **eye** → **Show Running in Groups Too**, or the link in a group's title, keeps them in their group as well.
- **Toolbar**: filter field (name, host, group, module name or local port), **List** / **Map**, the **life ring** (what the page shows), the **eye** (view options, remembered: the sections **Running Now** and **Recent**; **Buttons Always** – off: terminal, file browser, Finder and upload show when the pointer is on a row; **Host Names Always** – otherwise the host appears next to the name on hover; **Unavailable Buttons** – a faint, dashed button where a connection has no such module), **Details**, and **End…**: **Disconnect all tunnels**, **Unmount all**, **Close terminal connections**, **End AI access** – each with its count – or **End everything**.
- **Filter bar**: **All**, **Active**, **Problems** (an error or a host key that is not checked) and **Favorites**, then the kinds that are up – tunnels, mounts, terminals, AI access – each with its count. A click shows only those, a second click all again.
- **Details**: click a connection's row next to its buttons (a second click closes them again), **Details** in the toolbar or the right-click menu, or press **→** on a row. The pane shows the way the login takes, host and user, every module with target and local address, and a switch per log / file source for AI access; the pencil opens the connection in Connections. It follows the row you click. The window gets wider while the pane is open, so the list keeps its width; without room on the screen the pane lies over the list. **Esc** or **✕** closes it.
![Connect page with details](img/connect-details.png)

*Details of the selected connection beside the list.*

- **Connect / Disconnect** (the main button) starts or ends every tunnel of the connection; a connection without tunnels shows **Mount** / **Unmount** or **Terminal** there. **Return** on a selected row does the same, **↑ / ↓** move between rows, **Space** (or right click, or **…**) opens the row's menu.
- **Module chips**: every tunnel is a chip with its local port (`mysql :33238`) – green while connected, orange while connecting, red after an error. A **click** on the chip connects or disconnects only that module; each tunnel logs in on its own (with a security key one touch per module). The **▾** of a chip (or a right click on it) has the rest: **Open in Browser** for a web forward (also **Open** next to the chip while connected), **Open in Data** for a database (also **Data** on the connected chip), **Copy Address** / the ready client command / JDBC URL, **Local Port…** (only on this computer, while disconnected), **Favorites…** and **Show Log**. A SQLite file on this computer is a dotted chip “local” – no tunnel needed. AI assistants, the Data page and your own tools (DBeaver, browser) use the local port.
- **Search and filter fields** (here and everywhere else in MoleCP) take several alternatives separated by `|`: `prod|stage` shows everything that contains “prod” or “stage”.
- The **mount** chip mounts the SFTP folder (click), its **▾** has **Show in Finder**, **Upload…**, the endpoint's file browser and **User and Mount Point…** (your SFTP user and local mount point, only on this computer). The **Finder** column opens the mounted folder (grey until it is mounted), **Upload** sends files or folders – also by drag & drop on the row.
- The **file browser** (arrows icon) and the **terminal** open over the same login – one touch for both; both turn green while connected, right click the terminal to close its connection. With several targets (further Files modules, a mount on another host) the arrows icon shows their number and a click lists them. On a server with **SCP only** the arrows icon has the “unavailable” look: the file browser needs SFTP, your assistant reads the files over SCP.
- **AI access** of logs and file sources: one chip per kind – the source's name, or “Logs 1/3” for several. A click lists every source with a switch: opening one lets your assistant read it without an approval dialog (with *Ask for every task* it still asks), closing it ends the access; **Access All** / **End All** for all of them. The chip turns green while all are open (dashed while some are). **End…** → **End AI access** in the toolbar closes all of them.
- **Errors** of a tunnel, mount or terminal login stay in a line under the row until you dismiss them. **Try Again** starts exactly the part that failed, **Show Log** opens its log, **✕** clears that connection's errors and **Clear errors** in the filter bar (shown only while there are any) all of them; the logs stay. An error you have seen – on the Connect page or in the menu bar panel – turns into a grey note after 10 minutes (“Last attempt failed at 14:32: …”) and no longer counts as an error, e.g. for the ⚠︎ next to the menu bar icon. The next connect removes it anyway. In the menu bar panel, right-click a row → **Dismiss Errors**.
- **Favorites** are the tiles on top. A **click** connects everything in a favorite, top to bottom, and opens its windows; when all is connected already it brings the windows back to the front. It never disconnects. The tile shows one segment per module, “2/4” and how many windows it opens; hover it to see what a click does. Drag a tile (or ←/→ on it) to sort.
  - The **▾** lists every module with its state, connects or ends just that one and opens its window. Below: **Connect rest**, **Cancel** (stops the logins still to come), **Show all windows** and **End connections** – windows stay open.
  - **Add by dragging**: pull a module chip, the terminal or the file browser button of a row onto a tile and drop it on *Connect only* or *Connect + Data* (or the browser / the folder), or on **New favorite**. Esc cancels.
  - **Add with the ☆** of a row: choose the favorite on top, tick what it connects, and switch on **Open in Data**, **Open in Browser** or **Show in Finder** where you want the window too. Terminal and file browser always open. The ☆ is filled for the whole connection and yellow when some of its modules are in a favorite; a small ★ on a chip marks the module. A whole connection means its tunnels and mount, never a terminal or its AI access.
  - **Edit…** opens the favorite beside the list: its name, the order, what opens after each step, and **Open windows** – *When everything is connected*, *Each as soon as it connects* or *Only when I click*. Meanwhile the rows show everything you can add: click a chip or drag it to its place; a click on a tile chooses another favorite. Changes are saved right away; **New…** starts an empty one. **Split into modules** turns a whole connection into single steps.

![Editing a favorite](img/favorite-edit.png)
- **Recent** lists the last tunnels and mounts that are not up – a click brings one back.
- **Groups fold** with the arrow in front of their name. MoleCP remembers which groups are folded – also after a restart; the same goes for the groups you pin open in the menu bar panel.

![Menu bar panel](img/panel.png)

*Menu bar panel – click a section's title to fold it, drag it by the handle left of the title to move it: **Attention** (failing Monitor checks, a missing tool, reviews waiting – click to open it), the **Monitor** folders as their settings say (expanded, drop-down or one line), favorites, what is running now, groups. The cursor is in the search field when the panel opens: type part of a name, a module, a port or an action, ↑/↓ select a hit, Return connects or runs it, ⌘ Return (Ctrl+Return) opens its terminal, ⌥ Return (Alt+Return) its data. With connections of several teams a drop-down in the title of **Connections** shows one team or all. Logs and file sources have a switch for AI access; the folded “Logs” / “Files” line has one switch for all (half way while some are open), and **End all** → **End AI access** closes all of them.*

- **Header chips** count tunnels, mounts, terminals and AI accesses – a click filters **Running now** to that kind, a second click shows all again.
- **Search** finds connections first, then modules by name or local port, the tables of a database, favorites and actions (Open Terminal, Browse files, Lock Now, End everything, pages, settings). For a port such as `33238` it also offers to copy `127.0.0.1:33238`.
- **End all** in the title of **Running now** opens a menu: **End everything**, or only the tunnels, mounts, terminals or AI access.
- **Lock and disconnect** at the bottom forgets the unlocked passwords, passphrases and PINs and ends every connection at once – like pulling the security key, whatever the connections log in with. Nothing reconnects on its own afterwards. Also in the Connect page's **End…** menu and in the search (⌘K).
- Hover a favorite for its connections with every module, its address and state.
- **A favorite** connects and opens its windows like its tile in Connect. While it connects it lists its modules with what each is doing – connected, waiting for touch, next. **Cancel** stops the logins still to come; what is connected stays.
- **Recent** lists your last connections and mounts that are not active, each with a switch.
- Hover a connected forward: the copy icon copies `127.0.0.1:port`. A failed row shows **Retry**; with two or more failures **Attention** offers **Retry all**. A failing Monitor check stands in Attention with its cause and **Check now**; its folder under Monitor then only says “1 in Attention”. A tunnel that dropped while your saved values are locked offers **Unlock** – it reconnects right after. Attention also shows Sources reviews waiting (click opens AI Assistants → Sources).
- The line under the search shows what is up, the lock countdown (**Lock** locks now, also while the timeout lock is switched off) and a key: green while your security key is plugged in. Running AI assistant calls appear with their time and **Stop**. After a network change a banner shows how many connections are back, with **Stop** to end the reconnect run.
- **Sections of the panel**: click a section's title (Attention, Monitor, AI calls running, Recent, Favorites, Running now) to **fold** it – only the title stays, with a count (Monitor: its counts per state); click again to show it. To change the **order**, drag a section by the handle that appears left of its title (or focus the handle and press ↑ / ↓). MoleCP remembers both. The **Connections** title keeps its own click (open all groups and keep them open / fold them again).
- **Only problems** on the Monitor title shows just the checks with a warning or worse, a missing login or a broken dependency, under their folders – also for folders set to one line; nothing wrong = one “All OK” line. Checks listed in Attention are not repeated. Click it again for the folders as set in Monitor.
- **Settings → General → Menu bar panel**: how many recent entries (off, 1–5), the copy icon, the lock / key line, running AI calls, the network banner, Monitor outages and a waiting unlock in the icon, and a **global shortcut** that opens the panel from any app (click **Record…** and press it – it needs ⌘/Ctrl or ⌥/Alt; on Linux only under X11).

When several tunnels end at once, MoleCP shows one message that names what they share – for example "Connection through FinanceJump lost – 5 tunnels ended". Click it, or **Reconnect** in the menu bar panel under Attention, to connect all of them again. "Cause unclear" means that MoleCP cannot tell whether the jump host, the server or the network was the reason.

**The menu bar / tray icon** is filled while something is connected and shows a hand while a login waits for your touch. **⚠︎** next to it means a connection failed; a pulse line with a number means that many Monitor checks fail; a **lock** means a tunnel dropped while your saved values are locked – click the icon to unlock and reconnect (decline, and the next click opens the panel as usual). On Linux and Windows the icon has colored badges instead – orange: something waits for you, red: a failure – and the tooltip says what it is.

**Right-click the icon** for a menu without the panel: favorites, running connections with their actions, all groups, **Lock Now**, **Lock and Disconnect**, **End Everything**, Open Window, Activity, Settings and Quit.

### Security key

While ssh waits for your key, MoleCP shows “Touch your security key” with the step (“1/2 Jump host …”). Pull the key and MoleCP ends its connections (Settings → Logins & Keychain). Network changes (LAN ↔ Wi-Fi) reconnect the tunnels that ran. When the server of a mount restarts, MoleCP mounts it again with one login once the server answers – how many attempts and how far apart is set in Settings → Network & Mounts → Lost mount (default 10 attempts, 10 seconds apart; *Cancel* next to the mount stops it).

### Jump hosts

Jump hosts have their own row: open a terminal or the file browser on them directly.

### Map: which way a login takes

![Connect page, Map view](img/connect-map.png)

*Map: this computer on the left, then jump hosts, servers and their databases, forwards, MCP servers and mounts. A selected node shows its path at the bottom and the actions of its row.*

- **List \| Map** next to the search field switches the view (remembered). The map shows the connections ticked for Connect and every jump host on their way; **All connections** shows the others too, **Only active** only what is connecting or connected.
- Colors are the list's states: grey not connected, blue connecting, orange waiting for your security key, green connected, red failed. A jump host is green while anything behind it is connected. Dashed lines are a mount's own SFTP login, MCP servers reached directly and folders on this computer.
- **Hover** a node: its path (*This computer → jump host → server*) and everything that depends on it light up – handy when several tunnels dropped at once (they usually share a jump host). **Click** it for the same actions as its row: Connect / Disconnect, Open, Mount, Terminal, Files, Log.
- ⌘/Ctrl + scroll zooms, **Fit** shows everything. The search field dims what does not match.

## 5. Connections and modules

Connections are configuration: they live in **Connections**. The editor saves with **Save** (⌘S); leaving the page or closing the window with unsaved changes asks whether to save them.

![Connections](img/connections.png)

*Connections: the list shows each connection with its module icons (hover for details), team tags and a person icon for personal parts. On the right the overview – fields only appear when you click Edit or the pencil of a module.*

| Module       | What it does                                                                                                                                                                                                                                                                                                               |
|--------------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Terminal     | ssh session in your terminal app                                                                                                                                                                                                                                                                                           |
| Files        | file browser over the SSH login (start folder optional)                                                                                                                                                                                                                                                                    |
| Mount        | SFTP folder in the Finder – on the connection's host or on **another host** (own port, jump host, user, host key)                                                                                                                                                                                                          |
| Database     | MySQL, MariaDB, PostgreSQL, ClickHouse, MongoDB, Redis or Elasticsearch through its own tunnel, or a SQLite file on the server (read automatically: there when the server has sqlite3 3.37 or newer, else as an encrypted copy on this computer – or always one of the two; **Test** checks it and shows which way); choose whether it appears in the Data page and whether AI assistants may use it automatically, only when named, or not at all |
| Port forward | any port, optionally with a web address for “Open” (http/https only)                                                                                                                                                                                                                                                       |
| MCP server   | a remote MCP server for AI assistants – directly by URL or through the connection                                                                                                                                                                                                                                          |

**Your identity** (first row of **Login** under **Edit**): pick one of your SSH identities from **Settings → Logins & Keychain** instead of typing user and key – it replaces the login written into the connection, only for you on this computer, and is never saved in the connection or exported. The written login below it (user, key or password) is what colleagues use. A saved connection uses the identity right away, a new one after Save.

**Personal settings on this Mac** (below the overview) are yours only and never exported: the Connect selection. Settings of a single module are in the module itself, under **Your settings**: the database login, your own local port, the SFTP user and mount point. Files and Mount modules also take your own **Login** (an SSH identity – user plus key or password – for just this module), your own **Start folder** / **Remote path** and whether **AI assistants** may use the module on this computer. Both apply immediately, without Save, and never go into exports.

A connection can have **several Files modules**: the first may stay unnamed, every further one needs a **Name** (e.g. `logs` with the start folder `/var/log/app`). Each gets its own file browser button in Connect (the name is in its tooltip) and is a file source of its own for AI assistants.

**SSH Options** (when editing a connection) set a few ssh settings for this connection only: **Address family** (*IPv4 only* helps when a `.local` name answers on IPv6 first and the login hangs), **Compression**, **Connect timeout**, **Keepalive** and older algorithms for servers that offer nothing newer. Algorithms are always added to ssh's defaults; the import review points them out.

**Test Login** logs in once with the current values (also unsaved) and offers to **pin** the host key it saw.

### Duplicates: two connections to the same server

If two connections lead to the same server (same host, port and jump host), MoleCP says so: in the wizard under the host, at the top of the list (**1 possible duplicate**) and on the connection itself. It is only a hint. If you want both, click **It's Intended** – the hint goes away on this computer. Two connections with different logins are usually wanted, so they are only mentioned. An IP address and a DNS name of the same server are not recognized as the same.

**Merge…** makes one connection out of the two; a right click → **Merge with…** does it for any two connections. Choose which one stays and what applies where they differ – a connection has only one login, so with different logins one is dropped. The dialog lists what happens to every module: the same module in both becomes one, two different ones with the same name both stay and one gets a new name you can change. The former name keeps working (`ssh <name>`, jump host). Favorites, logins, ports, saved queries and history of this computer follow; open tunnels of the merged connection are closed. **Undo…** next to Save brings back both connections, but not the settings that moved.

Colleagues still have both until they import a new export. If their file brings the merged connection back, the import review leaves it out unless you choose **Import**.

### Go back to an earlier version

MoleCP keeps your connections as they were before each change – the newest 20. **Versions…** in the toolbar lists them with the reason (edit, import, AI assistant, merge) and what that change did. Select one to see what restoring it changes, click a connection for the exact lines, then **Restore**. The state before the restore becomes a version too, so you can always go back. Right after an import, **Undo…** next to Save opens the version from before it.

Settings of this computer – which connections are used in Connect, identities, logins, favorites – are not part of a version. A connection you deleted and restored must be ticked for Connect again.

### Cloud: AWS and Azure

Cloud servers, databases and file storage are connections like any other. What fits which case:

| You want                                                   | How                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
|------------------------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| An EC2 instance without open SSH port                      | Edit the connection → **Reached: through AWS Session Manager**. Host = the instance id (`i-0123456789abcdef0`), plus the AWS region and – if not the default – the profile from `~/.aws/config`. Needs the AWS CLI and the Session Manager plugin (MoleCP → Requirements) and your AWS login: run `aws sso login` in a terminal when it expired.                                                                                                                                                                  |
| Amazon RDS / Aurora, Azure Database for MySQL / PostgreSQL | A **Database** module on a connection inside the network (an SSH VM, or an instance reached through AWS Session Manager – mark it “Offer as jump host” to share it). Target = the database endpoint, e.g. `billing.c1a2b3.eu-central-1.rds.amazonaws.com:5432`. Set **TLS: required** – cloud databases usually demand it. For PostgreSQL, **required + check certificate** also checks that the certificate is the endpoint's (needs psql 16 or newer and the provider's CA in your system's certificate store). |
| Azure Blob Storage                                         | Turn on the storage account's **SFTP** endpoint and create a local user. Then a connection with host `<account>.blob.core.windows.net`, user `<account>.<container>.<user>` and a **Files** module (and a Mount if you want the folder in the Finder).                                                                                                                                                                                                                                                            |
| Amazon S3                                                  | Through an **AWS Transfer Family** SFTP server: a connection with its host name and a **Files** module.                                                                                                                                                                                                                                                                                                                                                                                                           |

![A connection reached through AWS Session Manager](img/connection-aws.png)

*A connection reached through AWS Session Manager, with an Amazon RDS PostgreSQL database whose certificate is checked.*

Not possible yet: Azure Bastion (use an Azure VM with SSH as jump host), databases reached without any SSH connection, and database logins with IAM / Entra ID tokens.

## 6. Creating a connection (wizard)

![New connection wizard](img/wizard-type.png)

*New… opens the wizard: choose what you connect, then name and login (with Test Login), the modules and finally group, teams and whether it is a team or personal connection.*

The type only preselects modules – everything stays editable. A **jump host** is a normal connection with “Offer as jump host”: other connections can log in through it. The steps follow the type: a **local folder**, an **MCP server**, an **API** and a **SQLite file on this computer** need no SSH login and no modules step (an MCP server or API behind a server gets a host for its tunnel); **Database** asks first whether it is on a server or a local file. **From ~/.ssh/config** lists the hosts of your ssh config (read when you click) and imports the ones you tick – each as Team or Personal, with tags and a group; commands in that file are never taken over. **Group** only arranges the list; **Teams** decide which connections a team export contains.

## 7. Team, personal and sharing

- **Team** connections are what your team shares; editing one is a team change.
- **Personal**: a whole connection or single modules (e.g. your own forward to a web UI on a team server). The connection's choice is inherited by its modules and can be switched per module.
- **Teams** are tags on connections (one connection can belong to several teams). **Groups** only arrange the list.
- **Teams of a module**: on a connection with several teams, each module can be for **all** of them or only for some (e.g. the billing database for *finance*, the Grafana forward for *sales*). Its tile and its chip in the list show the teams. A module can only name teams of its connection: if you remove a team from the connection, MoleCP marks the modules that named it until you choose their teams again or make them personal.
- **No team yet**: a module you add to a connection with several teams belongs to nobody until you choose. It works for you as usual, but no team's export contains it – only an export without a team filter does. MoleCP marks it with **No team**.
- Passwords, PINs and tokens are never part of a file – they stay in the Keychain (Linux: Secret Service).

![Team matrix](img/teams.png)

*Connections → Teams…: modules as rows, teams as columns. **All** = every team of the connection, also teams it gets later. The numbers in a connection's row switch all its modules at once.*

**Teams…** shows who gets what over all connections. The list on the left chooses the columns, up to four teams; a click on a name shows only that team, and “+2” in a row means further teams that are not shown. **Without team** lists the modules nobody has chosen a team for. The pencil next to a team **renames** it everywhere – send a new export afterwards, because a file with the old name brings it back. **Done** saves. The last step of the wizard has the same table; the editor of a single module has one checkbox per team.

![Export dialog](img/export.png)

*Export: pick connections (filter by team), then Personal, Team or Complete. The file name follows the suffix you type, e.g. `connections_team_sales.yaml`. Jump hosts the connections need travel along.*

With a team chosen in **Export**, the team file contains only that team's modules – each row says how many (“3 of 5 modules”, or “no module for finance”, then the connection stays out). **Everything (no team filter)** takes the modules of all teams. If selected modules have no team yet, the dialog says so and **Assign…** opens them in the matrix. When a colleague imports it, the modules of other teams on their computer stay; the review lists them (“Keeps your modules of other teams …”).

## 8. Data page

Browse tables, filter, sort and run SELECT queries on the databases of your connections – always read-only (read-only transaction plus a check of every statement). Database logins are set per database in its module (*Your settings → Login*). When a database refuses access, the message offers the fix right there: **Set Up Login…**, **Enter Password…** or **Edit Login…** – **Test Login** tries the values first, **Save and Retry** runs the query again, **Open in Connections** jumps to the module. Connect marks such a database with *Login missing*, *Password missing* or *No access*; a click opens the same window. User and password stay on your computer: they are not saved in the connection and never exported. If the database's tunnel is not connected yet, the Data page offers to connect just that one – also right when you pick a database that is not connected. Once it is up, the table list is read fresh, and the table, its structure or the schema overview load again by themselves.

- **Schema overview**: click a schema (MySQL database / PostgreSQL schema) in the sidebar to see all its tables with engine, estimated rows, data and index size, collation, auto increment, created / updated and comment. Click a column header to sort, a row to open the table. The collations in use are listed on top – mixed collations are marked, because joining text columns of different collations may need `COLLATE` and skip indexes. The arrow only folds the schema.
- **Column hints**: in the **WHERE** filter and in a query's `WHERE` / `JOIN … ON`, a column the table does not have is underlined in red (*Unknown column: statsu*, with *Did you mean status?* for a likely typo). A column no index can serve gets a blue dotted line; hover one for the reason – no index on the column, only a later column of a multi-column index, the column inside a function (`DATE(created_at) = …` – compare a range instead) or `LIKE '%…'`. Such a condition may make the database read the whole table – on big tables, add a condition on an indexed column. The notes next to the field (*Unknown column: …*, *No index: city*, *3 index notes*) list them all. The query still runs as typed. In the Query tab the hints appear after the first run (the structures of the query's tables are read then).
- **Reload**: the button next to the filter field reads the table list again; so does **Reload Tables** in the right-click menu of a schema or table (*Connect and Reload Tables* while not connected). The line below the filter field says when the list was read (*Tables read 3 h ago*, orange after a day). When a query fails on a table the list still shows – or a table page on one of its columns – the list is read again by itself. The schema menu also has **New Query in …** (a query tab that runs in that database), **Show Overview** and, for the open overview, **Reload Overview**; a table's menu has **Reload Rows and Structure** for the open table.
- **Structure** shows each column's collation (other than the table's: orange) and a line with engine, table collation, rows, sizes and times.
- **Export** of a query result you sorted by clicking a column header keeps that order – for the shown rows, the selected ones and “All rows”.
- **Query**: **Run** (⌘↩ / F9) frames what was sent in the editor – the query and the `SET @…` lines it used; the frame is red when the query failed or was refused.
- **Query tabs** close with the × on the tab or a **middle click** on it – closing a saved tab deletes its query.
- **Temporary queries** (clock icon, name in italics) are not saved and are gone when MoleCP quits. Create one with the clock button next to **+**; **Keep** in the query bar (or *Keep (Save Query)* in the tab's context menu) saves it like any other tab, *Make Temporary* does the opposite.
- **History** lists the queries you ran on this database. Type to search, click to put one into the editor; ✕ removes one, **Clear all…** removes all of this database. MoleCP keeps queries for 30 days on your computer only – change it in Settings → General → Query history.
- **Explain** shows the plan of the query under the cursor without running it. Full table scans are named above the plan with the database's estimate. On a small table they are normal; on a big one an index may help.
- **Format** (⇧⌘F) lays out the selection or the whole tab: each clause keyword (`SELECT`, `FROM`, `WHERE`, …) on its own line with its content indented below, one column per line, `AND` / `OR` on their own lines, subqueries indented. Only line breaks, spaces and the case of reserved words change – undo (⌘Z) brings the old layout back.

### Tabs: several connections in one window

![Tabs in the Data page](img/data-tabs.png)

*Two tabs side by side: a table of one database and a tool of an MCP server. The sidebar belongs to the tab with the blue line.*

- **+** (⌘T) opens a tab: search for a connection, a table or a saved query. In the sidebar, **+** on a row, **⌘-click** or a **middle click** opens a table or tool in a new tab.
- A click on a tab shows it. The small **arrow** in it changes the tab's connection. Nothing loads by itself then; when the new connection has the table you were looking at, **Open … here too** opens it.
- The button with the two halves shows **two tabs side by side**. A right click on a tab (or **…**) has the rest: **Move to New Window**, **Duplicate Tab**, **Close Other Tabs**, **Reopen Closed Tab** (⇧⌘T). **⌘W** closes a tab, the last one closes with the window; Ctrl+Tab goes to the next.
- The tabs in the **Query** view are your saved queries of that database – the same ones in every tab and window.
- After a restart the main window shows its tabs again, without connecting. Filters and tool arguments are not remembered.

### Server logs in the Data page

Log modules (section 10, *Server logs for your assistant*) show up in the connection list of a tab with a **LOG** badge. **Connect** opens the log in a session of the Data page – your assistant gets no access by that. **Rows** lists the newest matching lines (time window, conditions per field, text in the line, sort by clicking a column), **Group by** counts lines per field value or time bucket, or sums / averages a number field. The status line says whether the result is complete, how many lines were read and how much came to your computer.

The **sidebar** lists the log's fields (kind, how often they occur, a clock at the time field) and its files with size, newest first – read when you connect, again with the reload button next to the filter. Hover a field: the funnel adds a condition for it, the bars show its top values (lines per hour for the time field). Right-click a field for more: group by it, top values per hour, the average per hour of a number, a CIDR condition for an address, or copy its name. **Double-click a field** to show it as a column of Rows; the chips above the grid remove a column again, **Show All** brings every column back. The columns are kept until MoleCP quits.

![A log in the Data page](img/data-logs.png)

*Group by: requests per client address over the last 24 hours, counted on the server.*

**Live** follows the log while it grows – an access or error log you want to watch. Choose how often MoleCP looks (every 1–10 seconds) and **Start**: it shows the last part of the file, then every new line that matches your conditions and text. Errors are red, warnings and 4xx answers orange. The view stays at the newest line until you scroll up (**Jump to newest** brings you back); **Pause** holds new rows back without losing them, **Clear** empties the view. With a wildcard path (`*.access.log`) Live follows the newest matching file – its name is in the status line. A rotated file (logrotate) is followed from its new start; when more was written between two looks than MoleCP reads at once, it skips ahead and says how much it skipped. Live stops with **Stop**, **Disconnect**, the module's transfer limit, or a minute after the window closed.

![Live view of an access log](img/data-logs-live.png)

*Live: new lines of an access log as they arrive; errors and warnings stand out.*

### MongoDB and Redis

Both are read-only too: MoleCP never runs text you type as a script – it reads the request itself and refuses writes, server-side JavaScript (`$where`, `$function`), `$out` / `$merge`, `KEYS` and Lua scripts before anything is sent. A database user with read rights only is still the best protection (MongoDB role `read`, Redis ACL `+@read -@dangerous`). The login's **Database** is MongoDB's authentication database (empty = `admin`) or the Redis database number.

- **MongoDB**: collections appear as tables under their database. The filter is a document like `{status: "paid", total: {$gt: 10}}`; click headers to sort. Nested values open in the value viewer as JSON. **Structure** lists the fields of sampled documents (with their types and how often they occur) and the indexes. In a query tab write `db.orders.find({…}).sort({…}).limit(20)`, `db.orders.aggregate([…])`, `countDocuments`, `distinct`, `show collections` – ⌘↩ runs the request under the cursor (blank lines separate requests); pick the database above the editor or write `db.getSiblingDB("shop").orders…`.
- **Redis**: keys are grouped by the part before the first colon (`user:*`) per database (`db0`). The key browser shows type, time to live, size, memory and a preview of the value (a string's first 4 KB, the first 50 elements of a hash, list, set, sorted set or stream). The filter is a key pattern like `user:1*`. Redis has no Query pane – the key browser covers it; AI assistants can still send single read commands.

### Elasticsearch

For Elasticsearch 8; it needs only `curl`. Add a **Database** module with the engine **Elasticsearch** and the target `host:9200`.

- **TLS**: a new Elasticsearch 8 speaks https only – leave **on (https)**. Choose **off (http)** when TLS is switched off on the server. When the choice does not fit, the error says so.
- **Login**: user and password, or leave the user empty and enter an **API key** (the “encoded” value Kibana shows when the key is created). A role with `read` and `view_index_metadata` on the indexes is enough and the best protection; the number of documents in the table list also needs `monitor`.
- **Tables**: indexes, aliases and data streams, without hidden ones and those whose name starts with a dot. Numbered indexes behind an alias (`orders-000001`) appear only as the alias, daily indexes without an alias (`logs-2026.12.27`) as one entry `logs-*`.
- **Filter**: text like `status:paid AND total:>10`, or a query clause like `{"range": {"total": {"gt": 10}}}`. Click headers to sort; a text field is sorted by its keyword sub-field when it has one – **Structure** shows it as `text (.keyword)`.
- **Query tab**: write requests as in Kibana's Dev Tools, with a blank line between two of them; ⌘↩ runs the one under the cursor:

  ```
  GET orders/_search
  {"aggs": {"by_status": {"terms": {"field": "status"}, "aggs": {"sum": {"sum": {"field": "total"}}}}}}
  ```

  Aggregations become rows, one per bucket. Available are `_search`, `_count`, `_doc/<id>`, `_mapping`, `_cat/indices` and `_cat/aliases`. Everything that writes is refused before anything is sent, and so are scripts.
- Elasticsearch pages only through the first 10,000 documents – that is also the limit of an export. Narrow the filter to reach others.

### MCP servers in the Data page

![Tools pane of an MCP server](img/data-mcp-tools.png)

*An MCP server in the Data page (badge **MCP**): the sidebar lists its tables and tools; each tool gets a form built from its input schema and shows the answer as a table, JSON or text.*

The MCP server modules of your connections show up in the connection list too. MoleCP uses the server's tools where it can recognize them: a tool that **lists tables** fills the sidebar, one that **describes a table** fills **Structure**, and a **query** tool runs the **Data** pages, Count and the **Query** tab – still SELECT only. What works depends on the server; the **Tools** pane always lets you call any tool by hand. The database chosen in the Query tab goes to the query tool – as its database argument, or as the prefix of the table names after FROM/JOIN (visible in the sent statement).

- The sidebar groups the tools: **Tools** you can run, **Waiting for your review**, **Write tools** and **Excluded**. A server that cannot list tables shows only its tools.
- MoleCP did not recognize the table list or the query tool? Right-click the tool: **Use as Table List** or **Use as Query Tool** (**Not a Table List** undoes it). A table list is tried first – if its answer is no list of tables, MoleCP shows the answer and changes nothing.
- **Recent** next to **Run** lists arguments you used before with the number of rows. A click only fills them in. They stay in memory and are gone when MoleCP quits.
- Right-click a value in an answer to use it in another tool, e.g. **Open in get_ticket (ticket_id)** on a ticket number; **Open in Another Tool…** lists all that take a value. It opens a new tab with the value filled in and does not run by itself. MoleCP remembers which tool you chose for that column.
- Only tools you confirmed for **reading** run – review new tools right in their form, in Connections (connection → **MCP login and tools**) or under AI Assistants → Sources → Remote Servers (the same decision applies to AI assistants). Tools that write never run from the Data page.
- An MCP server starts **not connected** (grey dot), also when it is reachable by its URL. **Connect** in the sidebar starts its tunnel (if it has one), opens the login in your browser when the server needs one and none is saved (**Connect & Log In**), and opens a session – then the dot turns green. **Disconnect** ends the session (a tunnel stays; disconnect it in the Connect page). Opening a table while not connected asks **Connect to …?** first.
- **Log in…** also appears right next to a login error in the Data page; the login fetches the tools too. **Fetch Tools** reads the tool list again.
- If no tool names MySQL or PostgreSQL, MoleCP assumes MySQL quoting (shown in the Tools pane).

## 9. Monitor: watch web pages

Monitor calls status and HTML pages on a schedule and tells you when something breaks – an “uptime robot” inside MoleCP. It is off by default: switch it on in **Settings → General → Monitor** (the setup wizard asks once). Then the main window has a **Monitor** page and the menu bar panel a Monitor button in the color of the worst check.

- **New Check**: name, URL (http or https), interval and timeout, and optionally a module it **depends on** – pick it in the searchable list (e.g. `shop-prod+grafana`). `{port}` in the URL is that module's local port. A check through a tunnel runs only while the tunnel is connected; MoleCP never opens a tunnel for a check. If the module is removed later, the check shows **Broken** – choose another module or delete it.
- **Login**: the same kinds as an API module – none, API key (header, query parameter or cookie), bearer token, user + password (Basic, Digest, NTLM), Kerberos, OAuth client credentials (token URL, client id, scopes) or AWS Signature V4 – optionally with a **client certificate** and your own CA (see *Client certificates* under section 10; the certificate rows appear once the check is saved). Logins that need a browser are not offered: nobody is there to log in when a check runs. The key, password or client secret is saved in your secret store, never in a file and never exported, and is sent only to the check's host (and the token URL). A check with a client certificate that is not chosen on this computer shows **Login missing**.
- **Rules** (**+ Add Rule**): each sets a level – **notice**, **warning**, **failure** or **blocker** – when its condition matches: unreachable, text contains / text missing (several words separated by commas), HTTP status (`5xx`, `404`), slower than, redirected elsewhere (a login or maintenance page that still answers 200), certificate expires in less than N days, page changed. Several rules may lead to the same level; the highest matching level wins. Text is matched in the page's **visible text** – without scripts, styles and HTML tags, upper/lower case ignored. Pages built only with JavaScript show almost no text; check a status or API URL there.
- **Folders** (**New Folder** in the toolbar): group checks, e.g. by environment or team – one level, no subfolders. A folder line shows its checks' counts per level, the worst level (the folder icon's color), a summary (“2 failures · 1 warning · 8 OK”) and the combined history of the last checks; click it to expand or collapse it (the arrows in the toolbar expand or collapse all; MoleCP remembers it). Select a folder for its **overview**: counts, the checks that need attention, Check Folder Now, Mute Folder and **Folder Settings**. To put a check into another folder, drag it by its handle onto the folder line (the line lights up; the check lands at the end and the folder opens) – or onto **No folder** to take it out – or use its editor (**Folder**) or right-click → **Move to …**. Drag folders and the checks inside an open folder to sort them. Deleting a folder keeps its checks (they move out of it).
- **Always show**: a collapsed folder still lists the checks from a level on – by default from **warning**, so a failing check is never hidden; choose **never**, a level, or set it per check in the check's editor (**Always show** – “Folder default” or an own level, e.g. “always” for a check you want to see all the time). A filter or a level chip in the toolbar shows every matching check, folded or not.
- **Folder settings**: name, always show, how the folder appears in the **menu bar panel** – **expanded** (all its checks), **drop-down** (one line with the summary, click to open it), **one line** (the summary only; a click opens the Monitor page) or **hidden** – which parts the folder line shows (counts, history, colored icon), and its **notifications**: as set per check, **bundled** (one notification for the folder that replaces the previous one – “Production: Shop API – Failure”) or **off**. The bell on the folder line switches between them too.
- **Notifications** per check (bell icon): from which level, after how many failed checks in a row, and “when OK again”. Only a change notifies, not every check. **Mute** silences a check for 1 hour, 4 hours or until tomorrow morning.
- **Right-click** a check for **Edit**, **Use as Template for a New Check** (a copy with everything but the login value – enter it again), Check Now, Show Messages, **Open in Browser**, Copy URL, Pause and Mute. **Double-click** shows its messages (the URL on top opens the page in your browser) – or opens the editor when the check cannot run (login missing, module gone). The URL below the list opens the page in your browser; `{port}` needs the tunnel to be connected.
- **Messages**: each check keeps its different results since MoleCP started – OK included. The same result again only counts up (“Failure · Text contains “maintenance” ×6, 09:12 – 09:42”) instead of being kept twice; a slower or faster answer of the same rule is the same message. The detail pane below the list shows them, newest first; click one (or **Show Messages**) to read it with the page text of its last time – ‹ / › or the arrow keys step through them, **Copy** at the text box copies the page text. A check keeps at most 10 messages (the one not seen for the longest time goes first, OK before the others), and all page texts together stay below 16 MB – older messages may lose their text, the line stays. Messages are kept in memory only: never written to disk, gone when MoleCP quits, and cleared when you change a check's URL, rules or module. The page text keeps the page's lines (paragraphs, list items, table rows, headings).
- **Export / Import** (icons next to New Check): pick the checks; a file never contains login values or what you share with AI assistants. The export takes the folders of the chosen checks along; the import puts a new check into the folder with the same name (or adds it) – a check you already have stays in your folder. The import shows what is new or changed and which hosts will be called – new checks start **paused** until you switch them on.
- **AI assistants** (sparkles icon per check): off (default), status only, or status and page text. With MCP and **AI Assistants → Access → Monitor** on, an assistant can ask “which servers have certificate problems?” (*monitor_status*) or read the text of a page as fetched by its last check (*monitor_page*) – it never triggers a request itself.

## 10. AI assistants (MCP)

Under **AI Assistants → Access** MoleCP registers itself with one click in Claude Code, Claude Desktop, Codex, VS Code (GitHub Copilot), GitHub Copilot CLI, Grok Build (formerly Cursor), Antigravity, Gemini CLI, Windsurf or OpenCode – assistants that are not installed are listed under “Show … more”. For Claude Code and Codex MoleCP copies the command to run in a terminal; for the others it adds its entry to the assistant's config file (listed there as **MoleCP**; other assistants: see below). The assistant can then list your databases, find the right tables (*find_data*, using the team **glossary** and your **data catalog**) and run read-only queries. Before it uses a connection, MoleCP asks you (see below). When a table is missing from the catalog, the assistant can collect it again for a connected server (*refresh_catalog*).

- *describe_table* answers from the catalog; when the server is connected it adds the table's keys and foreign keys, read live (they are not stored in the catalog).
- *browse_table* reads rows of one table with a filter, sort order and limit – the same read-only statement the Data page builds, without the assistant writing SQL.
- *query* accepts `SET @name = value;` lines before the statement on MySQL, like the Query tab: MoleCP puts the values in and sends only the one checked statement.
- Turning MCP access on or off in AI Assistants → Access applies at once – no restart. Only processes of your own user account can talk to the app.

### What leaves your computer

An assistant is usually a program on your computer with a model at a provider (Anthropic, OpenAI, Google, …). **Everything it reads through MoleCP – rows, log lines, files, API answers – goes to that provider.** Read-only access protects your data from changes, not from being passed on, and MoleCP cannot take back what was read. AI Assistants → Access and the setup wizard say so too.

Decide what an assistant can reach before you allow it – strongest first:

- **Limit the rights on the server.** What a user may not read, no assistant can pass on. Give the database module a user that may read only uncritical tables or views (**⋯ → Copy GRANT Statements** in the Data Catalog prepares the statements), and use an SSH user with few rights. Tunnels need only port forwarding; files need SFTP or SCP, logs a shell with the usual tools for all functions.
- **Switch AI access off** for a module that is none of an assistant's business (its AI setting in Connections), or block a whole connection.
- **Exclude tables and columns** with personal data ([below](#exclude-tables-and-columns)), hide fields of APIs, and mask IP addresses in logs.
- **Use a model on your own computer** for sensitive data ([Other assistants](#other-assistants)) – then the data goes to no AI provider, as long as the assistant itself sends nothing.

Whether a provider may keep your data or train with it depends on your plan and contract with it, not on MoleCP. In a company, ask your data protection officer first. MoleCP also works without any AI: leave **Allow AI assistants** off.

### What assistants ask for, and how often

![Several access requests in one dialog](img/mcp-approval.png)

*Requests that come together are one dialog. Switch off what the assistant should not use, then **Allow 3 of 4**.*

- A request can be for a database, a log, files, an API or a remote MCP server. One that arrives while the dialog is open joins the list, marked **New**. A connection you did not select in Connect starts switched off.
- **Refuse** a row with **Not this time** (the assistant may ask again after your next message, or after a minute if it does not report tasks), for the assistant's session, or with **Never – block for AI assistants**. A blocked connection is refused without a dialog, even while its tunnel is up. It is listed under **AI Assistants → Access → Blocked for AI** (**Allow Again**). In Connect, right-click a connection → **Block for AI Assistants**. This applies to your computer only and is never exported.
- **How often assistants ask** – in **AI Assistants → Access**, with the three icons in the menu bar panel, or with a right click on the menu bar icon:
  - **Ask once** (default): a connected tunnel is used without asking again until it is disconnected.
  - **Ask for every task**: after each of your messages the assistant asks again, also for tunnels that are already open. Tunnels stay connected.
  - **Ask for every task, then disconnect**: the same, and tunnels the assistant opened are closed when the task ends. Tunnels you opened or use yourself stay. With a security key, reconnecting needs a touch each time.
- **From now on** in the dialog changes this only for the connections in that dialog.
- Connect shows who has access (“Claude Code · this task”) with **End AI Access**; listing servers and searching the data catalog or glossary never asks.
- **When does a task end?** The assistant tells MoleCP through hooks, which the setup adds together with the MCP server. They pass on only that a task started or ended, never your messages. This works with Claude Code, Codex, GitHub Copilot (VS Code and CLI), Grok Build (Cursor), Antigravity, Gemini CLI, Windsurf and OpenCode. Without a report – Claude Desktop and other assistants – access ends 30 minutes after you allowed it.
  - If Access asks you to set up an assistant again, its hooks are missing: click **Add to …** or run the copied command, then restart the assistant.
  - **Codex** asks once whether you trust the new hook (also under `/hooks`); it does not run before that.
  - Editors run all chats in one program: a new message or a finished answer in one chat ends the access of the others too, and they ask again.
  - The hooks are entries in the assistant's own hook or settings file (a backup is kept); **Reset** removes them.

### Exclude tables and columns

Some data is none of an assistant's business. **AI Assistants → Data Catalog** shows for every table and column of a MySQL, MariaDB, PostgreSQL, ClickHouse, SQLite or Elasticsearch database whether assistants may read it – click **Allowed** to exclude it:

- **In Every Table** excludes each column of that name, also in tables that are added later. **Only in …** is meant for common names like `name`.
- **For the team** saves the rule in the connection, so it is part of exports. **Only on this computer** adds a rule for you. You can also edit the team's list in Connections → the database module → **Excluded for AI**, one `schema.table` or `schema.table.column` per line (`*` = any).
- Assistants do not see excluded names in the catalog; they are only told that some columns are not available. A query that uses one is refused, also in a filter, with `SELECT *`, through a view or through a function of your own. MoleCP never sends masked values, because a filter on them would give wrong numbers. The Activity page shows such a query as **Excluded**, with the rule.
- **An excluded column has disappeared**: when it was moved or renamed, no rule fits the new place. Until you clicked **Review…** and decided, assistants cannot read any table or column that is new since then. The notice is in the Data Catalog and in **Sources → To Review**. **New tables and columns wait for my review** in the module makes this the rule for everything new.
- **n columns look like personal data** suggests rules by column name. No values are read.
- This prevents accidental access. The safest way is a database user that may read only what it should: **⋯ → Copy GRANT Statements** prepares the statements for your administrator.
- **Redis** has keys instead of tables: exclude a key group (`session:*`) or one field of its hashes (`user:*->password`). In Connections, write one pattern per line – `*` is any text, `?` one character – and it counts in every database of the server. Excluded keys are missing from lists, and commands that show a whole hash with an excluded field are refused; the assistant reads the other fields one by one. **⋯ → Copy ACL Command** prepares a Redis user with the same limits (Redis 7). There is no review of new keys, because Redis has no fixed structure.
- **MongoDB**: exclude a collection, or a field – it counts at any depth, so `email` also closes `contact.email`. Assistants get documents without the excluded fields, so they can still look at a collection as a whole; a request that names such a field in a filter, a sort or a pipeline is refused. MoleCP knows the collections of a database but not all fields of its documents: a renamed or new **collection** waits for your review like a new table, a field that gets another **name** does not. Data kept as name and value (`{name: "email", value: "…"}`) is not recognized. MongoDB has no rights per field: **⋯ → Copy Role Command** prepares a role for the collections without excluded data.
- **Elasticsearch**: exclude an index (`payment-data`, `customers-*`) or a field – `customers->email` in one index, `*->email` in every one, at any depth. The rule of an alias also counts for its indexes. Fields that pass the value on (aliases, `copy_to`, runtime fields) are closed too. Assistants get the documents without the excluded fields; in such an index their searches must name each field, so free-text search over all fields and highlighting are refused. **⋯ → Copy Role Request** prepares a role; limits per field need a paid Elastic license.
- **SQLite** has no users: the rules are the only limit there.
- Not covered: copies of the data in text or JSON columns, in files and logs you share, or behind remote MCP servers.

For APIs, list field names under **Hide fields** in the API module (`iban`, or `customer.email`): they are taken out of every answer, and requests that filter or sort by them are refused.

### Glossary

**AI Assistants → Glossary** (shown while AI assistants are allowed) explains the words your team uses in questions: what a term means, which tables hold the data and instructions for the assistant (with **Apply to every question** they become team rules). The servers that have a table are found in your data catalog, so a moved table needs no change.

- **Used for** – a term that means something on certain databases only (e.g. a status code of one system): pick the connections or databases. The assistant sees the term and its team rule only when one of them is involved; without a choice the term counts everywhere.
- The button next to a table binds it to one database (**Any server** = found automatically). The assistant is pointed to that database first; when the table is no longer there (moved), it is still found on the others and the assistant is told so.
- In `glossary.yaml` this is `scope:` (a connection or `connection/module`, one value or a list) and a table entry `table:` + `source:`.
- **Several glossaries** – the file button at the top lists your glossary files: **New Glossary File…** or **Add Existing Glossary File…** (e.g. one kept by the team that owns a database). **Used for** next to it dedicates the whole file to connections or databases – its terms count only there; a term can still narrow it to one database of them. The assistant reads all glossaries.
- **Asked, but not explained** – the entry above the terms lists words your assistants searched for that no term explains. It is off until you press **Switch On**; the page says what is kept (search texts, time, assistant, names of tables read next – only on your computer, 30 days by default) and what never is (answers, SQL, rows). **Add as Alias…** adds the word to a term, **Add Term** starts a new one with the questions above and the tables the assistant read after them. Both count after **Save**. The eye button ignores a word; words asked only once are folded. **Switch Off…** removes the list.
- Tables mostly move inside one server: when a table is no longer on its database, another database of the same server is named first.

### Other assistants

Any assistant that can start a local (“stdio”) MCP server works the same way: name the server **MoleCP** and let it start `molecp-cli` with the argument `--mcp` – no environment variables, no API key. The command – or a ready `mcpServers` entry to paste – is copied by **AI Assistants → Access → Other assistants**: on macOS `/Applications/MoleCP.app/Contents/MacOS/molecp-cli`, with the Linux .deb `/usr/bin/molecp-cli`, with the AppImage the AppImage file itself, on Windows `%LOCALAPPDATA%\MoleCP\molecp-cli.exe`.

- **GitHub Copilot** in VS Code: *MCP: Open User Configuration* (or `code --add-mcp`); **Copilot CLI**: `/mcp add`.
- **OpenAI Codex** (CLI, IDE extension and ChatGPT desktop app share one config): `codex mcp add MoleCP -- <command> --mcp`. ChatGPT in the browser cannot start local servers.
- **LM Studio** (local models): Program → Install → *Edit mcp.json*, entry under `mcpServers`. **Goose** (local models via Ollama): `goose configure` → Add Extension → Command-line Extension.

With local models, choose one trained for tool calls – small models often call tools badly. Read-only access and your approval before a tunnel apply to every assistant.

**OpenCode** (shown in AI Assistants → Access when it is installed) works with any model provider – cloud or local. **Add to OpenCode** writes the entry into its global config (`~/.config/opencode/opencode.json`); start OpenCode again afterwards. A config file with comments is left as it is – MoleCP then shows the entry to paste. Keep in mind that what MoleCP answers (query results, file contents) goes to the provider you chose in OpenCode.

### Remote MCP servers

![Remote MCP servers](img/mcp-remote.png)

*AI Assistants → Sources → Remote Servers: MoleCP passes the tools of your team's MCP servers on to your assistant.*

![Sources → To Review](img/sources-review.png)

*AI Assistants → Sources → To Review: everything waiting for your review in one list.*

**To Review** (first button, shown while something waits) collects the new and changed tools of all remote MCP servers and the new operations of all APIs you use in one list: choose per row (or **set all** per source), then one **Confirm** reviews them all – the same decision as on the cards. **Open Server** / **Open API** leads to the source's card (login, write access, every tool). The menu bar panel's Attention line “… to review” opens it. Waiting items of sources you don't use right now are only mentioned below the list.

The same card is in Connections under each connection with an MCP module (**MCP login and tools**); each place links to the other (**Connection …** / **All MCP servers**).

- **Login**: an MCP server logs in with its own OAuth or like an API (API key, token, user + password, client credentials, browser or device login, OpenID Connect, AWS Signature V4, client certificate – see below). Enter your values in Connections → the MCP module → **Your settings → Login** and check them with **Test Login**. With **OAuth of the MCP server** you may enter the **Client id** registered for MoleCP (otherwise MoleCP registers itself with the login server) and the **Scopes**; with it and with the browser logins (**OAuth login in the browser**, **OpenID Connect**) a **Callback port** makes the login answer to `http://localhost:<port>/callback` – the same as `claude mcp add --client-id … --callback-port …`, so the client registered for Claude Code works for MoleCP too. A change of the login kind or of **Client certificate** is saved at once (when the connection has no problems), **Done** saves the module's other fields, and **Log in…** / **Test Login** save pending edits first.
- **Log in…** opens the server's login page in your browser (OAuth) – only when you click it – and fetches the tools afterwards. When your assistant calls a tool and you are not logged in, MoleCP asks you in a dialog (like before a tunnel): **Log in…** continues the request after the login, **Not Now** declines it.
- **Fetch tools**, then decide per tool: **Read**, **Write** or **Excluded**. Tools waiting for your decision are counted in the sidebar (Sources badge) – only of servers you use (reached directly, or through a connection ticked for Connect). The server's own “read only” note is only a suggestion; a tool without such a note shows **Choose…** and stays out until you decide. **set all** (or **set shown** after a search) chooses for many tools at once. Only tools you confirmed are offered; if the server changes a tool, it is excluded until you confirm it again. An assistant that calls an excluded tool anyway gets “not available”; with the activity log on, the attempt shows up in the Activity page as **Excluded**.
- **Allow writing tools on this Mac** (Linux: *this computer*) offers Write tools – and MoleCP still asks before every single call. While it is off, Write tools are not offered at all (not even for reading – MoleCP cannot keep a tool from writing); the card says how many and offers **Allow writing tools…**.
- After a login or review MoleCP tells your assistant that its tool list changed – a running session picks up the tools by itself. An assistant that ignores the notice (Claude Desktop) finds them with *find_tools* and uses them with *call_tool* – ask it for the MCP server by name. *find_tools* also says when a server still waits for your login or review.
- **AI Assistants → Data Catalog** lists the remote servers too, with the tables read through their confirmed tools (*find_data* does not search them – the assistant uses the server's own tools). **Update Now** reads them again; servers behind a tunnel have a **Connect** button right there.

### APIs for your assistant

An **API** module makes a REST API usable for your assistant – your team's internal services as well as external ones. MoleCP reads the API's description (**OpenAPI 3** or **Swagger 2**, JSON or YAML) and offers your assistant three tools: *api_list* (the operations), *api_describe* (parameters and answer of one operation) and *api_call*. *find_data* finds matching operations too.

- **Description**: a path on the API (`/openapi.json`), a URL – also an external documentation site – or a file you upload (**Upload File…**). It is stored in the data catalog: **AI Assistants → Data Catalog → APIs** shows the operations, their AI access and exactly what *api_describe* tells your assistant.
- **Login** (Connections → the module → **Your settings → Login**, or AI Assistants → Sources → APIs → the module): API key (header, query parameter or cookie), bearer token, user + password (Basic, Digest, NTLM), Kerberos (your system's ticket), OAuth 2 (client credentials, browser login, device code, OpenID Connect discovery), AWS Signature V4, optionally with a client certificate. Values are saved in your secret store – never in the connection or an export – and your assistant never sees them. When the connection names no user for Basic, Digest or NTLM, you save your own user name with the password. **Test Login** sends one request with your login and tells you whether the API accepts it (a tunnel must be connected first).
- **Read by default**: decide per operation – **Read**, **Write** or **Excluded**. Write operations are offered only after you turn on **Allow writing operations on this Mac** (Linux: *this computer*) for the module, and MoleCP asks before every single call. Operations you have not reviewed yet are not offered.
- **Excluded** operations – by you or by the connection's `exclude` list – are invisible to your assistant, and calls to them are refused before anything is sent (also a request that only looks like another operation). With the activity log on, the Activity page shows such attempts as **Excluded**.
- **New… → API** creates a connection with just the API, reached by its base URL. An API behind a server is reached through the module's own tunnel (like an MCP server). Answers reach your assistant marked as data, cut at 2 MB; at most 60 calls a minute per module.

### Client certificates

Some servers want a **client certificate** – the browser then shows its certificate picker. Ticking **Client certificate** in a module's login (MCP, API) or a Monitor check's login is all the connection says; which certificate you use is chosen on each computer in **Your settings → Login → Certificate → Choose…**:

- **File…** (macOS, Linux) – a `.p12` / `.pfx` file exactly as you received it, or a PEM certificate (`.pem`, `.crt`) with its key (inside the file or as a separate **Key** file). Nothing has to be converted – also old `.p12` exports of Keychain Access or Windows work. Enter the file's passphrase in **Key passphrase**; MoleCP checks it right when you save.
- **From Keychain…** (macOS) – the certificates you see in the browser's picker, with name, issuer and “valid until”. Entries MoleCP cannot use are greyed with the reason (expired, no key, the key can't leave the Keychain – Secure Enclave, smart cards, some company profiles). The first use after MoleCP starts asks macOS to export the key – **Keep a copy** (off by default) seals a copy in your saved values (Settings → Logins & Keychain lists it as *Client certificate copy*) so macOS asks only once.
- **From Certificate Store…** (Windows) – the certificates of your personal store; the key stays there (smart cards ask for their PIN themselves). On Windows this is the only way: its curl can't use a certificate file. Double-click the `.p12` / `.pfx` file to import it into your store (current user), then choose it here.
- **Own CA** – when the server's own certificate comes from your company's CA: **File…**, or on macOS **From Keychain…** (the CAs your Mac trusts). The check of the server's certificate is never switched off. On Windows the system store is used anyway.

The row shows the chosen certificate with its expiry – orange from 30 days before, red when expired. A file is read again for every request, so a renewed file needs no new choice; a renewed Keychain certificate has to be chosen again. **Test Login** names the problem: certificate missing or refused, key and certificate don't belong together, wrong passphrase, or the server's certificate not trusted (→ Own CA).

### Server logs for your assistant

A **Logs** module makes a log file on a server usable for your assistant and the Data page – web server access and error logs, application logs, database audit logs, anything written line by line. MoleCP does not copy the file to your computer: the filter, the counting and the grouping run **on the server**, and only the result travels. The format is generic – **JSON lines** (nested keys become dotted fields like `user.plan`), **logfmt** (`key=value`), **csv**, a **pattern** (`{remote_addr} - [{time:%d/%b/%Y:%H:%M:%S %z}] …`) or plain text – so any service that writes such lines works without a parser of its own.

- **Add one** in the connection editor (**+ Module → Logs**): pick a preset (Combined Log Format of nginx and Apache, nginx error log, JSON, logfmt, csv, …) or **Detect Logs…**, which looks at the log files in a folder you name and suggests a format for each. **Preview** shows the first lines as fields, so you see at once whether the format fits. Rotated copies (`access.log.1`, `access.log.2.gz`) are read too. To read several logs of the same format as one – the access logs of all sites, say – use `*` (any characters) or `?` (one character) in the file name: `/var/log/nginx/*.access.log`. Wildcards work in the file name only, not in folder names; **Preview** and **Live** show the newest matching file.
- **Several logs at once**: **+ Module → Add Logs from Server…** (for a saved connection) reads the server's log folders once and lists every log file – grouped by folder, with its size, the rotated copies and the format MoleCP recognized. Tick the ones you want, adjust the suggested module names and the AI access, and **Add** creates one Logs module per file with the matching preset. Files that are already a module or cannot be read are greyed out. Nothing is saved until you click **Save**. While you set up logs, MoleCP keeps one login to the server (ended after 5 minutes without a click or when you leave the connection), so detection and **Preview** don't log in again – with a security key, you touch it once.
- **What the server offers** decides how a log is read: with **jq** on the server everything is evaluated there (*full*); without jq the server only narrows the lines down with `grep` and compresses them, and MoleCP checks the rest (*reduced*); a login that only allows SFTP reads the newest part of the current file (*SFTP only* – answers then say “partial”).
- **Access**: your assistant first lists the logs (*list_log_sources*) and asks for one with *access_logs* – MoleCP asks you before it opens it (or open it yourself with **Access** on the log's row in **Connect** or the menu bar, or in **AI Assistants → Sources → Logs**). Then it searches (*search_logs*), counts and groups (*aggregate_logs*, e.g. “which addresses got the most 404 responses today”) or reads the newest lines (*tail_log*). Logs are not file sources: an assistant that looks for them with the file tools or in the server list is pointed to the log sources, so you can just ask about “the logs of web1”.
- **Limits**: how much a run may read (200 MB), how long it may take (300 s) and how many rows an answer holds are set in **AI Assistants → Access → Logs**; a module can override them (`max-transfer`, `max-time`, `max-rows`). An answer always names the limit it reached.
- **Mask IP addresses** (`mask-ips`) hides addresses in your assistant's answers – the Data page shows them unmasked.
- **Data Catalog → Logs** keeps a log's structure – fields, their kind and share, the time field, the files – so your assistant knows where to look. It never stores values from the log.

![AI Assistants → Sources → Logs](img/mcp-logs.png)

*AI Assistants → Sources → Logs: the structure of a log, its mode and limits; **Access** opens it for your assistant.*

### Files for your assistant

![File sources](img/mcp-files.png)

*AI Assistants → Sources → File Sources: what your assistant may read – with the stored metadata and AI summaries.*

Your assistant can find and read files of the **Files** and **Mount** modules of your connections (SFTP, or **SCP only** for servers without SFTP) and of **Local folder** modules – a connection without SSH, like an MCP server by URL (**New… → Local folder**, e.g. a Dropbox folder). A Files or Mount module is no file source until you turn on **AI assistants** in the module.

To let an assistant read a server's **log files** without opening up the rest of it, add a further Files module with the log folder as start folder (e.g. `logs`, `/var/log/app`) and share only that one. Symbolic links are never followed – a link into a shared folder does not make its target readable.

- Per module: **Files: offered / only when named / not shared**, **Include hidden files and folders** (names starting with a dot such as `.env` are left out by default), **AI summaries**, **Metadata age** and **Max file size** – they override the general settings in **AI Assistants → Access → Files**.
- Nothing is read before you allow it: the assistant asks in a dialog, or you click **Access** on the source's row in **Connect** (the switch in the menu bar) or in **AI Assistants → Sources → File Sources**. **End Access** stops it. Remote folders log in like the file browser and are read over SFTP – never through a mount.
- On access MoleCP reads the folder list again when it is older than the limit (default 24 hours); **Refresh** forces it. Reading a file stores its SHA-256; **Index with Checksums** does it for all files.
- Text files are read in windows. **Images** reach the assistant as an image; **PDF, Word, Excel** and other files as an attached file the assistant opens in its work environment (Claude Desktop). Files larger than **Hand files to assistants up to** (AI Assistants → Access → Files, default 10 MB, at most 100 MB) – or the module's **Max file size** – return only their size, date and checksum.
- **AI summaries**: the assistant may store a short summary of a file it read. Unless the module decides, MoleCP asks once: **Yes**, **Ask Each Session** or **Never** (change it in AI Assistants → Access). Summaries stay on your computer, belong to that version of the file and must not contain personal or confidential data – texts with e-mail addresses, phone numbers, IBANs, card numbers or passwords are refused. **Clear Summaries…** removes them, **Clear Stored Metadata…** everything of a source; **Data Catalog → Clear All…** removes every stored catalog.

### Changes proposed by your assistant

![A proposed connection](img/mcp-config-change.png)

*An assistant proposes a new connection: what it adds, the risks MoleCP found and the assistant's note.*

Your assistant can prepare **connections**, **Monitor checks** and **glossary terms** for you – it never saves them itself. Switch it on per area under **AI Assistants → Access → Changes** (all off by default; Monitor checks only while Monitor is on). The assistant then reads the current entries (*read_config*) and proposes one entry at a time (*propose_config_change*); it can add and change entries, never delete one.

- Each proposal opens a dialog: “Claude Code wants to **add** / **extend** / **change** …”. MoleCP decides the word from the difference itself – a proposal that moves a connection to another server is a **change**, whatever the assistant calls it. **Summary** shows the fields (old value struck out, new one green) and the modules or rules with **+** / **–** / **~**; **YAML** shows the lines of the file that change.
- Orange lines are the **risks**: a new host or another server for the connection's logins, a replaced host key, another login, removed modules, a team tag (the connection goes into your next team export), hosts a check will call, a team rule every assistant gets.
- **Add Connection** / **Change Check** / … saves it; **Decline** saves nothing; **Answer with a note…** sends a line back to the assistant (“use port 48310”). **Open in Editor…** (connections) puts the proposal into Connections as an unsaved change – adjust it and click **Save**.
- A new connection is ticked for Connect and the menu bar unless you clear **Use in Connect and the menu bar**. A new Monitor check starts paused unless you tick **Start checking right away**. Passwords and other login values are never part of a proposal – enter them afterwards in the connection or the check.
- Proposals that are not valid (like a broken import), that name an entry that does not exist or that change nothing are refused without a dialog – the assistant gets the reason and can try again. Several proposals wait for each other (at most 5 per assistant; **Decline All** ends the waiting ones), and a dialog without an answer expires after 10 minutes.
- When you saved the same entry while the dialog was open, it says so and the apply button is off – decline and let the assistant read it again. When you are editing in Connections while a proposal is applied, the page warns you: saving your edits would undo it.

### Activity

![MCP activity](img/mcp-activity.png)

*The Activity page: what your assistants do through MoleCP, live – as a data flow and as a list.*

While AI assistants are allowed (AI Assistants → Access → Access), the **Activity** page shows live what they do – no setting needed; the calls are kept in memory only. Its header says **Live** and whether log files are written; **Log Settings…** opens AI Assistants → Access. Its icon shows a pulsing dot while a call runs and the number of new calls since you last looked (red with the number of calls that were not OK); the window button opens it in its own window, next to the Connect page. The **Activity** button in the menu bar panel opens that window directly (on Linux also the tray's right-click menu). While a call runs, the menu bar icon shows the MCP sparkle in its bottom left corner (Linux: a violet badge, bottom left). It shows which tools your assistant calls and what it asks for: the SQL it sends (as MoleCP sent it after the read-only check), what it searches, which files it reads (with size and SHA-256), which remote MCP tools it uses, which logs it searches (conditions, time window, grouping – with the files read and the amount transferred, never log lines), and your answer to approval dialogs. **Answers are never recorded** – only their size, and the error message of a failed call. **Log files** (AI Assistants → Access → Activity log → **Write log files**) are off by default because requests can contain personal data (for example values in SQL).

MoleCP's MCP server runs inside the app, so an update reaches assistants that are already running – no restart of the assistant needed. A call that runs while MoleCP restarts is answered with "call the tool again"; while MoleCP does not run, the assistant gets "MoleCP is not running". (Updating from a version before 2026-12-15, restart your assistants once.) Claude Desktop shows tools you switched on or added in MoleCP (changes by your assistant, a new remote MCP server) only after a restart – Claude Code picks them up by itself.

- The **data flow** shows your assistants on the left, MoleCP in the middle and databases, file sources, remote MCP servers and the catalog on the right. A running call moves along its line; when it ends, the line flashes green (OK), orange (you denied it, or the read-only check rejected it) or red (error). Thicker lines = more calls in the last minute. Boxes with a running call come first, then the others by their latest call; a box with a running call is never folded into **+n more**. Hovering a box outlines its calls in the list; a click filters by it, **Ctrl-click** (**⌘-click** on the Mac) adds or removes a box – also **+n more**, which stands for everything it hides.
- **Parallel requests**: MoleCP works on several calls of your assistants at the same time – at most 4 at once, 2 per server and one per database, log or file source (calls to a remote MCP server or an API run side by side within the per-server limit), so a server is never flooded. Your assistant can also send a **batch** of up to 16 read calls with *run_parallel* (e.g. "is 192.0.2.10 in any of the access logs?" searches all logs at once) and gets the answers together; when the batch takes longer than its wait time (60 s), it gets what is done and collects the rest with *run_parallel_result*. The list shows a batch as one row with its progress (“5/6 done”) – click it to fold its calls in or out. Each call has a time bar: grey while it waited for a free place, colored while it ran. In the data flow, MoleCP shows the same count (“batch 5/6 done”). Change the limits or switch batches off in **AI Assistants → Access → Parallel requests**; the change applies to running assistants at once.
- A running call that takes long – a log search over many files, a slow query – has a **stop button** at the end of its row. Your assistant gets “Cancelled by the user” right away and can go on; MoleCP ends the command on the server (or the database client) and the row says **Cancelled**. Connecting a tunnel and proposed changes cannot be stopped there – answer their dialog instead.
- **Quick filters** above the list: **Problems** (failed, denied, rejected and excluded calls), **Running**, **Writes** (write calls you were asked about) and **Changes** (proposed configuration changes). The red number next to Activity in the sidebar counts new calls that were not OK – click it to see them. The filter field searches tools, servers, SQL, paths and error messages; `|` separates alternatives.
- **List / Tasks**: *Tasks* shows one row for each message you sent to a coding agent – time, what it used, one mark per call (orange or red = not OK) and the number of calls. Click it to fold its calls in or out. Assistants that do not report their tasks (e.g. Claude Desktop) are grouped by session and the row says *whole session*. MoleCP never reads your message, so a task has no title.
- **Actions**: an opened row says why a call was refused and offers what you can do, also in the right-click menu: **End AI Access** (the next request asks you again), **Block for AI Assistants** / **Allow Again**, **Let It Ask Again** after *not in this session*, **Add Data Rule…** (excludes a table or column of the statement, see *Exclude tables and columns*), **Open Connection**. **Stop All** in the header ends every running call.
- **A past day** (from the **Live** menu, needs log files) starts with an overview: calls per hour, busiest targets, slowest calls and the size of the answers per assistant. Every bar filters the list. **Hide Overview** folds it.
- **Undo a change**: open an applied configuration change to see every value before and after. **Undo…** takes back only this change of a connection – what you edited elsewhere in it stays – and **Apply Again** brings it back. When the same value was changed again since, compare the states in **Connections → Versions…** instead. Changes of Monitor checks and glossary terms are shown, but cannot be undone here yet.
- Click a row for the whole request and the details; a failed call shows its error message there and as a tooltip over **Error**. The size column says how big the answer was (its content is not recorded). **Pause** freezes the list while recording goes on.
- **Open in Query** (the arrow button in a database call's row, or in the opened row) copies the SQL the assistant sent into a temporary query tab of that database in the Data page – to run, change or keep it yourself. When the main window shows another database, the tab opens in an extra Data window, so your work there stays as it is. The editor gets the caret right away; nothing runs until you run it. Very long statements the log kept only in part cannot be opened. The copy button next to it copies the request. A Redis key browser call offers **Open in Data** instead: the key group with the assistant's pattern in the filter field, read right away.
- With **Write log files** on, the calls also go to your computer (log folder (`~/Library/Logs/MoleCP`, Linux `~/.local/state/molecp/log`), `mcp-<date>.jsonl`) and are kept for the days you choose in AI Assistants → Access (today only – the default –, 3, 7, 14 or 30 days); older days can be opened from the **Live** menu. The trash button deletes the files and the calls shown.

## 11. Security

- MoleCP uses OpenSSH with its own config (`connections.conf` in `~/Library/Caches/MoleCP`, Linux `/run/user/<uid>/molecp`); your `~/.ssh/config` is only touched by the optional SSH Export.
- MoleCP does not look around on your computer or your servers by itself: the key files in `~/.ssh` are listed only when you click **Keys → Show Keys in ~/.ssh** (only their names, every time anew), and nothing is probed on a server except what you start (Test Login, connecting).
- Saved passphrases, PINs and passwords live in an encrypted file (`secrets.bin`); only its master key is in the Keychain (Linux: the secret store of your desktop – GNOME Keyring, KWallet or KeePassXC; Settings → Logins & Keychain shows which one). A timeout lock forgets the values after inactivity (unlock with Touch ID / password). A PIN that was rejected is never retried automatically.
- **Show Master Key** (after Touch ID / your password) shows the key to copy into your password manager as a backup. With it, **Unlock with Key** recovers the saved values after a new Keychain or on another computer (copy `secrets.bin` along). Without the key they cannot be read – **Discard Saved Values** starts over.
- **Unlock password** (Settings → Logins & Keychain → **Unlock with**, also in the setup wizard): besides **Keychain only** (the default) you can add a password of at least 12 characters that your password manager saves under the account **MoleCP unlock** and fills in later (1Password: ⌘\\ KeePassXC: auto-type). Password managers that fill only in the browser (e.g. Proton Pass) cannot fill the app's dialog – copy the password there and paste it. Every password field has an eye button to show the typed text for a moment.
  - **Keychain or unlock password**: everything works as before; the password also opens the saved values when the Keychain is unavailable or on another computer (copy `secrets.bin` along – no master key needed).
  - **Unlock password only**: the key is removed from the Keychain. MoleCP asks for the password once per app session, when a saved value is first needed (never at launch); the timeout lock forgets the key, so the next login asks again. **Continue without saved values** stops these questions until you click **Unlock…** (next to the lock in the window or the menu bar panel). On Linux without a secret store this is the way to save values at all.

  A wrong password changes nothing – just try again. If both the password and the master key are lost, the saved values cannot be recovered.
- Pinned host keys: a matching key is trusted without asking, a different one is refused. **Show Pinned Key…** in that warning (and next to a `known_hosts` conflict in Connect) opens the connection in Settings with the pinned key marked – change it only if you know the server's key really changed.
- Files from colleagues are checked on import: no shell commands, only http/https addresses, names without special characters. Review foreign files before importing them.
- **What an AI assistant reads goes to its provider** – unless the model runs on your computer. Section 10, [What leaves your computer](#what-leaves-your-computer), says how to limit it.
- Databases are read-only for the Data page and AI assistants. Still use a read-only database user where you can.
- AI assistants use a connection only after you allowed it – once or for every task, as you choose – and never one you blocked for them (section 10, *What assistants ask for, and how often*).
- Files: AI assistants read only after you allowed access, and never change files. Paths cannot leave the shared folder; local folders on network mounts are refused.

![Settings → Logins & Keychain → Unlock with](img/unlock-mode.png)

*Settings → Logins & Keychain → Unlock with: setting an unlock password.*

![Unlock dialog](img/unlock-dialog.png)

*The unlock dialog – your password manager fills in the “MoleCP unlock” entry.*

## 12. Troubleshooting

First step for any connection problem: the **log** icon of the row (full ssh output). **Settings → General → Support → Copy Diagnostics** collects versions, setup and recent logs without secrets – send it to the team.

| Message                                              | Cause and fix                                                                                                                                                                                                                                                                                                         |
|------------------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Local port … is already in use                       | another program holds the port: `lsof -nP -iTCP:<port> -sTCP:LISTEN` shows which one.                                                                                                                                                                                                                                 |
| the server is not reachable                          | the host can't be reached: connect the VPN, check the network.                                                                                                                                                                                                                                                        |
| your AWS login has expired                           | a connection through AWS Session Manager: run `aws sso login` (with `--profile` of the connection) in a terminal, then connect again.                                                                                                                                                                                 |
| certificate verify failed / does not match host name | a database with **TLS: required + check certificate**: add the provider's CA to your system's certificate store, or use **TLS: required**.                                                                                                                                                                            |
| The server wants a client certificate                | an MCP / API module or Monitor check without one: tick **Client certificate** in its login and choose the certificate under **Your settings → Login** (*Client certificates*, section 10). |
| The server's certificate is not trusted              | its certificate comes from an own CA: choose that CA under **Login → Own CA** (file or Keychain). |
| Permission denied (publickey)                        | on macOS with a security key: install OpenSSH from Homebrew (Settings → Requirements); otherwise the key is not authorized on the server.                                                                                                                                                                             |
| Port forwarding not allowed for this login           | the server refused the first connection through the tunnel (*open failed: administratively prohibited*) and the app ended the tunnel: the login may not forward ports – a server setting (`restrict` / `no-port-forwarding` / `AllowTcpForwarding no`). Ask the server's admin; a jump host needs forwarding as well. |
| Terminal: The server allows no shell for this login  | the login works for tunnels and files, but its shell is `nologin` / `false` or the server forces SFTP (`ForceCommand internal-sftp`) – MoleCP checks this before it opens the terminal window. Remove the terminal module of the connection, or ask the server's admin for a shell.                                   |
| Terminal window: Session ended with exit status …    | the ssh session ended with an error; the window stays open so you can read the message above the line. Press Return to close it.                                                                                                                                                                                      |
| Terminal: PTY allocation request failed              | the login allows no terminal (sftp-only, `no-pty`); use files and mount instead.                                                                                                                                                                                                                                      |
| Assistant does not find a MoleCP tool (e.g. *propose_config_change* after switching on Changes) | the assistant still uses the tool list of an ended MoleCP session – reconnect MoleCP in it (Claude Code: `/mcp` → MoleCP → Reconnect; Claude Desktop: quit and start it again). |
| Login page: *Invalid parameter: redirect_uri*         | the login server does not accept MoleCP's return address for this client. Without a **Callback port** MoleCP waits at `http://127.0.0.1:<any port>/callback` – allow that for the client (Keycloak: `http://127.0.0.1/*` under Valid redirect URIs), or enter the port the client is registered with (e.g. the `--callback-port` of `claude mcp add`). Click **Cancel** next to **Log in…** to stop waiting. |
| Remote MCP: not logged in                            | click **Log in…** next to the message in the Data page, in Settings → Connections (MCP login and tools) or in AI Assistants → Sources → Remote Servers (connect the tunnel first if the server is reached through one).                                                                                               |
| Remote MCP: the saved login could not be read        | the saved passwords are locked and the unlock prompt was cancelled (or the keychain access denied): click **Try again** and confirm the prompt – no new login needed.                                                                                                                                                 |
| Remote tools don't show up                           | log in, review and confirm them – the assistant is told within a few seconds; an assistant that ignores the notice finds them with *find_tools* (ask for the server by name).                                                                                                                                                                |
