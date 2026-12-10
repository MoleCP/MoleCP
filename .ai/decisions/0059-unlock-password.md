# 0059 Optional unlock password as a second key slot of the secrets file
**Status:** accepted (2026-12-09, with the user, including the `argon2` dependency) – built 2026-12-09, plan `.ai/plan/2026-12-unlock-password.md`,
mockup `.ai/plan/mockups/unlock-password.html`. Extends 0043 and revises its "Rejected: a master password typed by
the user"; 0007 (read once, never write while unread, timeout lock) stays the rule.

**Context:** Since 0043 the saved values are sealed in `secrets.bin`, the master key lives only in the OS secret
store (login Keychain / Secret Service); a copy in a password manager is a backup for "Unlock with Key". The user
asked (2026-12-09, translated) whether decrypting could work "not only over the Keychain, but also with a password
input that a password manager can fill in". 0043 had rejected a master password because it would have forced an
extra password on every colleague, and its addendum removed the password manager *command* source (an external CLI
per manager, reference syntax, a command runner in security-critical code). A typed password filled by the password
manager's own autofill needs none of that: the app shows a password field, nothing else.
The user chose (2026-12-09) to offer **both** password modes, to show the choice in the setup wizard and to keep it
changeable in Settings → Keychain.

**Decision:**
- **Three unlock modes** (Settings → Keychain → "Unlock with", setup wizard → Security):
  1. **Keychain only** – today's behavior and the default; no password exists.
  2. **Keychain or unlock password** – the key stays in the OS store; the password opens the file when the store
     is unavailable, the prompt is denied, or on another computer (the key is then written to that computer's store).
  3. **Unlock password only** – the key is **not** in the OS store; the app asks for the password once per app
     session, when a saved value is first needed (never at launch, never for the automatic catalog update).
  The mode is **derived from facts**, never stored as a plain setting: a password slot in the file + the key item in
  the store (mode 2), a slot without the item (mode 3), no slot (mode 1). Like the former `secretKeySource` (0043),
  it changes only through checked commands – a settings patch could otherwise lock the user out.
- **Key slot (like LUKS):** the master key stays the one 256-bit random key of 0043; the password does not replace
  it, it *wraps* it. `secrets.bin` format **version 2** adds slots to the header (all of it stays associated data of
  the seal): `kind = password`, `kdf = Argon2id (v0x13)`, memory / iterations / lanes, 16-byte salt, 24-byte nonce,
  the key sealed with XChaCha20-Poly1305 under the derived key (associated data: a label, the key id, the KDF
  parameters, the salt). An unwrapped key must match the header's key id. A file without slots is still written as
  version 1, so a build without this feature keeps reading it; a version-2 file is "newer version" for such a build
  and is never overwritten there (0043 rule).
- **Argon2id** (`argon2` crate, RustCrypto, pure Rust, `default-features = false`) – a new dependency (ADR 0001, the
  user's OK is part of accepting this record). Defaults 64 MiB, 3 iterations, 1 lane (≈0.3–0.8 s); the parameters
  are stored per slot, so they can be raised later. A slot outside fixed bounds (8 MiB–1 GiB, 1–10 iterations, 1–4
  lanes) is refused as damaged – a changed file must not make the app allocate gigabytes. Derivation runs off the
  main thread.
- **Password rules:** at least 12 characters, no composition rules (password managers generate long ones); the
  strength hint is length-based (no new dependency). Typed values go once from the dialog to Rust (`Secret`,
  zeroed), never back, never into logs, events, settings or diagnostics.
- **Unlock dialog:** a dialog window like the askpass dialogs (`dialog-*`, on all Spaces), headed with what needs
  the value ("Tunnel shop-db (2/2 via shop-jump)", "MCP query on shop-db"). A read-only account field
  (`autocomplete="username"`, fixed value `MoleCP unlock`) and the password field (`current-password`) let password
  managers match the entry; the window title stays stable for auto-type (KeePassXC). Return inside the password
  field unlocks; the buttons have no Return/Escape shortcut (askpass rule). "Use Keychain instead" (mode 2) and
  "Continue without saved values" (the request falls back to the normal login dialog). One unlock dialog at a time;
  requests that arrive meanwhile wait for its outcome. After "Continue without", no further unlock dialog opens by
  itself in this app run – the user unlocks from Settings → Keychain or the panel's lock.
- **Wrong password:** the slot does not open → the dialog stays with a red note; nothing is deleted, rewritten or
  counted (Argon2id's cost slows guessing). Never a reason to treat the file as damaged.
- **Timeout lock:** mode 3 forgets the master key **and** the decrypted values (a real lock – Touch ID cannot
  produce the key); the next use asks for the password. Modes 1/2 keep 0007's behavior (values stay loaded, the
  unlock is the owner authentication); in mode 2 a setting `secretLockPassword` (default off) asks the unlock
  password instead of Touch ID. On Linux, where `ask_unlock` is only the app's own confirmation, the password (when
  set) becomes the real check – also for "Show Master Key" (`Auth::confirm_owner`).
- **Mode changes** (checked commands in `molecp-auth`, each with its own self-test case):
  - 1 → 2: the key must be readable (OS prompt) + a new password → slot written, file read back with the password.
  - 2 → 3: the user types the password again (proves it before the only other copy goes), file read back with it,
    then the store item is deleted.
  - 3 → 2 / 3 → 1: the key must be unlocked; it is written to the store and read back before (→ 1) the slot goes.
  - 2 → 1: the store item is read back, then the slot is removed.
  - Change password: the current key must be unlocked **and** the owner confirmed (current password, or Touch ID in
    mode 2); new salt, new slot, read back.
  - Nothing saved yet (no file): choosing a password mode creates the key and an empty file holding the slot.
- **No Secret Service (Linux, state `Unavailable`):** today the values stay in memory only. Mode 3 needs no store,
  so it makes saving possible there; the wizard preselects it and disables the Keychain options.
- **Recovery stays:** "Show Master Key" and "Unlock with Key" (`MCPK1-…`) work in every mode; in mode 3 a recovered
  key is kept in memory and the user is asked to set a new password (it never silently enters the OS store).
  Password and key both lost → only "Discard Saved Values", as today.
- **Reset (0039):** unchanged – the slot lives in `secrets.bin`, which Reset removes with the store items.

**Consequences:**
- Colleagues who never open the setting see no change (mode 1 default, file stays version 1).
- Copying `secrets.bin` to a new computer is enough in modes 2/3 – the password opens it without the `MCPK1-…` text.
- Mode 3 protects the values against processes that may read the user's Keychain/Secret Service item (on Linux every
  process of the session can), and against a stolen, unlocked login keychain – not against malware that reads the
  app's memory or the typed password. The strength is the password's: a weak password plus a copied file can be
  guessed offline, slowed only by Argon2id.
- Whether macOS' own Passwords AutoFill offers entries inside the Tauri web view is unverified; 1Password Universal
  Autofill and KeePassXC auto-type work with any window. The dialog must stay usable by typing/pasting.
- New dependency `argon2` (+ `blake2`, `base64ct`) in `molecp-ssh`.

**Rejected:** a password instead of the random master key (changing the password would re-seal everything, and
"Unlock with Key" would break); scrypt / PBKDF2 (Argon2id is the current recommendation and memory-hard); storing the
mode in `settings.json` (could disagree with the file and the store – derived instead); a lockout after N wrong
passwords (would lock the user out by a typo loop, adds a time-based rule – `15-coding.md`); asking the password at
app launch (the app starts in the menu bar without window; values are asked when needed, as with the Keychain).

**Implementation notes (2026-12-09):**
- On another computer (file copied, no key item in that store) the derived mode is "password only" – the password
  opens the file and the key stays in memory; Settings → Keychain → "Keychain or unlock password" writes it into that
  computer's store (read back first). Nothing is written to a store by itself.
- One command sets and changes the password (`secrets_set_password { password, mode, current }`); a separate
  `secrets_change_password` was not needed. `secrets_set_mode { mode, current }` switches between the modes,
  `secrets_unlock` is "Unlock…" (Settings → Keychain, the lock indicator in the window and the panel).
- A file holding a slot but no values stays (`{}` sealed) – "Remove All" keeps the password; Reset removes the file.
- Argon2id with the defaults took ≈0.2 s in a 4-core Linux container (release build); the dev profile builds
  `argon2` / `blake2` with `opt-level = 3` so tests and debug builds do not wait seconds.
- User test 2026-12-10: the dialog works; Proton Pass does not fill it (browser-extension autofill only) – copy and
  paste. Every password field got an eye button (`components/ui/PasswordInput.vue`) at the user's request.
