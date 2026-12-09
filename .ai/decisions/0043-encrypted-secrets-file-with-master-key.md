# 0043 Saved secrets in an encrypted file, its master key in the OS store or a password manager
**Status:** accepted (2026-11-29, with the user), password manager source removed by the addendum 2026-11-30; an optional unlock password as a second key slot: 0059 – extends 0007 (one item, read once, timeout lock stay the rules).
Plan: `.ai/plan/2026-11-secret-vault.md`.

**Context:** Since 0007 all saved passphrases, PINs and passwords were one JSON item in the macOS Keychain / Linux
Secret Service. Planning Windows (`.ai/plan/2026-11-windows.md`) showed the limit of that: a Windows Credential
Manager item holds at most 2560 bytes. The user also asked how password managers protect their data (translated)
and proposed: "create a random, large master key, store it in the Keychain and decrypt the password file with it.
The passwords may then only be in memory, never decrypted on disk. The master key can be shown, but that always
requires unlocking. Then it could also be kept in the password manager. Maybe we could offer the password manager
directly instead of the Keychain storage?"

**Decision:**
- **File:** `secrets.bin` in the data folder (`molecp_ssh::sealed`): header `MOLECP` + version 1 + key id (8 bytes of
  SHA-256 over a label and the key) + 24-byte random nonce, then the JSON of 0007 sealed with **XChaCha20-Poly1305**
  (header = associated data). Fresh nonce on every write, written atomically with 0600 (`write_private`). Decrypted
  values exist only in memory (the vault's cache, zeroed wrappers) – never in a file, a temp file or the web view.
- **Master key:** 256 random bits from the OS, no password derivation (nothing human-chosen to stretch). Text form
  `MCPK1-` + 14 groups of four Base32 characters with a 3-byte checksum (typos are caught before a recovery).
- **Where the key lives (`KeySource`, Settings → Keychain):** the OS secret store (item account `master-key`, same
  service "MoleCP" as before – default) or a **password manager command** that prints it, run once per app run with an
  argument array, no shell, no stdin, 120 s limit, output taken when the command exits (rbw keeps an agent with the
  pipe open): 1Password `op read --no-newline op://…`, Proton Pass `pass-cli item view pass://…`, Bitwarden through
  `rbw get <item>` (the official `bw` needs a `BW_SESSION` per shell – not usable from an app), or a custom program
  with arguments. Switching to a command is accepted only when it prints the **current** key; then the key is removed
  from the OS store. Switching back writes it there again. The setting `secretKeySource` changes only through that
  checked command (`secrets_key_source`), never by a plain settings patch – a lost key would lock the file.
- **Show master key:** only after the owner authentication (`Auth::confirm_owner`: Touch ID / Mac password; Linux has
  no system API – the app's own confirmation, like the unlock after the lock). It is the one deliberate exception
  to "secrets never go to the frontend": shown on request, kept only in the component while visible, never in events,
  logs or settings. When nothing is saved yet, showing creates the key so it can go into a password manager first.
- **Never destroy on a guess:** a file whose key is missing, different (key id) or that does not authenticate is
  never overwritten and no new key is created while it exists. The vault treats it as unreadable (0007: no write
  while unread). Settings → Keychain offers **Unlock with Key** (the key must open the file; it is saved in the OS
  store, which becomes the source again) or **Discard Saved Values** (explicit, confirmed).
- **Migration:** without a file the former item (account `secrets`) is read; the first read seals it: key into the
  store first, then the file, read back and compared, then the former item is removed. Any failure keeps the former
  item (state `former`, retried on the next save); a file plus a left-over former item → the former item goes.
- "Remove All" removes the file and keeps the key (it may be in a password manager). Reset (0039) removes every item
  of the service (key and former item) and the data folder with the file.

**Consequences:**
- One format for every OS – Windows only needs a place for 32 bytes (Credential Manager / DPAPI).
- The file in backups or on another disk is useless without the key; with the key from the password manager the
  values move to a new computer (copy `secrets.bin`, then "Unlock with Key").
- Not stronger against software running as the same user: whoever may read the key item (or run the password manager
  command) can decrypt the file – like before. Linux: no per-app ACL, and showing the key has no real owner check.
- A password manager source adds its unlock to the first secret access of an app run; its prompt duration counts like
  a keychain prompt (no second Touch ID right after it).
- New dependency `chacha20poly1305` (RustCrypto, pure Rust) in `molecp-ssh` – accepted by the user with this plan.

**Rejected:** a master password typed by the user (an extra password for every colleague, contradicts auto-fill –
a password manager source gives the same protection for those who want it); password managers as the store of every
value (one CLI write per change, each manager with own sessions and prompts – too much surface in security-critical
code); AES-GCM (random 12-byte nonces need care; XChaCha's 24 bytes do not); the official Bitwarden CLI `bw`.

## Addendum 2026-11-30: no password manager source
**Context:** The user tried the Proton Pass source (translated): first install `pass-cli` separately, then put the
key into the right place by hand, then enter the reference correctly in the field – "that's a bit complicated, then
we could just as well leave the password manager out". The source added an external CLI per manager, a reference
syntax per manager, a check-then-switch flow and a command runner (PATH guessing, timeouts, agents keeping pipes
open) to security-critical code – for no protection against software running as the same user (see Consequences).
The real benefit, recovering the values after a new Keychain or on another computer, needs only a copy of the key.

**Decision:** the master key lives only in the OS secret store (macOS login Keychain; Linux whatever provides the
Freedesktop Secret Service – GNOME Keyring, KWallet, KeePassXC – the app uses the default collection, like every other
app on that desktop). The app never runs a password manager. "Show Master Key" stays (copy into any password manager
as a backup), "Unlock with Key" stays (the recovery path). Removed: `KeySource`, `KeyRunner`/`SystemRunner`,
`SealedState::CommandFailed`, `molecp_ssh::sealed::{KeyCommand, key_command, key_in_output}`, the
`secrets_key_source` command and the `secretKeySource` setting (an old value in settings.json is ignored and dropped
on the next save).

**Migration:** none automatic. A user who had switched (builds of 2026-11-29 only, never released) has the key only
in the password manager; the file then reports "master key missing" and Settings → Keychain asks for it once
("Unlock with Key" saves it in the OS store). Running the old command once to migrate would have kept the command
runner alive for a handful of testers.

Settings → Keychain names the Linux provider (`molecp_platform::secrets::store_provider`) – which program serves
the Secret Service is the desktop's choice, and a KeePassXC user should not look for "the keyring" on unlock.
