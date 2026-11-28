# 0013 Dock icon only with an open window; open at login by default
**Status:** accepted
**Context:** With the menu bar icon the app keeps running after the window is closed (tunnels/mounts stay up); a Dock
icon of an app without window confused users. Colleagues should have the app available after login.
**Decision:** Activation policy Accessory (Tauri `ActivationPolicy`) when the last titled non-panel window closes (menu bar mode),
Regular again when a window becomes key or before opening one. "Open at login" as a login item
(default on, registered at launch; status/approval hint in Settings; Linux: XDG autostart – `molecp-platform`
`autostart.rs`).
In menu bar mode the app also **starts without window** (also at login): the main window is created hidden and the
policy set to accessory – except on the first start (no servers file) or with "Show window at
launch". Launching the app again (reopen) or "Open Window" brings the window back.
**Consequences:** Without the menu bar icon closing the window still quits the app.
