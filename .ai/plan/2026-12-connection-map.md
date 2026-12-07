# Connection map (graphical view of server chains and dependencies)
Status: done in code (2026-12-07) – mockup `mockups/connection-map.html`; real app not checked on macOS / a Linux desktop yet

## Goal
User, 2026-12-06 (translated): "Plan a graphical view of the server chain / dependencies."
Which way does a login take (this computer → jump host(s) → server → database / web app / MCP server), what depends on
what ("if this jump host drops, these tunnels and mounts go with it"), and what is connected right now – at a glance,
without reading `via:` lines in the editor.

## What the graph shows (from the data that exists today)
| Node | Source |
|---|---|
| **This computer** (root, left) | – |
| Cloud entry (AWS SSM, region) | `cloud:` (ADR 0047) – a hop instead of a network route |
| Jump host | connection with `jump-host: yes` (may itself have `via` → chains of any length) |
| Server (connection) | every connection with a `host` |
| Mount endpoint on another host | mount module `endpoint` (own `host`, own `via`) |
| Targets behind a server | database / forward / tunnelled mcp modules: `target` (socket or `host:port`), local port on the edge |
| Direct targets | mcp modules reached by URL without tunnel, `folder` modules, local SQLite – hang off "This computer" |

| Edge | Meaning |
|---|---|
| SSH hop | `via` (ProxyJump) / `cloud` (ProxyCommand) / direct from this computer |
| Forward | `local-port → target` of a module (label `:33238 → mysqld.sock`) |
| SFTP | mount endpoint login (dashed, own login) |
| URL | direct MCP (warning style when `is_unencrypted_mcp_url`) |

Modules without a network target (terminal, files) are chips on the server node, not own nodes – the graph stays
readable with 50+ connections.

## Decisions
- **Where:** a view switch in the **Connect tab** – `List | Map` (`Segmented`, stored as `ui.connectView`), not a new
  main tab and not a detail window (UX preference: flat, quick actions). The map shows the same selection as the list
  (ticked for Connect, modules switched off per device left out – ADR 0053), with a toggle "All connections" for the
  whole file. Settings → Connections gets a small read-only "Path" line in the editor (`This computer → J1 → J2 →
  server`) instead of a second map – that is where `via` is edited.
- **Live status as overlay**, the same states the list shows (`Overview` store, no new polling): edges/nodes grey =
  idle, blue pulse = connecting, green = connected / mounted / master ready, orange = waiting for security key / touch,
  red = failed / dropped. A jump host is "up" while a jump master on it is ready.
- **Dependency highlight:** hover / select a node → the path to "This computer" and everything that depends on it are
  highlighted, the rest dims. A jump host's tooltip counts the dependants ("4 tunnels, 1 mount use this jump host").
  This is the main value for diagnosing "everything dropped at once" (shared jump master – see `backlog.md`).
- **Actions on nodes = the existing quick actions:** click opens a small popover with the same buttons as the row
  (`ConnectionRow` / `ModuleTunnelRow` – Connect/Disconnect per module, Terminal, Files, Mount, Data, open URL, copy
  log). No new actions, no new commands that start anything; the map is a second view of the same commands.
- **One implementation of the graph (pure Rust):** new module `molecp-core::topology` builds the graph from the
  `ConnectionsFile` / `ServerEntry` projection: nodes, edges, kinds, the chain of every node, dependants, and a
  layered layout key (column = hop depth, order inside a column by group, then by the barycenter of the parents to
  reduce crossings). Deterministic and covered by self-test cases (chain of 3 jump hosts, mount endpoint via another
  jump host, SSM entry, MCP direct + tunnelled, connection without host, forward module keys `<server>+<module>`
  matching `ServerEntry::tunnel_key`). The frontend only turns columns/rows into pixels and draws.
- **Drawing:** plain SVG + HTML nodes like `views/mcp/McpFlow.vue` (no graph library – ADR 0001, strict CSP), icons from
  `Icon.vue` / `DIcon.vue` (one icon per meaning, same as list and Data tab), light/dark via CSS tokens,
  `prefers-reduced-motion` → no pulse, only colours. Columns left → right, curved edges; pan by scrolling, zoom with
  ⌘/Ctrl + scroll, "Fit" button. Groups as faint background bands (grouping as in the list).
- **Scale:** collapse by default what is not on an active path when > ~40 nodes: a group band shows "n connections"
  and expands on click; the search field of the Connect tab filters the map too (matches + their chains stay).
- **New check found while planning:** `ConnectionsFile::problem` rejects a connection that is its own jump host, but
  not a **cycle** (`A via B`, `B via A`, longer loops) – ssh would loop through ProxyJump. `topology` needs cycle
  detection anyway → the same function becomes the check in `ConnectionsFile::problem` (import review, editor, CLI),
  with self-test cases. Shipped first, independent of the UI.
- **No hostnames leave the app:** no "export as image / Mermaid" in the first version (a picture of the map holds the
  infrastructure – easy to paste into a chat by accident). Open point below.
- No new ADR needed for the view; the cycle rule is a validation change → short addendum to ADR 0033.

## Steps
- [x] `molecp-core`: `topology.rs` – `Topology { nodes, edges }`, `Node { key, kind, label, host, column, order,
      chain }`, `dependants(key)`; jump chain resolution with cycle detection (`chain_problem`). Row in the
      `00-project.md` layout table.
- [x] `ConnectionsFile::problem` uses `chain_problem` ("jump host chain loops: A → B → A"); self-test cases in
      `core/src/self_test.rs`; ADR 0033 addendum; CHANGELOG entry.
- [x] `tests/fixtures/shop.yaml` / `edge-cases.yaml`: make sure a 2-hop chain and a mount endpoint via another jump host
      exist; `molecp-cli --print-topology <file>` (text form: one line per edge) + golden file in `tests/golden/` –
      the headless check of the graph.
- [x] App: `connect_topology` command (`commands/connect/topology.rs`) – topology of the Connect selection or the whole
      file; status stays in the existing `Overview` events (node keys = server ids / tunnel keys, joined in the store).
- [x] UI: `components/connect/ConnectionMap.vue` (layout + SVG), `MapNodePopover.vue` (reuses the row buttons),
      `List | Map` switch in `ConnectTab.vue`, `ui.connectView` in settings; `lib/api.ts` types; mock in `lib/mock*.ts`
      with the shop fixture (chain, SSM, mount endpoint, direct MCP).
- [x] Settings → Connections editor: "Path" line under `via` (from the same `chain`).
- [x] Guide: section + mock screenshot (`docs/guide`), PDF re-rendered.

## As built (2026-12-07)
- Layout (pixels) lives in `rust/ui/src/lib/topology.ts` (pure: visibility, state, rows, parents at the middle of
  their children); the tree, columns and order come from Rust. A node's state joins the overview by `server` and the
  tunnel key – no new event. Status rank for hops: connected > key > connecting > failed > idle.
- Fixture `shop.yaml`: `LabJump` now goes `via: ShopJump` (2-hop chain) – golden configs gained one `ProxyJump` line
  (intended); `tests/golden/*.topology.txt` are new.
- The editor shows the path under "Jump host" and the whole chain in the summary ("via A → B").
- Not built: collapsing big groups into one node, export of the map (open points).

## Verification
- `tests/regression.sh` (new golden `--print-topology`, cycle cases in `--self-test`), `cargo fmt --check`, clippy,
  `cargo test --locked`, `npm run build`.
- `npm run dev` against the mocks: screenshots light/dark, 5 and ~60 connections, reduced motion.
- `testenv/`: import `dev-connections.yaml` (jump host + servers behind it), connect tunnels/mount, check the overlay
  follows the states; stop the jump container → dependants turn red together.
- CPU with the map open and idle (no animation without a state change) and during a reconnect.
- Not testable here: the security-key orange state (touch) – the user checks with their key.

## Open points
- Should the **menu bar panel** get a mini version (only the active chains)? Proposal: no – the panel stays a list.
- Export of the map (SVG/PNG, Mermaid for docs) – only with a "contains hostnames" note, or with names only? Ask.
- Show the **remote side** of a target (e.g. the database host behind `host:port` on the server) as an own node or only
  as the edge label? Proposal: label only – the app does not know what is behind it.
- "All connections" also for connections not ticked for Connect – default off (the list does the same).
