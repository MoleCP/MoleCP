# 0087 Activity page: quick filters, tasks, actions, day overview, undo of changes
**Status:** accepted (2026-12-29, proposed to the user with a clickable mockup and chosen as a whole – `../plan/mockups/activity-page.html`).
Extends 0040 (activity log), 0065 (AI proposals), 0076 (access per task), 0082 (versions).

**Context:** The page showed what assistants do, but only as one long list: the red badge could not be followed to the
calls it counted, two sessions side by side got mixed up, a refused or unwanted access could not be acted on there, a
past day was a list of hundreds of rows, and an applied proposal could only be taken back by restoring a whole version.

**Decision:**
- **Quick filters** Problems / Running / Writes / Changes with counts; the badge shows the number of problems and a click on it
  opens exactly those. The text filter also searches error texts. The filter of a day runs in Rust over the whole file
  (`mcp_log::Filter`) – before, it only saw the pages loaded so far. Live entries are filtered in the web view
  (`lib/activityFilter.ts`): two implementations of one small rule, kept in step like the search query (`lib/search.ts`).
- **Tasks:** an entry keeps the time of the last task report of its session (`task`, from the hooks of ADR 0076). Entries without
  one are grouped by session and the row says so – never by pauses (rule 15). A task has no title: MoleCP does not read
  the user's message.
- **Actions** work on the entry's `connection`, resolved by the app when the call starts (any alias). "End AI Access" now also has
  an effect with *Ask once*: the ledger remembers connections whose access the user ended, and an open tunnel alone no
  longer counts there – before, the next call went through as long as the tunnel was up. "Let It Ask Again" forgets the
  refusals of one connection. The refusal's kind (`once`, `session`, `blocked`) is recorded; refused log and file calls
  are logged as denied (they were "error" before).
- **Add Data Rule…** suggests names read from FROM / JOIN of the statement – only a prefilled field; Rust checks the rule as in the
  Data Catalog. A rule that names nothing closes the database until the user looked at it (ADR 0083), and the note says so.
- **Overview of a past day** (hours, targets, slowest, size per assistant, one repeated request), computed in Rust over the whole
  file; every bar is a filter. Not live: memory holds only the last 500 calls. Repeated requests are counted, not judged.
- **Undo of one applied change:** the entry keeps the item before and after (`change`). Undo is a three-way merge by lines
  (`proposal::merge`): later edits of other values stay, an edit of the same place refuses the undo and leads to
  Versions… – no guess. The result is checked like a file and saved like an edit (a version is kept, reason `undo`).
  Whether it can be undone is computed from the stored item each time, never stored. The user's undo is an entry of its
  own (client "You", session 0); a day file is only ever appended to.

**Consequences:** the activity log now holds configuration of applied proposals (hosts, ports – the files hold no login
values), in memory and, only with "Write log files", in the day files. Entries of former builds have no task, connection
or change: they are grouped by session and offer no undo.

**Not done:** undo for Monitor checks and glossary terms (their former values are shown; they keep no versions, and a check's
login is dropped when its hosts change) – backlog.

**Rejected:** marking the assistant's entry as undone (rewrites a log file); restoring the version before the change (takes back
everything after it); an overview of the live view; grouping by time gaps.
