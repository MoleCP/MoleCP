# Encrypted secrets file with a master key (password manager optional)
Status: in progress (2026-11-29) – implemented on branch `feat/secret-vault`, user test at work pending. Decision:
ADR 0043.

## Goal
"Create a random, large master key, store it in the Keychain and decrypt the password file with it. The passwords may
then only be in memory, never decrypted on disk. The master key can be shown, but that always requires unlocking.
Then it could also be kept in the password manager. Maybe we could offer the password manager directly instead of the
Keychain storage?" – and: "let's implement it including B" (B = the password manager holds the master key, not
every value). (translated)

## Decisions
See ADR 0043: XChaCha20-Poly1305 file `secrets.bin`, 256-bit random key with a checksummed text form, key in the OS
store or printed by a password manager command (1Password, Proton Pass, Bitwarden via rbw, custom), switching
checks the key, showing it needs the owner authentication, a file without its key is never overwritten (recovery
or explicit discard), migration from the former single item.

## Steps
- [x] `molecp-ssh` `sealed.rs`: format, key, key text, commands, unit tests + self-test cases (`sealed: …`).
- [x] `molecp-platform` `SecretStore`: `delete_item`, account-specific `exists`; `Arc<T>` impl.
- [x] `molecp-auth` `sealed_store.rs`: `SealedStore` (vault store), migration, recovery, discard, sources,
      `SystemRunner`; `Auth::confirm_owner`, `key_store_id`, `secret_items_exist`.
- [x] Settings `secretKeySource` (blocked in `settings_patch`), app start, commands `secrets_master_key`,
      `secrets_recover`, `secrets_discard`, `secrets_key_source`, Reset removes the key.
- [x] UI: Settings → Keychain → "Master key" (`MasterKeyPane.vue`), mocks.
- [x] Docs: ADR 0043, rules, troubleshooting, changelog, guide text.
- [ ] User test on the work Mac (below); guide screenshot + PDF with the next release.

## Verification
- Automatic (Linux container): unit tests of `sealed` and `sealed_store` (migration, missing/wrong key never
  overwritten, recovery, discard, command source incl. a command whose child keeps stdout open), self-test, clippy
  (Linux + macOS cross-check of `molecp-platform`/`molecp-auth`), Secret Service round trip with `delete_item`,
  regression suite, UI build + mock UI click-through.
- Not tested here (needs the user): real macOS Keychain (migration of the existing item, Touch ID before showing the
  key), real password manager CLIs.

### Test on the work Mac
1. Install the branch build, start, use a saved passphrase/PIN once → the former item is migrated: Keychain Access
   shows "MoleCP – master key of the secrets file", `~/Library/Application Support/MoleCP/secrets.bin` exists, the
   former "MoleCP – SSH key passphrases" item is gone.
2. Settings → Keychain → Show Master Key → Touch ID → key shown, Copy works.
3. Put the key into 1Password, choose "1Password (op)" with `op://<vault>/<item>/<field>` → Use. The Keychain item
   disappears. Quit + start → first login asks 1Password once.
4. Recovery: switch back to Keychain, delete the key item in Keychain Access, restart → Settings shows the red note;
   "Unlock with Key" with the key from 1Password brings the entries back.

## Open points
- Key rotation ("new master key") – backlog.
- Windows: the key item needs Credential Manager / DPAPI (32 bytes) – `2026-11-windows.md`.
