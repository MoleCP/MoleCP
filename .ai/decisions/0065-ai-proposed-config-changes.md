# 0065 Configuration changes proposed by AI assistants, applied only by the user's click
**Status:** accepted (2026-12-14, with the user) – plan `../plan/2026-12-ai-config-changes.md`, mockup
`../plan/mockups/ai-config-changes.html`. Extends 0015 (the MCP server reads; tunnels after approval); references
0033 (connections.yaml), 0040 (activity log), 0044 (glossary files), 0058 (Monitor).

**Context:** The user (2026-12-14, translated): "Maintain Connections, Monitor and Glossary through the LLM / MCP. A
popup then shows: *Claude wants to add / edit / extend connection xy in MoleCP* … details of the change … When
something is changed, the differences are shown." Answers to the open points: no delete ("leave deleting out too"), a
"Use in Connect" checkbox in the popup, ticked by default, and the words add / extend / change.

A connection decides where logins, PINs and passwords go, a Monitor check makes the app call hosts on a schedule, a
glossary rule (`always: yes`) steers every later AI answer. An assistant's text can come from a prompt injection.

**Decision:**
- **Propose, never write.** Two MCP tools, offered only for the areas the user switched on in AI Assistants →
  Access → Changes (`aiChanges { connections, monitor, glossary }` in `settings.json`, all default **off**; Monitor
  only while Monitor is on): `read_config { area, name? }` (a list, or one item in its file format plus a
  `revision` = hash of the stored block) and `propose_config_change { area, action: add | change, yaml, revision?,
  reason? }`. No delete action; removing a module / rule inside a `change` is possible and shown in red. There is no
  "apply without asking" switch.
- **One validation path:** a proposal is one item of the file format, parsed and checked like an import of a foreign
  file (`Connection::problem` + `ConnectionsFile::problem` of the whole store with the item in it, the Monitor
  import rules, `GlossaryEntry::problems` + the file's scope). An invalid proposal, a stale `revision`, a name that
  exists (add) or is missing (change) and a proposal that changes nothing are refused **without a dialog** – the
  answer lists the problems. Keys outside the format refuse the item like an import does.
- **The app names the change** from the diff (`molecp_core::proposal`): *add* (new item), *extend* (only additions –
  fields, modules, rules), *change* (anything else). The assistant's `reason` is shown quoted as its note, never as
  the app's text.
- **Differences** (`molecp_core::proposal`, pure, one implementation for all three areas via a `Layout`): field
  changes with a word diff for long texts, list items (modules, rules) matched by identity with +/–/~, and a YAML
  line diff (LCS, capped) of the two blocks. **Risks** in orange on top: a new host or another server for a
  connection's logins, a host key replaced or added, login / `via` / cloud changes, removed modules, the
  `sharing::risks` of the item, team tags (it goes into the next team export), hosts a check will call, a login value
  the check needs (entered after applying), a team rule (`always: yes`).
- **The dialog** (`DialogView` kind `configChange`, 560 px): Decline · Open in Editor… (connections: the proposal
  becomes an unsaved draft on the Connections page) · Add / Extend / Change; an optional note back to the assistant;
  "Use in Connect and the menu bar" for a new connection (**ticked**, adds it to `connectServers` – a device
  setting, never part of the proposal); "Start checking right away" for a new check (**unticked** – checks start
  paused like imported ones, ADR 0058); "Decline All from …" while more proposals of that assistant wait. No
  Return / Escape on the buttons (dialog rule).
- **Apply writes through the normal save paths** against the item as it is *now*: when it differs from the block the
  dialog showed (the user saved it meanwhile), the dialog is shown again with "changed meanwhile" and Apply is off.
  Connections are saved like the editor's Save (read back, renames followed, servers reloaded) and the windows get
  `connectionsChanged` – the Connections page reloads, or warns while it has unsaved edits (saving them would undo
  the applied change). A changed check keeps its MCP sharing; it stays active only when it calls the same hosts, and
  its saved login is dropped when the login kind or the hosts change. A glossary term goes into the file it is in,
  a new one into the further file whose `scope:` covers it (ADR 0044), else the main file.
- **Pace:** one dialog at a time (the control socket's dialog lock), at most 5 waiting proposals per assistant
  (more are refused), "Decline All" also declines the proposals of that assistant waiting at that moment, a dialog expires
  after 10 minutes ("no decision").
- **Tool answers:** applied (+ the stored block and its new revision), opened in the editor, declined (+ the user's
  note), expired, refused (+ problems). A declined answer gives no reason without a note.
- **Runs over the control socket** (`configTools` / `config`): the `--mcp` process never writes a file; the app
  validates again. Every call is one activity log entry (ADR 0040, kind `config`: area, item, kind, the changed
  field names, outcome – never values).

**Consequences:**
- Assistants can prepare connections, checks and terms; the user still decides each one with the diff in front of
  them. A proposal can never carry secrets or device settings – logins are entered after applying.
- Not done yet (plan, open points): Open in Editor for Monitor checks and glossary terms (the dialog offers it for
  connections only), Undo from the Activity page, an Activity filter "Changes", Apply disabled while the editor holds
  unsaved edits of the same item (today: a warning in the editor after applying).
**Addendum 2026-12-15:** assistants did not know the tools exist while every area is off, and guessed module keys
(an MCP server with an `x-api-key` header could not be expressed at all before ADR 0034 addendum 2026-12-15). The
server instructions now name the switch (AI Assistants → Access → Changes) and say never to edit MoleCP's files;
`read_config` without `name` for connections appends the format of a new connection with MCP / API modules and their
login keys (a test loads that example). Login values stay outside proposals – the user enters them in Your settings.
