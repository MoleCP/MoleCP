# Unlock password for the saved values (Keychain or password / password only)
Status: done (2026-12-09) – ADR 0059 accepted incl. the `argon2` dependency; user tests open (see Verification)

## Goal
User (2026-12-09, translated): "decrypting should not only work over the Keychain – also a password input that can
be filled in with a password manager". After the mockups: "Plan both modes. Which mode is used is also shown in the
setup wizard. It can be changed later in Settings."
Mockup: `mockups/unlock-password.html` (Settings → Keychain, set password, unlock dialog with autofill, wrong
password, key slots, setup wizard → Security).

## Decisions
ADR 0059 (accepted). In short:
- Three modes: **Keychain only** (default, unchanged), **Keychain or unlock password**, **Unlock password only**.
  Derived from facts (slot in `secrets.bin` + key item in the OS store), changed only by checked commands.
- The password wraps the existing random master key in a key slot (Argon2id → XChaCha20-Poly1305) in the header of
  `secrets.bin` version 2; files without a slot stay version 1.
- Asked when a saved value is first needed (never at launch, never for automatic background work); one dialog at a
  time; "Continue without saved values" suppresses further unlock dialogs for this app run.
- Mode 3: the timeout lock forgets the key and the values. Mode 2: optional password instead of Touch ID after the
  lock. Linux: the password becomes the real owner check where it exists.
- Wrong password: never deletes or rewrites anything, no lockout.
- Rejected alternatives: see the ADR.

## Steps
- [x] User OK for ADR 0059 and the `argon2` dependency → status "accepted", row in `decisions/README.md`, 0043's
      status line points to 0059.
- [x] `molecp-ssh` `sealed.rs`: format v2 (slot list in the header, header = associated data), `PasswordSlot`
      (`wrap(key, password, salt, nonce, params)` / `unwrap(password)`), KDF parameter bounds, v1 still read and
      written while there is no slot; `Cargo.toml` `argon2 = { default-features = false }` with a reason comment.
- [x] `molecp-ssh` `self_test.rs` + unit tests: round trip, wrong password, changed salt/params/key id refused,
      params outside the bounds refused, v1 file read by the v2 reader, slot survives a rewrite of the values,
      key id mismatch after unwrap.
- [x] `molecp-auth` `sealed_store.rs`: states for mode 3 (`PasswordLocked` – file + slot, no store item: not a
      recovery case), `unlock_with_password`, mode-change operations of ADR 0059 (each reads the result back before
      removing the previous copy), password change; `SealedStatus` carries `mode` and `has_password`.
- [x] `molecp-auth` `Presenter`: `ask_unlock_password(context) -> UnlockAnswer` (password / use keychain / continue
      without / cancel); responder + vault: in mode 3 `preload` asks the presenter instead of the store; waiting
      requests share one outcome; "continue without" flag per app run; non-interactive callers (`stored_secret(…,
      false)`) never ask.
- [x] `molecp-auth` lock: mode 3 → `lock_now` drops key + vault cache; mode 2 + `secretLockPassword` → unlock by
      password; Linux `confirm_owner` uses the password when a slot exists.
- [x] `molecp-auth` `tests.rs` (scripted presenter, in-memory store): every mode change incl. failure in the middle
      (old copy kept), wrong password keeps the file byte-identical, mode 3 never touches the OS store, lock in mode 3
      forgets the key, catalog update never prompts, two parallel requests → one dialog.
- [x] `molecp-engine` settings: `secretLockPassword` (bool, default off); nothing else stored.
- [x] `molecp-app`: commands `secrets_set_password` (also changes it – no separate change command), `secrets_set_mode`,
      `secrets_unlock` (Settings / panel "Unlock…"); dialog kind `unlockPassword` in `dialogs.rs` /
      `auth_setup.rs` (answer via the existing `dialog_answer` – no new `DIALOG_COMMANDS` entry needed unless the
      dialog calls something else); diagnostics name the mode, never a value.
- [x] UI: `MasterKeyPane.vue` / `SecretsPane.vue` → "Unlock with" radio group, Set/Change/Remove, lock option;
      `SetPasswordSheet.vue` (account field readonly, `new-password`, repeat, length hint, ≥ 12 chars);
      `DialogView.vue` unlock variant (account `username` + `current-password`, Return in the field = Unlock, links
      "Use Keychain instead" / "Continue without saved values", wrong-password note); panel lock → "Unlock…" in mode 3;
      `lib/api.ts` types + `lib/mock*.ts` (dialog demo id for the unlock dialog, modes in the secrets mock).
- [x] Setup wizard (`SetupView.vue`, Security step): "Unlock saved values with" as three option cards (default
      Keychain), inline password fields for modes 2/3, Next disabled until the password is set or the choice is
      back on Keychain; Linux `Unavailable` → Keychain options disabled, mode 3 preselected; "Run Setup Again" shows
      the current mode and changes it through the same commands.
- [x] Docs: user guide section "Saved values → Unlock password" (+ screenshot from the mock UI), CHANGELOG entry,
      `00-project.md` (files: `secrets.bin` v2 note), `30-ssh-security-keys.md` → "Secret store & lock" (modes,
      lock in mode 3), `.ai/troubleshooting.md` ("The password does not open the file", "newer version" on an
      older build).

## Verification
- `tests/regression.sh` (self-test cases above), `cargo fmt --check`, clippy `-D warnings`, `cargo test --locked`,
  `npm run build`; Linux clippy via `rust/docker/linux.sh`.
- Argon2id timing with the default parameters on the slowest Mac/Linux machine at hand (target ≤ 1 s) – ≈0.2 s in
  the 4-core Linux cloud container (release); still to check on the oldest Mac.
- Mock UI screenshots of every new view (light/dark, macOS/Linux).
- Linux: `rust/docker/secret-service-test.sh` for modes 1/2; mode 3 without a Secret Service.
- **User tests (cannot be done here):** autofill in the real dialog with the user's password manager (1Password
  Universal Autofill ⌘\, Passwords app, KeePassXC auto-type); Touch ID vs. password after the lock; copying
  `secrets.bin` to a second Mac and unlocking with the password; an older build refusing a v2 file without
  overwriting it.

## Open points
- Does the macOS Passwords app offer AutoFill inside the Tauri web view (WKWebView without a website domain)? If not,
  the guide names ⌘\ (1Password) / copy-paste.
- Should "Continue without saved values" hold for the whole app run, or until the next explicit Connect click?
  (ADR draft: whole run, unlock from Settings / panel.)
- Account name: fixed `MoleCP unlock` (same password on several computers) vs. per computer.
