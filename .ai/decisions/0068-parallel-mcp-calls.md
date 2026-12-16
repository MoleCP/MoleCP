# 0068 Parallel MCP calls and one session for setting up logs
**Status:** accepted (2026-12-15, with the user – mockups shown before the implementation). Extends 0015 (MCP
server), 0040 (activity log), 0062 (log modules).

**Context:** The user (2026-12-15, translated): "I would like an MCP tool where Claude sends several requests at
once, MoleCP works them off in parallel and Claude gets the result when all are done (or partial answers) … e.g. *is
IP 1.1.1.1 anywhere in the access logs?* What belongs to a parallel run should show well in Activity and the log."
And: "Setting up the logs of a server needed a new connect for every choice … with several logs that took quite
long. A multi-select that creates one module per log, after the defined schema?"

Before, `molecp-cli --mcp` handled one `tools/call` after another: a client that sent several requests waited for
the slowest in a row, and an assistant had no way to ask for a fan-out itself. Log detection and preview each opened
and closed their own file session – one login (security key: one touch) per click.

**Decision – parallel calls:**
- **Every `tools/call` runs on its own thread** of the MCP server (inside the app since ADR 0069 – one gate for all assistants); replies go out when they are done (JSON-RPC
  ids pair them). A `Gate` in the process limits what runs at once: overall (default 4, 1–8), per server (default
  2, 1–4) and **one call per exact target** (the activity log's target – the same database, log, file source), so
  an assistant never runs two queries on one database connection or two jq runs over one log at the same time.
- **Calls that wait for the user take no slot** (`parallel::waits_for_user`: `connect_server`, `access_files`,
  `access_logs`, `propose_config_change`, and the two batch tools) – an open approval dialog must not block reads.
- **`run_parallel { calls: [{tool, arguments}], wait? }`** runs 2…`maxCalls` (default 16, ≤ 32) calls of MoleCP's
  read tools as one batch and answers when all are done or after `wait` seconds (default 60, 5–600) with what is
  done so far plus a batch id; **`run_parallel_result { batch, wait? }`** collects the rest. Parts already
  delivered are not repeated. Refused inside a batch: the batch tools themselves, the tools that wait for the user
  (the assistant asks for access first, one dialog at a time), `save_file_summary` and remote MCP tools the user
  marked as writing. An `api_call` of a write operation still asks the user per call (ADR 0060) – inside a batch
  as well. The answer shares one budget (400 000 characters, at least 4 000 per
  part); a part cut short says so. Batches are kept 30 minutes after they finished, only in the process's memory.
- **Always listed**: both tools are in `tools/list` even while switched off (the call then says how to switch it
  on). Claude Desktop does not re-read a tool list after `notifications/tools/list_changed` (seen 2026-12-15:
  enabling a feature needed a restart of Claude Desktop, Claude Code re-lists at once) – a stable list avoids
  that for this feature.
- **Settings** `mcpParallel { enabled (true), overall, perServer, maxCalls, waitSeconds }`, AI Assistants →
  Access → **Parallel requests**; the MCP server reads them (control op `parallel`) per batch and per call,
  so a change applies without restarting the assistant. The values are clamped by `parallel::Limits::clamped` on
  both sides.
- **Activity / log** (0040): each part is an entry of its own with `batch` (id), `part` (1…n) and `waitedMs` (time
  in the gate before it ran); the batch itself is an entry of kind `batch` with a `calls` detail. The Activity list
  groups the parts under the batch (fold, progress, a time bar per part: grey = waited, colored = ran); the data
  flow shows "batch k/n done" at MoleCP (addendum 2026-12-16: the same count as the list – it was the parts running now, read like progress backwards). Answers are still never recorded.

**Decision – setting up logs:**
- **One editor session per connection** (`log-setup:<connection>`, a file session as in 0062): detection, preview
  and "Add Logs from Server…" share it. It ends after 5 minutes without a click, when the editor closes or another
  connection is opened (`log_setup_end`), on error and on the usual disconnects (network change, key removal,
  quit). Runs on it are serialized.
- **Add Logs from Server…** (Add module menu, only for a saved connection with a host): one read of the folders
  (the existing detection, ADR 0055: only after the click, the dialog says what is read), a table grouped by folder
  with size, rotated copies, the detected preset, a suggested unique module name (`lib/logSetup.ts` – folder +
  file, letters, digits, `_`, `-`) and AI access (default *named*); unreadable files and files that are already a
  module cannot be ticked. **Add** creates one module per ticked file with the preset's format, pattern and time
  field – the connection is not saved until the user clicks Save, every module stays editable.

**Consequences:** More load on a server when an assistant fans out – bounded by the per-server cap and the existing
per-run limits of logs (transfer, time, rows). Order of the activity log entries is no longer the order of the
requests. Not chosen: streaming partial answers through MCP progress notifications – clients show them, but do not
hand them to the model; the `wait` + `run_parallel_result` pair gives partial answers to the model itself.
