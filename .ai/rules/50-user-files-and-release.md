# User files, privacy, release

## Touching the user's files
- `~/.ssh/config` may be a **symlink** (e.g. into a synced dotfiles folder). Always write through symlinks
  (`molecp_platform::fs::resolve`), back up the *content* (not the link). Never replace a link with a file.
- Ask before modifying user files outside the project (`~/.ssh/*`, synced files). Never delete the user's own
  configs (e.g. `~/.ssh/cnf/*`); deleting app-generated files is fine after checking them.
- Logs and app files (runtime folder, log folder – ADR 0041) must be `0600` / directory `0700`.
- Logs are capped (log janitor in `molecp_engine::logs`: >1 MB → last 512 KB; files untouched 7 days are deleted).
  New log files only via `EnginePaths::log_file` (→ the log folder, ADR 0041), never next to the config.
- Do not print secrets; when inspecting the Keychain only check metadata (`security find-generic-password` without `-g`).
- The team data (`connections.yaml`, `servers.yaml`, `glossary.yaml`, `user.yaml`) contains internal hostnames and
  personal data → it lives in `../MoleCP-team/`, never in this repo (`00-project.md` → Team data).
- **No hints at the employer or real systems** (user, 2026-11-25) anywhere in the repo (the team data above is outside it): code,
  comments, tests, fixtures, `testenv/`, mocks, screenshots, docs, plans, ADRs, changelog. Use neutral fictional names
  – a subscription shop (`shop`, `finance`, `sales`; plans basic/plus/pro/…), hosts under `example.com` / `.test`,
  SSH port 2222, IPs from 192.0.2.0/24, people like "Max Mustermann". No company names, product/department names,
  real ports, host patterns or schema names of the team's infrastructure – also not "anonymized" copies of them.

## Release / distribution
- `rust/build.sh` (full build) → `rust/release/`: `MoleCP.dmg` (macOS disk image, universal arm64 + x86_64, ad-hoc signed
  with hardened runtime, `ditto` keeps the signature; no ZIP since 2026-12-08 – ADR 0057), `.deb` + AppImage per Linux architecture, the guide PDF and
  `SHA256SUMS` (details in `25-rust.md`). Send it **plus** the team export (`connections_team[_<team>].yaml`, Settings → Connections → Export → Team); the colleague imports it in Settings → Connections (an empty Connect tab offers
  "Open Connections…"; the first import is saved automatically).
- GitHub Releases (ADR 0038): tag `v<version>` → the release workflow builds a draft release with the same files
  (macOS disk image named `MoleCP_<version>_macos_universal.dmg`; the app's update check (ADR 0057) links the
  files by these exact names – `molecp_core::update::Package::file_name`). The team export is never attached to it – it stays a
  separate file sent to the team.
- The macOS app is ad-hoc signed, not notarized: Gatekeeper says "cannot verify … free of malware". Fix:
  `xattr -dr com.apple.quarantine "/Applications/MoleCP.app"` or System Settings → Privacy &
  Security → Open Anyway (right-click → Open no longer works since macOS 15).
- Real fix would be a Developer ID certificate + notarization (company Apple developer account) – not available yet.
- User guide: `docs/guide/user-guide.html` (English, screenshots in `docs/guide/img` from the mock UI – never real
  hosts) → `docs/guide/render.sh` → `docs/MoleCP-User-Guide.pdf`. Ship the PDF with every release; update text and
  screenshots when the UI changes.
- Defaults for new users: tray (menu bar) icon on, open at login on (login item / autostart), Keychain auto-fill on.
- Settings → Requirements shows each external tool's status and copies its install command; keep it in sync when a
  feature needs a new tool (the app never runs `brew` or another package manager itself).
  A tool is listed only while an **active** module needs it (connection ticked for Connect, module not switched off –
  `requirements::Usage`, user 2026-12-01); a new tool gets its own `Usage` flag, never an always-shown row.
- Requirements for colleagues: macOS 14+ or a Linux desktop (see `25-rust.md`); on macOS Homebrew `openssh`
  (security keys), sshfs via macFUSE or FUSE-T for mounts (Homebrew sshfs needs `glib` – was missing once). Parallel
  ssh sessions outside the app (old Terminal setup) can collide with the app on the security key → ask colleagues to
  close them.
  FUSE-T / newer macFUSE print "fuse: daemonize requested after mount started; continuing in foreground" –
  therefore sshfs always runs with `-f` and mounts are detected via the mount table.
