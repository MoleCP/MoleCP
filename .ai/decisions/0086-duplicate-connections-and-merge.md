# 0086 Duplicate connections: a hint, and merging two into one
**Status:** accepted (2026-12-29, proposed to the user with a mockup and chosen). Extends 0033 (connections), 0063 / 0078 (teams per
module), 0082 (versions), 0083 (data rules).

**Context:** connections to a server that already has one come from colleagues' files, `~/.ssh/config`, AI proposals, Duplicate and
the wizard – "some of them maybe even on purpose" (user, translated). Nothing pointed them out, and joining two meant retyping
modules and losing favorites, logins and history.

**Decision:**
- **Same server** = host (case ignored), port (empty = 22) and route (jump host by its connection, or the cloud entry). Behind another
  jump host the same address can be another machine. No name resolution: it would send lookups while the user types, and an answer
  can differ per network. Connections without host are not compared.
- **A hint, never a problem:** nothing is blocked. The same login too → hint with "Merge…" and "It's Intended"; another login is
  usually wanted → one quiet line. "It's Intended" is kept per pair of connection ids in `settings.json`
  (`intendedDuplicates`), never in connections.yaml.
- **Merging works on the saved file** for any two connections, with a preview of everything that changes. The user picks the
  connection that stays and every value that differs (address, login, group, pinned host key, mount). Differing logins have no
  preselection: one of them is lost for all modules.
- **The former name stays as an ssh alias**, so `ssh <name>` and `via` keep working.
- **Protection only gets stricter:** a module both had gets the data rules of both, the stricter AI access, the intersection of API
  allowlists (without a common entry they stay two modules – an empty list would allow everything), the stricter tool reviews. A
  block for AI of either holds. Pinned host keys are never added up.
- **No module reaches another team:** inherited teams are written out; a team module without a team becomes "unassigned".
- **Modules of the connection that stays come first, in their order** – forward keys count in it. Only the other connection is
  disconnected before the save; if that fails, nothing changes.
- **Settings of this computer follow** (`Moves`: former → new key per module). Where both have a value, the connection that stays
  wins. A favorite with the whole former connection gets exactly its modules, not those of the merged one.
- **Login values of MCP / API modules** are read before anything is written: locked values stop the merge instead of getting lost.
  They and the reviews (keyed by connection id) are copied, not moved – after an undo the former connection has them again.
- **Undo = Versions…** (reason `merge`). Settings keyed by name stay with the merged connection; the dialog says so.
- **Import:** a connection whose name is a further name of a local one is "merged": Skip is preselected, also for the counterpart in
  the same file, which would remove the merged modules again.

**Consequences:** a team is done with a merge only when everyone imported a new export. Glossary terms with the former name as scope
are counted in the dialog, not rewritten (glossary files may be shared). A new setting keyed by connection or module has to be added
to `apply_merge`.

**Rejected:** merging automatically on import; refusing duplicates; merging more than two at once (repeat it); a union of pinned host
keys (accepts a key the user did not choose).
