# Duplicate connections: hint and merge
Status: done in code 2026-12-29 (ADR 0086; mockup `mockups/merge-connections.html`)
## Goal
See while creating a connection that one to the same server exists, and merge two connections into one. "There are many
ways duplicate connections can come about. Some of them maybe even on purpose." (user, 2026-12-29, translated). Hint and
merge are built together.
## Decisions
- **Same server** = same host (case ignored), port (empty = 22) and route (`via` resolved to the connection, or `cloud`).
  Another login is named in the hint and merging is not suggested. No name resolution; connections without host are not
  compared. Pure logic in `molecp-core`, one implementation for editor, import and AI proposals.
- The hint never blocks and is not a problem (blue, not orange). "It's Intended" is stored per pair of connection ids in
  `settings.json`, never in connections.yaml or an export.
- Places: wizard (under the host), list (count + mark), connection card, import review (file and `~/.ssh/config`), AI proposal.
- **Merge** (hint or right click → "Merge with…", any two connections): the user picks the one that stays and the values
  that differ (login, group, host key when both are pinned).
  - Former names become further aliases, so `ssh <name>` and `via` keep working.
  - Identical modules become one with the teams of both; same name with other content = new name. Inherited teams are spelled
    out per module (ADR 0063, 0078): nothing reaches an export it was not in.
  - Team + personal = team connection, its personal modules stay personal.
  - Device settings follow by connection **and** module: favorites, ports, database logins, login values, saved queries,
    history, data rules, AI review and blocks. `apply_renames` only knows connection names – needs a module mapping
    and a rule for keys that exist on both sides (the connection that stays wins).
  - Data rules (ADR 0083): the merged module gets the rules of both, never fewer.
  - Saved at once with an own version reason (ADR 0082). Undo restores connections.yaml, not the device settings.
- Import: an incoming name that is a further alias of a local connection = "Merged", "Skip" preselected
  (`sharing::local_match` only compares ids and first names today, the duplicate would come back as New).
## Steps
- [x] Core: same-server check, merge with module mapping, self-test cases
- [x] Engine / data / app: device settings follow the mapping, tunnels and mounts closed first, version reason, commands
- [x] UI: wizard, list, card, merge dialog, import review, AI proposal; mocks; two new icons
- [x] ADR, rules, CHANGELOG, user guide
## Verification
Core and UI tests, regression script, `ssh -G` for the former name after a merge, team exports before and after compared.
## Open points
- Not tried in the real app: merging with an open mount, a security key login and locked saved values.
- Several duplicates of one server: merged two at a time.
