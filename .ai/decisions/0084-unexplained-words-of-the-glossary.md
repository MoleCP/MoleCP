# 0084 "Asked, but not explained": glossary suggestions from the assistants' searches
**Status:** accepted (2026-12-27). Extends 0016 (glossary, `find_data`); storage rules like 0079 (query history).

**Context:** Nobody saw which words are missing in the glossary. The user liked the proposal and its mockup and decided
(2026-12-27, translated): "off at first (a message what exactly happens), 30 days is fine (configurable), table suggestions
included right away".

**Decision:**
- **What counts as unexplained:** a word of a `find_data` search that is in no term, alias, description, table or column note of a
  term that applies to the searched databases, and that is not itself the name of a table or column. Instructions and team rules
  do not count as an explanation. Stop words, periods, numbers and words with digits are left out.
- **Each search is kept, the list is computed** (`molecp_catalog::gaps`): counts cover exactly the chosen days, and a word is gone as
  soon as any glossary file explains it – also a file a colleague changed. Nothing has to be "ticked off".
- **Table suggestions:** tables the same assistant session read successfully (`describe_table`, `browse_table`, `query`) between this
  search and its next one – by order, not by time. Only names the data catalog shows to assistants (0083); an ambiguous name
  without its schema is dropped. At most 10 per search. They are suggestions: the user adds each one.
- **Alias guess:** a term with the same word in another form ("KPIs" / "KPI board"), else the only term that names the table read most.
- **Off by default.** Search texts are written by the assistant from the user's question and can hold names of people. The page itself is
  the message: what is kept, what never is, how long – before **Switch On**. A search with an e-mail address, phone number, IBAN,
  card number or secret is dropped as a whole (`files::privacy_findings`); a plain name cannot be recognized, the page says so.
- **Own switch and file**, not the activity log (0040): that one keeps only today by default and holds whole requests.
  `glossary-gaps.json` (0600) in the data folder; settings `glossaryGaps`, `glossaryGapDays` (30, 1–365). Never in exports,
  diagnostics or answers for assistants. At most 2000 searches, 200 characters each.
- **Switching off removes the file** including ignored words (asked inline). "Clear List" keeps the ignored words. An unreadable or newer
  file is shown and never overwritten; only "Clear List" removes it. A reset closes the store first.
- **Changes are drafts:** alias and new term go into the edited glossary and are written by Save like every other edit.

**Consequences:** An assistant that adds synonyms to its keywords fills the list with them; words asked only once are therefore folded and
not counted in the badge. Tables of remote MCP servers, logs and APIs are not suggested. The same text again in one session counts once.
