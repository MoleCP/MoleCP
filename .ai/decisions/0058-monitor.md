# 0058 Monitor: scheduled checks of web pages as an optional, self-contained part of the app
**Status:** accepted (2026-12-08) – built the same day (plan `2026-12-monitor.md`). Extends 0033 (modules as
dependencies), 0034 (curl transport, OAuth), 0040 (MCP log), 0043 (secrets).

**Context:** The user wants an "Uptime Robot inside the app" for DevOps: call health and status pages (mostly
HTML) on an interval, raise alerts by keywords, with token / user + password / OAuth logins, also through tunnels.
A general plugin system was considered first and dropped (user, 2026-12-08): plugin code would run next to PINs,
passphrases, tunnels into internal networks and the MCP socket; a real sandbox (WASM runtime, capability manifest,
declarative UI, host-injected secrets) is a large new dependency (ADR 0001) and its main risks – exfiltration over
the network permission, malicious updates, phishing dialogs, permission fatigue, "install this plugin" in a chat –
apply exactly to a monitoring plugin (network + credentials). Monitor is therefore built in, but kept apart from
the rest "like an integrated plugin".

**Decision:**
- **Optional:** Settings → General → "Monitor" (`monitorEnabled`, default **off**). Off = no Monitor tab, no panel
  line, no requests, no MCP tools. The setup wizard asks once ("Watch web pages?", default "Not now"). No window
  opens for it (rule 00).
- **Own place:** a Monitor tab beside Connect / Data / Activity; its own file `monitors.yaml` in the data folder
  (0600, `format: molecp-monitors`, `version: 1`), its own pure logic (`molecp-core::monitor` or an own pure crate)
  and runner; Reset removes the file. Connections only appear as an optional dependency.
- **A check:** name, URL (http/https only), interval (≥ 30 s, jittered, ≤ 4 requests at a time), timeout, login
  `none | bearer | basic | oauth` (values only in `secrets.bin` as `monitor <id>`, ADR 0043, read without a prompt –
  locked values show "Locked"). OAuth is **client credentials** (token URL https or loopback, client id, scope; the
  access token in memory only) – a background check has nobody to log in in a browser; rules, notifications, MCP access. Requests go through the system `curl` (`molecp_data::remote::send`):
  no cookie jar, credentials never follow a redirect to another host, body capped (≈ 2 MB), no JavaScript – a page
  that renders only in the browser shows up as (almost) empty text, and the UI says so.
- **Dependency** (optional): a connection module, stored as connection UUID + module name (survives renames, shown
  as `<connection>+<module>`); `{port}` in the URL is that module's local port (personal port overrides included).
  The picker is a combo box with a search field. States beside the result levels: **Paused** – the module's tunnel
  is not connected (a check never opens a tunnel: a security key would need a touch per interval); **Broken** – the
  module no longer exists (also after an import): "Choose Dependency" / "Delete", never silently dropped.
- **Levels:** OK, **notice**, **warning**, **failure**, **blocker** – each with its own color *and* icon (readable
  without colors). Rules are added with "+": level + condition (+ value); several rules may lead to the same level,
  the highest matching level wins. Conditions: unreachable / timeout, text contains, text missing (several words =
  any, optional regex), HTTP status (`5xx`, `401`), slower than N ms, redirected to another URL (login or
  maintenance page with 200), TLS certificate expires in < N days, page changed (hash of the visible text). Text is
  matched in the **visible text** (no `<script>`, comments, attributes), case-insensitive. A new check starts with
  "unreachable → blocker".
- **Notifications** per check: on/off, from which level, after N failed checks in a row, "recovered", mute for
  1 h / 4 h / until tomorrow. Only a level change notifies, never every check. A notification names the check and
  the rule, never text from the page.
- **History** in memory only (last ≈ 20 results per check); uptime statistics over days would need day files like
  ADR 0040 – later.
- **Export / import:** own YAML, checks chosen by checkbox in both directions, review like connections (new /
  changed / same). Never exported: tokens, passwords, OAuth state – only the login kind; imported checks show
  "Login missing" until a value is entered. **Imported checks start paused**: a file from a chat must not make the
  app call hosts on a schedule; the review lists every host that will be called. Custom headers only from an
  allowlist – `Authorization` / `Cookie` only through the secret fields, so a token can't end up in an export.
  Unresolvable dependencies don't refuse the file – those checks are Broken.
- **MCP** (only while the MCP server **and** Monitor are on; Settings → MCP → "Monitor tools"): per check *off* /
  *status only* / *status + page text* (default off). Tools: `monitor_status` (levels, matching rule, response time,
  certificate expiry and issuer – answers "which servers have certificate problems?"; checks hidden from AI are only
  counted, never named) and `monitor_page` (visible text of the **last** check, ≤ 100 KB, no headers or cookies). The
  AI never triggers a request. Page text is untrusted: it is handed over marked as data, like remote MCP answers
  (a page can contain "ignore all instructions…"). Tool calls go into the MCP activity log (ADR 0040).

**Consequences:**
- One more background activity: CPU and requests stay small (interval ≥ 30 s, jitter, parallel cap); the menu bar
  panel's Monitor button shows the worst level's color (the tray icon itself is unchanged – backlog).
- Rules match the visible text only; regex conditions are left out (no regex crate – backlog).
- curl is listed in Settings → Requirements while Monitor is on.
- The `connections.yaml` format is unchanged; a check that depends on a module breaks visibly when the module goes.

**Rejected:** a general plugin system (see context; revisit when several ideas need the same host functions); checks
as a module type in `connections.yaml` (couples them to connection sharing, a team export would start requests on
import); headless browser rendering (new dependency, JavaScript of foreign pages in the app); opening tunnels for a
check (a touch per interval with security keys).

**Addendum 2026-12-09 (user wishes):**
- Right-click menu per check (flat, `showContextMenu`): Edit, **Use as Template for a New Check** (the editor with
  the check's draft, empty id = a new check on save, " (copy)" name, active; the saved login value is never copied –
  secrets don't go back to the web view and a copy may point elsewhere), Check Now, Show Page Text, Open in Browser,
  Copy URL, Pause / Resume, Mute.
- Double-click = **Check Now** (the quick "is it fixed?"); a check that cannot run (paused, Login missing, Broken)
  opens its editor instead, where the missing piece is set.
- **Open in Browser** (`monitor_open_page { id }`): the URL comes from the check in Rust, `{port}` resolved only while
  the dependency's tunnel is connected (otherwise an error naming the tunnel) – the web view never hands in a URL,
  like `open_update`. Only http(s).
- **Page text keeps lines** (`visible_text`): block elements (`p`, `div`, `br`, `li`, `tr`, headings, …) start a line,
  the HTML source's own line breaks don't; plain text / JSON keep their lines. Rules and "page changed" read
  `flat_text` (one line, as before), so a line break never changes whether a rule matches.

**Addendum 2026-12-18 (messages per check, user wish – translated: "click through a server's messages, but don't keep
the same message twice; not too many, so memory can't overflow; never on disk"):**
- Each check keeps its **messages** – distinct results – instead of only the last page text
  (`molecp_core::monitor::MessageLog`, fed by the runner). The same level with the same hits counts up (count, first /
  last time, up to 20 runs in a row, status, fastest / slowest answer) and keeps the page text of its **last** time.
  OK is a message too (user's choice), so "was it fine in between?" is answered.
- "The same hits" = `Outcome::keys`: the rule without what changes every run – the response time of *slower than*,
  the days of *certificate expires*, the digits in curl's error text ("after 3 ms"). Otherwise every slow answer or
  timeout would be a new message. The text shown is that of the last time (with its values).
- **Limits:** 10 messages per check (the least recently seen goes first, OK ones before the others; the current one
  never); page text ≤ 100 000 characters each (as before); all page texts together ≤ 16 MB – above it the least
  recently seen messages lose their text (the line stays, marked "dropped"), never the page of a check's last result.
  **Memory only**: no file, no log, nothing for Reset to remove; gone at quit. Changing a check's URL, rules or
  dependency clears its messages (they no longer describe what it checks); renaming does not.
- UI: "Show Page Text" became **Show Messages** (right-click, detail pane, double-click): ‹ / › and ← / → step
  through the messages, chips jump; the detail pane lists them, a click opens the dialog there. **Copy** sits at the
  text box as a link with "Copied" feedback, the footer has only **Close** (user: a grey Copy next to a blue Close
  read as "close" and got the clicks). `monitor_page_text` was replaced by `monitor_message_text { id, seq }`.
- AI assistants are unchanged: `monitor_status` / `monitor_page` see the last result only.

**Addendum 2026-12-19 (logins, ADR 0070):** a check's login is the module login of API modules (`HttpLogin`): API key,
bearer, basic, Digest, NTLM, Negotiate, OAuth client credentials, AWS SigV4, client certificate (`mtls: yes`) and an
own CA – browser logins are refused for a background check. `monitors.yaml` stays `version: 1` in the old spelling
while only the former kinds are used, otherwise `version: 2`. Details in ADR 0070.

**Addendum 2026-12-19 (folders, user wish – translated: "folders/groups for the Monitor that can be expanded; an
option that single monitors are always shown from severity X; a folder option drop-down in the overview; a summary at
the folder"; mockups accepted as drawn):**
- `monitors.yaml` gets a `folders:` list (`molecp_core::monitor::Folder`: `id`, `name`, `show-from`, `panel`,
  `counts` / `history` / `color` written only when `no`, `notify` only when not `checks`) and a check gets `folder:`
  (a folder id) and `show-from:`. **One level** – no subfolders (a tree costs drag-and-drop and panel space for little
  gain). Names unique (case ignored), ≤ 60 characters; a check naming an unknown folder refuses the file (untrusted
  input – never silently moved out).
- **Always show** (`ShowFrom`: `never` | a level | `always`): a collapsed folder still lists checks whose level is at
  least this. Folder default `warning` (a failure must never hide in a folded folder); a check may override it, a
  folder may not be `always` (that is just "expanded"). Login missing / broken count as warning. Filters and level
  chips ignore folding.
- **Panel mode** per folder: `expanded` | `dropdown` (default) | `line` (summary only, click opens the Monitor page)
  | `hidden`. The drop-down's open state is memory only; the main window's folded folders are `ui.monitorFoldersOpen`.
- **Folder notifications**: `checks` (each check's own setting), `off`, `bundled` – one notification per folder whose
  tag (`monitor-folder-<id>`) replaces the previous one, title "<folder>: <check> – <level>"; the check's own level
  and repeat rules still decide *whether* it fires.
- **Version 3**: only a file that uses folders or `show-from` is written as v3; others stay v1 / v2 so older builds
  keep reading them.
- **Export / import**: the export carries the folders of the exported checks. The import maps a folder by id, then by
  name (case ignored) and adds a missing one; a changed check keeps its local folder (where a check lives is the
  user's choice on this device), new checks start paused as before.
- **AI proposals (ADR 0065)** neither see nor set folders: `read_config` shows checks without them, a changed check
  keeps its folder, a new one starts without – organizing is the user's.
- Moving a check: drag it by its handle onto a folder line (or "No folder", shown as a drop line while dragging when
  no loose check exists) – it lands at the end of that folder, which opens; over its own folder line the row sorts as
  usual (`lib/dragSort.ts` drop targets). Also the editor (**Folder**) and right-click → Move to ….
