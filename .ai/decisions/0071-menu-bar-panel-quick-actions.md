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
