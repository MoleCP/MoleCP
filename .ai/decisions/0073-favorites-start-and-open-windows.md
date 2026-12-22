# 0073 Favorites connect and open their windows, edited beside the list
**Status:** accepted (2026-12-22, with the user – ten proposals, five overall concepts, then detailed mockups). Builds on
0033 (members), 0066 (AI members), 0071 (progress), 0072 (Connect page). Replaces the favorites tiles of 0072 and the
☆ list with its **Group** choice.

**Context (translated):** "How can the favorites in Connect be improved? It is also about how modules get into the
favorites and how favorites are managed." – "I find it exciting to open terminal and other windows through favorites."
– "A click on the tile connects everything, and the dropdown comes only with a click on ▾."

**Decision:**
- **Tile:** a click anywhere connects what is missing and opens the favorite's windows; everything up → the windows come
  to the front again. It never ends anything. The tip says before the click how many windows open. Only **▾** opens the
  list: one line per module with connect / end and its window, below **Connect rest** / **Cancel** / **Show all
  windows** / **End connections**. Ending ends connections only, windows stay (user).
- **Order and windows are part of the favorite:** `serverIDs` start top to bottom, `open` lists the entries whose
  window opens (Data, browser, Finder), `openWindows` says when: `together` (default, at the end – also when one
  failed), `each`, `manual`. Asked for as an option: "could be annoying when suddenly 5 windows open". Favorites from
  before have no windows until the user chooses some.
- **New entries** `<id>:terminal` and `<id>:files[/<name>|/mount]`: the login **and** the window. They are never part
  of a whole connection – its members stay tunnels and mount, so existing favorites do nothing new.
- **Three ways to add:** drag a chip / terminal / file browser button onto a tile (zones "Connect only" and
  "Connect + window"), the ☆ of a row, or the editor. Taking one module out of a broader entry, or giving it a window,
  splits that entry into its modules.
- **Editor** in the place of the details pane (same width rule): while it is open the rows show everything a favorite
  can start as written-out chips and nothing connects – a click on a tile chooses the favorite to edit. Changes are
  saved at once; **Cancel** exists only for a new favorite and deletes it.
- **Run** (`molecp_catalog::favorite_run`, pure; driven by `commands/connect/favorites.rs`): neighboring tunnels start
  together (the engine queues their logins), everything else after what is before it settled. A step waiting for the
  security key holds nobody back. Decided on states only, no time rule. Cancel, End everything, Lock and disconnect and
  the removal of the key end the run – nothing opens afterwards.
- **Progress counts modules** everywhere (tile, panel, menus) – `favorites::modules_of` in Rust, `favModules` in
  `lib/favorites.ts` as its twin.
- The menu bar panel and the icon's menu start favorites the same way, windows included; there is no editing there.

**Rejected:** a tile click that disconnects when all is up (one click too many ended work), the ▾ list on hover, HTML5
drag and drop (taken over by Tauri / WebView2, as in ADR 0061), promising the number of touches (ADR 0071).
