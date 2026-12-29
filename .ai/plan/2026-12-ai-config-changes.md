# Configuration changes by AI assistants
Status: implemented 2026-12-14 (decisions confirmed by the user the same day) – ADR 0065; the follow-ups are under
"Not done yet".
Mockup: `mockups/ai-config-changes.html` (dialogs: add / extend / change a connection, add a Monitor check, change a
glossary term; YAML view, refusal before a dialog, waiting proposals, conflict, Access settings, Activity entry,
the tool answers).

## Goal
User (2026-12-14, translated): "Maintain Connections, Monitor and Glossary through the LLM / MCP. A popup then shows:
*Claude wants to add / edit / extend connection xy in MoleCP* … details of the change … When something is changed,
the differences are shown."

Today the MCP server only reads (ADR 0015, 0025; the only writes are API / remote MCP calls the user confirms per call
– ADR 0034, 0060). Connections, Monitor checks and glossary terms are edited by hand or imported from a file
(`sharing` review, Monitor import review). Backlog had "let Claude propose glossary entries" – this plan covers it.

## Current state (main, 2026-12-14)
- `molecp_core::connections`: `Connection` + modules, `Connection::problem` / `ConnectionsFile::problem` (untrusted
  input), editable YAML blocks; `molecp_core::sharing`: `ImportAction` (`New` / `Update { changes }` / `Unchanged`),
  `changes(old, new)` = **labels only** ("host", "adds forward “grafana”"), `risks` (URLs, jump hosts, missing pins,
  `control.path`, unencrypted MCP).
- `molecp_core::monitor`: `monitors.yaml` model, checks as untrusted input, import review + merge – **imported checks
  start paused**, header allowlist, no secrets in the file.
- `molecp_catalog::glossary`: model, reader/writer, drafts, `SourceScope::parse`; several files (ADR 0044) – the main
  file (own copy or chosen file) plus further files that stay where they are.
- Dialog windows (`DialogView.vue`, `#/dialog/<id>`, 440 px wide, sized to content, no Return/Escape on decisions),
  `requester` = the MCP client's name; MCP activity log (ADR 0040).

## Decisions (proposal)
1. **Propose, never write.** An assistant can only *propose* a change; the app shows it in a dialog and only the user's
   click applies it. There is no setting "apply without asking" (not even per session) – a connection decides where
   logins, PINs and passwords go, a Monitor check makes the app call hosts on a schedule, a glossary rule steers every
   later AI answer. Rejected: a "trusted session" switch (one prompt injection away from redirecting a login).
2. **Opt-in per area**, default **off**: AI Assistants → Access → "Changes by AI assistants" with three switches
   Connections / Monitor checks / Glossary (`aiChanges: { connections, monitor, glossary }` in `settings.json`). Off =
   the tools are not offered for that area (not listed in the tool's `area` enum), not merely refused. Monitor only
   while Monitor is on (ADR 0058).
3. **Two MCP tools** (the tool list costs context in every client – not six):
   - `read_config { area, name? }` – without `name` a compact list (connections: name, group, host, via, module
     types/names; checks: name, URL, interval, level; terms: term, topic, scope); with `name` the item as the YAML block
     of its file format plus a `revision` (hash of the stored block). Connections are listed **all**, not only the
     Connect selection (ADR 0025 is about data access; an editor needs every name to avoid duplicates and to name a
     `via`). Never device settings (identities, port overrides, logins, module switches), never secrets – the files
     hold none.
   - `propose_config_change { area, action: add | change, yaml, revision?, reason }` – `yaml` is **one item in the
     file format** (connection item, check item, glossary term), `revision` is required for `change` (the block the
     assistant read), `reason` is a short text shown as the assistant's words. **No delete action** (user
     2026-12-14) – removing a *module / rule / alias* inside a `change` is possible and shown in red.
4. **One validation path:** a proposal is parsed and checked exactly like an import of a foreign file
   (`connections::servers_of` + `Connection::problem` + `ConnectionsFile::problem` against the whole store; Monitor
   import rules; `glossary::SourceScope::parse`). Invalid proposals **never open a dialog** – the tool answers at once
   with the problem list, so the assistant can fix it and the user is not bothered. Keys that are not allowed (secrets,
   device settings, `id` of another connection) are problems, not silently dropped.
5. **The app names the change, not the assistant:** the dialog title comes from the computed diff –
   *add* (new item), *extend* (only additions: modules, rules, aliases, tables), *change* (anything else). A `change`
   that only adds is shown as "extend"; a proposal claiming "small fix" that moves the host is shown as "change" with
   the risk line on top. `reason` is shown quoted and grey ("Claude's note"), never as the app's text.
6. **Differences:** new pure function `sharing::diff(old, new) -> Vec<FieldChange>` (field, old value, new value,
   kind added / removed / changed; modules matched by `same_module`) next to the existing `changes` labels (which it
   replaces in the import review later – one implementation). The dialog shows a field table (old struck out red, new
   green), module cards with +/–/~, and a toggle "YAML" with a line diff of the two rendered blocks. The line diff is a
   small LCS in `molecp_core::text` (pure, self-test cases; no new dependency). Glossary texts (`description`,
   `instructions`, `example`) show a word diff – those are long literal blocks.
7. **Risks on top, in orange** (from `sharing::risks`, extended): host / port / `via` / cloud change ("logins of
   shop-db1 go to another server"), a host key removed or added, a new jump host, `key:` path, `auth` change, `open` /
   `url`, `control.path`, team tags (the connection lands in the next team export), Monitor hosts that will be called,
   glossary `always: yes` (a team rule every assistant gets). Login values are never part of a proposal: a new
   connection with `auth: password` or a check with a login shows "Login missing – enter it in …" after applying.
8. **Buttons:** *Decline* · *Open in Editor…* · *Add / Apply* (no default button, no Return / Escape – dialog rule).
   "Open in Editor…" puts the proposal into the editor of that area as an **unsaved draft** (Connections page,
   Monitor check editor, Glossary form) – the user adjusts and saves; the assistant then gets "applied with changes by
   the user" and the saved block. An optional one-line **note to the assistant** (field under the buttons, "Decline
   with note") goes back in the tool answer ("Use port 48310, 48300 is taken").
8a. **New connections: "Use in Connect and the menu bar"** checkbox in the dialog, **ticked by default** (user
    2026-12-14) – adds the connection to `connectServers`. A device setting, so it is never part of the proposal.
9. **Monitor checks start paused** like imported ones (ADR 0058) – the dialog has "Start checking right away"
   (unticked) and lists every host the check will call.
10. **Glossary file:** a new term goes into the main glossary file, or into the further file whose `scope:` matches
    the term's scope (ADR 0044); a changed term stays in its file. The dialog names the file; a file that is not
    writable refuses the proposal (problem answer, no dialog).
11. **Conflicts:** `revision` differs from the stored block → no dialog, problem "changed since you read it – read it
    again". The item changes while the dialog is open (user saved in the editor, file watch) → the dialog marks it
    "Changed meanwhile", *Apply* is disabled, only *Decline* / *Open in Editor…*. Unsaved drafts of the same item in an
    open editor → *Apply* disabled with a hint (never overwrite the user's typing).
12. **Pace:** one proposal dialog at a time; further proposals wait (title shows "1 of 3"), max 5 waiting per client
    (more → refused "too many open proposals"). "Decline all from Claude Code" ends the waiting ones. A proposal
    expires after 10 minutes without an answer (tool answer "no decision"). No time heuristics beyond that.
13. **Tool answers** (what the assistant reads): `applied` (+ the stored block and new revision), `applied with
    changes` (+ block), `declined` (+ the user's note if any), `expired`, `refused` (+ problems). The answer never says
    *why* without a note – the user owes no reason.
14. **Activity log** (ADR 0040): every proposal is one entry (area, action, item, outcome, the diff labels – no
    values, like the log records requests but never answers). The Activity page shows "Undo" for an
    applied change while the previous block is still in memory (this app run) – undo is a normal edit, it never
    deletes anything else.
15. **Where it runs:** proposals go over the control socket like the other approvals (`op: "propose"`); the app
    validates again (the `--mcp` process is not trusted more than the file it got). The MCP process never writes
    `connections.yaml`, `monitors.yaml` or a glossary file itself.
16. Record as **ADR 0065 "Configuration changes proposed by AI assistants"** (extends ADR 0015; references 0033,
    0040, 0044, 0058).

## Steps
- [x] `core/src/proposal.rs` (instead of `sharing::diff` + `text`): one diff for all three areas through a `Layout`
      (fields, list items by identity, word diff, YAML line diff with an LCS cap), `ChangeKind`, `revision`,
      `connection_risks` / `check_risks`; unit tests + self-test cases `proposals`. The import review keeps
      `sharing::changes` for now.
- [x] `data/src/proposals.rs`: `read_config` / `propose_config_change`, areas from `aiChanges`, validation like an
      import, refusal without dialog, queue (5 per assistant), 10-minute expiry, apply through the save paths;
      `data/src/control.rs` ops `configTools` / `config` (activity log kind `config`), `data/src/mcp_stdio.rs` tools;
      `data/src/monitor.rs` `apply_proposal`.
- [x] App: `TunnelInfo::save_connections` (write, renames, reload, `connectionsChanged` event),
      `Approver::ask_config_change` (dialog with deadline), `open_proposal_in_editor` + `connections_proposal_take`.
- [x] UI: `components/mcp/ConfigChangeDialog.vue` in `DialogView` (560 px), Access → Changes, Connections page
      (reload / warning, proposal as an unsaved draft), `lib/api.ts`, mocks (dialogs 17–19).
- [x] Docs: ADR 0065, user guide "Changes proposed by your assistant" + screenshots, CHANGELOG, `00-project.md`.

## Not done yet
- Open in Editor for Monitor checks and glossary terms (the dialog offers it for connections only).
- Undo from the Activity page for Monitor checks and glossary terms (connections and the filter "Changes": ADR 0087).
- The tool answer after Open in Editor does not follow the later save ("applied with changes") – the assistant is
  told to read the item again.
- Apply is not disabled while the Connections page holds unsaved edits of the same item (decision 11); the page
  warns after the change was applied instead.

## Verification
- Self-test + unit tests for `diff` / kind / risks / line diff; `tests/regression.sh` (goldens unchanged – no output
  change of configs).
- End-to-end with `molecp-cli --mcp` against a test store: refused proposal without dialog, stale revision, apply,
  decline with note, expire, queue limit; the activity log line.
- Dialog sizes in the real window (macOS + Linux), dark mode; screenshots for the guide from the mocks.

## Open points
- Should *Open in Editor…* also exist for a declined-by-conflict proposal from the Activity page (proposal kept in
  memory)?
- Personal settings (Connect selection, favorites) by proposal – not planned (device settings stay the user's clicks).
- Undo across app restarts would need the previous blocks on disk – not planned.
