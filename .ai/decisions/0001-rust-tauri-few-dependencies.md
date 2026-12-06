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

**Addendum (2026-12-06):** Code instead of a crate where we use only a small, stable part and the result is easy to
check: the `base64` crate (in `molecp-ssh` for two functions) was replaced by the one implementation in
`molecp_core::text` (`base64`, `base64url`, strict `decode_base64` – padding required and canonical, fixed by
self-test cases). It removed the third base64 variant too (an own encoder already existed in `molecp-core` and
`molecp-catalog`). The pure crates, the CLI and the askpass helper no longer pull it in; the app still has it through
Tauri. Cryptography (`sha2`, `chacha20poly1305`) and OS bindings stay crates – never copy or rewrite those.
