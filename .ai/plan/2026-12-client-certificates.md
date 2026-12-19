# Client certificates without converting: .p12 files and the system certificate store – and Monitor checks with the same logins
Status: implemented 2026-12-19 (ADR 0070) – decisions agreed by the user 2026-12-19, mockup
`mockups/client-certificates.html`. Open: the checks only the user can do (Verification) and the testenv https server.

## Goal
Translated from the user's request (2026-12-19): "I'd like it to be user-friendly – nobody should have to convert
certificates first. Plan support for .p12 and Keychain certificates."

A server that asks for a client certificate (mTLS) works in the browser through its certificate picker. MCP and API
modules (`mtls: yes`, ADR 0034 addendum 2026-12-15, ADR 0060) accept today only PEM files (certificate + key) chosen
in Connections → the module → Your settings → Login. Colleagues usually have the certificate as a `.p12` / `.pfx`
file or already in the Keychain (macOS) / the certificate store (Windows) – the browser uses it from there. Goal:
choose exactly what the browser offers, or the file as it was handed out, and it works.

Translated, 2026-12-19: "Add the Monitor switch-over to the certificate plan." – Monitor checks (ADR 0058) get the
logins of API / MCP modules, client certificates included (decision 8).

The connections file does **not** change: it keeps saying only `mtls: yes`; which certificate a user takes stays a
device setting (`apiModules` / `mcpRemote`), its passphrase stays in `secrets.bin`.

## Today (2026-12-19)
- `TlsFiles { client_cert, client_key, ca_file }` (`engine/src/settings.rs`) – PEM paths; `http_login.rs` adds the
  curl options `cert`, `key`, `pass` (from the secret store), `cacert`. The curl config goes on stdin (`-K -`), so no
  value is in argv.
- No `cert-type`: curl reads PEM. A `.p12` fails with a curl error that names nothing the user understands.
- Windows' `curl.exe` uses Schannel – a PEM certificate + key is probably not readable there at all (unverified).
- Not tested end to end: no https test server with client certificates (`backlog.md` → API modules).
- Monitor checks (ADR 0058) have their own login model (`core/src/monitor.rs` `Auth`: none, bearer, basic, OAuth
  client credentials), build the login parts themselves (`data/src/monitor.rs`) and run their own curl (it reads the
  page text and `%{certs}` for the rules). No API key, no own headers (`headers:` is refused), no Digest / NTLM /
  Kerberos / SigV4, no client certificate, no own CA. Shared today only: `monitor::oauth_token`, which the module
  logins call for their client credentials token.

## Decisions (agreed by the user 2026-12-19: the new dependency, non-exportable keys to the backlog, the optional sealed copy)

### 1. Every choice becomes one PKCS#12 for curl
**As built (ADR 0070):** only PKCS#12 files and Keychain exports are rewritten; PEM / DER files go to curl unchanged
(`cert`, `key`, `pass`; DER with `cert-type = DER`) – curl on OpenSSL / LibreSSL reads them, and rewriting would mean
decrypting the user's key in our process only to encrypt it again. Windows: no files at all – Schannel's curl fails
with every file (PEM unreadable, PKCS#12 keys not persisted); the certificate store is the only way there (ADR 0070).
Whatever the user picks – a `.p12` / `.pfx`, a PEM pair, a Keychain identity – MoleCP hands curl one PKCS#12 that it
wrote itself for this call: encrypted with AES-256-CBC / PBKDF2-HMAC-SHA256 (PBES2), MAC SHA-256, under a **random
passphrase that exists only in memory** (curl gets it as `pass` in the stdin config, with `cert-type = P12`).
- One code path for all three TLS libraries the system curl can have: LibreSSL (macOS `/usr/bin/curl`), OpenSSL 3
  (Linux, Homebrew curl), Schannel (Windows) – all read PKCS#12.
- Old `.p12` files (RC2-40 / 3DES, as exported by older Keychain Access and Windows versions) fail with OpenSSL 3
  ("unsupported" – the legacy provider is not loaded by default). Rewriting them in Rust removes that trap without
  touching the system's OpenSSL configuration.
- The file lies only in a `MemFile` (`platform/src/memfile.rs`, ADR 0052): Linux `memfd` (never on a disk), macOS /
  Windows a 0600 file in a private 0700 folder, removed when the call ends. Its content is encrypted with a key only
  the app process knows – nothing readable on disk.
- Rejected: curl reading the user's file directly (legacy algorithms, no early check, Schannel unclear); writing a
  decrypted PEM key to a temp file (plain key on disk on macOS / Windows).

### 2. Read PKCS#12 in Rust – new dependency `p12-keystore` (user's OK 2026-12-19, ADR 0001)
`p12-keystore` 0.4 (pure Rust, RustCrypto: `pkcs12`, `pkcs5`, `pkcs8`, `cms`, `der`, `x509-parser`; legacy
algorithms behind features `rc2` / `des`; reads and writes). `aes`, `cbc`, `hmac`, `sha2` are already in the tree;
new are mainly `x509-parser` (+ `nom`), `der`, `cms`, `rc2`, `des`, `rand`. No C code – cross builds stay as they are.
- Gives the details the picker shows (subject, issuer, valid from/until, key type), checks the passphrase **when the
  user saves it** (like a key passphrase is checked locally before it is cached – rule 30) and writes the normalized
  file of decision 1.
- Alternative without a new crate: the OS functions (macOS `SecPKCS12Import`, Windows `PFXImportCertStore`) for the
  check and the details, curl reads the original file. Linux would get no check and no legacy files; three
  implementations of one rule (rule 15: one implementation per rule). Not recommended.
- Limits like for API descriptions (ADR 0060): file size (≤ 1 MB), nesting depth, number of bags; the file is
  untrusted input (it travels by mail / chat).

### 3. macOS Keychain: list identities, export once per app run
- **curl cannot use the Keychain itself any more:** only the Secure Transport backend accepted a Keychain identity
  name in `--cert`; curl removed that backend in 8.15.0 (2025). Apple's `/usr/bin/curl` still has it as a second
  backend today (`CURL_SSL_BACKEND=secure-transport`), but it is TLS 1.2 only and may disappear with any macOS update
  → rejected.
- Instead: `molecp-platform` lists the identities of the user's keychains (`SecItemCopyMatching`,
  `kSecClassIdentity` – `security-framework` is already a dependency); listing certificates needs no Keychain
  prompt. The picker shows name, issuer, valid until; the device setting stores the certificate's SHA-256
  fingerprint (labels are not unique, a renewed certificate gets a new fingerprint → "not found, choose again").
- First use per app run: `SecItemExport` as PKCS#12 → macOS asks ("MoleCP wants to export key …") through
  `focus::keep` (rule 25: system prompts). The exported data stays **in memory only** (encrypted under a random
  passphrase) until the timeout lock or quit – the lock forgets it like the other remembered secrets (`Auth::lock_now`).
- Keys that cannot leave the Keychain (Secure Enclave, smart card / CryptoTokenKit, many MDM / SCEP profiles that set
  "not exportable") cannot be used through curl. The picker shows them greyed with "This key can't leave the
  Keychain – MoleCP can't use it yet" (backlog – user 2026-12-19). Supporting them needs TLS inside MoleCP with the key signing in the
  Keychain (a local bridge, e.g. rustls with a custom signer) – a second HTTP/TLS path next to curl (ADR 0034) and a
  much larger change → backlog, own ADR if wanted.
- **Keep a copy** (user 2026-12-19): a checkbox under the chosen Keychain certificate, off by default – the exported
  PKCS#12 is sealed in `secrets.bin` (entry `client-cert <SHA-256>`, protected like every other saved value, listed
  in Settings → Logins & Keychain → Saved), so macOS asks once instead of every app run. Off by default because it
  copies the key out of the Keychain. Several modules with the same certificate share one export / one copy.
- Open: whether macOS offers "Always Allow" for the export prompt or asks for the login password every app run
  (verify on the dev Mac).

### 4. Windows certificate store: Schannel uses it directly
- Windows' `curl.exe` (Schannel) accepts `cert = "CurrentUser\MY\<SHA-1 thumbprint>"`: the key never leaves the
  store, non-exportable keys and smart cards work (Windows asks for the PIN itself). No export, no `MemFile`.
- `molecp-platform` (Windows FFI, `windows-sys` `Win32_Security_Cryptography`) lists `CurrentUser\MY` certificates
  that have a private key and allow client authentication (EKU), same picker as on macOS. Stored: store + thumbprint.
- Only when the found curl is Schannel (`curl -V`); a different curl on `PATH` is not used anyway
  (`tools::curl_candidates` takes System32 first).

### 5. Linux: files only
There is no common certificate store for applications: the Secret Service keeps secrets, not identities; browsers
use their own NSS databases (`~/.pki/nssdb`, Firefox profiles); smart cards go through PKCS#11. Linux gets `.p12` /
`.pfx` / PEM files. NSS database and PKCS#11 → backlog.

### 6. The server's CA from the Keychain too
A server that wants a client certificate is usually internal, and its TLS certificate then comes from an internal CA
that the browser trusts through the Keychain / Windows store – the system curl on macOS (LibreSSL) and Linux reads
only its CA file. "Own CA" gets the same choice: **File…** or **From Keychain…** (certificates of the user's keychains
marked as trusted; public data, no prompt – exported as PEM into a `MemFile` per call). Windows: Schannel already
verifies against the Windows store – no "From store" needed there. The check is never switched off (as today).

### 7. Device setting model
`TlsFiles` gets a typed choice instead of a bare path (old settings still read: `clientCert` / `clientKey` → `File`):
```rust
enum ClientIdentity {
    File { path: String, key: Option<String> }, // .p12/.pfx, or PEM cert (+ key file unless inside)
    Keychain { sha256: String },                // macOS
    CertStore { store: String, sha1: String },  // Windows, store "CurrentUser\MY"
}
```
The file kind is detected **by content** (PKCS#12 DER, PEM blocks, DER certificate), never by extension. A file is
read when the user picks it (to show the details and check the passphrase) and again for every call (the user may
replace it – details refreshed, "the file changed" when the fingerprint differs).

### 8. Monitor checks use the module logins (`HttpLogin`)
- A check's `auth` becomes an `HttpLogin` – the same kinds, keys, checks and import risks as an API module, one
  implementation (rule 15): `api-key` (header / query / cookie), `bearer`, `basic`, `digest`, `ntlm`, `negotiate`,
  `oauth-client`, `aws-sigv4`, plus `mtls: yes` and the own CA. `molecp_data::http_login` builds the parts (headers,
  query, cookies, curl options, certificate `MemFile`s) for the Monitor too; the Monitor keeps its own curl run (page
  text, `%{certs}`, write-out) and adds those parts to its stdin config. `oauth_token` moves from `monitor.rs` into
  `http_login.rs` (both use it; the Monitor keeps its token per check in memory as today).
- Not for a background check: `oauth-code`, `oauth-device`, `oidc` (and MCP's own `oauth`) need someone in a browser –
  the editor does not offer them, a file with them is refused with that reason. (A later option: log in once on
  click and let the check live on refresh tokens, "Log in again" when they end – only if asked for.)
- `monitors.yaml`: the `auth:` block takes the module keys (`kind`, `key-in`, `key-name`, `user`, `token-url`,
  `client-id`, `scopes`, `region`, `service`, `mtls`). Old files stay readable: `auth: bearer`, `kind: basic`,
  `kind: oauth` (+ `scope`) → `oauth-client` (+ `scopes`). The writer keeps `version: 1` and the old spelling as long
  as every check uses only the old kinds, so an export still opens in older builds; a check with a new kind makes it
  `version: 2` (older builds then say "update MoleCP" instead of misreading it).
- Saved values: the entry `monitor <id>` holds the same JSON as a module login (key, password, client secret, AWS
  keys, certificate passphrase, a user name for basic / digest / NTLM); a former bare value is read as the secret.
  Never in `monitors.yaml` or an export (as today).
- Certificate and CA choice of a check are device settings like a module's (`monitorChecks` in `settings.json`, keyed
  by the check id – a fingerprint or path means nothing on another computer); an export / a template copy never takes
  them over, an imported check with `mtls: yes` stays paused until a certificate is chosen (import review names it).
- Hosts: values are sent only to the check's URL host and, for `oauth-client`, its token URL (as today); the import
  review and AI proposals (ADR 0065) flag a token URL on another host like a module's.
- The Monitor's MCP tools (`monitor_status`, `monitor_page`) and the AI proposal path read / validate the new keys
  with the same checks as an import.

## UX (Connections → the module → Your settings → Login; same in AI Assistants → Sources → APIs / Remote Servers)
Mockup: `mockups/client-certificates.html` (8 screens: choice menu, Keychain picker, chosen certificate with Own CA
and "Keep a copy", file variants, the macOS prompt + saved entry, Windows store picker + Linux, messages, the
Monitor's check editor with the module logins).
- **Certificate** row: `Choose…` opens a small choice (icon + text, rule 00): **File…** (`.p12`, `.pfx`, `.pem`,
  `.crt`) and, on macOS / Windows, **From Keychain…** / **From Certificate Store…**.
- The store picker is a compact list like the browser's: name (CN), issuer, "valid until", greyed entries with the
  reason (expired, no key, key can't leave the Keychain); search field with `|` alternatives (`lib/search.ts`).
- After the choice the row shows: name · issuer · valid until (orange ≤ 30 days, red expired) and where it comes from
  (file name / "Keychain" / "Certificate Store"). The **Key** field appears only for a PEM certificate without key;
  the **Key passphrase** field only where one is needed (PKCS#12 / encrypted PEM key) – checked on save: "wrong
  passphrase" right there, not at the first AI call.
- **Test Login** separates the errors: certificate not found any more (renewed / removed), passphrase wrong, the
  server refused the certificate (TLS alert `certificate_required` / `bad_certificate` / `unknown_ca`), key and
  certificate don't belong together (curl 58), server's own certificate not trusted → "Choose its CA under Own CA".
- No change for the team: the connection editor keeps the single "client certificate" checkbox.
- Monitor → New / Edit Check → **Login**: the same kinds as an API module (grouped: none · key / token · user +
  password · OAuth client credentials · AWS) with their fields, the secret field(s), **client certificate** checkbox
  with the same Certificate / Own CA rows and pickers, and **Test** as today (one request with the login).

## Steps
- [x] Mockup `mockups/client-certificates.html` (2026-12-19).
- [x] ADR 0070 "Client certificates from files and system stores" (decisions 1–7, the rejected options, the
      dependency, the optional sealed copy).
- [x] Pure module for PKCS#12 / PEM (format detection, limits, details, passphrase check, normalized PKCS#12 with a
      random passphrase) – home: `molecp-api` (`api/src/client_cert.rs`; it already holds HTTP request building) or a
      small new pure crate; self-test cases in that crate's `self_test.rs`: modern / legacy (RC2, 3DES) PKCS#12, PEM
      pair, PEM with key inside, encrypted PEM key, wrong passphrase (error, no panic), cut / oversized / deeply
      nested files refused, certificate without key refused, round trip normalized → parsed again.
- [x] `molecp-platform`: `certstore.rs` (trait `ClientIdentities`: list identities, list trusted CAs, export one
      identity as PKCS#12, export a CA as PEM) – macOS via `security-framework`, Windows via `ffi/windows.rs`
      (list only), Linux returns an empty list ("not offered"); `MemFile` reused, folder name added to Reset
      (`core/src/reset.rs`, `data/src/reset.rs`) if a new one is needed.
- [x] `engine/src/settings.rs`: `ClientIdentity` + CA choice, reading the old `clientCert` / `clientKey` keys; tests.
- [x] `data/src/http_login.rs`: build the curl options per call (`cert-type = P12`, `cert`, `pass` / Schannel store
      path, `cacert` from a `MemFile`); the `MemFile`s live in the request parts until curl ended; Keychain export
      cached per app run (one per certificate), dropped on lock / quit; "Keep a copy" seals it in `secrets.bin`
      (`molecp_ssh::secrets::label` + Settings → Logins & Keychain list); the Monitor takes the same parts (decision 8).
- [x] Error mapping for Test Login and AI calls (curl exit 35 / 56 / 58 + stderr, TLS alerts) with the next step.
- [x] App commands (`commands/servers/module_login.rs`): pick file (filter extended), list store identities / CAs,
      choose one, details of the current choice; nothing secret to the web view (the passphrase only goes to Rust).
- [x] UI: `ModuleLogin.vue`, `ApiModuleCard.vue`, a picker component; `lib/api.ts`, mocks (`lib/mock.ts`) with
      Keychain / store entries incl. greyed ones; icons in `Icon.vue` (certificate, keychain).
- [ ] (not done – nothing certificate-related is in the diagnostics yet) Diagnostics ("Copy Diagnostics"): kind of choice and validity only – never the passphrase, a path's content or
      a fingerprint list of the Keychain.
- [ ] (open – the e2e test covers curl locally) Test server: `testenv/api` over https with an own test CA that requires a client certificate; `setup.sh`
      generates CA, server certificate, client certificate as PEM, modern `.p12` and legacy `.p12`
      (`openssl pkcs12 -legacy`), a check in `check_all`, README row (closes the backlog item).
- [x] End-to-end test in `crates/data/tests` against a local https server (Python `ssl` with `CERT_REQUIRED`, like
      `remote_e2e.rs`): every file kind succeeds, a wrong certificate is refused with the right message.
- [x] Monitor (decision 8): `core/src/monitor.rs` – `Auth` → `HttpLogin`, reader for old and new `auth:` spellings,
      writer with version 1 / 2, import review + proposal risks; self-test cases (old files read unchanged, browser
      kinds refused, round trip, an export of old kinds stays version 1); `tests/golden/monitors.render.yaml` stays unchanged for
      the existing fixture, a second fixture covers the new kinds.
- [x] `data/src/monitor.rs`: login parts from `http_login`, `oauth_token` moved there, secrets as module JSON (old
      bare value read), certificate / CA choice from `monitorChecks`, a check with `mtls` and no certificate =
      blocked "choose a certificate" (like a missing login), the TLS error messages of this plan in the check's state.
- [x] Monitor UI: `components/monitor/CheckEditor.vue` (login kinds + fields like `HttpLoginFields.vue`, reuse it where
      it fits; certificate rows shared with `ModuleLogin.vue`), `lib/api.ts`, mocks; ADR 0058 addendum in ADR 0070.
- [x] Docs: user guide (MCP + API login sections, Monitor login; no new screenshot yet), `CHANGELOG.md`,
      `40-connections.md` (comment on `mtls: yes`), `00-project.md` layout rows for new modules, `backlog.md`
      (non-exportable keys, Linux NSS / PKCS#11).

## Verification
- `tests/regression.sh`, `cargo fmt --check`, clippy `-D warnings` (also `--target x86_64-pc-windows-gnu`),
  `cargo test --locked`, `npm run build`.
- Monitor: an existing `monitors.yaml` (all four old kinds) loads, runs and saves unchanged (`cmp`); a check per new
  kind against `testenv/api` (API key header / query, digest, client certificate, own CA); a background run never
  prompts (locked secrets = "locked" state, as today).
- curl matrix with the test server, one request per file kind: macOS `/usr/bin/curl` (LibreSSL), Homebrew curl
  (OpenSSL 3), Linux distribution curl (OpenSSL 3; GnuTLS where a distribution uses it), Windows `curl.exe`
  (Schannel – PKCS#12 file and store path).
- Linux: no file with key material in `/tmp` or the runtime folder during a call (`ls -la /proc/<pid>/fd` shows the
  memfd); macOS / Windows: the temp file is gone after the call and its content does not open without the in-memory
  passphrase.
- Must be tested by the user (cannot be tested here): macOS Keychain prompt on export (how often, "Always Allow"?),
  an MDM-installed / non-exportable identity is shown greyed, a Windows smart card certificate, the real server.

## Open points
- The mockup's review by the user (wording, where "Keep a copy" sits, the greyed entries).
- Browsers preselect certificates by the CA names the server sends; MoleCP could probe the server and put matching
  certificates first – only if lists get long.
