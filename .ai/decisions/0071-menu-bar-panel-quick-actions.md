# 0071 Menu bar panel quick actions and a global shortcut
**Status:** accepted (2026-12-19, with the user – nine mockups shown first). Extends 0032 (Linux panel), 0061
(navigation), 0064 (Windows tray).

**Context:** The user (2026-12-19, translated): "Implement all of them. Make it configurable where it makes sense. A
global shortcut with the plugin is fine with me too." The panel is the quick-action surface (rule 00 → UX: one click
for common tasks); the ideas were: recent connections, copy `127.0.0.1:port`, keyboard use of the search, retry of
failed rows, lock / security key state, running AI calls with Stop, Sources reviews waiting, a progress banner after
a network change, and header chips that filter Active.

**Decision:**
- **Recent** (`settings.json` → `recentConnections`, at most 12 entries `{entry, at}`): written by the app only –
  the engine reports a module tunnel that became connected (`<server>+<module>`) or a mount that became mounted
  (`<server>:mount`) as an effect (`Fx::used`, delivered after the lock like events); `settings_patch` refuses the
  key. The panel shows the newest `panel.recent` (0–5, default 3) that are not active, with a switch.
- **Copy** next to a connected forward copies `127.0.0.1:<port>` (`panel.copyButton`, on).
- **Search keys:** ↑/↓ select a hit, Return toggles it (the first hit keeps the backend path of 0061), ⌘/Ctrl+Return
  opens the terminal, ⌥/Alt+Return the Data tab with the hit's database. No setting – keys cost nothing unused.
- **Retry** on a failed tunnel / mount / module line; Attention shows "n connections failed – Retry all" from two on.
- **Lock and security key** line under the header (`panel.lockKey`, on); the key chip only when a Connect connection
  uses a security key (`Snapshot::security_key_used`).
- **AI calls running** with elapsed time and Stop (the Activity page's cancel, 0040 addendum) (`panel.aiRunning`, on).
- **Sources reviews waiting** in Attention (the sidebar's count) – opens Sources at the section.
- **Network change:** `Engine::network_run` counts the reconnect run's tunnels and mounts (done / failed / current);
  the banner (`panel.networkBanner`, on) offers **Stop** = `network_run_stop`: bumps the generation (the run thread
  stops between steps) and ends the tunnels / mounts still coming up. Never a timer – the run ends when its thread
  ends or is superseded.
- **Header chips** (tunnels, mounts, terminals, AI) replace the summary text; a click filters Active to that kind.
- **Global shortcut** (`panel.hotkey`, empty = off): toggles the panel – macOS under the status item, Windows at the
  tray icon, Linux at the mouse pointer (X11; most Wayland compositors deliver no global shortcuts to apps – the
  setting says so). Needs Command/Ctrl/Alt (a plain letter would swallow typing everywhere); a taken shortcut is
  reported in a dialog. Registration runs off the main thread (the plugin waits for it).
- **New dependency** `tauri-plugin-global-shortcut` (Tauri's own plugin, `global-hotkey` underneath) in `molecp-app`
  only, with the user's OK (ADR 0001). No frontend permission: only Rust registers.

**Consequences:** `settings.json` gains `panel` and `recentConnections`. Not verified in this session (cloud, no
desktop): the shortcut on a real macOS / Linux / Windows desktop and the panel position it opens at.

**Rejected:** recent entries written by the web view (any window could forge them); a network-run timeout (no time
heuristics, rule 15); a shortcut without a command modifier.

## Addendum 2026-12-21: sections folded, sorted, Monitor "Only problems"

**Context (translated):** "The menu bar looks too full – I'd like to fold Monitor and Recent, and change the order by
drag and drop; the order must be remembered." Also wished: something like "show only errors".

**Decision:**
- The panel's list is sections (`lib/panelSections.ts`): attention, monitor, ai, recent, favorites, active,
  connections. A click on the title folds one (`ui.panelSectionsFolded`) – the title stays with a count (Monitor: its
  counts per state, like a folder line). Connections is never folded: its title keeps pinning / folding all groups
  (user 2026-12-03).
- Drag sorting with the shared pointer helper (`lib/dragSort.ts`, ↑ / ↓ on the handle); the order is
  `ui.panelSectionOrder`. Only sections with content take part in a drag – a hidden one keeps its place next to its
  neighbours (`reorderShown`); unknown ids are dropped and a section the saved order lacks goes behind its default
  predecessor (`sectionOrder`), so later builds can add sections.
- **Only problems** (`ui.panelMonitorProblems`, a toggle on the Monitor title – a quick action, no Settings switch):
  folders with a problem (warning and worse, login missing, broken – `isProblem`) with just those checks, also under a
  folder shown as one line; hidden folders stay hidden. Nothing wrong = one "All OK" line.
- Everything is UI state in `settings.json` → `ui` – the engine keeps unknown `ui` keys, no Rust change.

**Rejected:** a Settings page for the order (a drag where the sections are is one step); folding Connections (its
title click is taken); hiding Attention in "Only problems" mode (it lists failures of checks without a folder too).

## Addendum 2026-12-22: cursor in the search field, keys everywhere in the panel

**Context (translated):** "When I click the icon in the menu bar I'd like the focus to land in the input field", with
suggestions while typing and the search keys working on them. The field was focused only by the page's `focus` event;
a click elsewhere in the panel ended the keys, and hits appearing under the resting pointer changed the choice.

**Decision:**
- Opening the panel focuses the window **and** its web view (`tray::focus_panel`); when the window reports the focus,
  Rust sends `panel-focused` to the panel only (macOS: the web view is made first responder once more, the app becomes
  active later than the call). The page's `focus` event stays as the second trigger.
- Text left from the last time is selected once per opening – typing replaces it, Return still uses it.
- Keys pressed outside the field go to the search (typing, ↑/↓, Escape; Return only when no control has the focus –
  a focused switch or button keeps its own Return).
- Only a real pointer movement chooses a hit.

Not verified in this session (cloud, no desktop): the cursor after a click on the real macOS / Windows / Linux icon.

## Addendum 2026-12-22 (2): seven improvements of panel and icon

**Context (translated):** "Suggest a few improvements for the menu bar, with mockups" – then "implement all seven".

**Decision:**
- **Header:** counts, lock and key share one line under the search; the update link is icon + version next to the name;
  the team filter sits in the title of Connections, the only section it narrows.
- **"End all"** in the title of *Running now* (section id still `active`) replaces the four footer buttons. Trade-off:
  "Unmount all" takes two clicks. `end_everything` / `connect::end_all` is the one implementation for panel and menus.
- **Each problem once:** failing checks stand in Attention with cause and "Check now"; the Monitor section leaves exactly
  the listed ones out and says "n in Attention" (not "above" – the user sorts the sections). At most three are listed, the
  others stay under their folder; while Attention is folded nothing is left out.
- **Search:** `lib/panelSearch.ts` reuses the entries of the command palette (`lib/commands.ts`). A connection that
  matches is a full row, so its modules and actions are not repeated. The backend still repeats only the first
  connection hit (`activate_first_search_result`).
- **Favorite progress:** `lib/favoriteProgress.ts`, only states the engine reports – no promise how many touches follow.
  Only one favorite is unfolded (the one started in the panel, else the first busy one). Cancel ends the waiting logins
  before the running one, else ending that one would start the next.
- **Icon** (`tray::status`): "⚠︎" whenever a connection failed. Order: touch, lock, outage (not while something comes up:
  "2/4" next to the pulse line would read as outages), active, idle. Switch `panel.statusIcon` for lock and outages.
- **"Waits for the unlock" is a fact, no guess:** the engine notes a dropped tunnel when everything but the lock allowed
  the automatic reconnect (`Tunnels::wait_for_unlock`); any status change of the tunnel ends the note. A left click on
  the icon then opens the usual unlock (`Auth::unlock_saved_values`) and reconnects. Declined = the icon stops offering
  it for these tunnels, so the panel stays reachable; Attention and the right-click menu keep the offer.
- **Right-click menu on macOS:** the Windows menu became `tray::native` for both, on the shared `tray::model`; new entries
  Lock Now and End Everything, also in the Linux menu.
- Lock and pulse line are own drawings (`icons/tray-mac-states.svg`), no SF Symbols; Linux / Windows get a red `failed`
  badge, the lock uses the orange "needs you" badge and the tooltip names the reason.

**Rejected:** showing the touch notice inside the favorite (it scrolls out of sight – the banner stays on top and names
the favorite's progress); red "failed" for a tunnel that only waits for the unlock.

Not verified in this session (cloud, no desktop): the real icons, the right-click menu and the unlock click on macOS and
Windows (type-checked with clippy for both targets).

## Addendum 2026-12-22 (3): Lock and disconnect
**Context (translated):** "End all is hard to see. I'd always like a way to lock manually. Maybe also a quick 'lock and
disconnect', like when the YubiKey is pulled. The favorites' hover lacks information, e.g. which module."

**Decision:**
- `connect::lock_disconnect` = `Auth::lock_now`, AI access off, `Engine::disconnect_everything`. The engine shares
  `end_connections` with the key removal, but ends **every** connection, not only those that log in with the key, and
  forgets dropped tunnels that waited for the unlock – the next unlock brings nothing back. No confirmation: nothing is
  lost that a login does not restore, and the point is speed.
- Always offered (panel footer independent of the lock / key line, Connect → End…, tray menus, palette, panel search):
  logins in progress and file browsers are in no counter. With the lock line off, the footer also has **Lock**.
- "End all" is a bordered button. Favorites' tooltip: `favoriteProgress::memberTip`, lines with dot, module, address,
  state (`TipLine` in `lib/tip.ts`), placed below the tile (`data-tip-anchor`) so it covers no button.
