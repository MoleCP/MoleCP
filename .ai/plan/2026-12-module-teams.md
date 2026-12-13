# Teams per module
Status: done in code 2026-12-13 (branch `feat/module-teams` from `main` d6c82be) – ADR 0063
Mockup: `mockups/module-teams.html` (editor, team removal, list, export, import review, panel, file).

## Goal
User (2026-12-13, translated): "I want every module to be assignable to a team." Today `teams:` is a list of tags on the
whole connection (ADR 0033); a module can only be switched team → personal. A connection used by two teams (e.g. one
host with a database for `finance` and a web UI for `sales`) has to be split into two connections with different
aliases today.

## Current state (main d6c82be)
- `Connection::teams` (`core/src/connections.rs`) – tags; validated in the editor (`drafts.rs`, `is_valid_alias`) and
  by `Connection::problem`.
- `Module { scope: Option<Scope>, kind }` – `scope: personal` is the only per-module sharing field.
- Team export: the Export dialog (`ExportDialog.vue`) filters the *selection* by connection tag; the typed suffix
  becomes the file header `team:` and the file name. `sharing::export` itself does not know the team – it takes every
  team module of the selected connections (`part_of`).
- Import of a team file (`sharing::merge_one`): the file's modules replace the local team modules; only local
  personal modules are kept.
- Panel team filter (`PanelView.vue`) and the Connections list filter (`ConnectionList.vue`) work on
  connection tags only.
- Module keys the parser does not know are ignored (no allowlist like `ssh:`) – an older app reads a file with module
  `teams:` and drops the key.

## Decisions (proposal – confirm with the user before coding)
1. **Field:** optional `teams:` list on a module, same syntax and validation as the connection's
   (`[letters digits . _ -]`, not starting with `-`). Absent / empty = **all teams of the connection** (today's
   behavior, no change for existing files).
2. **Subset rule:** a module's teams must be tags of its connection (`Connection::problem`: "Module “x” belongs to
   team “b”, which the connection does not have"). The connection's `teams` stay the one place that says which teams
   see the connection at all (jump host export, list filters, panel filter keep working). Rejected: deriving the
   connection's teams from its modules (a connection without team modules – e.g. only a terminal – would lose its
   tag) and free module teams (a module could reach a team the connection is not shared with).
3. **Only for team modules:** `teams` together with `scope: personal`, or in a personal connection, is refused
   (a personal module never goes into a team file).
4. **Removing a team from the connection** never widens a module silently: the module keeps naming the team, which
   blocks saving ("… is for team “b”, which the connection does not have – choose its teams or make it personal");
   the editor shows that team struck out until it is unticked. "Selected" with no team ticked is refused too
   (`drafts.rs`) – the check lives in Rust (`Connection::problem`), the web view is not trusted. *(Implemented this
   way instead of removing the team from the modules automatically – see the mockup, picture 2.)*
5. **Team export with a team:** the Export dialog's team selection is passed to Rust as the team filter
   (`connections_export(ids, scope, suffix, team)`); `sharing::export(all, selected, scope, header, team)` keeps a
   module only when `module_scope == Team` and its effective teams contain the team. A connection with no module left
   for the team is left out – unless an exported connection uses it as jump host (it travels along, possibly without
   modules, like in a personal export today). "All teams" (no filter) = today's behavior. The file header `team:` is
   the chosen team; the suffix stays only for the file name (prefilled with the team as today).
6. **Module `teams:` stay in the export** (also the names of other teams of that module) – a colleague who re-exports
   keeps the assignment. Team names are tags, not secrets.
7. **Import of a team file with `team: T`:** local team modules whose effective teams do **not** contain `T` are kept
   (like local personal modules today) – the file of team A must never delete team B's modules. Local modules of
   team T missing from the file are removed (a team change, shown in the review as "removes …"). A file without
   `team:` header behaves as today (replaces all team modules). Older files whose header is a free suffix that matches
   no tag therefore keep more local modules – never fewer (safe direction).
8. **No format version bump:** older apps ignore the module key and import the (already filtered) modules – correct
   for them; only a re-export from an old app loses the assignment. The changelog asks colleagues to update.
9. **Display/filter:** the panel team filter and the Connections list filter hide modules that are not for the chosen
   team; a connection shows up when at least one module (or the connection itself, without modules) is for the team.
   Favorites, active connections and the search stay complete (as today). Module chips in the Connections list show
   the module's teams when it has its own.
10. **Out of scope:** teams have no meaning for AI access, MCP scope, Connect selection or ssh configs – the
    generated configs stay byte-identical (golden files of the ssh output unchanged).
11. Record as **ADR 0063 "Teams per module"** (extends ADR 0033; no supersede).

## Steps
- [x] Branch from the newest `main` (`git fetch origin main`), re-check the files below for changes since d6c82be.
- [x] `core/src/connections.rs`: `Module::teams: Vec<String>`, `Connection::module_teams(&Module) -> &[String]`
      (effective list), parse + render (`teams:` after `scope:` in the module block), `Connection::problem`
      (syntax, subset, not with personal), keep `same_module` by type + name.
- [x] `core/src/sharing.rs`: team filter in `export` / `part_of`, jump hosts with filtered modules, `merge_one` keeps
      other teams' modules for a file with `team:`, `changes` names "teams" changes of a module; doc comment rules.
- [x] `core/src/self_test.rs` + unit tests: parse/render round trip, subset/personal problems, export for team A
      leaves out B's module and a B-only connection, jump host travels, import of A's file keeps B's module, import
      without header replaces as before.
- [x] `tests/fixtures/shop.yaml`: one connection with two teams and modules assigned to each; `tests/regression.sh
      --update` – only the YAML render goldens may change, ssh config goldens must not.
- [x] App: `drafts.rs` (module teams in the draft, rule 4 checks), `editor.rs` (`connections_export` gets `team`),
      `overview.rs` (module teams for the panel filter), `ssh_import.rs` untouched (imports have no teams).
- [x] UI: `lib/api.ts` types, `ModuleEditor.vue` – row "Teams": segmented "All teams | Selected" + one checkbox per
      connection team (an explicit "All teams" instead of "none ticked = all", so unticking the last box never widens
      a module), only for team modules of a team connection with ≥ 2 tags (with one tag the choice means nothing);
      the module header shows "all teams" or its own teams; `ConnectionForm.vue` – removing a team cleans the modules (rule 4); `ConnectionList.vue`
      chips + filter; `ExportDialog.vue` passes the team, counts modules per team; `PanelView.vue` module filter;
      mocks `lib/mock.ts`.
- [x] Docs: ADR 0063, `40-connections.md` (YAML example + rules), `00-project.md` only if a module is added,
      user guide section "Team, personal and sharing" (text; the guide screenshots stay – no new image), `CHANGELOG.md`, plan index in `README.md`.

## Verification
- `tests/regression.sh` (round trip `--render-yaml` twice identical, ssh configs unchanged), `cargo fmt --check`,
  clippy `-D warnings`, `cargo test --locked`, `npm run build`.
- CLI: export logic covered by self-tests (`--self-test`); a file with module teams loads, renders and re-loads.
- UI against the mocks: module row, export dialog for team A / B / all, panel filter with two teams.
- User test: export team A and B from the app, import A's file on a second device that has B's module – B's module
  stays; colleague with an older build imports A's file (modules arrive, assignment is dropped).

## Open points
- Decisions 2, 5 and 9 were implemented as proposed (user, 2026-12-13: "implement it"); revisit after the team
  tried them.
- Should the Connect tab (main window) get the team filter too? Today only the panel and the Connections list have one.
- Connections list with a team filter: dim other teams' modules (mockup picture 3) or hide them like the panel?
