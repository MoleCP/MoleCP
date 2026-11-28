# 0012 Menu bar as a flat panel (window style), on by default
**Status:** accepted (supersedes a first version with a native menu and submenus)
**Context:** The user wants to connect favorites with one click while the window is closed. A native menu
(menu style) needed submenus for everything, did not update while open and could not show colors;
the user found it cumbersome ("not too deep into submenus", modeled after DisplayLink Manager).
**Decision:** A menu bar item with a **panel window** below it (not a native menu): favorites as one line with "n/m"
and a switch, "Active" servers with ports, departments as hover accordion (click pins) with "connected/total", rows
with right-aligned ports/mount folder, terminal button and one switch (tunnel, or mount for SFTP-only servers). Live
progress "3/7" next to the icon. On by default.
**Consequences:** The panel sizes to its content (a scrolling list inside needs a measured height, it collapses
otherwise); state bound to the menu bar item must only be written on real changes (an endless update loop at 100 % CPU
was seen). Windows opened from the panel (Settings, main window) must activate the app – in accessory mode they open
behind other windows otherwise. On Linux a left click on the tray icon opens the same panel, a right click a flat native menu (ADR 0032); implementation:
`rust/crates/app/src/tray.rs` + `rust/ui/src/components/panel`.
**Rejected:** cascading popover submenus inside the panel (a click inside a popover may close the panel; not testable).
