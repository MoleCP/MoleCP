# 0063 Teams per module: a module can be for some of its connection's teams
**Status:** accepted (2026-12-13, with the user) – plan `2026-12-module-teams.md`, mockup
`../plan/mockups/module-teams.html`. Extends 0033 (connections with modules, team / personal, sharing).

**Context:** Teams are tags on a whole connection (ADR 0033); a module could only be switched from team to personal.
One server used by two teams (a database for `finance`, a web UI for `sales`) had to be split into two connections
with different aliases. The user asked (2026-12-13, translated): "I want every module to be assignable to a team."
Worse, importing one team's file replaced *all* team modules of a connection – the file of team A would have deleted
team B's modules.

**Decision:**
- **Field:** optional `teams:` list on a module (same names as tags). Absent / empty = every team of the connection –
  existing files mean what they meant. `Connection::module_teams` gives the effective list, `module_for_team` the
  export rule.
- **Subset rule:** a module's teams must be tags of its connection (`Connection::problem`). The connection's tags stay
  the one place that says which teams see the connection at all (list and panel filters, jump hosts). A personal
  module has no teams. Removing a team from the connection never widens a module: the module keeps naming the team,
  which is a problem that blocks saving until the module's teams are chosen again or it is made personal. The editor
  has an explicit "All teams | Selected" choice, so unticking the last team cannot fall back to all teams either
  ("Selected" with none ticked is refused).
- **Export:** the Export dialog's team is passed to Rust (`connections_export(…, team)`). A team export for team T
  takes only the team modules for T; a connection with team modules but none for T is left out (one without team
  modules goes along when it carries the tag T); jump hosts travel along as before, with their modules for T only.
  The file's `team:` header is T. Module `teams:` stay in the file, so a colleague's re-export keeps them.
- **Import:** a team file with `team: T` keeps the local team modules that are not for T and not in the file, in
  their local order (forward keys `<id>#<n>` count in module order) – a module that inherited its teams gets them
  spelled out, so it does not turn into one of T's through the file's tags. The review lists them ("Keeps your
  modules of other teams …", `ReviewItem::kept`). A file without header behaves as before (replaces every team
  module); an older file whose header is a free suffix keeps more local modules, never fewer.
- **Display:** the Connections list shows a module's own teams in its chip and dims other teams' (and personal)
  modules under a team filter; the menu bar panel's team filter leaves other teams' modules out
  (`ServerEntry::module_teams`, device key → teams).
- **No format version bump:** older apps ignore the module key (module keys have no allowlist) and import the
  already filtered modules correctly; only a re-export from an old app loses the assignment.
- Teams mean nothing for AI access, MCP scope, the Connect selection or ssh configs – the generated configs are
  unchanged.

**Consequences:** One connection per server again, whatever the teams; sharing a team file no longer endangers other
teams' modules. Self-test cases `module teams: …` (`core/src/self_test.rs`) fix export, import, review and the rules.

**Rejected:** deriving the connection's teams from its modules (a connection without team modules would lose its
tag); free module teams outside the connection's tags (a module could reach a team the connection is not shared
with); "no box ticked = all teams" in the editor (the last untick would silently share the module with everyone).
