# Changelog

You can see which version you have in the app under **Settings (⌘,) → Version**: "Beta" plus the build time. The
entries are sorted by build date, newest first.

## Beta

### Build 2026-12-29

- **Activity: quick filters** – Problems, Running, Writes and Changes with their number. The red number in the sidebar counts the
  calls that were not OK; click it to see exactly those. The filter field also finds words in error messages, and on a past
  day it searches the whole day.
- **Activity: by task** – switch from **List** to **Tasks**: one row for each of your messages with what the assistant used for it
  and whether something failed. Assistants that do not report their tasks are grouped by session.
- **Activity: act on a call** – open a row or right-click it to end the access, block the connection for AI assistants, exclude a
  table for them or open the connection. Refused calls say why. **Stop All** ends every running call.
- **Activity: a past day at a glance** – calls per hour, busiest targets, slowest calls and how much each assistant fetched. Click
  a bar to filter the list.
- **Activity: undo a change of an assistant** – applied changes show every value before and after. **Undo…** takes back this one
  change of a connection and keeps what you edited elsewhere in it; **Apply Again** brings it back.
- **Fixed: End AI Access** had no effect with *Ask once* while the tunnel was open. Assistants now ask again.
- **Fixed: refused file and log requests** were shown as errors on the Activity page, now as denied.
- **Connections: see duplicates** – when you create a connection to a server you already have, the wizard says so and offers to open
  the existing one. The list on the Connections page counts possible duplicates, and imports point them out too. Nothing is blocked:
  with **It's Intended** the hint for the two goes away on your computer.
- **Connections: merge two into one** – **Merge…** in the hint, or right click a connection → **Merge with…**. You choose which one
  stays and which login, group or host key applies; the dialog shows what happens to every module before anything changes. The
  former name keeps working for `ssh` and as a jump host. Favorites, database logins, ports, saved queries and the query history
  follow. AI assistants never see more than before, and no module reaches a team it was not shared with.
- **Import: merged connections stay merged** – if a colleague's file still has both, MoleCP leaves them out unless you decide
  otherwise.

### Build 2026-12-27

- **Own builds without the update check** – organizations that build MoleCP themselves can leave out the check for new versions
  (`MOLECP_UPDATE_CHECK=off rust/build.sh`), so their users are not offered a version nobody there has reviewed. Settings →
  General → Updates then says that updates come from whoever provided the app. The releases on GitHub keep the check.
- **Elasticsearch** – a new engine for database modules (Elasticsearch 8), read-only and without anything to install. The Data page
  shows indexes, aliases and data streams as tables: filter with text like `status:paid AND total:>10` or a query clause, sort,
  page, count, export (up to 10,000 documents). In a query tab write requests as in Kibana's Dev Tools; aggregations become
  rows. Log in with user and password or an API key. Needs MoleCP of this version on every computer that imports such a
  connection.
- **AI assistants** use Elasticsearch with the same tools as other databases. Exclude indexes and fields for them in the Data
  Catalog – also copies of a field through an alias or `copy_to` are closed then.
- **Fixed: leaving the Data Catalog** could draw the next page above it instead of replacing it.
- **Connections: the engine of a database** is chosen from a list; the row of buttons had become wider than the window.
- **AI assistants: a clear notice where your data goes** – AI Assistants → Access and the setup wizard now say that what an
  assistant reads goes to its AI provider, unless the model runs on your computer – before you switch access on. The user
  guide explains how to limit it (section 10, *What leaves your computer*).
- **Glossary: Asked, but not explained** – see which words your AI assistants search for that no glossary term explains, how often
  and in which questions. One click adds a word as an alias of a term or starts a new term. For a new term MoleCP
  suggests the tables the assistant read after such searches. Nothing changes in the glossary before you save.
- **Off until you switch it on** – AI Assistants → Glossary says what is kept before you do: search texts, time, assistant and names of
  tables, only on your computer, for 30 days (or as long as you choose). Answers, SQL and rows are never kept. Searches with
  an e-mail address, phone number, IBAN, card number or password are left out. Switching it off removes the list.

### Build 2026-12-26

- **AI assistants: exclude tables and columns** – in **AI Assistants → Data Catalog**, click **Allowed** next to a table or column
  and exclude it. Assistants no longer see it, and queries that use it are refused – also in filters, with `SELECT *` or
  through a view. Everything else in the database stays usable. For MySQL, MariaDB, PostgreSQL, ClickHouse and SQLite. The
  Data page still shows you everything.
- **AI assistants: exclude Redis keys and hash fields** – `session:*` closes all keys with that beginning, `user:*->password` one
  field of the hashes. Assistants do not see such keys in lists either.
- **AI assistants: exclude MongoDB collections and fields** – a field is excluded at any depth of a document. Assistants still get
  the documents, without that field; requests that filter, sort or calculate with it are refused.
- **A column in every table** – excluding `email` covers every column of that name, also in a table that is added later. A rule
  can be for the team (saved in the connection, part of exports) or only for your computer.
- **When an excluded column disappears** – for example because it was moved or renamed – all new tables and columns stay closed for
  assistants until you looked at them. MoleCP shows what is new and marks similar names. With **New tables and columns wait
  for my review** (Connections → the database module) that is always so.
- **Calculated columns** – a column the database calculates from an excluded one is excluded with it.
- **Fixed: words such as `full` or `set` as a short name for a table** – with them a query could still read an excluded column.
- **Suggestions** – the Data Catalog points out columns that look like personal data. It goes by the name only and reads no values.
- **APIs: hide fields** – fields listed under **Hide fields** (Connections → the API module) are taken out of every answer for
  assistants.
- **Update MoleCP everywhere before you share such a connection** – a file with these rules cannot be imported by older versions,
  which would ignore them. This prevents accidental access; a database user with limited rights is still the safest way
  (**Copy GRANT Statements** in the Data Catalog helps to set one up, for Redis **Copy ACL Command**, for MongoDB **Copy Role
  Command**).

### Build 2026-12-24

- **Connections: go back to an earlier version** – MoleCP now keeps your connections as they were before every change:
  an edit, an import, a change by an AI assistant. **Versions…** on the Connections page lists the newest 20 with what
  each change did, shows what restoring one would change, and **Restore** brings it back. A restore can be undone the
  same way. After an import, an AI change or a restore there is an **Undo…** link next to Save. Versions stay on this
  computer; its own settings (Connect selection, identities, logins, favorites) are not part of them.
- **Data: query history** – **History** in the Query tab lists the queries you ran on this database, newest first, with
  time, rows and duration. Search in it (`a|b` finds either); a click puts a query into the editor – into the tab when it
  is empty, otherwise into a new temporary tab. Nothing runs by itself and your text stays.
- **The history stays on your computer** – never in exports, diagnostics or answers for AI assistants, and results are not
  kept. Queries are forgotten 30 days after their last run. Change that or switch it off (which removes everything) in
  Settings → General → Query history.
- **Data: Explain** – the button next to **Run** shows how the database would run the query under the cursor, without
  running it, and names full table scans with the database's row estimate. For MySQL, MariaDB, PostgreSQL, SQLite and
  ClickHouse.
- **Several tunnels lost at once: one clear message** – when a jump host or the network goes away, the notification says
  "Connection through FinanceJump lost – 5 tunnels ended" and names the tunnels; a click reconnects all of them. It
  only names a cause MoleCP knows (for example that the network just changed) and says so when it is unclear. The menu
  bar panel shows one row with **Reconnect** instead of a list of failed connections.
- **Connect** – modules of a connection that failed for the same reason share one line, and **Try Again** connects all of
  them. The row says when other tunnels through the same jump host were lost too.
- **Search (⌘K): tables and saved queries** – type part of a name and press Return: the table or query opens in a tab
  of the Data page. A saved query is only opened, never run. Nothing connects while you search.
- **Search (⌘K): what you used last comes first** – an empty search starts with **Recent**, and among equally good
  matches the one you used last wins. Entries that disconnect, unmount or lock never appear under Recent. MoleCP remembers
  the entries, not what you typed.
- **Search (⌘K): better order** – an exact name stands on top. Start with `>` for actions only, `#` for tables and
  queries, `/` for pages and settings.
- **Windows and Linux: MoleCP runs only once** – starting it again (desktop icon, start menu) brings the open MoleCP to
  the front. Before, a second one opened that could not log in or serve AI assistants. If the running one does not
  answer, you are asked whether to end it and start again.
- **Open at login** never opens a window when MoleCP is running already.
- **Teams at a glance** – **Connections → Teams…** shows all modules as rows and your teams as columns: tick who gets
  what, for one module or a whole connection. Up to four teams stand side by side; pick them in the list on the left.
- **New modules wait for a team** – on a connection with several teams a new module belongs to nobody yet. No team's
  export contains it until you choose; the export without a team filter does. Such modules are marked **No team**, and
  **Export** names them with **Assign…**. Existing modules stay as they are.
- **Teams while adding a module** – the module's editor has one checkbox per team, plus *All teams* and *Same as …*
  (another module) in one click. The last step of the wizard shows the table for all new modules.
- **Rename a team** everywhere at once (the pencil in Teams…). Send a new export afterwards – files with the old name
  bring it back.
- **Export: “all teams” is now “Everything (no team filter)”** – it takes the modules of every team.
- **Database logins: fix them where they fail** – when a database refuses access, the Data page now says in one sentence
  what is wrong and offers **Set Up Login…**, **Enter Password…** or **Edit Login…** right there. *Save and Retry* runs the
  query again. **Open in Connections** jumps to the login of that module.
- **Test Login** for databases – try user and password before you save them.
- **Connect** – a database that refused access shows **Login missing**, **Password missing** or **No access**; a click
  opens the login. *Database Login…* is also in the menu of every database.
- **The login window says what stays private** – user and password stay on your computer; they are not saved in the
  connection and never part of an export.
- **Test of a Redis or MongoDB module** (Connections) – it always reported an error.
- **Redis with only a password** – the user may stay empty now. The error message no longer names your SSH user, which
  was never sent to Redis or MongoDB.
- **A login added while disconnected** counts right after the next connect – the database stayed on "no access" for up
  to a day.

### Build 2026-12-23 (after 0.17.0)

- **Windows: logins work** – passwords, passphrases, one-time codes, pinned host keys and connections through a jump host
  with shared logins failed in 0.17.0.
- **Windows: security keys are found** – MoleCP waited forever for a YubiKey that was plugged in.
- **Windows: mounts work**, also after the server was away for a moment, and *Show in Explorer* opens the folder.
- **Windows: MySQL and PostgreSQL** – the data catalog was empty and the last column had a stray character. Refresh a
  catalog that is still empty.
- **Windows: the panel at the tray icon stays open** – it closed again right after the click.
- **Data tab** – blue buttons such as *Connect* stay readable under the mouse.
- **Windows installer** – asks to *close* a running MoleCP and says that open connections end.
- **Windows: host names with IPv6 and IPv4** – when nothing answers on IPv6, IPv4 is tried.
- **Windows: Claude Desktop from the Microsoft Store** is found in AI Assistants → Access.
- **One question to unlock** – several connections started at once after the lock asked for your saved values once each;
  now one answer counts for all of them.
- **Logs without a shell on the server** – a compressed copy with the same time is no longer read instead of the log.
- **SSH Export** – the name of a connection with many ports stays visible.

### Build 2026-12-23

- **Version 0.17.0** – contains this build and the builds of 2026-12-17 to 2026-12-22 below.
- **AI assistants: one dialog instead of many** – requests that come together are listed in one dialog with a switch for
  each connection, for databases, logs, files, APIs and remote MCP servers. A connection you did not select in Connect
  starts switched off.
- **AI assistants: refuse for good** – say no only now, for this session, or **Never**. A blocked connection is refused
  without a dialog, also while its tunnel is up. You find it in AI Assistants → Access → Blocked for AI and can allow it
  again; right-click a connection in Connect to block it yourself. This stays on your computer.
- **AI assistants: ask for every task** – choose how often assistants ask: *Ask once* (as before), *Ask for every task*
  (again after each of your messages, also for tunnels already open) or *Ask for every task, then disconnect* (tunnels
  the assistant opened are closed when it is done; yours stay). Switch it with the three icons in the menu bar panel,
  with a right click on the menu bar icon, in AI Assistants → Access, in the setup or in the dialog itself. Connect shows
  who has access, with **End AI Access**.
- **Set up your assistants once more** (AI Assistants → Access) – the setup now also adds hooks that tell MoleCP when a
  task starts and ends, never your messages: Claude Code, Codex, VS Code, GitHub Copilot CLI, Grok Build (Cursor),
  Antigravity, Gemini CLI, Windsurf and OpenCode. Codex asks once whether you trust the hook. Without it, and in
  Claude Desktop, access ends 30 minutes after you allowed it.
- **AI assistants: Gemini CLI and Copilot CLI are named** in the dialogs – not the terminal they run in.
- **Tooltips appear faster** – after 0.1 seconds everywhere.
- **Data: tabs** – several connections in one window. Each tab has its own connection, table and query; the sidebar
  follows the tab. **+** (⌘T) finds a connection, a table or a saved query. The small arrow in a tab changes its
  connection – nothing loads by itself then, but a table both have is one click away. ⌘W closes a tab, ⇧⌘T brings it
  back, ⌘-click or a middle click in the sidebar opens a new one. The main window remembers its tabs (never filters
  or tool arguments).
- **Data: two tabs side by side**, and **Move to New Window** – several windows work as before.
- **Data: tools of MCP servers in the sidebar**, sorted by what they may do. A server that cannot list tables shows just
  its tools instead of an error. A new tool is reviewed right in its form.
- **Data: choose the table list yourself** – right-click a tool: *Use as Table List* or *Use as Query Tool*, and *Not a …*
  to undo it. MoleCP tries a table list first and changes nothing when the answer is none.
- **Data: Recent** next to **Run** fills in arguments you used before (kept in memory until MoleCP quits).
- **Data: from a value to the next tool** – right-click a value of an answer, e.g. a ticket number, and choose *Open in
  get_ticket*: a new tab with the number filled in. You start it with Run.

### Build 2026-12-22

- **Favorites start your work** – a click on a favorite's tile connects everything in it, top to bottom, and then opens
  the windows you chose: the database in Data, a web page in the browser, a mount in the Finder, a terminal or a file
  browser. Everything up already? The click brings the windows back to the front. The tile's tip says beforehand what
  opens. Your existing favorites stay as they are – without windows until you choose some.
- **Favorites: ▾ shows every module** with its state, connect / end for each, its window, **Connect rest**, **Cancel**
  and **End connections** (windows stay open).
- **Favorites: add by dragging** – drag a module chip, the terminal or the file browser button onto a tile and choose
  *Connect only* or *Connect + Data*, or drop it on **New favorite**. The **☆** of a row does the same with ticks.
- **Favorites: Edit…** – beside the list: name, order, what opens after each step and when – all windows together at
  the end, each as soon as it connects, or only when you click. The rows show everything you can add as a chip.
- **Security hardening** (full security check) – read-only database access now follows PostgreSQL's own rules for
  special characters, so no crafted query can hide a second, writing statement behind a dollar-quoted string; a
  ClickHouse query may no longer use table functions that read from another host or a file on the database server. A
  connection whose host contains unusual characters is refused on import (it could otherwise run a command when you
  connect). Before you confirm a write an AI assistant wants to make, the dialog now shows the full address including
  its query parameters, and a long body is marked where it is cut. The Monitor no longer follows a redirect to another
  host for a check that sends a login (so a key cannot leak there). Internal: MySQL access can no longer be asked by a
  server to upload a local file.
- **Security hardening, second pass** – a mount folder name with a comma is refused on import: on macOS and Windows
  it could otherwise start a program when the folder is mounted. Commands MoleCP runs on a server (log search, SCP
  file reads) are now quoted so that also a server whose login shell is fish reads every value as plain text. More
  ClickHouse table functions that read from outside the database are refused, also when written in quotes.
- **Lock and disconnect** – one click forgets the unlocked passwords, passphrases and PINs and ends everything: tunnels,
  mounts, terminals, file browsers and AI access, like pulling the security key but for every connection. At the bottom
  of the menu bar panel, in the Connect page's **End…** menu, the icon's right-click menu and the search (⌘K).
- **Lock by hand is always possible** – also with *Lock after … min* switched off in Settings → Logins & Keychain; the
  next login then asks for the unlock.
- **Connect: a click on a row shows its details** – anywhere next to its buttons; a second click on the same row closes
  them. **Details** in the right-click menu stays.
- **Favorites tell what is in them** – hover a favorite (Connect page and menu bar panel) for the modules of every
  connection with local address or mount folder and state.
- **Connect: no empty groups** – a group whose connections all stand under **Running now** is hidden until one of them
  ends. The option in the eye menu is now called **Show Running in Groups Too**.
- **Fixed: Activity mixed up parallel calls** – after a restart of MoleCP a batch could stand there without its calls
  while another one had too many (“batch 16/12 done”). Days already logged show correctly too. A filter that finds a
  batch now shows all its calls.
- **Menu bar panel: End all** is a real button now, easier to see.
- **Menu bar panel: type right away** – a click on the menu bar icon puts the cursor into the search field. Type part
  of a name, choose with ↑/↓, then Return connects, ⌘ Return opens the terminal and ⌥ Return the data (Ctrl+Return /
  Alt+Return on Linux and Windows). The keys also keep working after a click elsewhere in the panel, a mouse pointer
  that only rests on the list no longer changes the choice, and text left from last time is selected, so typing
  replaces it.
- **Menu bar panel: the search finds everything** – besides connections also modules and ports (`33238`), a database's
  tables, favorites and actions (*Open Terminal*, *Lock Now*, *End everything*, pages and settings). For a port it
  offers to copy the address. The line below the results says what Return does.
- **Menu bar panel: End all** – the four buttons at the bottom are one menu in the title of **Running now** (formerly
  *Active*): **End everything**, or only tunnels, mounts, terminals or AI access.
- **Menu bar panel: a favorite shows its progress** – while it connects, every tunnel and mount has its line (connected,
  waiting for touch, next) with a progress bar. **Cancel** stops the logins still to come and keeps what is connected.
- **Menu bar panel: each problem once, with its cause** – a failing Monitor check stands in Attention with the reason and
  **Check now**; its folder below only says “2 in Attention”.
- **Menu bar panel: less header** – counts, lock and security key share one line, the update link sits next to the name,
  the team filter in the title of Connections.
- **The menu bar icon tells more** – ⚠︎ also when your only connection failed (before, only while others were up), the
  number of Monitor outages, and a lock when a tunnel dropped while your saved values are locked: a click unlocks and
  brings it back. Linux and Windows show a red badge for failures. Switch: Settings → General → Menu bar panel.
- **Mac: right click on the menu bar icon** opens a menu like on Linux and Windows – favorites, running connections,
  groups, and new on all three **Lock Now** and **End Everything**.
- **AI assistants find a new MCP server without a restart** – an assistant that was started before MoleCP never
  heard of your MCP servers' tools; now it is told as soon as MoleCP runs. For assistants that ignore that notice
  (Claude Desktop) there are two new tools: *find_tools* names everything MoleCP offers right now – and MCP servers
  that still wait for your login or review –, *call_tool* uses it. Your review and the dialogs for writing tools apply
  as before. Restart your assistant **once** after this update.
- **Connect: Running now** – what is connected or on its way sits on top, one line per module with its next step:
  copy the local address, **Open in Data**, show or upload to the mount, open the terminal, end AI access, or cancel a
  login that waits. A running connection shows only there; the eye button (**Running Connections Also in Their
  Group**) or the link in the group's title keeps it in its group too, **Running Now** switches the section off.
- **Connect: details beside the list** – click a connection's name (or **Details** in the toolbar, → on a row) for the
  way its login takes, host and user, every module with its address, and AI access per source. The window gets wider for
  it, so the list keeps its width; on a small screen the details lie over the list.
- **Connect: clearer rows** – the terminal, file browser, Finder and upload buttons are always visible now (eye button →
  **Buttons Always** for the former look on hover), missing ones leave an empty place. Main buttons have an icon,
  chips show their state as a sign too, and a connected database chip has **Data**. Messages have their own line with
  **Try Again**, **Show Log** and **✕**.
- **Connect: filter bar** – All, Active, Problems and Favorites with counts, then the kinds that are up, by name. The
  filter field also finds module names and local ports (`33238`). Groups show “2 of 4 active” and their problems.
- **Connect: Recent** brings your last tunnels and mounts back with one click.
- **Connections: module logins apply without Save** – changing an API / MCP module's login kind or **Client
  certificate** saves the connection at once (when it has no problems), and **Done** saves the module. **Your settings
  → Login** follows right away; before, it kept showing the certificate rows of the saved login until you clicked Save.
  **Log in…** and **Test Login** save pending edits first.
- **MCP login with a registered client** – **OAuth of the MCP server** takes an optional **Client id** and **Scopes**,
  and the browser logins take a **Callback port**: the same as `claude mcp add --client-id … --callback-port …`, for
  login servers that allow no self-registration or only one return address (`http://localhost:<port>/callback`).
- **Cancel a browser login** – while MoleCP waits for the browser, **Cancel** next to **Log in…** ends the wait. A
  login page that shows an error (“Invalid parameter: redirect_uri”) never comes back, and the login waited five
  minutes. After a cancel, the module explains which return address the login server must allow.

### Build 2026-12-21

- **Menu bar panel, tidier**: click a section's title (Attention, Monitor, AI calls running, Recent, Favorites,
  Active) to fold it – only the title with a count stays (Monitor: its counts per state). Drag a section by the handle
  left of its title (or ↑ / ↓ on the handle) to change the order. Both are remembered.
- **Monitor in the panel: Only problems**: the button on the Monitor title shows only the checks with a warning or
  worse, a missing login or a broken dependency, grouped by folder – or one "All OK" line when nothing is wrong.

### Build 2026-12-20

- **Minimized windows come back**: opening the main window or the Activity window from the menu bar (e.g.
  Connect) restores it when it was minimized to the Dock (macOS) – before, nothing happened.

### Build 2026-12-19

- **Connect rows, new layout**: one row per connection – ☆, status, name (host on hover), a chip per module, then
  terminal, file browser, Finder and upload always in the same columns, and one main button. A chip connects only its
  module; its ▾ (or right click) has Open, copy address / client command / JDBC URL, the local port, favorites and the
  log. The mount is a chip too (user and mount point in its menu), AI access of logs and file sources is one chip per
  kind with a switch per source. The ☆ lists everything a favorites group can hold (whole connection, each module, the
  mount, AI access); several file browser targets sit behind one button. The eye button in the toolbar shows buttons
  and host names always instead of on hover; buttons a connection does not have are faint and dashed. Keyboard: ↑ / ↓,
  Return, Space for the menu.
- **Connect toolbar in one line**: chips show what is up (tunnels, mounts, terminals, AI access) – click one to see
  only those connections. **End…** collects Disconnect all tunnels, Unmount all, Close terminal connections and End AI
  access with their counts, plus **End everything**; the page's explanation moved behind **ⓘ**.
- **Sources → To Review**: new and changed tools of remote MCP servers and new API operations of all sources you use in
  one list – choose, then one **Confirm**. The menu bar panel's “… to review” line opens it.
- **Menu bar panel quick actions**: the header shows chips per kind (tunnels, mounts, terminals, AI) – click one to
  filter **Active**. **Recent** lists your last connections and mounts with a switch. Hover a connected forward to
  copy `127.0.0.1:port`. Failed rows get **Retry**, two or more failures **Retry all** under Attention, and Attention
  also shows Sources reviews waiting. A line under the header shows the lock countdown and whether your security key
  is plugged in; running AI assistant calls appear with their time and **Stop**; after a network change a banner
  shows the reconnect progress with **Stop**. In the search field ↑/↓ select a hit, Return connects it, ⌘ Return
  (Ctrl+Return) opens its terminal and ⌥ Return (Alt+Return) its data. **Settings → General → Menu bar panel**
  switches each part on or off and sets a **global shortcut** that opens the panel from anywhere (Linux: X11 only).
- **Monitor folders**: group your checks in folders (**New Folder**), expand and collapse them, and see each folder's
  summary at a glance – counts per level, the worst level and the combined history of the last checks. Selecting a
  folder shows its overview with the checks that need attention, **Check Folder Now** and **Mute Folder**. Drag a
  check onto a folder line to move it there. A collapsed folder still shows its checks from a level on (**Always
  show**, by default from warning; a check can set its own level). In the menu bar panel each folder appears expanded, as a drop-down, as one summary line or not at
  all, and a folder can bundle its notifications into one. Exports carry the folders along; a file with folders is
  written as version 3 (older builds ask to update).
- **Client certificates without converting**: an MCP / API module with **Client certificate** now takes the
  certificate the way you have it – a `.p12` / `.pfx` file as you received it (old exports of Keychain Access or
  Windows included), a PEM certificate with its key, or, on macOS, a certificate **from the Keychain** (the same list
  the browser's picker shows). On Windows the certificate comes **from the certificate store** – import the file
  there with a double-click first, Windows' curl can't use certificate files. The passphrase is checked when you save, and
  the row shows name, issuer and expiry (orange 30 days before, red when expired). The server's own CA can come from
  the Keychain too (**Own CA**). macOS asks once per app run to export a Keychain key – **Keep a copy** seals it in
  your saved values so it asks only once. Errors name the next step (certificate refused, wrong passphrase, server
  certificate not trusted → Own CA). The connection file does not change: it still says only “client certificate”.
- **Monitor checks with every API login**: API key, bearer, user + password (Basic, Digest, NTLM), Kerberos, OAuth
  client credentials with scopes, AWS Signature V4 – and client certificates with an own CA. Existing checks and
  exports stay as they are; a file with one of the new logins is written as version 2 (older builds ask to update).
- **macOS: client certificates with newer servers**: macOS' own curl could not log in with a client certificate to
  servers on TLS 1.3 with OpenSSL 4 (“tlsv1 alert decode error”). MoleCP now tries such a call once more with TLS 1.2.

### Build 2026-12-18

- **Monitor – click through a check's messages**: a check now keeps its different results since MoleCP started,
  OK included – the same result again only counts up (“×6, 09:12 – 09:42”) instead of being kept twice. The detail
  pane lists them; **Show Messages** (double-click, right-click or a click on a message) steps through them with
  ‹ / › or the arrow keys and shows each one's page text. At most 10 messages per check and 16 MB of page text for
  all checks together; kept in memory only, never on disk.
- **Monitor – Copy no longer next to Close**: in the messages window **Copy** is a small link at the text box (it
  shows “Copied”); the footer has only **Close**.
- **Sources badge**: the sidebar counts the tools of remote MCP servers and the API operations waiting for your
  review (orange, the tooltip names them); the Sources page shows the numbers on its **Remote Servers** and **APIs**
  buttons. Only sources you use count – reached directly, or through a connection ticked for Connect.
- **Errors on the Connect page no longer stay forever**: **✕** next to a tunnel, mount or terminal error dismisses
  that connection's errors, **Clear errors** in the toolbar all of them (the button shows only while there are any;
  the logs stay). An error you have seen on the Connect page or in the menu bar panel turns into a grey note after
  10 minutes (“Last attempt failed at 14:32: …”) and no longer raises the ⚠︎ next to the menu bar icon. In the panel,
  right-click a row → **Dismiss Errors**.

### Build 2026-12-17

- **Linux: install the AppImage with one command** (Arch, CachyOS, Fedora and every other distribution without
  `.deb`): `curl -fsSL https://github.com/MoleCP/MoleCP/releases/latest/download/install-linux.sh | bash` downloads
  the AppImage for your processor, checks its checksum, saves it as `~/Applications/MoleCP.AppImage`, makes it
  executable and starts MoleCP, which adds itself to the start menu – no administrator password. Run it again to
  update; a running MoleCP is never stopped. The AppImage needs no `fuse2` (only `fuse3`, which most desktops have –
  the script names the package if it is missing).
- **Data page – connect when you pick a database**: choosing a database or MCP server in the server list that is
  not connected asks right away whether to connect it. Connecting from the Data page reads the table list fresh –
  before, a list younger than a day stayed as it was.
- **Data page – reload from the sidebar**: right-click a schema or table for **Reload Tables** (or *Connect and
  Reload Tables*), **Show Overview** / **Reload Overview**, and **Reload Rows and Structure** of the open table.
- **Query tabs close with a middle click**, like browser tabs.
- **New Query in a schema**: right-click a schema for a query tab that runs in that database.
- **Age of the table list**: below the filter field the sidebar says when the tables were read ("Tables read 3 h
  ago", orange after a day) – a hint when Reload makes sense.
- **Icons in the Data page's context menus** (tables, schemas, query tabs, grid cells and column headers) – quicker
  to scan.
- **Data page – fields and files of a log in the sidebar**: a log module shows its fields (kind, share, the time
  field) and its files (size, newest first) where a database shows its tables. Hover a field for **Add Condition**
  and **Top Values** (Lines per Hour for the time field); right-click for more (Group by, per hour, average, CIDR for
  addresses, Copy Field Name). **Double-click a field** to show it as a column of Rows – the chips above the grid
  remove it again. **Reload** reads the field list fresh; connecting from the Data page does that too.
- **Outdated table list read again by itself**: when a query fails on a table the list still shows, or a table page
  fails on one of the table's columns, MoleCP reads the table list again (a typo in a query reads nothing).

### Build 2026-12-15

- **Version 0.16.0** – contains this build and the builds of 2026-12-11 to 2026-12-14 below.
- **Parallel calls to one remote MCP server or API**: calls of an assistant to the same remote MCP server or API
  module now run side by side (within the "per server" limit) – before, a batch of nine calls to one MCP server ran
  one after another. Databases, logs and file sources still take one call at a time. When the login expired, the
  parallel calls refresh it once and ask for a browser login only once.
- **Security fixes (audit)**: on Linux, files downloaded by dragging or read by an AI assistant over SCP no longer
  pass through fixed folder names in the shared `/tmp` – another user on the same computer could have created that
  folder first and read the files. MoleCP now uses its private runtime folder and refuses a runtime or temp folder that
  belongs to someone else (the message names the folder to remove). The JSON parser was updated: a crafted answer of a
  remote MCP server or API could crash the app before.
- **SQLite read automatically – no copy after a network error**: when MoleCP cannot ask the server about its sqlite3
  (network error, timeout), it now shows the error instead of fetching a copy of the whole database file; a copy is
  only read for logins that run no commands (SFTP-only, nologin). Database files are opened with untrusted views and
  triggers kept from calling anything but harmless functions.
- **SQLite on a server: read there when possible, else a copy**: a SQLite module now checks once whether the
  server has `sqlite3` 3.37 or newer. If it has, the file is read on the server (only results travel); if not, MoleCP
  fetches a copy and reads it on this computer – instead of failing with "sqlite3 is not installed". This is the new
  default (**Read: automatically**); **on the server** and **on this computer** can still be chosen. **Test** in
  Connections checks again and says which way was chosen.
- **Log calls in Activity**: calls to logs now show up as **Logs** with the log they read and what was asked –
  e.g. `status = 404 · from 24h · count by remote_addr · top 10` – instead of a bare tool name under "Other". The
  opened row adds the mode, the files read and how much was transferred; log lines are never recorded.
- **Stop a running assistant call**: a call that runs long – a log search over many files, a slow query – has a
  stop button in its row on the **Activity** page. The assistant gets "Cancelled by the user" right away and can go
  on; MoleCP ends the command on the server, kills the database client or does not send the API / MCP request.
  Connecting a tunnel and proposed changes are not stopped there – they wait for your answer in their dialog anyway.
- **Column hints in the Data page**: in the WHERE filter and in a query's `WHERE` / `JOIN … ON`, a column the table
  does not have is underlined in red ("Unknown column: statsu – Did you mean status?"), and a column no index can
  serve gets a calm blue dotted line – hover it for the reason (no index, only the second column of an index, wrapped
  in a function like `DATE(created_at)`, `LIKE '%…'`). Notes next to the field count both. Hints, not a block: the
  query runs as typed. MySQL, MariaDB, PostgreSQL and SQLite; in the Query tab the tables' structures are read after
  the first run.
- **AI access in Connect and the menu bar**: the logs and file sources an AI assistant may read are now rows under
  their connection in **Connect** and in the menu bar panel, like a tunnel or a mount – one click on **Access**
  (or the switch in the panel) and the assistant can read it without the approval dialog; **End Access** closes it
  again. Several logs or file sources of one connection fold into one row ("Logs" / "Files") with **Access All** /
  **End All**; unfold it to switch them one by one. **End AI access** in the toolbar and the panel's footer closes
  all of them. The details (structure, catalog, limits) stay in **AI Assistants → Sources**.
- **AI access in favorites**: the ☆ of a log or file row – or of the folded row for all of them – adds its AI access
  to a favorites group. **Connect all** of the group opens it (one login after another), **Disconnect all** closes it.
  Adding a whole connection to a favorite still means its tunnels and mount only.
- **Wildcards in log paths**: a log module reads several files of the same format as one – `*` and `?` in the file
  name, e.g. `/var/log/nginx/*.access.log` for the access logs of all sites. Counts and groups cover every matching
  file; **Rows** shows the newest lines by time across them. **Preview** and **Live** use the newest matching file.
- **Detect Logs… lists each file once**: on servers where the login cannot read every folder under `/var/log`, each
  log was suggested twice.
- **Every login for MCP servers**: an MCP server in a connection can now log in like an API module – API key,
  bearer token, user + password (Basic, Digest, NTLM), Kerberos, OAuth client credentials, OAuth in the browser,
  device code, OpenID Connect, AWS Signature V4 and a client certificate – besides the server's own OAuth.
- **Login values and Test Login in Connections**: under **Your settings** of an API module or MCP server you enter
  your key, token or password (shown as "saved" only), log in in the browser, choose certificate files and click
  **Test Login** to see whether the server accepts it. The values stay in this computer's secret store – never in the
  connection file or an export.
- **Assistants add MCP servers and APIs correctly**: when you allow changes (AI Assistants → Access → Changes →
  Connections), an assistant now knows how to write an MCP server or API with its login (e.g. a key in an
  `x-api-key` header) – you still confirm every proposal and enter the key yourself under Your settings. Without
  that switch, assistants now tell you where to turn it on instead of guessing.
- **Reviewing MCP tools**: tools a server does not mark as read only or writing are no longer pre-set to Write – each
  shows “Choose…” and Confirm leaves it out until you decide. “set all: Read / Write / Excluded” (or “set shown” after a
  search) changes every tool at once. When tools are set to Write while writing tools are off, the card says that they
  are not offered and offers “Allow writing tools…” – before, such a server could end up with no tool offered at all.
- **Folding is remembered**: groups in Connect can be folded with the arrow in front of the name, and the groups you
  pin open in the menu bar panel stay pinned – both also after restarting MoleCP.
- **Parallel requests for AI assistants**: MoleCP's MCP server now works on several calls at once instead of one
  after another – at most 4 at a time, 2 per server and one per database or log (AI Assistants → Access →
  **Parallel requests**). Your assistant can also send a whole batch with the new tool *run_parallel* – e.g.
  "is 192.0.2.10 in any of the access logs?" searches every log at the same time – and gets the answers together,
  or what is done after a wait time plus the rest later. The **Activity** page groups the calls of a batch under
  one row with a progress bar and a time bar per call (waiting grey, running colored), and the data flow shows
  "batch k/n done".
- **Add Logs from Server…**: in the connection editor (Add module), read the server's log folders once and tick the
  logs you want – MoleCP suggests a format and a module name for each and creates one Logs module per file.
  Detection and preview now keep one login while you set up logs (ended after 5 minutes without a click or when
  you leave the connection) – no new login or security key touch for every click. **Detect Logs…** remembers its
  result and offers **Read Again**.
- **No more restarting your assistant after a MoleCP update**: MoleCP's MCP server now runs inside the app; the
  process your assistant starts only passes messages through and reconnects by itself when MoleCP restarts. A call
  that runs during the restart is answered with "call the tool again". **End Old Sessions** in Activity is gone.
  Restart your assistants **once** after installing this build (their running process is still the former
  version).
- Claude Desktop shows tools that you switched on or added in MoleCP only after a restart (it ignores the
  "tool list changed" notice that Claude Code follows).
- **Switch off modules of connections without SSH**: MCP servers and APIs reached by URL, local folders and SQLite
  files on this computer now have the same checkbox as the modules of SSH connections (**Connections**, module
  tile). A module switched off is no longer offered to AI assistants or shown in the Data tab – only for you on this
  computer. Requirements now also lists `sqlite3` for SQLite files on this computer.
- **Activity**: a running batch shows the same count in the data flow and in its row – “batch 5/6 done” / “5/6 done”
  (the data flow showed the calls still running, which read like progress backwards).
- The stop button of a running call in **Activity** is a filled square now – the outline looked like a missing icon.
- **Release notes cover every build of a version**: on the GitHub release page and in the *What's new* window, not
  only the newest build.

### Build 2026-12-14

- **Changes proposed by AI assistants**: your assistant can prepare connections, Monitor checks and glossary terms
  – switch it on per area in **AI Assistants → Access → Changes** (off by default). Each proposal opens a dialog
  that shows what is added or changed (summary or YAML lines), the risks (another server, a replaced host key, a
  team export, hosts a check calls) and the assistant's note. Nothing is saved before you click; you can decline
  with a note or open a proposed connection in the editor. Entries are never deleted, new connections are ticked
  for Connect (unless you clear the box), new checks start paused, login values are never part of a proposal.
- **Windows: mounts** – SFTP mounts work on Windows with SSHFS-Win and WinFsp (Requirements shows the `winget`
  commands). The mount logs in with MoleCP's own login – saved passphrases, PIN dialogs and pinned host keys apply as
  on macOS and Linux – and appears in File Explorer. Mounts end when MoleCP quits. A lost connection is mounted
  again under the **Lost mount** settings, never by sshfs on its own (that would ask for the PIN or a touch again and
  again). Not yet tested on a real Windows PC.
- **ClickHouse over HTTP**: a ClickHouse database module can use the server's HTTP interface instead of the native
  protocol (**Protocol → HTTP** in the module, target usually `host:8123`). It needs only curl, no `clickhouse`
  client – the way to read ClickHouse on Windows, which has no official client. Read-only as before.
- **Assistants find your logs on their own**: an assistant that looks for server logs with the file tools (or in
  the server list) is now pointed to the log tools – naming a connection that only shares logs no longer ends in
  "Unknown file source", it lists the connection's log sources. You don't need to tell the assistant which tools to
  use.
- **Redis without redis-cli**: Redis modules now use MoleCP's own Redis client, so `redis-cli` is no longer needed
  (also on Windows). Only a module with TLS still needs `redis-cli`.

### Build 2026-12-13

- **Windows (preview)**: a per-user installer for Windows 10 22H2 and 11 (x64) – tray icon with panel and menu,
  tunnels, terminal, file browser, Data page, Monitor, APIs, remote MCP servers and the MCP server for AI
  assistants. Every module logs in on its own (Windows' OpenSSH shares no login), mounts are not available yet.
  Requirements shows `winget` commands. Not yet tested on a real Windows PC beyond the first login checks.
  **Import from ~/.ssh/config** reads `%USERPROFILE%\.ssh\config`, the file Windows' OpenSSH client uses.
- **Setup wizard**: "Show in Connect" has an **All** checkbox that ticks or clears every connection at once.
- **Teams per module**: a module of a connection can belong to some of its teams – e.g. the database for
  *finance* and the Grafana forward for *sales* on the same server. In the module choose **Teams → Selected** and
  tick the teams. A team export for one team (choose the team in **Export**) contains only that team's modules and
  shows per connection how many go into the file; importing it keeps the modules of the other teams (the review
  lists them). The Connections list shows a module's teams, the menu bar's team filter hides other teams' modules.
  Colleagues need this build to keep the assignment when they export again.
- **Live view of server logs** in the Data page: a log's new **Live** view follows the end of the current file –
  new lines appear every 1–10 seconds, filtered by the conditions and text above, errors and 5xx red, warnings and
  4xx orange. Log rotation is followed; Pause holds the view while reading goes on; scrolling up stops following.
  Works with every login, also SFTP-only ones. Reading stops with Stop, Disconnect, the module's transfer limit, or
  a minute after the window was closed or hidden.
- **User guide in Markdown**: the guide is now `docs/guide/user-guide.md` (readable on GitHub, linked from the
  release notes) instead of a PDF attached to each release.

### Build 2026-12-12

- **Server logs for AI assistants and the Data page** (new module type **Logs**): web server access and error logs,
  application logs, database audit logs – any log written line by line as JSON, logfmt, csv, a pattern or plain text.
  Filters, counts and groupings run **on the server** (with jq; without jq the server narrows the lines down with
  grep; an SFTP-only login reads the newest part), only the result comes to your computer. Your assistant asks
  before it opens a log and gets five tools: list, access, search, aggregate (“which addresses got the most 404s
  today?”) and the newest lines.
- In the connection editor: presets (nginx / Apache access log, nginx error log, JSON, logfmt, csv, …), **Detect
  Logs…** for a folder on the server, and a **Preview** of the first lines as fields.
- **AI Assistants → Sources → Logs** shows each log's mode, structure and files; **Data Catalog → Logs** keeps the
  structure (fields, time field, files – never values) so your assistant knows where to look.
- **AI Assistants → Access → Logs**: limits for transfer, time, rows and answer size – a module can override them.
  Optional IP masking in your assistant's answers (`mask-ips`).
- **Data page**: logs appear as sources with a LOG badge – rows of the newest matches or “Group by” with counts,
  sums and averages.

### Build 2026-12-11

- **New main window layout**: a sidebar replaces the tabs and holds everything you use – **Work** (Connect ⌘1,
  Data ⌘2, Monitor ⌘3), **AI Assistants** (Activity ⌘4, Glossary, Data Catalog, Sources, Access) and **Setup**
  (Connections ⌘5, SSH Export, Requirements). Badges show what needs a look: active tunnels, failing Monitor checks,
  running assistant calls, unsaved connections, a missing tool. The button at the bottom shows icons only; a narrow
  window does that by itself. On Linux every shortcut uses Ctrl instead of ⌘.
- **Search and actions** (⌘K / Ctrl+K, or the search field at the top of the sidebar): find a page, a setting, a
  favorite or a connection and run its action right away – connect, open, terminal, files, mount, edit.
- **Connections** and the AI assistant setup moved from Settings into the main window: Connections (editor, import,
  export), SSH Export, Requirements, **Sources** (remote MCP servers, APIs, file sources) and **Access** (what
  assistants may do, where they are set up, activity log). Glossary and Data Catalog are pages of their own instead
  of sections of the Data tab.
- **Settings** keeps only how this computer behaves, in four tabs: General, **Logins & Keychain** (SSH identities,
  security key, saved secrets, database logins; "Logins & Secrets" on Linux), **Network & Mounts** and **Tools**
  (paths of sshfs and the database clients).
- The menu bar panel shows an **Attention** block with failing Monitor checks and a missing tool – one click opens it.
- Hints in error messages point to the new places.
- **Open a page in its own window**: right click a sidebar item → *Open in New Window* – e.g. Monitor next to the
  Connect page.
- **Sort by drag and drop**: favorite groups (Connect), Monitor checks and connections within a group (Connections,
  then Save). Grab the handle that appears on hover; with the keyboard, focus it and use ↑/↓.
- **Requirements: Ignore** a missing tool you don't need (e.g. the MCP setup for an AI client you don't use) – it
  no longer raises the badge or the panel's Attention block. *Don't Ignore* brings the warning back.
- **Update on macOS**: the What's new window and Settings → General show the Terminal command that removes the
  quarantine flag from the new version, with a copy button.
- Fixed: in the menu bar panel the *Update* link ran under the page buttons – it now has its own line.
- **Monitor – double-click a check to see what it saw**: its result and page text, e.g. the error page. The window
  shows the check's URL as a link that opens the page in your browser. A check that cannot run (login missing,
  dependency gone) still opens its editor; *Check Now* stays in the buttons and the right-click menu.

### Build 2026-12-10

- **Version 0.15.0**
- **New… → API**: the new-connection wizard has an **API** tile. It creates a connection with just an API module –
  reached directly by its base URL, or through a tunnel when you enter a server's host. Connections that hold only
  APIs show the API icon in the list.
- **APIs for AI assistants** (new module type **API** in Settings → Connections): a REST API with an OpenAPI 3 or
  Swagger 2 description (JSON or YAML) becomes usable for your assistant through three tools – *api_list*,
  *api_describe* and *api_call* – and *find_data* finds matching operations.
  - The description comes from the API itself, from any URL (also an external documentation site) or from a file you
    upload. It is stored in the data catalog: **Data tab → Data Catalog → APIs** shows the operations, their AI access
    and what the assistant is told about each one.
  - Logins: API key (header, query parameter or cookie), bearer token, Basic, Digest, NTLM, Kerberos, OAuth 2 (client
    credentials, browser login, device code, OpenID Connect discovery), AWS Signature V4, optional client
    certificate. Settings → MCP → **APIs** keeps the values in your secret store – never in the connection file.
  - **Read by default**: every operation is reviewed once (Read / Write / Excluded). Write operations need *Allow
    writing operations* for the module and your confirmation for every call.
  - **Excluded** operations (yours, or the connection's `exclude` list) are invisible to the assistant and refused
    before anything is sent. With the activity log on, attempts show up in the Activity tab as *Excluded*.
  - APIs behind a server use the module's own tunnel; answers are marked as data and cut at 2 MB, at most 60 calls a
    minute per module.
- Remote MCP servers: the tool decision **Blocked** is now called **Excluded**, the same word as for APIs. Calls to an
  excluded tool show up in the Activity tab as *Excluded* (with the activity log on).
- **What's new at app start**: when a newer MoleCP version is out, a small **Update Available** window appears once
  per version shortly after MoleCP starts – with the changes of every version newer than yours, **Download Update**
  (the file for your computer, downloaded by your browser) and **Release Notes**. It does not take the keyboard: you
  can keep typing in the app you are in. **Don't show update notices in a popup** in the window, or Settings → General
  → Updates → **Show new versions in a popup at app start**, switches it off; the panel link and Settings stay.
  Settings → General → Updates → **What's new** opens the window any time.
- **Activity tab – boxes sorted by activity**: in the data flow, assistants and targets with a running call come
  first, the others follow by their latest call (newest first). A box with a running call is never folded into
  "+n more" anymore.

### Build 2026-12-09

- **Unlock password for saved values** (Settings → Keychain → *Unlock with*, also in the setup wizard): besides
  *Keychain only* (the default, nothing changes) you can set a password of at least 12 characters that your password
  manager saves under the account *MoleCP unlock* and fills in later.
  - *Keychain or unlock password*: works as before; the password also opens the saved values when the Keychain is
    unavailable or on another computer (copy `secrets.bin` along).
  - *Unlock password only*: the key leaves the Keychain; MoleCP asks for the password once per app session when a
    saved value is needed, and the lock forgets the key. *Continue without saved values* stops the questions until
    you click *Unlock…* next to the lock. On Linux without a secret store this lets you save values at all.
  - A wrong password changes nothing. Files with a password can't be read by older builds – they leave them untouched.
  - Password managers that fill only in the browser (Proton Pass) cannot fill the dialog – copy and paste instead.
- **Eye button in every password field** (login dialogs, unlock password, database logins, Monitor logins): shows
  the typed text while you check it; it hides again after each entry.
- **Less memory over long runs**: closing the main window now ends it instead of only hiding it. A hidden window
  kept everything it had loaded and grew to over 2 GB after days in the menu bar; the next "Open Window" starts it
  fresh (a moment to load). Tabs, the Data tab's server and query tabs are kept as before.
- The menu bar panel no longer reloads the overview on every change while it is closed – it catches up when it
  opens. Monitor updates are sent at most four times a second.
- **Choose your SSH identity in the connection's Login**: Settings → Connections → Edit → **Login** starts with
  *Your identity* – pick one of your identities from Settings → SSH instead of typing user and key again. It applies
  only on your computer (never saved in the connection or exported), right away for a saved connection and on Save
  for a new one; the New connection wizard offers it too. The login written into the connection stays for colleagues.
  Jump hosts can now get an identity as well.
- **Monitor – right-click menu** on a check: Edit, **Use as Template for a New Check** (a copy of everything but the
  saved login value), Check Now, Show Page Text, **Open in Browser**, Copy URL, Pause / Resume and Mute.
- **Monitor – double-click** a check to check it at once; a check that cannot run (paused, login missing, dependency
  gone) opens its editor instead.
- **Monitor – the URL below the list opens the page in your browser** (`{port}` = the local port of the connected
  tunnel the check depends on).
- **Monitor – page text keeps its lines**: paragraphs, list items, table rows, headings and line breaks of the page
  start a new line; plain text and JSON keep their own lines and indentation. Rules still match across line breaks.

### Build 2026-12-08

- **Version 0.14.0**
- **Monitor – watch web pages** (optional, off by default; Settings → General → Monitor, the setup wizard asks
  once): a new **Monitor** tab checks status and HTML pages on a schedule – directly or through a connection's tunnel
  (`{port}` = the module's local port; a check never opens a tunnel, it waits). Rules added with **+** raise
  **notice**, **warning**, **failure** or **blocker** (own color and icon each): unreachable, text contains / missing,
  HTTP status, slower than, redirected elsewhere, certificate expires soon, page changed – matched in the visible
  page text. Logins: bearer token, user + password or OAuth client credentials, saved in the secret store only.
  Notifications per check (from which level, after how many failures, recovery, mute). Checks can be exported and
  imported as their own file – never with login values; imported checks start paused. The module a check depends on
  is picked from a searchable list; if it disappears, the check shows **Broken**. The menu bar panel's Monitor button
  takes the color of the worst check.
- **Monitor for AI assistants**: with MCP and Settings → MCP → *Monitor tools* on, assistants can ask about the
  checks you share (per check: off, status only, status + page text) – e.g. “which servers have certificate
  problems?” (`monitor_status`) or read a page's text from its last check (`monitor_page`).
- **Search with alternatives**: every search and filter field – Connect tab, menu bar, export, connection map, Data
  tab (tables, columns, structure, schema), glossary, data catalog, MCP tools, file sources and Activity – takes
  several alternatives separated by `|`. `ar|az` finds “bar” and “baz”.
- **Update check**: MoleCP looks for a newer version on GitHub at launch and once a day and shows it in
  **Settings → General → Updates** (*Version … is available*) and as a small *Update …* link in the menu bar panel.
  **Download** opens exactly the file your computer needs – the disk image on a Mac, the AppImage or the `.deb` on
  Linux, for your processor – so you no longer have to pick from the list; *Release Notes* opens the release page.
  MoleCP never downloads or installs anything itself, and only regular releases are offered (no beta builds or
  pre-releases). *Check for new versions* is on by default; *Check Now* asks right away.
- **macOS download is a disk image**: the release now has `MoleCP_<version>_macos_universal.dmg` instead of a ZIP –
  open it and drag MoleCP onto *Applications*. The release notes start with a table *Which file do I need?*

### Build 2026-12-07

- **Version 0.13.0**
- **SSH options per connection**: the connection editor has a new section **SSH Options** (and connections.yaml an
  `ssh:` block): IP version (*IPv4 only* helps with `.local` names), compression, connect timeout, keepalive, and
  older algorithms for servers that offer nothing newer (host key, key, key exchange, ciphers – always added to ssh's
  defaults, never replacing them). Only these options are possible – a shared file can never add a command. The import
  review points out older algorithms; *Import from ~/.ssh/config* takes these options over.
- **Mounts after a server restart**: when the server of a mount restarts or the connection breaks, MoleCP no longer
  asks for the passphrase, PIN and a touch again and again (the dialogs came back after every *Cancel*, the security
  key could get stuck, and the server could block your address for a while). The mount is now ended with
  *Connection to the server lost* and mounted again by MoleCP itself with one fresh login (saved passphrase, PIN or
  password; a security key needs one touch). While the server is still restarting it tries again – by default 10
  attempts, 10 seconds apart; both and switching it off are in **Settings → SSH → Lost mount**. A rejected or
  cancelled login stops it at once, and *Cancel* next to the mount stops it. While it waits, the row (and the menu
  bar tooltip) counts down to the next attempt (*Server not reachable – attempt 3 of 10 in 7 s*).
  **Unmount** of a mount whose connection is gone no longer fails with "Device or resource busy" and jumps back to
  *mounted*.
- **Connection map**: Connect has a **List | Map** switch. The map shows the way every login takes – this computer →
  jump hosts (also chains of several) or AWS Session Manager → servers → their databases, forwards, MCP servers and
  mounts (a mount on another host as its own node), plus MCP servers reached directly and local folders. It shows the
  same live state as the list: grey not connected, blue connecting, orange waiting for the security key, green
  connected, red failed. Hover a node to see its path and everything that depends on it ("4 tunnels, 1 mount use this
  jump host"); click it for the same actions as its row (Connect / Disconnect, Open, Mount, Terminal, Files, Log).
  *All connections* also shows the ones not ticked for Connect, *Only active* hides the rest; ⌘/Ctrl + scroll zooms.
- **Jump host loops are refused**: a file where jump hosts lead back to each other (`a` via `b`, `b` via `a`) is no
  longer accepted on import or save – ssh would go round in circles.
- **Connection editor**: a connection behind a jump host shows its whole path (*This computer → … → server*), also in
  the summary when the jump host itself goes through another one.

### Build 2026-12-03

- **Version 0.12.0**
- **Setup wizard**: at the very first start MoleCP opens a short setup – requirements, your SSH login, importing
  connections (file or ~/.ssh/config), security, how the app runs and AI assistants. Every step explains its options
  and applies them right away; *Skip setup* keeps the defaults. Run it again any time from **Settings → General →
  Run Setup Again**. Its login step is the full identity editor: several identities, a name each, key or password,
  and which one is the default.
- **Import: Replace all connections** – removes the connections that are not in the imported file. Team connections
  that are missing are listed and removed; your personal ones are listed with a checkbox each (none ticked, *Select
  all* available) – only the ticked ones go.
- **Your `~/.ssh` folder is only read when you ask**: the **Keys** menu (identities, connection editor, mount
  endpoint) no longer lists the keys in `~/.ssh` whenever a window opens. It offers **Choose File…** and **Show Keys
  in ~/.ssh** – the folder is listed on that click only, every time anew, and only the file names are read.
- **SSH Export follows `Include`**: the check for `Host` entries of your own that clash with exported names now reads
  every file your `~/.ssh/config` includes (also outside `~/.ssh/conf.d`, also nested) – and no longer files in
  `conf.d` that nothing includes.
- **Import from ~/.ssh/config**: Settings → Connections → New… → *From ~/.ssh/config* reads your ssh config (and the
  files it includes) when you click, lists its hosts and imports the ones you tick – each as Team or Personal, with
  team tags and a group. Name, host, port, user, key, jump host and port forwards are taken over; commands in the
  file (ProxyCommand, LocalCommand, …) never. The result goes through the usual import review.
- **Connection names**: the editor now also refuses the same name twice within one connection and a name like
  `web-sftp` while the connection `web` has a mount (the mount uses that name internally).
- **More AI assistants in Settings → MCP**: besides Claude Code, Claude Desktop, Grok Build and OpenCode, MoleCP now
  sets itself up in **Codex** (copies `codex mcp add …`), **VS Code (GitHub Copilot)**, **GitHub Copilot CLI**,
  **Antigravity**, **Gemini CLI** and **Windsurf** (adds its entry to their config file on your click). Assistants that
  are not installed are listed under *Show … more*. Reset removes the entries from all of them.
- **New connection wizard per type**: a local folder, an MCP server and a SQLite file on this computer skip the
  SSH and modules steps; *Database* asks first whether it is on a server (through a tunnel) or a local SQLite file.
  The name shows whether it is free; Group, Teams, Scope and the AI access choices have a short explanation and an
  (i) with details. The mount point has a **Choose…** button. Fixed: a connection with only a local SQLite file was
  refused with "Host is required".
- **Activity log files**: kept for **1 day** by default (was 7) – choose 1, 3, 7, 14 or 30 days. Logging stays off
  until you switch it on; a value you chose before is kept.
- **Menu bar panel**: a click on the **Connections** title opens all groups and keeps them open (pinned); a second
  click folds them again.
- **Connect tab**: a web forward's **Open** button now sits next to its port (where databases have the copy menu) –
  a connection with Open *and* a file browser shifted its icons one column to the left.
- **SQLite copy read on this computer**: the Data tab shows when the copy was fetched (or that it expired) with
  **Fetch fresh**; while a copy is downloaded a progress bar shows how much of the file arrived. **Reload** always
  fetches a fresh copy, and an error (server not reachable, copy missing) offers **Fetch fresh copy**.
- **SQLite cache encryption** can be switched off per database under **Your settings** (Settings → Connections, the
  database module; default on, an info button explains the trade-off). Without encryption sqlite3 opens the cached
  file directly – faster for big files, the data lies readable in MoleCP's private cache folder. The choice stays on
  this computer and is never part of a shared connections file. The Local port field is gone for SQLite (it has none).

### Build 2026-12-02

- **Version 0.11.0** – contains this build and the builds of 2026-12-01 and 2026-11-30 below.
- **SQLite on a server**: the Data tab showed the file as disconnected, "Connect" and Reload did nothing. A SQLite
  file needs no tunnel – it now counts as connected, and opening it in the Data tab reads its tables right away. The
  Connect tab shows it with a green dot and "No tunnel" instead of a port field and a greyed-out Connect button.
- **Activity → Open in Query**: the query tab now gets the caret right away – before, the first keystroke went
  nowhere. Nothing runs until you run it. For a **Redis** key browser call the button is **Open in Data**: the key
  group with the assistant's pattern in the filter field, read right away (before, it copied the log's
  shortened `SCAN … MATCH` line into a query tab, which Redis refused with "invalid cursor").
- **Redis has no Query pane** any more – the key browser covers it. AI assistants can still send single read commands.
- **Reload keeps the tab**: reloading the main window (right click → Reload) sometimes switched to another tab – the
  tab of the last "open on this tab" request (menu bar panel, Open in Query, "Show…" in Settings).
- **Requirements**: a missing tool's install command is shown like in a terminal, with a copy button and **Open
  Terminal** (an empty terminal window to paste it into – MoleCP still never runs it). Remarks are shown below the
  block, no longer inside the command. mongosh no longer needs npm (Arch/CachyOS: `mongosh-bin` from the AUR; Debian/Ubuntu/Fedora: MongoDB's
  `mongodb-mongosh` package). MoleCP finds `clickhouse` and `mongosh` in `~/.local/bin` too – ClickHouse's installer
  downloads its single binary into the current folder, so it showed as missing although it was there.

- **MongoDB and Redis**: a database module can now be **MongoDB** (`engine: mongodb`) or **Redis** (`engine: redis`),
  through its own tunnel like the other databases. In the **Data tab** MongoDB collections are tables – filter with a
  document like `{status: "paid"}`, sort, page, count, Structure shows the fields of sampled documents and the
  indexes; the Query tab takes requests like `db.orders.find({…})` or `db.orders.aggregate([…])`. Redis keys are
  grouped by prefix (`user:*`) – the key browser shows type, TTL, size and a preview of the value, the filter is a
  key pattern. **AI assistants** get the same (plus single Redis read commands like `HGETALL user:1`), and the data
  catalog lists collections with their fields and Redis key groups (never values). Everything is read-only: MoleCP
  checks every request itself – writes, `$where`/JavaScript, `KEYS` and scripts are refused before anything is sent.
  Needs **mongosh** / **redis-cli** on this computer (Settings → Requirements shows the install command). MoleCP
  keeps mongosh running while the database's tunnel is connected, so requests answer in milliseconds instead of
  about a second; it gets the password only through its input (never the command line or environment) and writes no
  log files and sends no telemetry.
- **Terminal on a login without a shell**: when a server allows no shell for your login (`/sbin/nologin`, `/bin/false`
  or `ForceCommand internal-sftp` – tunnels and files still work), MoleCP now checks this before it opens the terminal
  window: no window opens, and the connection's row says "The server allows no shell for this login" with the
  server's own message. Before, the row showed the terminal as connected while the window closed again at once.
  **Test Login** notes it too when the connection has a terminal module.
- **Switch single modules on or off**: in **Settings → Connections** every module tile has its own checkbox – only for
  you on this computer, like the connection's Connect checkbox. A switched-off module disappears from the Connect tab
  and the menu bar, opens no tunnel and is not offered to AI assistants or the Data tab. Ticking or unticking a
  connection switches all its modules; a connection with some modules off shows a minus. Switching on one module of
  an unticked connection ticks it with only that module; switching off its last module unticks it.
- **SQLite with sqlite3 3.50 or newer**: empty values (NULL) were shown as the text `^Z` with newer sqlite3 versions
  (e.g. the one of macOS). They are NULL again.
- **Terminal window stays open after an error**: when the ssh session in the terminal window ends with an error, the
  window now shows the exit status and waits for Return – most Linux terminals closed it at once, so the error was
  never seen.

### Build 2026-12-01

- **Several file modules per connection**: a connection can now have more than one **files** module – give each
  further one a name (e.g. `logs` with the path `/var/log/app`). Each gets its own file browser button in Connect and
  is its own source for AI assistants. That way an assistant can read a server's log folder without access to the
  rest of the server's files.
- **Your own login per file module**: under **Your settings** of a files or mount module you can now choose an SSH
  identity (user + key or password) for just that module, your own start folder / remote path, and whether AI
  assistants may use it – only on this computer, never exported. A mount with its own SFTP server can now use your
  key or password instead of the team's.
- **SQLite**: a database module can be a **SQLite** file on the server (`engine: sqlite`, `target: ~/data/app.db`).
  It is read with sqlite3 **on the server** (recommended, sqlite3 3.37+ there) or as a **copy on this computer** –
  cached encrypted for 24 hours by default (adjustable, whole hours), re-fetched when the file changed; on Linux the
  decrypted copy stays in memory, on macOS it lies in MoleCP's private temp folder while a query runs (the editor
  says so). Always read-only (`-readonly -safe`). **Test** in the module checks it right away.
  A SQLite file **on this computer** goes into a connection without host (**SQLite file**, with **Choose…**): read in
  place, and its table list follows the file automatically when it changes.
- **ClickHouse**: a database module can now be **ClickHouse** (`engine: clickhouse`, through a tunnel to its native
  port 9000). The Data tab browses, filters and queries it, AI assistants query it read-only – the server itself
  refuses writes (`readonly`), the password goes to `clickhouse-client` only through its environment. Needs
  `clickhouse-client` (Settings → Requirements / Databases).
- **MariaDB**: a database module can now be **MariaDB** (connections.yaml `engine: mariadb`). It works like MySQL in
  the Data tab and for AI assistants – read-only, catalog, structure – and Requirements offers MariaDB's own client.
- **From a host key warning to the pin**: "Host key does not match" and a `known_hosts` conflict in Connect now have
  **Show Pinned Key…** – it opens the connection in Settings → Connections with the pinned key (also a mount
  endpoint's) scrolled into view and marked. The read-only host key list under Settings → Keychain is gone.
- **Settings → Mounts** (formerly SFTP) shows up only once a connection has a mount module. A tool that was found
  takes one line ("found" – **Use Another…** for an own path), the mount folder opens in the Finder / file manager,
  and the sshfs options moved under **Advanced**.
- **Settings → Databases** shows up only once a connection has a database module (or you have database logins), and
  lists only the clients your databases need – with the install command when one is missing.
- **Requirements list only what you use**: Settings → Requirements now shows a tool only when a connection you use
  needs it – ticked for Connect, with the module switched on: OpenSSH for SSH connections, libfido2 / Homebrew's
  OpenSSH for security keys, sshfs for a mount module, the MySQL / PostgreSQL client for a database module, curl for
  remote MCP servers, the AWS tools for Session Manager connections. The "MCP in …" rows appear only while AI access
  is on and that assistant is installed. Without SSH connections MoleCP needs nothing else.
- **Any other MCP assistant**: Settings → MCP → **Other assistants** copies the `molecp-cli` path or a ready
  `mcpServers` entry to paste into assistants without one-click setup.
- **AddKeysToAgent per identity**: the global switch under **Settings → SSH** is gone. Instead an SSH identity with a
  key file can **add the key to the ssh-agent in your terminal** – written only into the exported SSH config, never for
  a security key. Without it MoleCP writes no `AddKeysToAgent` line, so your own `~/.ssh/config` decides (before,
  MoleCP's "no" silently won over it). A former "yes" is carried over to your key identities.
- **Grok Build (formerly Cursor)**: Cursor is now called Grok Build. Settings → MCP, Requirements, Reset and the
  Activity tab show it as **Grok Build (Cursor)**; **Add to Grok Build** works as before – also when the app is still
  installed under its old name.
- **OpenCode**: when OpenCode is installed, **Settings → MCP** and **Settings → Requirements** offer **Add to
  OpenCode** – MoleCP adds itself to OpenCode's global config (other settings stay, the previous file is kept as a
  backup). A config file with comments is not rewritten; MoleCP shows the entry to paste instead. A note reminds you
  that OpenCode sends what MoleCP answers to the model provider you chose there. **Reset** removes the entry again.
- **Cloud servers and databases (AWS, Azure)**:
  - **AWS Session Manager**: a connection can be reached through AWS Systems Manager instead of the network – no open
    SSH port or bastion needed. In the connection editor choose **Reached → through AWS Session Manager**, enter the
    instance id as host plus the AWS region (and profile, if not the default). Terminal, file browser, mounts and
    database tunnels work as usual; such a connection can also be the jump host for databases in the VPC (Amazon RDS,
    Aurora). Needs the AWS CLI and the Session Manager plugin (**Settings → Requirements**) and your AWS login
    (`aws sso login`); expired logins and a missing plugin are explained in the connection's error.
  - **TLS for databases**: a database module can now **require** TLS (cloud databases such as Amazon RDS and Azure
    Database usually do) or – for PostgreSQL – **require it and check the certificate** against the database's host
    name. Default stays "when offered".
  - The user guide has a new section **Cloud: AWS and Azure** – including the ways that work without anything new
    (Azure Blob Storage's SFTP endpoint, AWS Transfer Family, a database behind an SSH VM).

### Build 2026-11-30 (not yet released)

- **Security fixes** (audit of 2026-11-30):
  - A server could ask for a key passphrase with its own login prompt and receive the saved passphrase. Prompts a
    server writes are now never answered with saved passphrases or PINs – they are asked like one-time codes. On
    Linux, **Settings → Requirements** flags an OpenSSH older than 8.4 (it cannot tell server prompts apart).
  - A crafted database name in an AI assistant's request could send a PostgreSQL password to another server. Database
    names are now always passed as names only.
  - AI assistants could follow symbolic links out of a shared local folder. Links inside a local file source are no
    longer followed.
  - Remote MCP servers reached over plain **http://** (no tunnel) show a warning in Settings → MCP, in the connection
    editor and when importing. Login servers that would receive tokens unencrypted are refused.
  - Importing a connection whose control socket lies outside your home folder (e.g. `/tmp`) shows it as a risk.
  - Smaller hardening: sockets in a folder of another user are refused (Linux), login dialogs can only call their own
    functions, no proxy from the environment for MCP requests, a crash in the OAuth login page fixed.
- **Activity → Open in Query opens the right database**: when the AI assistant named a database by an alias or in
  other letter case, the Data tab stayed on the database shown before. The name is now resolved like the MCP tools
  do it; a database that is not in the Data tab says so instead of doing nothing. When the main window shows
  another database, the query opens in an extra Data window – your work in the main window stays as it is.
- **Settings hold the configuration, the main window the daily work**: the main window has three tabs – **Connect**
  (⌘1), **Data** (⌘2) and **Activity** (⌘3). The former **Connections** and **MCP** tabs moved into Settings:
  **Settings → Connections** (connection list, import, export, SSH export) and **Settings → MCP** with the sections
  **General**, **Remote Servers** and **File Sources**. The Settings window is bigger for that; closing it with unsaved
  connections asks whether to save them. The menu bar panel opens Connect, Data and Activity; Connections and MCP are
  behind its **Settings** link.
- **Glossary and Data Catalog in the Data tab**: next to **Databases** at the top of the Data tab (while AI
  assistants are allowed) – what your assistant knows about the databases sits right next to them.
- **Activity is always live**: while AI assistants are allowed, the **Activity** tab, its badge and the menu bar
  sparkle show every call as it happens – no switch needed, kept in memory only. **Log files** are optional: Settings
  → MCP → Activity log → **Write log files** (off by default) and how long they are kept. The tab's header shows
  **Live**, whether log files are written and **Log Settings…**.
- **Glossaries for one database**: besides the main glossary you can keep further glossary files (Data tab →
  Glossary → file menu at the top: **New Glossary File…** / **Add Existing Glossary File…**). A whole glossary can be
  dedicated to a connection or one of its databases (**Used for** at the top): its terms and team rules count only
  there. Assistants read all glossaries.
- **MCP servers without a query tool**: table rows (Data) and the Query tab both need a tool like “query”. Without
  one confirmed for read, both now show the same message – why (tools waiting for the review, or no SQL tool at all)
  and **Open Tools** straight to the Tools pane – instead of an error card, an editor that can only fail and a
  connect prompt. Structure keeps working through the describe tool.
- **Moved tables**: when a table bound to a database is no longer there but on another database of the same server,
  the assistant is pointed there first ("moved within the server?").
- **Open an assistant's SQL in the Data tab**: every database call in the Activity log (query, browse table) has an
  **Open in Query** button right in its row – the SQL lands in a temporary query tab of that database, and the main
  window shows it in Data → Query. A **copy** button next to it copies the request.
- **Format SQL** in the Query tab (button or ⇧⌘F): the selection or the whole tab gets each clause keyword (`SELECT`,
  `FROM`, `WHERE`, …) on its own line with its content indented below, one column per line, `AND` / `OR` on their
  own lines and indented subqueries – handy for the one-line queries assistants send. Only line breaks,
  spaces and the case of reserved words change; SQL it cannot format safely stays as it is.
- **Temporary query tabs**: not saved, gone when MoleCP quits (clock icon, name in italics). Create one with the clock
  button next to **+**; **Keep** saves it like any other tab.
- **Run shows what ran**: after Run, the Query editor frames the query that was sent and the `SET @…` lines it used
  (red when it failed or was refused).
- **Shortcuts for your system**: on Linux, tooltips and hints show `Ctrl+Enter`, `Ctrl+Shift+F`, `Ctrl+R`,
  `Ctrl+S`, `Shift-click` instead of the macOS symbols (⌘↩, ⇧⌘F, …) – the keys themselves already worked.
- **Master key: Keychain only**: the option to fetch the master key from a password manager command (1Password,
  Proton Pass, Bitwarden, own command) is gone again – it needed an extra command line tool and manual setup and
  protected no better than the Keychain. The key stays in the Keychain (Linux: the secret store your desktop runs);
  a copy in your password manager (**Show Master Key**) remains the backup. If you had switched to a password
  manager: Settings → Keychain asks for the key once – paste it from your password manager (**Unlock with Key**).
- **Linux: which secret store** – Settings → Keychain names the program that keeps the master key (KWallet, GNOME
  Keyring, KeePassXC, …), so you know whose unlock dialog to expect. "Copy Diagnostics" lists it too.
- **No more surprise table list reloads**: connecting a tunnel reads the table list only for the databases behind
  that tunnel, and only when it is missing or older than a day. Before, every connect – also automatic reconnects
  after a network change and connecting another module of the same connection – read the table lists of all its
  databases again, and the Data tab's tree reloaded while you worked. The **Reload** button next to the table filter
  (and an assistant's *refresh_catalog*) still reads the current table list right away.

### Build 2026-11-29 (not yet released)

- **Old assistant sessions after an update**: an AI assistant keeps MoleCP's MCP process for its whole session, also
  after MoleCP was updated – that process still runs the former version, its calls were missing from the Activity
  tab and it lacked newer tools. The Activity tab now names such sessions ("…uses an older MoleCP version (Claude
  Code)") and **End Old Sessions** ends them; then reconnect MoleCP in the assistant (Claude Code: `/mcp`, Claude
  Desktop: restart it). From this build on, MoleCP's MCP process reports itself every 30 seconds, so after the next
  update also idle sessions are listed.
- **Version 0.10.0**. Saved passwords move to a new format on first use – an older MoleCP no longer
  finds them and asks again.
- **Saved passwords are encrypted with a master key**: passphrases, PINs and passwords live in an encrypted file
  (`secrets.bin`); the Keychain (Linux: secret store) keeps only its master key. Existing saved values move over by
  themselves on first use. Settings → Keychain → **Show Master Key** (after Touch ID / your password) lets you keep a
  copy in your password manager – with it, saved values can be recovered after a new Keychain or on another computer
  (**Unlock with Key**).
- **Activity from the menu bar**: the menu bar panel has an **Activity** button next to MCP (while MCP access and
  "Record activity" are on). It opens the activity in its own window; a pulsing dot on the button shows a running
  call. On Linux the tray's right-click menu has an "Activity" item too.
- **The tray shows when an assistant reads**: while "Record activity" is on, the menu bar icon gets the MCP sparkle in
  its bottom left corner as long as an assistant's call runs (and two seconds after it). On Linux it is a violet badge
  bottom left; the connection state stays bottom right.
- **Glossary terms for one connection or database**: MCP tab → Glossary → **Used for** limits a term (and its team
  rule) to connections or databases – the assistant sees it only when one of them is involved; terms without a choice
  count everywhere as before. A table of a term can be **bound to one database**: the assistant is pointed there
  first, and a table that moved is still found on the other servers. In `glossary.yaml`: `scope:` and table entries
  with `table:` / `source:`.
  The table picker lists the whole data catalog before you type, and PostgreSQL tables (`database.schema.table`)
  no longer count as a problem.
- **AI assistants can browse a table**: new MCP tool `browse_table` – rows of one table with a filter, sort order,
  limit and offset, built and checked like a Data tab page (no SQL written by the assistant).
- **Keys in `describe_table`**: when the server is connected, the answer adds the table's primary key, unique keys,
  indexes and foreign keys, read live – assistants join tables on the right columns.
- **`SET @var` in MCP queries**: the `query` tool accepts `SET @name = value;` lines before the statement (MySQL),
  like the Query tab – the values are put in and only the checked statement runs.
- **MCP access applies at once**: turning it on or off in Settings → MCP starts or stops the app's MCP connection –
  no restart. The app also answers only processes of your own user account (checked on every connection).
- Fixed: exporting a query result sorted by a header click wrote the rows in the server's order, and "selected" rows
  could export other rows than the ones selected.
- **"Port forwarding not allowed for this login"**: a tunnel on a login that may not forward ports (`restrict`,
  `no-port-forwarding`, `AllowTcpForwarding no` on the server) looked connected while every connection through it
  failed. The app now ends it at the first refused connection and says why – no reconnect attempts. A jump host
  without forwarding gets the same hint.
- **"Open at login" works from the first start**: the setting was on by default, but the login item was only written
  when you toggled it. The first start now registers it once; if you switched it off, nothing changes.
- **Mounts end their login when unmounted**: unmounting (or ejecting) a mount now also ends the SSH login it opened,
  unless a terminal, the file browser or AI file access still uses it – no idle connection stays behind.
- **AI assistants can read images, PDFs and Office files**: `read_file` no longer stops at text. Images reach the
  assistant as an image; PDF, Word, Excel and other files as an attached file it opens itself (Claude Desktop with
  its work environment). Files above a size limit return only their metadata – **Settings → MCP → Files** sets the
  limit (default 10 MB, up to 100 MB), a files, mount or folder module can set its own ("Max file size",
  `max-file-size:` in `connections.yaml`).
- **Linux AppImage: one file name for every version**: README, user guide and release notes recommend saving the
  AppImage as `~/Applications/MoleCP.AppImage` and replacing it under that name on updates – "Open at login" and the
  MCP setup store its path, which a versioned file name broke with every update.
- **Any MCP assistant**: README and user guide explain how to add MoleCP to assistants without a one-click setup –
  GitHub Copilot (VS Code, CLI), OpenAI Codex / ChatGPT desktop app, LM Studio and Goose with local models, and any
  other client that starts a local MCP server (`molecp-cli --mcp`).
- Fixed: **favorites per ☆** – ticking a ☆ in the Connect tab adds exactly that module tunnel or mount to the group;
  ticking every ☆ of a connection no longer turns it into the whole connection, and "n/m connected" counts the ☆.
  Older favorites that hold a whole connection keep working; un-ticking one of its ☆ keeps the others.
- **Linux AppImage in the start menu**: MoleCP now shows up when you search for it in the start menu / launcher
  (the entry it writes for the window icon was hidden before). It appears after the next start of the AppImage.
- Fixed: the ☆, log and Open buttons of a connection with one web forward were one column off.
- Fixed: an app instance that quit could remove the askpass/MCP socket of a newer instance that had replaced its
  broken socket (the file system reused the file number) – that instance then had no askpass and no MCP.

### Build 2026-11-28 (not yet released)

- **Activity has its own tab**: next to MCP while MCP access and "Record activity" are on (⌘5 / Ctrl+5). Its icon
  shows a pulsing dot while an assistant's call runs and the number of new calls since you last looked (red when one
  was not OK). The window button opens the activity in its own window – activity and connections side by side.
- **AI assistants can refresh the data catalog**: new MCP tool `refresh_catalog` – when a table exists but find_data
  or describe_table do not know it (or the catalog is old or missing), the assistant collects the catalog of the
  connected server again and gets a short summary. It may ask you to unlock the saved database password.
- **MCP activity – data flow**: hovering a box (an assistant or a target, also "+n more") outlines its rows in the
  list; a click filters by it, Ctrl-click (Cmd-click on macOS) adds or removes it – several assistants and targets
  at once, each shown as a removable chip. "+n more" lists what it stands for in its tooltip. Scripts are named by
  their file (`agent.py (python3)`), helpers like `timeout` are skipped.
- **The app's files left `~/.ssh/molecp`**: its ssh config, control sockets and terminal scripts now live in
  `~/Library/Caches/MoleCP` (Linux: `/run/user/<uid>/molecp`), the logs in `~/Library/Logs/MoleCP` (Linux:
  `~/.local/state/molecp/log`). `~/.ssh` is only touched by the optional SSH export. The old folder is removed once
  at the next start (sessions of the previous run end; if a mount still uses one, on a later start).
- **MCP activity**: MySQL errors show the error line without the echoed statement.
- **AI assistants: a writing statement is refused at once** – also on a server that is not connected yet, instead
  of first asking to connect it (shown as "Rejected" in the activity log).
- **AI assistants: `describe_table` works for PostgreSQL tables** – it accepts `database.schema.table`, the name the
  catalog uses for them (before it asked for `schema.table` and never found one).
- **MCP activity log**: a failed call shows its error message – in the list as a tooltip over "Error" and in the
  opened row – and every call shows how big its answer was (B … TB, also per box and per minute in the data flow).
- **Linux AppImage: the MCP setup survives app restarts**: AI clients are set up with the AppImage itself
  (`MoleCP.AppImage --mcp`) instead of a path inside its temporary mount, which changed with every start. Set it up
  once more in Settings → MCP (shown as "outdated").
- **Linux: AI assistants reach MoleCP from Claude Desktop**: Claude Desktop starts MCP servers with an almost empty
  environment, so MoleCP's MCP server looked for the app in the wrong folder and every tool said "MoleCP is not
  running". It now finds the app's sockets in `/run/user/<uid>` as well. The approval dialog and the activity log name
  the client "Claude Desktop" on Linux too.
- **Reset (new)**: Settings → General → **Reset**. *Clear Cache* removes what MoleCP rebuilds by itself (data
  catalogs, file catalogs and AI summaries, logs, leftovers of early builds) – connections, settings and saved
  passwords stay. *Clear Cache & Config* removes everything MoleCP wrote on this computer: connections, settings,
  saved passwords and PINs, logs, the login item, the SSH export and its MoleCP entries in Claude Desktop and Cursor;
  every connection ends and MoleCP quits, so the app can then be deleted without leftovers. Both show the list with
  sizes first. Files that only look like MoleCP's (an `Include` you wrote yourself, a foreign `generated-servers.conf`)
  stay, and so do `~/.ssh/known_hosts` and your mount folder. Without the app: `molecp-cli --reset cache|all
  [--dry-run]`.
- **MCP activity log (new)**: the **Activity** tab shows live what your AI assistants do through MoleCP – which
  tools they call, the SQL they send (as MoleCP sent it after the read-only check), what they search, which files they
  read (size and SHA-256), which remote MCP tools they use and how you answered approval dialogs. A **data flow** view
  draws your assistants, MoleCP and the servers they reach; running calls move along the lines, finished ones flash
  green, orange (denied / rejected) or red. Answers are never recorded. Off by default (requests can contain personal
  data): turn on **Record activity** there or in Settings → MCP → Activity log, and choose how long it is kept (today
  only, 7, 30 or 90 days). The log stays on your computer in `~/.ssh/molecp/log/`.
- **Version**: the build time in Settings → General, the panel tooltip and Copy Diagnostics is now in UTC and says
  so (e.g. "Beta (2026-11-28 17:16 UTC)") – the same for every platform of a build.
- **Import**: only connections files are imported now – the former `servers.yaml` format is no longer converted,
  and a `user.yaml` next to the file is no longer read (set your user in Settings → SSH → Identities).
- **New installations** start without an SSH identity: ssh uses your local user name and its own default keys. With
  a security key, add an identity with it in Settings → SSH so MoleCP waits for the key. If you never edited your
  identities, your former user and key file become the identity "Default" once (logins stay the same). The last
  identity can now be deleted.
- The group name "JumpProxy" is no longer reserved – jump hosts are marked with "Offer as jump host" in the connection.
- Texts: "server not reachable" now suggests checking the network connection; Copy Diagnostics no longer assumes a
  particular chat tool.
- **Menu bar panel: team filter (new)**: when your connections belong to more than one team, a drop-down below the
  search shows the connections of one team or **All teams**. Favorites, active connections and the search stay
  complete.
- **Menu bar panel**: the buttons and links stay at the bottom of the panel, also when it shows only a few rows.
- **Menu bar panel**: the panel no longer changes its size while the mouse moves over the groups – it keeps room for
  the biggest group that unfolds on hover.
- **Linux tray icon**: the tray shows the app icon now (with a green dot while connected, an orange one while a
  security key waits for a touch) – the former drawn mole head was hard to recognize at panel size.
- **Clean-up of early-build leftovers**: Settings → MCP no longer looks for an entry under the old name `molecp`
  (builds before 2026-11-27) – if your AI client still lists MoleCP twice, remove the `molecp` entry there. AI
  assistants see the column **group** instead of "department" in `list_servers`. `molecp-cli --print` no longer knows
  `--no-identity-file` (it writes no key file unless `--identity-file` is given).
- **Settings → Requirements**: whether OpenSSH from Homebrew (macOS) or libfido2 (Linux) is needed now follows your
  SSH identities and the connections' own keys – before, it looked at the key file of builds without identities and
  could mark them optional although you log in with a security key.
- **Settings → General → GitHub**: opens the project page (source code, releases, issues) in your browser.
- **Appearance (new)**: Settings → General → **Appearance**: System (default), Light or Dark – all windows switch at
  once.
- **Linux**: the app uses your desktop's font (e.g. Noto Sans on KDE) instead of Cantarell; drop-down fields no longer
  cut off their value (e.g. the schema field in the Data tab's Tools pane).
- **MCP tab → File Sources**: the filter field and the status line no longer overlap the file list.
- **Servers with SCP only** (Files module "SCP only"): Connect shows the file browser button greyed out with the
  reason – the file browser needs SFTP; AI file access works over SCP. Before, the browser only said "Connection
  closed". A server without SFTP reached without a shared login now says "The server offers no SFTP".
- **Linux: tunnels left over after a crash** are ended again when MoleCP starts (they kept their local port, the
  next Connect said "port already in use"). Under systemd the leftover tunnel belongs to `systemd --user`, not to
  process 1 – MoleCP only looked for the latter.
- **MCP servers in the Data tab**: when the tool that lists tables only waits for your review, the sidebar says so
  (instead of "has no read-only tool") – and after **Confirm** in the Tools pane the tables are read right away.

### Build 2026-11-27 (not yet released)

- **Files for AI assistants (new)**: Your assistant (Claude Code, Claude Desktop, Cursor) can now find and read
  files – from the SFTP folders of your connections (modules **Files** and **Mount**), from servers with SCP only
  (module option "SCP only") and from local folders, e.g. Dropbox (own module, see below). Overview in the MCP tab → **File Sources**.
  - Nothing is read until you allow it: the assistant asks with the dialog "Allow file access?", or you click
    **Access**. **End Access** ends it. Remote folders log in like the file browser (security key if needed) and
    are read via SFTP – never through the mount, even if the path lies in the mount folder.
  - On access, MoleCP re-reads the metadata (paths, sizes, times) when it is older than 24 hours
    (Settings → MCP, can be overridden per module). **Refresh** forces it at any time, as does the assistant with `refresh_files`. "Index with
    Checksums" computes SHA-256 for all files; reading a file creates its checksum automatically.
  - **Summaries**: The assistant can save a short summary of a file it read. The first
    time, MoleCP asks once: **Yes**, **Ask Each Session** or **Never** – changeable under Settings → MCP. Texts with
    email addresses, phone numbers, IBANs, card numbers or passwords are rejected (GDPR); they are stored
    only locally, bound to the file version. **Clear Summaries** deletes only the summaries.
  - **Configurable per module** (Connections tab → Files / Mount / Local folder → "AI assistants"): A server only becomes a
    file source once you switch it on in the module (default: off). Hidden files and folders (`.env`, `.ssh`, `.git`)
    stay out unless you tick "Include hidden files". Summaries (never / ask per session / yes) and
    the metadata age can be set per module and override the general settings.
  - **Local folders are a module of their own**: a connection without SSH with the module **Local folder** (like an
    MCP server by URL) – in the wizard "New…" → "Local folder". It can be shared with the team like any connection.
  - The general settings (metadata age, AI summaries) are under **Settings → MCP → Files**.
- **SFTP without a mount**: The wizard's "SFTP account" now only creates the **Files** module – file browser and AI
  file access work over SFTP without sshfs/FUSE. Add a **Mount** module only if you want the folder in Finder.
- **SCP servers with BusyBox** (e.g. Alpine-based hosts): file names with umlauts were listed as "??" and could not
  be read. MoleCP now lists them with `stat` when `find -printf` is missing.
- **Test environment** (`testenv/`, for developers): containers and connections renamed so the names say what they
  test (`ssh-mysql`, `sftp-only`, `dev-mysql-key`, `dev-multidb-password`, …). New: an SFTP account without a mount,
  an SCP-only server, a local folder, an MCP server without login, an internal web app behind a forward, sample files
  with hidden names and documents for summaries. Re-run `testenv/setup.sh` and import `dev-connections.yaml` again.
- **Repository language**: changelog, AI instructions and plans are now English.
- **Clear the Data Catalog**: MCP tab → Data Catalog → **Clear All…** deletes all saved catalogs (tables,
  table lists of the MCP servers, file catalogs with summaries). Single servers as before via "…".
- **MCP servers in the Data tab no longer permanently "connected"**: An MCP server without a tunnel was always shown green
  as soon as it was in the list. Now every MCP server starts as "Not connected" (grey dot). **Connect** in the
  sidebar starts the tunnel if needed, opens the login in the browser if none is saved yet ("Connect & Log
  In"), and sets up the session – only then does the dot turn green. **Disconnect** ends the session again. If the
  server is no longer reachable or the login has expired, the display switches back as well. Note: if an
  AI assistant calls tools of the server, that also opens a session – the server is then connected in the Data tab too.
- **Touch dialog no longer cut off**: With "Always show scroll bars" (macOS) the notice "Touch your
  security key" lost its last line. The dialogs now reserve room for the scroll bar and measure again.
- **Dialogs show their whole text**: Questions like "Allow database connection?" were too short on macOS – the
  last lines were cut off and only readable by scrolling. The dialogs now reliably fit their height to
  the content.
- **Linux: MoleCP logo in the title bar**: As an AppImage, KDE on Wayland showed a "W" instead of the logo at the top left.
  For this, the app creates a hidden desktop entry (`~/.local/share/applications/molecp.desktop`) and
  the logo in the icon theme at launch; the logo appears from the next start on. The .deb already shipped the entry.

- **Listed as “MoleCP” in your assistant**: Claude Code, Claude Desktop and Cursor now get the MCP server under
  the name **MoleCP** instead of `molecp`. If you set it up with an older build, Settings → MCP shows "Outdated":
  run the copied command again (Claude Code – it removes the old entry) or click **Add to Claude Desktop** /
  **Add to Cursor**. In Cursor, remove the old `molecp` entry yourself in its MCP settings – otherwise MoleCP is
  listed twice. Claude Code permission rules that name `mcp__molecp__…` need the new prefix `mcp__MoleCP__…`.
- **Tunnel errors keep their reason**: When ssh ended right after printing its error, the tunnel sometimes showed
  only "ssh exited with code 255" – without the actual message and hint (e.g. "server not reachable. Are you
  connected to the VPN?"). MoleCP now waits for the rest of ssh's output before it reports the failure.
- **Linux: build time in local time**: Settings → Version showed the build time of the Linux packages in UTC – one
  hour (in summer two) behind the macOS build of the same day. It is the build machine's local time now.
- **Updated components**: Third-party libraries were updated; this closes known security advisories in `time`,
  `quick-xml`, `cookie` and `serde_with`.

### Build 2026-11-26 (not yet released)

- **Window stays in front after Keychain / Touch ID prompts**: After a macOS prompt (Keychain password, Touch ID)
  the open MoleCP window ended up behind the last used app (e.g. the browser) and looked closed –
  for example when connecting in the Data tab. Now the window you were working in gets the focus back. If no
  window was open or you were in another app, nothing changes.
- **MCP servers without a tunnel** (reachable directly by URL): The Data tab shows "Direct connection" instead of "Tunnel
  connected".
- **MCP login**: After the login in the browser the app fetches the tools right away – before, the list stayed empty until you
  clicked "Fetch Tools", and the Data tab could not read any tables. As soon as a tool for listing the tables
  is confirmed as Read, the Data tab reads the tables by itself.
- **Data tab**: An error while reading the tables no longer disappears behind an endless "Reading tables…";
  when switching servers, no spinner of the previous server is left behind.
- **MCP login directly in the Data tab**: If the login of an MCP server is missing, **Log in…** now appears next to the message –
  no more detour via the MCP tab. If only the saved login could not be read (saved passwords
  locked, unlock prompt cancelled), the app now says so and offers **Try again** instead of wrongly
  reporting "Not logged in".
- **Login dialog for AI requests**: If your AI assistant calls a tool of an MCP server you are not
  logged in to, MoleCP now asks – like when connecting a database tunnel. **Log in…** opens the
  login page in the browser, then the request continues; **Not Now** declines.
- **Query tab for MCP servers**: The selected database (e.g. `shop_dev`) now applies there too – before, the result was
  "No database selected". If the server's query tool knows a database argument, it gets the selection; otherwise
  MoleCP puts the database in front of the table names after FROM/JOIN (visible in the sent statement).
- **Dialog windows** (login, approvals, unlock) were one title bar too short on macOS – the text was
  cut off and scrolled. They now fit their content completely. The security key dialog
  with a wrapped SHA256 fingerprint no longer shows a scroll bar either: after the resize the window checks whether
  something is still missing and grows by exactly that.
- **AI assistants get new remote tools right away**: After a login or review, MoleCP tells the assistant that
  its tool list has changed – a running Claude session sees the tools after a few seconds. Before,
  tools confirmed after the session started never arrived there.
- **MCP → Data Catalog**: Remote MCP servers are now in the list too (badge **MCP**) – with their tables
  and **Update Now**. *find_data* still does not search them: assistants use these servers through their own
  tools. Servers behind a tunnel get a **Connect** button there; before, "Update Now" was just
  greyed out without a tunnel.
- **Connections tab**: Connections with an MCP module have the section **MCP login and tools** below the modules –
  login, fetch tools, review tools and write access, as under MCP → Remote Servers. Both places link
  to each other ("All MCP servers" / "Connection …").
- **Test environment**: A second test MCP server is reachable without SSH (`http://mcp.molecp.localhost:42180/mcp`,
  connection `dev-mcp-direct`). The containers no longer start automatically with Docker – `docker compose up -d` in
  `testenv/` starts them when needed.

### Build 2026-11-25 (not yet released)

- **MCP servers in the Data tab**: The MCP server modules of your connections now also appear in the server list of the
  Data tab (badge **MCP**). If the server has suitable tools, it works almost like a database: a tool for
  listing the tables fills the sidebar, a tool for describing a table fills the **Structure**, and a
  query tool delivers the **Data** pages (filter, sorting, paging, count) and the **Query** tab – still only
  SELECT. What exactly works depends on the server.
- **Tool browser**: New section **Tools** for MCP servers – every tool gets a form from its
  description (text, number, yes/no, choice, JSON), the answer appears as a table (exportable), JSON or text.
  Only tools you confirmed as **Read** run; the review and the login happen right there or as before
  in the MCP tab and also apply to AI assistants. Writing tools never run in the Data tab.
- **Test environment**: The test MCP server has two more tools (`customer_lookup`, `server_info`) and marks all
  of them as read-only; the test data now has neutral names (`shop_dev`, `finance_dev`, `webstats`). Set it up again once:
  `docker compose down -v && docker compose up -d --build` in `testenv/`.
- **MCP tab → Data Catalog**: For servers with many tables, the table slid over the header rows (login choice
  covered). Fixed, as well as for the rows below the glossary.
- **WHERE filter**: On Linux the autocompletion was behind the table – it now always appears above it.
- **Data tab after saving/importing connections**: The server list now updates right away (also when
  ticking/unticking "Connect") – before, it stayed empty until a restart.
- **Linux**: The menu bar window has a border and stands out from the background. Dialogs (e.g. "Unlock saved
  passwords?") fit their height to the content instead of showing a lot of empty space; the unlock question shows
  the MoleCP logo. Texts say "this computer" instead of "this Mac".
- **Test environment**: `testenv/setup.sh` now sets everything up in one step – containers recreated with the current
  passwords, databases refilled – and then checks every test login itself. The databases of the
  key servers no longer need a database login; only `dev-password1` tests the login. Cause of the wrong
  passwords: containers/databases came from an earlier setup with a different `.env`.

- **Data tab: automatic reload after "Connect"** – data, structure and schema overview, which only showed an error
  message because of the missing tunnel, reload by themselves after the login; "Reload" is no longer needed.
  For servers with several databases, the tunnel status of the further databases was wrong before.
- **Schema overview**: A click on a schema (MySQL database or PostgreSQL schema) in the sidebar shows
  all tables with engine, estimated rows, data and index size, collation, auto increment, created/updated and
  comment – sortable, searchable, a click opens the table. At the top are the default collation and all
  collations in use; mixed collations are marked (joins may need `COLLATE` then). The arrow only expands and
  collapses the schema.
- **Database login in the database module**: Login, own local port, SFTP user and mount point are now directly in the
  respective module under **Your settings** (only on this computer, not exported, applied immediately) – the tile
  shows the chosen login. The connection's "Personal settings" now only contain Connect and the SSH identity.
- **Collations in the Structure**: New column **Collation**; columns with a different collation than the table are
  marked orange. Above it a line with engine, table collation, rows, size, auto increment and times.

### Build 2026-11-24 (not yet released)

- **"Servers" becomes "Connections"** – a connection says *how* you get there (SSH host, jump host or direct
  address), its **modules** say *what* you do there: terminal, files, mount, database, port forward (optionally
  with an "Open" address for web interfaces) and MCP server. Every module is a button in Connect and in the menu bar.
  The list shows the modules as small icons, details on hover.
- **New connection with a wizard**: choose the type (server, jump host, database, SFTP account, MCP server or
  import), then name and login with **Test Login** and host key pinning, then modules, finally group, teams and
  whether it is for the team or only for you. Afterwards it is edited in the usual form.
- **Jump hosts show up in Connect**: with terminal and file browser – and with their own forwards if you like.
- **Team and Personal**: Connections and single modules can be marked as "personal" (e.g. your own
  forward on a team server). "Department" is now called **Group**, plus there are **team tags**.
- **Sharing with export/import**: Select connections, then **Personal**, **Team** or **Complete** – the
  file name is pre-filled (`connections_team_sales.yaml`). On import the app asks: **My file** (take it over
  directly) or **Someone else's file – review**: per connection you see what is new and what changes, what to
  watch out for (addresses that get opened, AI servers, jump hosts, missing host keys) and can adjust every block
  before the import. Passwords are never in a file.
- **Finer database settings**: Per database you choose whether it appears in the Data tab and whether AI assistants may use it
  automatically, only on request or not at all.
- **Favorites per module**: A favorite can contain a whole connection or only its tunnel or only its mount.
- **Remote MCP servers** (MCP tab → **Remote Servers**): MoleCP passes the tools of a team MCP server on to your
  AI assistant – also when the server is only reachable behind the jump host (tunnel on request) or
  needs an OAuth login ("Log in…" opens the browser). Only tools you reviewed once are offered;
  if the server changes a tool, it is blocked until it is reviewed again. Writing tools only if you allow it on this
  Mac – and then MoleCP asks before every single call.
- **Important when updating:** The app no longer reads a `servers.yaml` from disk. Import your team's
  connections file once in the Connections tab (an old `servers.yaml` is converted on import). Your
  personal settings (selection, favorites, logins) are kept.
- **Every module connects on its own**: If a connection has several forwards (e.g. a BI server with `admin` and `postgres`),
  each gets its own row with status, port, star and Connect/Disconnect – also in the menu bar with its own
  switch. Every tunnel logs in on its own (with a security key: one touch per module). The Data tab and
  AI assistants only connect the database they need.
- **User guide**: `MoleCP-User-Guide.pdf` (English, with screenshots) explains import, Connect, menu bar,
  connections and modules, sharing, the Data tab and MCP – included with every version.
- **Ports neatly aligned**: In Connect the port fields of all modules (database, forward, MCP) are aligned in
  one column, even if a row has no copy menu.
- **Favorite star on the right row**: tunnel row, mount row or module row – whatever the row
  connects.
- **SFTP on another host** stays part of its server: the mount module optionally has its own host
  ("another host" with port, jump host, user, login, host key). In Connect the mount appears under the server as usual.
  Connections that only have files/mount (SFTP account) are a single row.
- **New app icon**: The mole is bigger and stands on an almost white background – easier to recognize in the Dock and
  the taskbar. The previous logo with lettering is under **Settings → General → Version** (hover over it with the
  mouse to enlarge it).
- **Linux: own tray icon** instead of the generic server symbol – the mole's head, with a green dot for active
  connections and an orange dot when the security key should be touched.
- **Several databases per server**: If a server has several MySQL/PostgreSQL forwards (e.g. MySQL and PostgreSQL
  or two MySQL instances), each database appears on its own – in the Data tab as "server · postgres", for
  AI assistants (MCP) as `server/postgres`. Each has its own database login and its own data catalog.
  The first database of a server is still named like the server; existing logins and catalogs stay valid.
- **Database login always configurable in the Servers tab**: Under **Personal settings** there is one row per database,
  "MySQL login" / "PostgreSQL login" – even if access for AI assistants is off (the Data tab uses the
  logins as well). After a change the table list is read again.
- **New settings tab "Databases"**: all database logins with user, change password, delete and which
  databases use them; plus the paths to `mysql`/`psql` (formerly under MCP).
- **"Access denied" explains itself**: The Data tab, the table list and AI assistants now say which login was used
  to connect (e.g. "SSH user without password (auth_socket)") and where you change it.
- **Settings from every tab**: The gear is now at the top right of the window (Connect, Data, Servers, MCP),
  shortcut **⌘,**.
- **Linux: panel by left click on the tray icon**: As on the Mac, a left click now opens the panel with search,
  favorites and switches instead of the plain menu; a click next to it or on the icon again closes it. The
  right click still shows the previous menu. On Wayland the desktop decides where the panel appears.
- **Linux (AppImage): ssh, terminal and database clients start without the AppImage's libraries**: Before,
  errors like `/bin/fish: …libpcre2-8.so.0: no version information available` appeared instead of the actual
  message, and connections via a jump host could fail.
- **Data catalog after Connect**: A database password entered in the Servers tab applies right away to the running
  session – the catalog is updated on the next Connect. If an update fails, the Data tab shows the
  error instead of an endless "Reading tables…".
- **Servers tab: "Connect all"** at the top of the list ticks all servers for the Connect tab and the menu bar (or
  unticks them), with the display "n of m in Connect".
- **Test environment**: `testenv/setup.sh` writes the key paths as `~/…`, so that `dev-servers.yaml` also works
  on the Linux computer via the sync folder.
- **Password dialog no longer comes three times after "Cancel"**: Before, ssh sent an empty
  password after cancelling and asked again up to three times (each attempt is a failed login on the server). Now
  "Cancel" in the password or one-time code dialog aborts the login right away ("Login cancelled").
- **Test environment**: `dev-password1` now has three databases – MySQL and PostgreSQL with password login plus a
  second MySQL instance that is only reachable over the socket with `auth_socket` (SSH user = database user,
  no login needed). After the update: `testenv/setup.sh` and `docker compose up -d --build` in `testenv/`.

### Build 2026-11-23 (not yet released)

- **Several SSH identities** (Settings → SSH → Identities): Each identity has a name, an optional
  user and either a key or a password. One of them is the **default** for all servers without their own
  login in the `servers.yaml`. For single servers you choose a different one in the Servers tab under **Personal settings →
  SSH identity** – that applies only to you. Next to each identity it says how many servers use it; hovering
  or clicking shows the servers. Your previous values (User, IdentityFile) are the default identity.
- **SSH user is optional**: Without a user the app writes no `User` line – ssh takes your local
  user name (or your own `~/.ssh/config`).
- **"Settings"** in the menu bar panel and the tray menu is now written without "…".
- **Linux:**
  - The app sometimes crashed at launch ("Cannot start a runtime from within a runtime"). Result: the tray menu
    only showed "Open Window / Settings / Version / Quit" without servers, and "Reading tables…" in the Data tab hung forever.
    Fixed.
  - A left click on the tray icon now opens the menu (like the panel on macOS), no longer just the window.
  - The unlock question for saved passwords appeared twice – now one question.
  - Error messages of the MariaDB client no longer start with "WARNING: option --ssl-verify-server-cert is
    disabled …" – the actual message (e.g. "Access denied …") is shown directly.
  - New setup script `testenv/setup-linux.sh`: shows missing packages (OpenSSH, libfido2, sshfs, database clients,
    Docker, …), installs them only after asking, sets up Docker and checks Secret Service, tray and YubiKey.
  - `testenv/setup.sh --credentials` shows all test logins of the Docker test environment (SSH, database, MCP).

### Build 2026-11-21 (not yet released)

- **MoleCP is now also available for Linux** (`.deb`, AppImage) – with (almost) the same features as on the Mac.
  Instead of the menu bar panel there is a tray menu; passwords, passphrases and PIN are kept in the Secret Service
  (GNOME Keyring, KWallet, KeePassXC). What needs to be installed for it is shown in Settings → Requirements.
- **New logo.**
- **Logs are now in `~/.ssh/molecp/log/`** (`tunnel-<server>.log`, `session-…`, `mount-…`, `browse-…`, …).
  Only the config, control sockets and terminal scripts stay in the folder `~/.ssh/molecp/`. Existing logs are moved
  there once at launch.
- **Settings easier to find**: The settings icon is now a gear (before, it looked like a sun). In the menu bar
  panel, **MCP** is at the top next to Connect/Data/Servers; at the bottom stay **Settings**,
  **Diagnostics** and **Quit**, each with an icon. "Open Window" is gone – the buttons at the top open the window.
- macOS now also shows the app in system displays (e.g. Control Center "… is using") as **MoleCP** instead of
  "Molecp".

**Transfer files without FUSE: a file browser for every server, uploading by drag & drop from the Finder, copying
between two servers. New tab "Data" for viewing and filtering tables like in HeidiSQL. Plus tabs like in the settings.**

- **New tab "Data" (⌘2) – view databases like in HeidiSQL**: For servers with a MySQL or PostgreSQL forward.
  On the left the server and all databases/tables (search also by column names), on the right:
  - **Data**: the first 100 rows of the table (limit adjustable, remembered), page forward/back, "⇤" jumps
    to the first page. **Sorting**: a click on a column header sorts ascending, another click descending, a third
    click removes the sorting. Button **"Sorting (n)"** (like in HeidiSQL): choose columns, ascending/descending,
    remove, "Add Column", "Reset Sorting". Button **"Columns (visible/all)"**: tick/untick columns, search,
    "Show All" / "Hide All"; one row per column, long ENUM/SET types shortened as `enum(7)` (tooltip: all values). **⇧-click** adds more columns (a number in the column header shows the
    order); right click on the header: ascending/descending, "Then by …", "Clear Sort". At the bottom it says
    "Sorted: …" with ✕. The button ↺ resets filter, sorting and page. **"Open in Query"** takes the
    displayed data as a query into a new Query tab: visible columns, filter, sorting, limit and page,
    the database is already selected. Right click on selected rows → "Open n Rows in Query" (via the
    primary key). Filter like in HeidiSQL as a WHERE condition, e.g. `id IN (10, 20, 33, 45)` or
    `created_at > '2026-11-01'` (subqueries too). Right click on a value: "Filter: column = value" (with several
    selected rows `IN (…)`), copy value/rows; ⌘C copies the selected rows. "Count" counts all matches,
    at the bottom is the executed SQL for copying.
  - **Structure**: columns with type, null, default, extra, comment and key (PRI/UNI/MUL), all keys/indexes
    (multi-column ones too) and foreign keys.
  - **Query**: your own SELECT queries, e.g. with JOIN and GROUP BY. Several query tabs that you can rename
    (double click or right click: rename, duplicate, close). They are saved per server and are back the
    next time. You separate several queries in one tab with `;`. ⌘↩ runs the query under the cursor,
    or the selection. Database selectable, limit as in Data. **Only SELECT** is allowed (also `WITH … SELECT`):
    the app rejects everything else beforehand, e.g. `UPDATE`, `SHOW`, `SELECT … INTO` or a second statement.
    "New Query" above a table opens `SELECT * FROM` that table in a new tab.
    **Variables (MySQL)**: `SET @PRODUCT = 'ABC';` above the query – the app inserts the values into the
    query before sending it (also `COLLATE …`, several variables in one SET, variables in later SETs). Only the
    one finished query is sent, and only then comes the SELECT-only check – nothing is replaced after it. At the bottom it says
    "n variables" (tooltip: the values) and the sent SQL. The app rejects a variable that is not set instead of
    silently using NULL. `WITH …` queries (also `WITH RECURSIVE`) work.
  - **Colors**: values in the grid colored by data type (numbers, text, date, JSON, enum, binary, boolean; NULL grey).
    For tables the column type applies; for your own queries it is estimated from the values. The query editor, the
    executed SQL at the bottom and the Structure view (types, defaults, keys) are colored too.
  - **Autocompletion** in the query editor and in the WHERE filter: while you type, the app suggests tables and
    columns from the data catalog:
    - after `FROM`/`JOIN` tables first, otherwise first the columns of the query's tables; in the filter those of the
      displayed table
    - after `alias.` or `table.` their columns, after `database.` its tables
    - Usage: ↑/↓ select, Return or Tab insert, Esc closes the list; Esc without a list shows all suggestions
    For this the filter is a colored SQL field. Return applies it; pasted line breaks become spaces.
  - **PostgreSQL: values with line breaks** (e.g. XML in tables of a reporting server) stay in their row – before,
    such a record fell apart into many rows full of NULL. NULL and the text 'NULL' can now be told apart
    in PostgreSQL.
  - **Server picker with status and database kind**: In front of each server a dot shows the tunnel (green = connected,
    orange = connecting, red = failed, grey ring = not connected), followed by an abbreviation of the database:
    "MY" = MySQL, "PG" = PostgreSQL, "SQL" = not recognized. The kind comes from the forward in the servers.yaml (name
    or socket/port) – the same information the app uses to choose the matching client.
  - **Several Data windows**: The window icon next to the server picker (or right click on a table →
    "Open in New Window") opens another Data window. Each window has its own server, its own table, its own
    filter and its own results, also several windows for the same server or the same table, to compare data
    side by side. The window title shows server and table. Query tabs and hidden columns
    are the same in all windows of a server.
  - **Index icons in the column headers** (Data), colors like in HeidiSQL: gold = primary key, red = unique,
    green = index (paler: only a later column of a multi-column index), blue = FULLTEXT, purple = SPATIAL,
    chain link = foreign key. The same colors in the Structure view. The tooltip names
    the index name and position ("Index idx_shop_created (column 2 of 2)").
  - **Search columns in Structure**: a search field above the column list (name, type or comment). Keys and
    foreign keys are narrowed down to the columns found.
  - **Highlight index columns in Structure**: Hovering over a key/index or foreign key highlights its columns
    at the top of the table; a small number shows the order in the index. A click pins the highlight (and
    scrolls to the first column), a second click removes it.
  - **Help for SQL functions**: When the cursor is in a function call like `MAX(…)`, `DATE_FORMAT(…)` or
    `COALESCE(…)`, a line below the editor or filter shows the signature (current parameter highlighted), a
    short description and an example. About 100 common MySQL and PostgreSQL functions are included (aggregates,
    text, numbers, date, JSON, window functions), each for the matching database. The autocompletion
    suggests them with their signature.
  - **Filter history**: A click on "🕘 WHERE" to the left of the filter shows the last 10 filters of this table that ran
    without errors – choosing one applies it again; "Clear History" empties the list.
  - **Bug fixed**: After a quick filter (e.g. on a BLOB/UUID column) the filter row could look
    empty – the text had slid up out of view in the single-line field.
  - **Copy a single cell**: A click selects the cell (white border), **⌘C copies only this value**; ← / →
    move to another cell in the row. With several selected rows ⌘C copies the rows.
  - **Binary columns readable**: `binary(16)` (e.g. `sso_uuid_user_id`) appears as a UUID
    (`d9eadf25-6e1f-450a-90dc-d04d4f5da14b`), other BLOB/BINARY values as `0x…` – before, garbled characters. For this the app reads
    them with `HEX(…)`. Quick filter, sorting and SQL export work with it (`= 0xd9ea…`). In your own
    queries: `HEX(column)` or `BIN_TO_UUID(column)`.
  - **Value in its own window**: A double click on a value (or right click → "Show Value…") opens it in a
    window with the whole text, character/byte/line count, line wrap on/off and "Copy":
    - **JSON** is formatted and shown in color; the order of keys and the contents stay unchanged.
    - **XML** is formatted too.
    - **Hex** shows the bytes; for binary columns that is the first view.
    "Original" shows the unchanged value at any time.
  - **F9** applies the filter (Data) or runs the query (Query), like in HeidiSQL. On Mac keyboards possibly
    with fn.
  - **Export**: "Export…" at the bottom of Data and Query, or right click → "Export n Rows…" for selected rows.
    - **Formats**: CSV/TSV (separator, header row, everything in quotes, NULL as empty/`NULL`/`\N`, UTF-8 BOM,
      Windows line endings, "Excel preset" for German Excel), JSON (numbers and JSON columns keep their type),
      SQL INSERT (table name, rows per INSERT), Markdown table.
    - **Rows**: selected, displayed or all – "all" reads the table with filter and sorting, or the query,
      once more without a limit (up to 1 million rows).
    - **Columns**: only the visible ones or all.
    - Preview; save as a file or to the clipboard. The settings are remembered.
  - **Hide columns**: Right click on a column header (tick/untick columns, "Show All Columns") or on a
    value ("Hide Column"). Remembered per table or query tab; "Show All" at the bottom.
  - **Table list always up to date**: It is read again on **every** tunnel connect, even without MCP. Before,
    at most once a day, so deleted tables were still in the list. If you click a table that no longer
    exists, the app reads the list again as well.
  - **Tunnel not connected? The app asks**: If you click a table, open Structure or run a
    query while the tunnel is not connected, the app asks "Connect to …?". With "Connect" you log in
    as usual; table, structure or query are loaded automatically afterwards.
  - **Server picker always opens downwards**: Before, for a server further down the list slid upwards
    and the first entries were cut off.
  Read-only (like the MCP access): every query runs in a read-only transaction; write commands or a
  second statement in the filter are rejected. The tunnel must be connected ("Connect" button in the tab or the question above). Needs the
  MySQL or PostgreSQL client (Settings → Requirements).

- **File browser for every server – transfer files, also without FUSE**: The arrow icon in the server row
  (Connect tab, menu bar, or right click → "Browse Files…") opens the server's files in a window of its own
  – over the normal SSH login, in the home folder. Works for **every** server.
  **SFTP servers** have a second arrow icon in their SFTP row: it opens the SFTP endpoint from the servers.yaml
  (own host/user, starts in the configured folder) – both ways also work at the same time, each in its own
  window ("server" or "server – SFTP"). The icon is green while its browser is connected.
  Dragging files and folders in from the Finder uploads them, "Download…" (or a double click on a file → Downloads)
  downloads. Also: type a path (also `~`), new folder, rename,
  delete (with confirmation and the number of files), show/hide hidden files. Transfers show progress
  and speed and can be cancelled; if a file already exists, the app asks (Replace / Skip /
  Replace All). Needs no macFUSE/FUSE-T – only the Homebrew OpenSSH.
- **Copy between two servers**: Open two browser windows and drag files
  or folders from one into the other – dropped on a folder, they land in that folder. Or via
  right click → "Copy to" → target server. For this the app briefly downloads into a temporary folder on your Mac
  and uploads right away again (progress in two steps, cancellable); afterwards the temporary folder is deleted.
- **Login only as long as needed**: The file browser's SSH connection ends as soon as you close its window.
  It only stays open if a terminal (or a mount) uses it. The terminal icon is now only green when
  a terminal is really running – a login only for the file browser or a mount no longer looks like a
  terminal.
- **Tabs like in the settings**: Connect, Data, Servers and MCP are now icons at the top of the
  window bar. Shortcuts: Connect ⌘1, Data **⌘2**, Servers **⌘3** (formerly ⌘2), MCP **⌘4** (formerly ⌘3).
- **Data tab with its own icon** (stacked layers) – stands out from "Servers".
- **Faster, clearer tooltips** throughout the app: they appear after a good third of a second instead of after
  1–2 seconds and disappear on click. Colored in the Data tab: values show JSON formatted (XML as well), column headers
  the type, ENUM values, keys in their colors and the sorting help, the Columns list the full type. In Structure
  the column name shows everything about the column (type with ENUM values, null, default, extra, comment, keys); ENUM types and
  truncated texts (also after making a column narrower) get a tooltip. Short values that are fully
  visible get none.
- **Menu bar → window with one click**: At the top of the menu bar panel, "Connect", "Data" and "Servers" open the
  main window directly on that tab. "Close terminals" now only closes real terminals.
- **MCP (Claude, Cursor) now only uses your Connect servers**: `list_servers` and the data search only show servers
  you ticked for "Connect" in the Servers tab (plus currently connected ones). Before, Claude could suggest a server
  and want to connect it that you had not selected at all – e.g. because it had been connected once before.
  If you name another server explicitly, that still works: Claude gets the note that it is not selected for
  Connect and you may have no access, and the approval dialog says the same.
- **Security, read-only check (Data tab, MCP)**: A quote or semicolon directly followed by a
  combining character (e.g. U+0301) could hide a second statement from the check. The database still
  rejected such write attempts (read-only transaction), but the second layer of protection did not work.
  Fixed.
- **FUSE-T installation with current Homebrew**: Since Homebrew 6 the command from Settings →
  Requirements aborted with "Refusing to load cask … from untrusted tap". The copied command now first trusts the
  two FUSE-T packages (`brew trust`, only these two, not the whole tap) and then installs them.
- **MCP**: Claude reported large query results (over 64 KB) as "app is not running" – now they arrive in full.

### Build 2026-11-17

**More security: saved passwords now only go to ssh that the app started itself. Plus warnings about
outdated host keys and an unmount that no longer hangs.**

- **Saved passwords, passphrases and the PIN** are now only handed out by the app to ssh connections it started
  itself (tunnel, terminal, mount, upload, Test Login). Before, any program on your Mac could ask for them
  and got saved values without a prompt. If an ssh connection asks that does not come from this app session
  (e.g. a mount from before a restart of the app), a dialog appears – saved values are then not
  used. In addition, the app is now signed with "Hardened Runtime": other programs can no longer hook into
  the app to get at the keychain item that way.
- **One-time codes (OTP / 2FA)**: If a server asks for a verification code ("Verification code", "OTP", "Token"
  …), the app shows a field of its own, "One-time code" – without "Remember in Keychain"; nothing is saved or
  sent automatically. YubiKey PIN, passphrase and server password work as before.
- **Warning about a different host key in `known_hosts`**: If a host key is pinned for a server, but
  `~/.ssh/known_hosts` contains a different one (e.g. confirmed earlier without a check), ssh trusts the old key
  without asking – the check does not apply then. The app now shows this in the Connect tab and the Servers tab; with
  "Remove from known_hosts" the next connection asks again and the pinned key decides.
- **Unmount no longer hangs**: If a mount's connection was dead, "Unmount" stayed at
  "Unmounting…" forever. Now the app ends sshfs after 10 seconds and removes the mount by force. If only a file
  on the mount is still open ("Resource busy"), a message appears as before – then nothing is forced.

### Build 2026-11-12

**Bug fix: the app could quit without a message; afterwards local ports stayed in use.**

- The app sometimes quit abruptly (without a crash report) when it wanted to answer a program that
  was no longer running – e.g. a cancelled AI query (MCP) or a finished login prompt of ssh.
  That no longer happens.
- **Leftover tunnels are closed at launch:** If the app did not quit normally (crash,
  "Force Quit"), its tunnels kept running and held the local ports (e.g. 48201 for the admin interface of a BI server) –
  a new connection attempt reported "Local port … is already in use". On the next launch the app now ends these
  tunnels itself; then simply connect again. The server's log says
  "tunnel left over from an app run that did not quit normally".

### Build 2026-11-11

**Import is saved right away, bug fixes around MCP: passwords of database logins and the approval dialog.**

- **Importing a new servers.yaml without an extra "Save":** After "Merge" or "Replace" the result is saved
  directly – the servers can be selected for Connect right away. Only if entries have problems (duplicate
  names, unknown jump host) does it stay unsaved, with a note. Your own unsaved changes are saved
  along with it (the import dialog says so then).
- Error messages in the Servers tab (e.g. "Import failed", "Could not save servers") are now shown – before,
  they only appeared when the Connect tab was open.

- **MCP queries with a database login:** If the saved passwords were locked (lock after 5 minutes) and
  Touch ID / the Mac password was cancelled, the app wrongly reported "no password saved" – with the
  old location (MCP → Data Catalog). Now it says that the values are locked or that keychain access was
  denied. The hint about the login points to the new location: **Servers → Server → Personal settings → Database login**.
- A database login without a password ("empty = no password") now also works for queries.
- If access to the keychain was denied once, the app asks again the next time, instead of treating all saved
  values as "not present" until a restart – and then no longer overwrites the item
  with a single new value. (This bug could delete saved values, e.g. the password of a
  database login – if "Database login – …" is missing under Settings → Keychain, enter the password once
  again.)
- **Approval dialog for MCP connections** ("Allow database connection?") now also appears over full-screen apps
  (e.g. Claude or Terminal in full screen) – before, it waited invisibly on the desktop. Escape no longer
  declines (in Claude Code, Escape cancels – the dialog was declined that way before you saw it); only clicking does.
  If a server was declined within the last minute, the answer to the AI now says explicitly that this is why
  no dialog came.

### Build 2026-11-06

**The Servers tab is now the central place for your servers – the SSH export is optional.**

- **Own selection for the Connect tab:** In the Servers tab every server (and every department) has a checkbox
  "Connect". It determines which servers appear in the Connect tab and in the menu bar. After the update
  the same selection is set as before in the "SSH Config" tab – so nothing changes until you change it.
- **SSH export is a sub-item of Servers** ("Servers | SSH Export"): It is only needed if you want to use `ssh <name>`
  in your own terminal, in the IDE or in a database tool – the app itself does not need it. It has
  its own selection; "Use Connect Servers" takes over the Connect selection with one click.
- **Personal settings per server** are at the top of the server form: "Show in Connect" and – with
  MCP enabled – the **database login** (formerly under MCP → Data Catalog). They apply only to you on this
  Mac, are applied immediately (without Save) and never end up in the `servers.yaml` or the export. The Data Catalog
  now only shows the login, with "Change in Servers Tab…".
- Shortcuts: Connect ⌘1, Servers ⌘2, MCP ⌘3.
- The Servers tab keeps the selected server when switching tabs; renamed servers keep their database login.

### Build 2026-11-05

**Mount external SFTP servers – also with a password, an own user or an own key – plus Test Login, upload and
pinned host keys.**

- **Own user and key per server** (Servers tab → "Login"): Left empty, everything stays as before (user and
  IdentityFile from the settings). Also applies to jump hosts.
- **Login with a password** ("Login with: password"): The app asks for the password on the first connect and can save it in
  the Keychain – like the passphrase. A saved password is sent automatically at most once per
  login; if the server rejects it, it is removed from the Keychain and asked for again (so that external
  servers do not lock the account because of repeated failed attempts). Passphrases of other keys are also saved per key
  in the Keychain.
- **More flexible SFTP settings**: SFTP host empty = the server itself (same host, port and jump host) – ideal
  for pure SFTP servers. An own SFTP host can now also run via a jump host. The SFTP access takes user, key and
  login type from the server or gets its own.
- Servers with a password or a normal key **no longer wait for the YubiKey** and stay connected when you
  pull it.
- **Pin the host key** (Servers tab → "Host key", in `servers.yaml` `hostkey:`): fingerprint (`SHA256:…`) or
  public key of the server. If the key matches, the question "Unknown host key – Accept?" is skipped; if it does not match,
  the app refuses the connection with a clear warning. Protects against blindly confirmed wrong servers.
- **"Test Login"** in the Servers tab: logs in once with the values in the form (unsaved ones too) – via ssh
  and, if present, via SFTP into the remote path – and shows what works and what does not. You take over the
  host key seen along the way with "Pin".
- **Upload without mounting**: Drag files or folders onto the SFTP row in the Connect tab or use the upload button
  next to it; in the menu bar panel via right click on the server → "Upload Files…". Lands in the remote path.
- **Clear what you press the YubiKey for**: Behind a jump host a login needs two touches. The
  touch window and the PIN dialog now say what for: "1/2 Jump host JumpProxy – then db1",
  then "2/2 db1". While a touch is due, the menu bar shows a hand instead of the normal
  icon, and the window and the menu bar panel show a notice "Touch your security key" at the top. The connection's
  status also names the step (e.g. "1/2 Jump host …: Key accepted"). If the jump host is already connected,
  step 1 is skipped.
- **New settings tab "Keychain"**: everything the app remembers in one place – automatic filling,
  lock after x minutes (with countdown), what is unlocked right now, the saved entries (passwords,
  passphrases, PIN – only the names, never the values) with the servers they belong to, and the pinned
  host keys. Single entries can be deleted, e.g. after a password change.
- **PostgreSQL for AI assistants (MCP)**: Besides MySQL, Claude can now also read PostgreSQL databases (e.g.
  the database of a reporting server), including the data catalog. Needs `brew install libpq` (Settings → Requirements).
- **Database login per server** (MCP tab → Data Catalog → server → "… login"): The default stays your SSH user
  without a password (auth_socket). With "New Login…" you create user, password (Keychain) and default database –
  and choose the same login via the dropdown for other servers too. Applies only on your Mac. The queries now run
  in the app itself; the password never leaves it.
- **Copy connection details**: Next to every database port in the Connect tab (and via right click in the
  menu bar panel) you copy the `mysql`/`psql` command or the JDBC URL for DBeaver, DataGrip, TablePlus –
  without a password.
- **Search field in the menu bar panel**: Type server names; Enter connects (or disconnects) the first match.
- **Notification for a dropped tunnel**: If a connected tunnel drops, macOS reports it – a click connects
  again. Logins without a YubiKey (password, normal key) reconnect by themselves; with a YubiKey every reconnect needs
  a touch and therefore only starts on your click. Can be turned off under Settings → SSH → "Dropped tunnel".
- **Fewer YubiKey touches for mounts**: An SFTP mount uses the same logged-in connection as the
  Terminal button. Terminal and mount of the same server now need only one login, and sshfs reconnects
  over the existing connection without asking for PIN and touch again.
- **Tunnel logs are kept**: They are also written to a file – after a restart of the app the
  last attempt can still be seen via the magnifier.
- **"Copy Diagnostics"** (Settings → General, "Diagnostics" in the menu bar panel): copies versions, setup
  (FUSE-T/macFUSE, ssh agents, YubiKey), settings, connection status and the latest logs as text for a chat or ticket –
  with host and user names, never with passwords or PINs.
- Settings: If a tool is missing (sshfs, mysql, psql), the note and "Copy Install Command" are now in a
  row of their own below the field instead of narrowly wrapped next to it. Error messages of PostgreSQL no longer start
  with the warning `password file "/dev/null" is not a plain file`.
- **Security:** A crafted `servers.yaml` can no longer run commands on your Mac. Values with
  line breaks could have written their own lines into the SSH config (e.g. `ProxyCommand`). Names with
  shell characters used to end up unquoted in the terminal script. Such files are now rejected with a message;
  server names may only contain letters, digits, `.`, `_` and `-` (not `-` at the start).
  Files with a line break in their name are not uploaded.
- **Security (MCP):** The read-only check for SQL could be bypassed in PostgreSQL with a backslash before a
  quote (`E'\''`). Such queries are now rejected; Claude doubles the
  quote instead (`'it''s'`).
- **Remaining PIN attempts of the YubiKey** (Settings → SSH → Security key): e.g. "8 of 8", with a warning if
  failed attempts happened since the last correct PIN.

**Claude now finds the right server by itself** – you no longer have to name it in the question.

- **Pull the YubiKey = disconnect everything** (Settings → SSH → Security key, on by default): If you pull the security
  key, the app ends all connections – tunnels, SFTP mounts, terminal sessions including the shared
  ssh connections behind them (ControlMaster, also those of the jump hosts) – and locks passphrase/PIN again, so that the
  next login needs Touch ID / the Mac password again. Logins that are running or waiting for the key
  are cancelled. Both can be turned off separately; locking requires "Lock passphrase/PIN after … min".
  Only applies if the IdentityFile is a security key (`id_ed25519_sk`).

- **New tab "MCP" (⌘4, "MCP…" in the menu bar panel)** – only visible if access for AI assistants is allowed under
  Settings → MCP. It shows what Claude & co. know about your databases, in two parts:
  - **Data Catalog (automatic, per person)**: As soon as a tunnel is up, the app remembers which databases,
    tables and columns exist on the server – only names, types, comments and estimated row counts, no
    contents, with your MySQL access, at most once a day. In the tab you see per server what was collected
    (filter tables, view columns), can read it again while the tunnel is connected ("Update Now") or delete it.
    With the new tool `find_data` Claude looks here for where the data is, without opening tunnels. If
    tables move to another server, the catalog notices on the next connect. Servers without MySQL access are not
    suggested by Claude. If MCP is switched off, nothing is collected.
  - **Glossary**: Business terms for Claude – what a term means, what others call it and (optionally) which
    table is the right one. You choose tables by searching your data catalog instead of typing them; the app finds the
    servers for them by itself. Column notes and an example query are optional and collapsed. From the Data
    Catalog you create a term for a table directly with "Add to Glossary…". Schema lists per product are
    no longer needed: if Claude finds a term (e.g. "Premium"), it automatically also searches for the
    abbreviation (`plus`). The glossary is a `glossary.yaml`; via "Change… → Use Existing File…" it can live in a
    shared folder or Git repo – the app takes over changes from others automatically. A first version
    (product abbreviations, schema names) is included.
- **Instructions for AI assistants** in the glossary: Each term has the field "Instructions for AI assistants" – Claude
  follows it like a prompt as soon as the term comes up (e.g. "only count rows with action = conversion"). With
  "Apply to every question" it becomes a **team rule** that comes along with every answer of the MCP server, e.g.
  "Always use LIMIT 100 when querying data". Terms with instructions are marked with ✨ in the list.
- **Servers only when explicitly asked for**: In the Servers tab there is "AI assistants (MCP): only when asked for this
  server". Claude does not search such servers on its own, only when you name them. Meant for
  servers with confidential data.
- New tool `describe_table`: shows Claude the columns of a table from the catalog, also without a tunnel.
- Settings: The labels on the left are now level with the first line instead of centered next to multi-line
  entries.

## Alpha

### Build 2026-11-03

Biggest change: **AI assistants (Claude Code, Claude Desktop, Cursor) can query databases through the app** – read-only and
only after your approval. Also new settings with tabs and an overview of what needs to be installed.

- **Claude Code / Cursor can query databases (MCP, read-only)**: The app comes with a built-in MCP server.
  With it, Claude Code or Cursor can list the servers with a MySQL tunnel and run read-only queries (SELECT, SHOW, DESCRIBE,
  EXPLAIN – always in a read-only transaction). If the tunnel is not up, the app asks with a dialog whether Claude may
  open it ("Connect" / "Don't Allow"), then PIN and touch as usual. Without your approval Claude never opens
  a connection. Set up and switch off under **Settings → MCP** (the command to copy is
  there). Needs the MySQL client: `brew install mysql-client`.
- **Settings tidied up**: Instead of a long list there are now the tabs General, SSH, SFTP, MCP and
  Requirements.
- **New tab "Requirements"**: shows what needs to be installed for which feature (Homebrew, OpenSSH, sshfs +
  FUSE-T, MySQL client, Claude Code, MCP entry) – with a check mark or warning and a button that copies the matching
  install command for pasting into the terminal. If something is missing for a feature in use, the tab shows a
  warning icon. The warnings under SFTP and MCP now have the copy button too.
- **MCP for Cursor too**: Under Settings → MCP or Requirements, "Add to Cursor" sets up the MCP server in Cursor with one
  click (Cursor asks for confirmation).
- **MCP in the Claude chat too (Claude Desktop)**: "Add to Claude Desktop" adds the MCP server to the configuration of the
  Claude app (existing entries stay, a backup copy is made first). If Claude is running, the app waits
  until Claude has quit (⌘Q) and only then adds it – otherwise Claude would overwrite the file again while
  running. Then open Claude again – the database tools are then available in the normal chat too.
- After `brew install openssh` the app no longer needs to be restarted.
- **No more reconnecting without a plugged-in YubiKey**: If no security key is plugged in (e.g. pulled together with the
  dock that the LAN is also attached to), tunnels, SFTP mounts and terminal logins wait with "Waiting for
  security key – plug it in" instead of failing right away. As soon as the key is back in, they connect by themselves
  (one after another). Cancel with the switch or "Cancel". Only applies if a security key
  (`id_ed25519_sk`) is set in the settings.
- **No more endless spinner without VPN**: If a server is not reachable (e.g. VPN not connected yet), the
  connection setup (terminal, tunnel, SFTP) aborts after 10 s with "server not reachable. Are you connected to the
  VPN?" instead of waiting for over a minute. Then simply click again.
- If the app detects a network change while connecting, it restarts the terminal login; the terminal
  opens as soon as the login is done.
- **Open terminal connections in the menu bar panel under "Active"** (green dot, green terminal icon);
  the menu bar icon is then "connected" as well. While the login is running, a spinner turns there.

### Build 2026-10-20

- **App no longer freezes on LAN ↔ WLAN with mounted SFTP servers** (follow-up fix): Despite the fix of 10/19 the mount check
  still touched the mount folder indirectly (while building the path) and hung
  there until the connection was back – including the PIN prompt that sshfs needs to reconnect.
  The check now only works with the path as text and runs in the background; the app stays usable.
- **SFTP mounts are reconnected in a controlled way after a network change**: Instead of sshfs noticing only after up to
  ~45 s by itself that the connection is dead and then unexpectedly asking for the PIN (sometimes several times), the
  app ends the old mounts right away and mounts them again **one after another** – PIN from the keychain, touch the key
  once per mount. Setting: Settings → Network ("Reconnect tunnels and SFTP mounts …").
  Finder windows on the mounts close in the process.
- Prompts of connections that no longer exist now disappear by themselves instead of staying open.

### Build 2026-10-19

- **App no longer hangs on LAN ↔ WLAN with mounted SFTP servers**: The app checked the mount state in a way
  that made it get stuck on a mount with a dead connection – so sshfs could not reconnect either (it
  needed the PIN from the hanging app); only a restart helped. Now only the mount table is read.
- If the app is not running (quit) while mounted SFTP servers reconnect, **one prompt after the
  other** comes instead of many windows at the same time, and **without keychain password prompts**. When the app is
  started, it takes over the waiting prompts (saved PIN, one keychain access).

### Build 2026-10-16

- **Version number** at the bottom of the menu bar panel; the clickable entries ("Open Window", "Settings…", "Quit")
  are highlighted in color. "Open Window" and "Settings…" close the panel.
- The settings have a **"Close"** button at the bottom with the note that changes are saved automatically
  (the red close button still works the same way).

- After a connection drop, a **correct PIN is no longer wrongly deleted**: An error of the
  security key (touch timeout, key still busy, blocked until re-plugged) no longer counts as a wrong PIN.
  If the key rejects a PIN that already worked before, it stays in the keychain; the app asks again and
  recommends re-plugging the key.
- If the shared connection to the jump host is broken (e.g. jump host restarted), it is ended after a
  failed tunnel – the next attempt connects fresh.

### Build 2026-10-15

- The tab "Generate" is now called **"SSH Config"** (⌘2).
- The **first import** of a `servers.yaml` is saved automatically – the other tabs are filled right away.
- A **cancelled PIN/passphrase dialog** is shown as "Login cancelled" instead of as a wrong PIN; the
  saved PIN is kept.
- **Autostart** (Settings → Start → "Open at login", default: on): the app starts when you log in.
- When the window is closed, the app only runs in the menu bar – **without a Dock icon**; it appears again
  as soon as a window is opened.
- With the menu bar icon **the app starts without a window** (also at autostart). Open the window via "Open Window" in the panel
  or by starting the app again; at the first start (no servers yet) it opens automatically.
  Configurable under Settings → Start → "Show window at launch".
- **Menu bar icon** – now active by default (Settings → Menu bar) – with a compact panel: connect/disconnect favorites
  with one click on a switch ("n/m"), active servers always visible, other servers expandable by department (switch for
  the tunnel, buttons for terminal and mount) – also with the window closed (the app keeps running then).
  While connections are being set up, the icon shows the progress (e.g. "3/7"). Active servers show their
  local ports (right-aligned, also before connecting); departments expand on hover (a click pins them)
  and show "connected/total". SFTP servers are mounted via their switch; instead of the port the
  mount folder is shown (a click opens it in the Finder).
- "Settings…" in the menu bar now brings the settings window to the front.
- The window **"Touch your security key"** has a **Cancel** button (also Esc): it cancels the login, the key
  stops waiting – even if something hangs.

### Build 2026-10-13

The app is now called **MoleCP** and has turned from a config generator into a connection tool.

#### Connecting
- **Connect tab:** start/stop port forwards (tunnels) per server, status, progress and log per server.
- **Several port forwards per server** (e.g. admin interface + PostgreSQL for a BI server), local port changeable per forward.
- **Terminal button:** The app logs in and opens the terminal already logged in; further terminals open
  right away. Terminal app selectable (Terminal, iTerm, …).
- **Favorite groups:** own groups with "n/m connected" and "Connect all" (incl. SFTP mounts).
- **SFTP mounts** via sshfs (macFUSE or FUSE-T), mount folder `~/mnt`, user/mount point changeable per server.
- **Network change LAN ↔ WLAN** is detected, tunnels reconnect automatically.

#### Login & security
- Hardware keys (YubiKey) are supported – requires `brew install openssh`.
- Passphrase and PIN can be saved in the keychain and used automatically (default: on).
  A saved PIN is tried automatically at most **once**; if it is wrong, it is removed and asked for.
- Lock after 5 minutes (configurable): then Touch ID / the Mac password is needed; remaining time at the top right.
- Dialogs always appear one at a time; the key is never addressed in parallel.
- Other SSH agents (e.g. 1Password) no longer disturb the app.

#### Managing servers
- **Servers tab:** create, edit, delete servers and jump hosts; manage departments; import/export.
- The app **no longer contains a server list**: at the first start, import the `servers.yaml` that was sent along.
- Corrected host names in the `servers.yaml`.

#### Other
- Logs are capped automatically (max. 1 MB per file, cleanup after 7 days).
- Search shows matches reliably; empty states with hints.

### Build 2026-10-07

- First version: select servers from `servers.yaml` and
  generate `~/.ssh/conf.d/generated-servers.conf`, Include in `~/.ssh/config`.
- User from `user.yaml`, forward port per server, `AddKeysToAgent` global, `IdentityFile` + `IdentitiesOnly`.
