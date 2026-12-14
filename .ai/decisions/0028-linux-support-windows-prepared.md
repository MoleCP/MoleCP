# 0028 Linux support with (almost) the same feature set; Windows prepared, not built
**Status:** accepted (2026-11-21), done – extends 0001. Plan: `.ai/plan/2026-11-linux.md`. Windows: ADR 0064 (2026-12-13).

**Context:** The app should also run on Linux with (almost) the same feature set, later maybe on Windows. The stack
(Rust + Tauri 2, ADR 0001) runs on all three; what differs is the OS layer: secrets, tray, security key hot-plug,
askpass peer check, mounts, autostart, notifications, packaging.

**Decision:**
- Same code base and UI; OS code only in `molecp-platform` (`cfg(target_os = …)` nowhere else, minimal window tweaks
  in `molecp-app`). The OpenSSH binaries stay (`ssh`, `sftp`, `sshfs`), so security keys (`*_sk`), PIN logic and the
  lessons of ADR 0002–0027 stay valid on Linux.
- **Linux secrets:** Freedesktop **Secret Service API** over D-Bus (gnome-keyring, KWallet from KDE Frameworks 5.97,
  KeePassXC). One item like on macOS (same JSON, label "MoleCP"). No Secret Service → secrets only for the
  session (in memory), **never** a plaintext file.
- **Linux tray:** StatusNotifierItem + DBusMenu (what KDE, the GNOME AppIndicator extension, XFCE, Cinnamon and Qt's
  `QSystemTrayIcon` use). The panel becomes a flat native **menu** on Linux (no custom panel window: SNI menus are
  drawn by the desktop shell, Wayland does not allow positioning a window at the tray icon). macOS keeps the panel
  window under the menu bar icon (ADR 0012). *Superseded by ADR 0032: a left click opens the panel window, the
  native menu stays on the right click.*
- **Packaging:** `.deb` + AppImage (x86_64 and arm64), built in Docker (`rust/build.sh --linux`).
- **Windows is not built now**, but nothing may block it: OS-specific code only behind platform traits
  (`platform/{macos,linux,windows}`), no Unix-only assumptions outside them. On Windows shared connections
  (ControlMaster) may be dropped – Win32-OpenSSH has no multiplexing; every tunnel/terminal/browser then logs in on
  its own (decided by the user: "If in doubt, I do without the shared connection on Windows" – translated).

**Consequences:**
- Behavior that does not exist on Linux: Touch ID unlock (→ own password dialog / Secret Service prompt), Dock icon
  handling, the menu bar panel (→ tray menu). GNOME needs the "AppIndicator and KStatusNotifierItem Support"
  extension (preinstalled on Ubuntu) – a Requirements entry.
- On Linux every process of the user session can read Secret Service items (no per-app ACL like the macOS
  Keychain) – the app's own timeout lock and "use without asking" setting stay important; documented for users.
- Settings and data follow XDG (`~/.config/molecp/`, `~/.local/share/molecp/`, sockets in `$XDG_RUNTIME_DIR`);
  `~/.ssh/molecp/` for ssh files on both.
- GUI, tray, FUSE, uevents and security keys need a real Linux desktop for testing; Docker covers build, unit tests
  and the regression suite.

**Rejected:** Qt for the Linux tray menu (a second GUI toolkit and event loop next to GTK/WebKitGTK in one process –
SNI/DBusMenu gives the same native menu); Tauri's own tray on Linux (libayatana-appindicator, no click events);
Flatpak/Snap (the sandbox breaks ssh/sshfs/FUSE/sockets).
