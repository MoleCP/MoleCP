# 0078 Team matrix, and modules without a team yet
**Status:** accepted (2026-12-24, with the user – mockups first) – plan `2026-12-team-matrix.md`. Extends 0063 (teams per
module).

**Context (translated):** teams per module worked but were hidden in the editor of each module: no place showed which
team gets what. The user chose a matrix out of three proposals, with two conditions: it must stay usable from five teams
on, and it must show when a module is created. On my suggestion to force a choice for a new module: "One does not have to
choose it, but then it only shows up in the export for all teams and otherwise not."

**Decision:**
- **Three states of a team module:** for some teams (`teams:`), for all teams of the connection (nothing written, as
  before) and **unassigned** (`unassigned: yes`). Unassigned = in no single team's export; a file without team filter
  and "Complete" take it, still marked.
- **An own key, not an empty list:** a missing `teams` means "all teams" in every existing file. Reading it as
  "unassigned" would have dropped modules from exports after an update. An invented team name would make older apps
  refuse the file (subset rule of 0063). Older apps ignore the key and treat the module as one for all teams.
- **New modules start unassigned** when the connection has two or more teams; with one team (or none) nothing changes.
  Same in the wizard, where teams are chosen after the modules, and for "Add Logs from Server…". An unassigned module
  stays so when the connection loses its other teams.
- **Unticking the last team** leaves the module unassigned – never "all teams" (0063) and no longer a blocking problem.
- **It must not go unnoticed:** "No team" on tile and chip, a count on **Teams…**, the view "Without team", and a line
  with **Assign…** in the export dialog – also without a team filter, because then everyone gets these modules.
  The dialog's choice "all teams" is called "Everything (no team filter)" now: "All teams" means something else on a
  module.
- **The matrix** (`TeamGrid.vue`) is one building block: the Teams dialog (all connections) and the wizard (several new
  modules at once). The **module editor has a plain list** instead (`ModuleTeams.vue`): one checkbox per team, "All teams |
  Selected", "Same as …" (user 2026-12-24, translated: "Does it make sense at all to edit the other modules in a
  connection's module? A simple team list would do"). A matrix there meant two sets of checkboxes for one question. At most **four teams are columns**, picked in a list with a filter
  (`TeamPicker.vue`); other teams of a row show as "+2". Only teams of the connection can be ticked.
- **Rename a team** in that list: every connection and module at once. An existing name is refused – joining two teams
  would hand each the other's modules.
- **Import:** one team's file keeps local unassigned modules it does not contain (as for other teams, 0063); a module
  the file has follows the file.

**Consequences:** forgetting to choose shares too little instead of too much. A colleague may miss a module – the export
says so. After a rename, a file with the old name brings that name back until everyone exported again.

**Rejected:** a forced choice for new modules (blocks adding a module); all teams as columns (too wide from five on);
turning the matrix by 90° (the module list is longer still); merging teams by renaming.
