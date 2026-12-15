# 0066 AI access of logs and file sources in Connect, the menu bar and favorites
**Status:** accepted (2026-12-15, with the user) – mockup variant C (module rows). Extends 0037 (file sources), 0062
(log modules); references 0033 (modules, favorites), 0053 (modules switched off), 0063 (module teams).

**Context:** Before an AI assistant could read a log or a file source without the approval dialog, the user had to
open AI Assistants → Sources and click "Access" there. The user (2026-12-15, translated): "To access [a log] you first
have to activate access under Sources … wouldn't that rather belong in Connect, like port forwards / mounts? As it is,
it is cumbersome." Later: "Also in the menu bar panel and as a favorite. Also for the files." On variant C: "I would
like to fold logs and files when there are several … folded, one row is left. It can be unfolded or (end) access all.
The state should be remembered, also across sessions (state memory please also for folding groups)."

**Decision:**
- **AI access is a module row.** Every log module (`ai: auto | named`, not `format: table` – table logs are SQL and
  have no access) and every file source of a connection (files / named files / mount modules with `ai` not off) is a
  row under the connection in Connect and the menu bar panel, like a module tunnel or the mount: dot (grey = closed,
  orange = logging in, green = open), the "AI" field, ☆, and Access / End Access (Connect) or a switch (panel).
  "Access" is exactly AI Assistants → Sources' access (`LogAccess::refresh`, `FileAccess::access_by_user`): a click of
  the user, no approval dialog later. Local folder connections have no host and therefore no Connect row – they stay
  in Sources.
- **Two or more of a kind fold** into one row ("Logs" / "Files", `AI n/m`): Access All / End All (Connect), one switch
  that is mixed while some are open (panel), a ☆ for all of that kind. Fold rows start folded; the unfolded ones are
  remembered per window kind in the settings' `ui` (`connectAiOpen`, `panelAiOpen`). Connect groups fold too
  (`connectGroupsFolded`), the panel's pinned groups are remembered (`panelPinned`) – both across app runs.
- **Several sources log in one after another** (`commands::connect::ai::access`, a security key handles one login at a
  time); a source already logging in (another click, another window) is skipped. The running state lives in the app
  (`AppCore::ai_busy`) so every window shows it. Errors name the source and do not stop the others.
- **Favorites:** an AI member is `<server>:ai:<logs|files>` (all of that kind, also ones added later) or
  `<server>:ai:<kind>/<module>` (`molecp_catalog::favorites::ai_member`). The whole connection (`<server>`) stays
  tunnels + mount: an AI login may need a security key touch nobody asked for. "Connect all" of a favorite opens its
  AI members off the command thread (errors as an alert), "Disconnect all" ends them; they count in `n/m` like a
  tunnel (up = all covered sources open).
- **End AI access** in the Connect toolbar and the panel footer ends every open AI log / file session – also those an
  assistant opened after the approval dialog; the Data tab's own log sessions stay. Quit and Reset end them too.
- **Refresh:** `FileAccess` and `LogAccess` call a change hook on access / end; the app sends the `engine`
  `StateChanged` event, so Connect, the panel and the Linux / Windows tray reload the overview (in-memory state only –
  `FileAccess::access_states` reads no catalog file).

**Consequences:**
- The common case is one click where the user already works; Sources keeps the details (structure, catalog, limits).
- Team filter (0063) and modules switched off on this device (0053) apply to AI rows by the module's device key.
- Not done: a "Live" button on a log row (opening the Data tab's live view for that log) – the Data tab has no
  command to open a given source yet.
