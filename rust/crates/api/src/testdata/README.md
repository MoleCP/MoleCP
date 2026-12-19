# Test certificates (fictional, test only)

Generated with OpenSSL for the self-test of `client_cert.rs` (ADR 0070): a test CA "Shop Test Root CA" and a client
certificate "Max Mustermann" (EC P-256, client authentication, valid 20 years). The keys are throwaway test keys that
protect nothing. Passphrase of the encrypted files: `Straße-1` (non-ASCII on purpose).

- `client-modern.p12` – AES-256 / PBKDF2, MAC SHA-256 (OpenSSL 3 default)
- `client-legacy.p12` – RC2-40 + 3DES, MAC SHA-1 (`openssl pkcs12 -legacy`, like older Keychain / Windows exports)
- `client.pem` + `client.key`, `client-with-key.pem` (both in one file), `client-key-enc.pem` (encrypted PKCS#8)
- `ca.pem` – the test CA
