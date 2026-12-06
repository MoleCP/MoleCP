# 0001 Rust + Tauri 2, OpenSSH binaries, few dependencies
**Status:** accepted (2026-10-07); Linux support and the Windows preparation: ADR 0028
**Context:** The app runs all day in the menu bar (low memory), its askpass helper is started by ssh for every prompt
(small, fast binary), it needs much OS-level code (peer check, FIDO hot-plug, mount table) and security-critical
logic (PINs, secrets, later read-only SQL), plus a UI that can grow (lists, editors). It must be buildable on the dev
Mac without Xcode and be distributed without a runtime. Fetching packages may be blocked; every dependency is code
the team has to trust.
**Decision:**
- **Rust** for all logic in a Cargo workspace (`rust/`), **Tauri 2** as app shell, UI in TypeScript (Vue 3) in the
  system web view. Pure logic in side-effect-free crates (`molecp-core`, later `-ssh`, `-sql`, `-catalog`), OS code
  only in `molecp-platform` behind traits.
- **No built-in SSH library** (`russh`, `ssh2`, libssh): the app orchestrates the **OpenSSH binaries** (`ssh`, `sftp`,
  `sshfs`) with askpass, ControlMaster and ProxyJump – only they support the team's `*_sk` security keys (ADR 0002).
- **Few dependencies:** standard library / platform first, every crate needs a reason (comment in `Cargo.toml`),
  pure-Rust crates preferred (no OpenSSL / C builds). Own minimal YAML parser and writer (`molecp-core`
  `yaml.rs` / `servers_yaml.rs`) instead of a YAML library.
- Toolchain from Homebrew (rustup, keg-only → `rust/cargo` wrapper) and Node.js for the frontend build; no Xcode.
**Consequences:** The YAML subset is limited (block style only). Verification runs headless through the CLI
(`molecp-cli --print`, `--render-yaml`, `--self-test`) against golden files in `tests/golden/`, plus `cargo test`.
A new dependency, tool or language needs the user's OK and an ADR.
**Rejected:** a macOS-only native UI toolkit (no way to other platforms); Electron (too heavy for an always-running
tray app); Go + Wails (less mature tray/multi-window support, weaker compile-time guarantees); an embedded SSH library
(no FIDO security keys); a YAML library (dependency for a small, fixed subset).

**Addendum (2026-12-06):** Replace a small library with own code only when the library then really leaves the build –
check `cargo tree -i <crate> --target all` / `npm ls <package>` first. A crate that Tauri or another library pulls in
anyway stays (own code would add maintenance without removing external code; tried and reverted with `base64`, which
Tauri brings through `reqwest` and `plist`). Never replace cryptography or OS bindings. Done: `@tanstack/vue-virtual`
(one list with fixed rows) → the file browser's `FileTable.vue` renders the visible rows itself, like the Data tab's
`ResultGrid.vue`.
