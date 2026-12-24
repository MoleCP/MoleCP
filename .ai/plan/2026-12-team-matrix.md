# Team matrix and modules without a team
Status: done in code 2026-12-24 (branch `claude/stoic-curie-w2ilb3`) – ADR 0078
## Goal
User (2026-12-24, translated): "At some point we introduced that modules can be bound to teams too. What could we do to
improve it?" Of three proposals (teams on the tile, matrix, "my teams") the matrix was chosen – usable with many teams,
shown for a new module; a module nobody assigned is only in the export without team filter.
## Steps
- [x] `core`: `Module::unassigned` (key `unassigned: yes`), checks (not with teams, not personal), export / import /
      review, panel filter map; self-test cases `unassigned module: …`, fixture `shop.yaml` (only the YAML golden changed).
- [x] App: `ModuleDraft::unassigned`.
- [x] UI: `TeamGrid.vue`, `TeamPicker.vue`, `TeamMatrix.vue` (Teams…), `ModuleTeams.vue` (module editor: a plain team list, no matrix), wizard step
      Sharing, export notice with Assign…, chips and tiles, rename (`renameTeam`), mocks.
- [x] ADR 0078, rules 40, user guide with screenshot, changelog.
## Verification
`tests/regression.sh`, fmt, clippy, `cargo test`, `npm run build`; matrix, view "Without team", rename, export notice,
editor and wizard clicked through against the mocks with 3 and 8 teams. Not tested: the installed app, an import on a
colleague's older version.
## Left out (proposals 1 and 3)
- Asking which modules a team gets when it is **added** to a connection: modules for "all teams" go to it at once
  (backlog).
- "My teams" as one filter for Connect, panel and Connections (backlog).
