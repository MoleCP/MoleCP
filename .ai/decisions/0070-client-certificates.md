# 0070 Client certificates from files and system stores; Monitor checks with the module logins
**Status:** accepted (2026-12-19, with the user – plan `../plan/2026-12-client-certificates.md`, mockup
`../plan/mockups/client-certificates.html`). Extends 0034 (remote MCP, addendum 2026-12-15: module logins), 0043
(secrets file), 0058 (Monitor), 0060 (API modules).

**Context:** The user (2026-12-19, translated): "I'd like it to be user-friendly – nobody should have to convert
certificates first. Plan support for .p12 and Keychain certificates." And: "Add the Monitor switch-over to the
certificate plan." Before, `mtls: yes` of an MCP / API module took only PEM files (certificate + key); colleagues get
a `.p12` / `.pfx` by mail or have the certificate in the Keychain / Windows certificate store, where the browser
finds it. Monitor checks (0058) had their own, smaller login model (none, bearer, basic, OAuth client credentials).

**Decision – client certificates:**
- **The connections file does not change.** It keeps `mtls: yes`; which certificate a user takes is a device setting
  (`apiModules` / `mcpRemote` → `TlsFiles`, for Monitor checks `monitorChecks`), keyed by the module / check – a path
  or fingerprint means nothing on another computer. Passphrases stay in `secrets.bin` (`certPass` of the login JSON).
- **Typed choice** (`engine::settings`): `ClientIdentity { File { path, key }, Keychain { sha256 }, CertStore { sha1 } }`
  and `CaChoice { System, File, Keychain { sha256 } }`. The settings keep their flat keys (`clientCert`, `clientKey`,
  `clientKeychain`, `clientStore`, `caFile`, `caKeychain`); old settings read unchanged, setting one choice clears
  the others.
- **The file kind is detected by content** (PKCS#12 DER, PEM blocks, a DER certificate), never by the extension;
  files are untrusted (they travel by mail / chat) – size ≤ 1 MB, parse errors are errors, never panics.
- **PKCS#12 (`.p12` / `.pfx`) is rewritten for every call**: `molecp_api::client_cert` (pure) reads it with
  `p12-keystore` (new dependency, the user's OK 2026-12-19, ADR 0001 – pure Rust, legacy RC2 / 3DES included) and
  writes one PKCS#12 with AES-256-CBC / PBKDF2-HMAC-SHA256 and an HMAC-SHA256 MAC under a **random passphrase that
  exists only in memory**; curl gets `cert-type = P12`, `cert`, `pass` in its stdin config. The file lies in a
  `MemFile` (Linux memfd, macOS / Windows 0600 temp file in the private temp folder, removed after the call). Old
  files (RC2-40 / 3DES from older Keychain Access / Windows exports) work although OpenSSL 3 refuses them without its
  legacy provider. The passphrase is checked when the user saves it ("wrong passphrase" right there).
- **PEM / DER are handed to curl unchanged** (`cert`, `key`, `pass`; DER with `cert-type = DER`) – a deviation from
  the plan's decision 1 ("every choice becomes one PKCS#12"): curl on OpenSSL / LibreSSL reads them itself, and
  rewriting would mean decrypting the user's key in our process only to encrypt it again.
- **macOS Keychain:** `molecp_platform::certstore` lists identities and trusted CAs without a prompt; the setting
  stores the certificate's SHA-256. The first use per app run exports the identity (`SecItemExport`, PKCS#12 – macOS
  asks) through `SecretAccess::system_prompt` (focus handling, rule 25); the export is kept in memory per certificate
  and dropped when the lock generation changes (`Auth::lock_now` counts it up) or the app quits. A background call
  (Monitor, catalog refresh) never prompts – it reports "locked". **Keep a copy** (off by default – it copies the key
  out of the Keychain): the export is sealed in `secrets.bin` as `client-cert <sha256>` (JSON `{p12, pass}`), listed
  in Settings → Logins & Keychain, so macOS asks once. Keys that cannot leave the Keychain (Secure Enclave, smart
  cards, MDM "not exportable") are shown greyed with the reason – backlog.
- **Windows: the certificate store only.** Schannel's curl takes `cert = "CurrentUser\MY\<SHA-1>"` – the key never
  leaves the store, smart cards and non-exportable keys work. The picker lists `CurrentUser\MY` certificates with a
  private key. Schannel verifies the server against the Windows store, so there is no "Own CA from the store" on
  Windows (an own CA file still works). **Certificate files are not offered there** (`client_cert::files_usable`,
  `WINDOWS_FILE`; the command refuses them too): the Windows CI runner (Server 2025, 2026-12-19) showed that
  Schannel's curl reads no PEM (`0x80092002`) and fails with every PKCS#12 – also ones OpenSSL made, with or without
  the CA inside – because it imports the key only for the call (`PKCS12_NO_PERSIST_KEY`): EC keys with
  `SEC_E_UNKNOWN_CREDENTIALS`, RSA keys in the handshake with `SEC_E_INTERNAL_ERROR`. The same certificates work once
  imported into the store (the e2e test imports them with `certutil`). The row tells the user to import the file
  (double-click) and choose it from the store.
- **Linux:** files only (no common application certificate store; NSS / PKCS#11 → backlog).
- **Own CA from the Keychain** (macOS): a trusted CA is written as PEM into a `MemFile` for `cacert`. The check is
  never switched off.
- **Errors name the next step** (`client_cert::explain_tls_error`, shared by every curl call of the gateway): the
  server wants / refused the certificate, unknown CA, key and certificate don't match, the file did not load, the
  server's certificate is not trusted ("choose its CA under Login → Own CA"), wrong host name. curl's words stay in
  brackets for the log.
- **Nothing secret reaches the web view:** the rows show name, issuer, validity (orange ≤ 30 days, red expired),
  file name and source; the passphrase only goes to Rust. Commands `cert_state`, `cert_choose`, `cert_keep_copy`,
  `cert_store_list` serve MCP / API modules and Monitor checks alike (`commands/servers/certificates.rs`).

**Decision – Monitor checks use the module logins (addendum to 0058):**
- A check's `auth` is an `HttpLogin` like an API module's – the same kinds, keys, checks and import risks, one
  implementation (rule 15): `api-key` (header / query / cookie), `bearer`, `basic`, `digest`, `ntlm`, `negotiate`,
  `oauth-client`, `aws-sigv4`, plus `mtls: yes` and the own CA. `oauth-code`, `oauth-device` and `oidc` need someone
  at a browser and are refused for a background check. `molecp_data::http_login` builds the parts (headers, query,
  cookies, curl options, certificate files); the Monitor keeps its own curl run (page text, `%{certs}`) and adds
  them. `oauth_token` moved from `monitor.rs` into `http_login.rs`.
- `monitors.yaml`: old files read unchanged (`auth: bearer`, `kind: basic`, `kind: oauth` + `scope` →
  `oauth-client` + `scopes`). The writer keeps `version: 1` and the old spelling while every check uses only the old
  kinds (an export still opens in older builds); any other login makes the file `version: 2` (older builds say
  "update" instead of misreading it).
- The saved value `monitor <id>` holds the module login JSON (secret, user, certificate passphrase); a former bare
  value is read as the secret. A check with `mtls` and no certificate chosen is blocked with "choose it in the
  check's login"; the certificate rows appear once the check is saved (they are keyed by its id).

**Addendum 2026-12-19 – Apple's curl and TLS 1.3 servers on OpenSSL 4:** the first macOS CI run on `main` failed in
every file case with `LibreSSL/3.3.6: … tlsv1 alert decode error`. Probes on the runner: Apple's `/usr/bin/curl`
(LibreSSL 3.3.6, the curl MoleCP uses first on macOS) fails against a TLS 1.3 server with OpenSSL 4.1 (Python 3.15)
whenever the server asks for a client certificate – valid RSA and EC certificates, PEM and PKCS#12 alike; the same
certificates work when the server stops at TLS 1.2, with Homebrew's OpenSSL curl, and against Apple's Python
(LibreSSL). Real servers built with OpenSSL 4 will show the same.
- **Decision:** a call that fails with LibreSSL's "alert decode error" is sent once more with `tls-max = "1.2"` in
  the curl config (`molecp_api::client_cert::retry_with_tls12`; API / MCP calls in
  `molecp_data::remote::send`, Monitor checks in `monitor::fetch`). The alert ends the handshake before curl sent the
  request, so nothing reaches the server twice; other errors are never retried. Also without a certificate: the
  decode error hides the real cause (none chosen, server not trusted → Own CA), TLS 1.2 shows it.
- Not chosen: TLS 1.2 for every call with a certificate (gives up TLS 1.3 for every working server and every
  OpenSSL / Schannel curl); preferring Homebrew curl (a Requirements entry for every macOS user of the feature).
- The e2e test makes its runtime certificates with `req -new` + `x509 -req` and an own config file – the runner's
  `openssl` is 1.1.1, which has no `req -CA` and adds its default CA extensions next to `-addext` (a doubled
  `basicConstraints` that OpenSSL 4 refuses: "unknown ca"); Apple's curl also reads no `.p12` with a non-ASCII passphrase (`mac verify failure`) – harmless,
  MoleCP hands curl the rewritten file with an ASCII passphrase.

**Consequences:** New dependencies `p12-keystore`, `x509-parser`, `base64` in `molecp-api` (pure Rust), macOS
`security-framework-sys` / `core-foundation` in `molecp-platform`. The secrets file may hold a copy of a Keychain key
(opt-in, sealed like every other value). Not verified here (needs the user's machines): the macOS export prompt
(how often, "Always Allow"), greyed MDM / Secure Enclave identities, Windows smart cards. Verified: `crates/data/tests/client_cert_e2e.rs` – the system curl against a Python server
with `CERT_REQUIRED`: on Linux (OpenSSL 3) modern and legacy `.p12`, RSA / EC keys with and without the CA in the
file, PEM pair, PEM with key inside, encrypted PEM key, own CA, wrong passphrase, missing choice, no certificate,
untrusted server; on macOS (Apple's LibreSSL curl, OpenSSL 4 server) the same file cases through the TLS 1.2 retry
(addendum 2026-12-19); on Windows the certificate store with RSA and EC keys and the refusal of files.

**Rejected:** curl reading the user's `.p12` directly (legacy algorithms fail on OpenSSL 3, no early check);
decrypting a key into a plain temp file (readable on disk on macOS / Windows); curl's Keychain support (only the
Secure Transport backend had it – removed in curl 8.15, TLS 1.2 only in Apple's curl); the OS PKCS#12 functions for
the check (three implementations of one rule, nothing on Linux); TLS inside MoleCP with a Keychain signer for
non-exportable keys (a second HTTP path next to curl – backlog, own ADR if wanted).
