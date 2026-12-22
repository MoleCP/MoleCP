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
