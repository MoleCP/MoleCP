//! Client certificates of API / MCP modules and Monitor checks (ADR 0070), pure: what a chosen file is (PKCS#12 or
//! PEM – by its content, never by the extension), the details the picker shows (name, issuer, validity, SHA-256
//! fingerprint, client login allowed), the passphrase check when the user saves it, and the PKCS#12 that curl gets.
//!
//! curl is handed one PKCS#12 per call that MoleCP wrote itself – AES-256 / PBKDF2 with HMAC-SHA256, under a random
//! passphrase that only the app process knows: every TLS library of a system curl reads that (`LibreSSL`, OpenSSL 3,
//! Schannel), also when the user's file is an old RC2 / 3DES export that OpenSSL 3 refuses without its legacy
//! provider. PEM files go to curl as they are (as before ADR 0070).
//!
//! Every file is untrusted input (certificates travel by mail and chat): size-capped before parsing, errors are
//! values, never panics.

use std::fmt;

use base64::Engine as _;
use p12_keystore::{EncryptionAlgorithm, KeyStore, KeyStoreEntry, MacAlgorithm, Pkcs12ImportPolicy};
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use x509_parser::prelude::{FromDer as _, X509Certificate};

/// Largest certificate file read (a client PKCS#12 with its chain is a few KB).
pub const MAX_FILE_BYTES: usize = 1024 * 1024;

/// Days before the end of validity from which a certificate counts as "expiring".
pub const EXPIRING_DAYS: i64 = 30;

/// PBKDF2 / MAC iterations of the PKCS#12 written for curl: its passphrase is 192 random bits, so iterations add no
/// protection – a low count keeps each call cheap.
const NORMALIZED_ITERATIONS: u32 = 2048;

/// What a chosen file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    /// PKCS#12 / PFX (`.p12`, `.pfx`): certificate, chain and key, usually encrypted.
    Pkcs12,
    /// PEM text: certificates, maybe the key.
    Pem,
    /// One DER certificate (no key).
    Der,
}

/// Why a certificate file or store entry cannot be used – shown to the user as is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertError {
    TooLarge,
    /// Neither PKCS#12, PEM nor a DER certificate.
    Unknown,
    /// The passphrase does not open the PKCS#12 file (or none was given).
    WrongPassphrase,
    /// A PKCS#12 file without a private key next to its certificate.
    NoKey,
    /// No certificate in the file.
    NoCertificate,
    Unreadable(String),
}

impl fmt::Display for CertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "the file is larger than 1 MB – not a certificate"),
            Self::Unknown => write!(f, "not a certificate file (PKCS#12 / .p12 / .pfx or PEM)"),
            Self::WrongPassphrase => write!(f, "the passphrase does not open the file"),
            Self::NoKey => write!(f, "the file holds no private key for its certificate"),
            Self::NoCertificate => write!(f, "the file holds no certificate"),
            Self::Unreadable(e) => write!(f, "the file cannot be read: {e}"),
        }
    }
}

/// The details of one certificate (public data).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CertInfo {
    /// The subject's common name, else the whole subject.
    pub name: String,
    pub subject: String,
    /// The issuer's common name, else the whole issuer.
    pub issuer: String,
    /// Unix seconds.
    pub not_before: i64,
    pub not_after: i64,
    /// SHA-256 of the DER certificate, lowercase hex – how a store entry is remembered (names are not unique).
    pub sha256: String,
    /// The certificate may log in a client: no extended key usage, `anyExtendedKeyUsage` or `clientAuth`.
    pub client_auth: bool,
    /// A CA certificate (basic constraints).
    pub ca: bool,
}

/// Where a certificate stands in its validity at `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state", content = "days")]
pub enum Validity {
    Valid,
    /// Fewer than `EXPIRING_DAYS` days left (the number of whole days).
    Expiring(i64),
    Expired,
    NotYetValid,
}

impl CertInfo {
    /// Reads one DER certificate.
    pub fn of_der(der: &[u8]) -> Result<Self, CertError> {
        let (_, cert) = X509Certificate::from_der(der).map_err(|_| CertError::NoCertificate)?;
        let common = |name: &x509_parser::x509::X509Name<'_>| {
            name.iter_common_name()
                .next()
                .and_then(|cn| cn.as_str().ok())
                .map(str::to_owned)
                .filter(|cn| !cn.trim().is_empty())
                .unwrap_or_else(|| name.to_string())
        };
        let client_auth = match cert.extended_key_usage() {
            Ok(Some(eku)) => eku.value.any || eku.value.client_auth,
            Ok(None) => true,
            Err(_) => false,
        };
        Ok(Self {
            name: clean(&common(cert.subject())),
            subject: clean(&cert.subject().to_string()),
            issuer: clean(&common(cert.issuer())),
            not_before: cert.validity().not_before.timestamp(),
            not_after: cert.validity().not_after.timestamp(),
            sha256: fingerprint(der),
            client_auth,
            ca: cert.is_ca(),
        })
    }

    pub fn validity(&self, now: i64) -> Validity {
        if now < self.not_before {
            Validity::NotYetValid
        } else if now >= self.not_after {
            Validity::Expired
        } else {
            let days = (self.not_after - now) / 86_400;
            if days < EXPIRING_DAYS {
                Validity::Expiring(days)
            } else {
                Validity::Valid
            }
        }
    }
}

/// Names come from the file: control characters (line breaks in a crafted subject) never reach a label or a log.
fn clean(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// SHA-256 of DER bytes, lowercase hex.
pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().fold(String::new(), |mut out, b| {
        use fmt::Write as _;
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// What the file is, by its content.
pub fn detect(bytes: &[u8]) -> Result<FileKind, CertError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(CertError::TooLarge);
    }
    if find(bytes, b"-----BEGIN ").is_some() {
        return Ok(FileKind::Pem);
    }
    // PFX ::= SEQUENCE { version INTEGER (3), authSafe ContentInfo, … }
    if let Some(body) = sequence_body(bytes)
        && body.starts_with(&[0x02, 0x01, 0x03])
    {
        return Ok(FileKind::Pkcs12);
    }
    if CertInfo::of_der(bytes).is_ok() {
        return Ok(FileKind::Der);
    }
    Err(CertError::Unknown)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The content of a DER SEQUENCE at the start of `bytes` (definite length only).
fn sequence_body(bytes: &[u8]) -> Option<&[u8]> {
    let (&tag, rest) = bytes.split_first()?;
    if tag != 0x30 {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let len = rest[..n].iter().fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
        (len, &rest[n..])
    };
    rest.get(..len)
}

/// A PKCS#12 identity: the client certificate and how many certificates its chain holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub info: CertInfo,
    pub chain: usize,
}

fn open_pkcs12(bytes: &[u8], passphrase: &str) -> Result<KeyStore, CertError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(CertError::TooLarge);
    }
    KeyStore::from_pkcs12(bytes, passphrase, Pkcs12ImportPolicy::Strict).map_err(|e| match e {
        p12_keystore::error::Error::MacError(_)
        | p12_keystore::error::Error::Pkcs5Error(_)
        | p12_keystore::error::Error::UnpadError => CertError::WrongPassphrase,
        other => CertError::Unreadable(other.to_string()),
    })
}

/// Opens a PKCS#12 file with its passphrase ("" = none) and returns its client certificate.
pub fn read_pkcs12(bytes: &[u8], passphrase: &str) -> Result<Identity, CertError> {
    let store = open_pkcs12(bytes, passphrase)?;
    let (_, chain) = store.private_key_chain().ok_or(CertError::NoKey)?;
    let leaf = chain.certs().first().ok_or(CertError::NoCertificate)?;
    Ok(Identity {
        info: CertInfo::of_der(leaf.as_der())?,
        chain: chain.certs().len(),
    })
}

/// The PKCS#12 curl gets: the file's key and chain, encrypted again with AES-256 / PBKDF2 and an HMAC-SHA256 MAC under
/// `new_passphrase` (random, per app run). Only the identity travels – other entries of the file stay out.
pub fn normalize_pkcs12(bytes: &[u8], passphrase: &str, new_passphrase: &str) -> Result<Vec<u8>, CertError> {
    let store = open_pkcs12(bytes, passphrase)?;
    let (alias, chain) = store.private_key_chain().ok_or(CertError::NoKey)?;
    let mut out = KeyStore::new();
    out.add_entry(alias, KeyStoreEntry::PrivateKeyChain(chain.clone()));
    out.writer(new_passphrase)
        .encryption_algorithm(EncryptionAlgorithm::PbeWithHmacSha256AndAes256)
        .encryption_iterations(NORMALIZED_ITERATIONS)
        .mac_algorithm(MacAlgorithm::HmacSha256)
        .mac_iterations(NORMALIZED_ITERATIONS)
        .write()
        .map_err(|e| CertError::Unreadable(e.to_string()))
}

/// A PEM file: its first certificate and whether a private key is in it too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PemFile {
    pub info: CertInfo,
    pub has_key: bool,
    /// The key in the file is encrypted (PKCS#8 `ENCRYPTED PRIVATE KEY` or an OpenSSL `Proc-Type: 4,ENCRYPTED` key).
    pub key_encrypted: bool,
}

/// PEM blocks with labels; a file with text around the blocks (OpenSSL's "Bag Attributes") is fine.
fn pem_blocks(bytes: &[u8]) -> Vec<(String, Vec<u8>, bool)> {
    let text = String::from_utf8_lossy(bytes);
    let mut blocks = Vec::new();
    let mut rest = text.as_ref();
    while let Some(start) = rest.find("-----BEGIN ") {
        let after = &rest[start + 11..];
        let Some(label_end) = after.find("-----") else { break };
        let label = after[..label_end].to_owned();
        let body_start = &after[label_end + 5..];
        let end_marker = format!("-----END {label}-----");
        let Some(body_end) = body_start.find(&end_marker) else {
            break;
        };
        let body = &body_start[..body_end];
        let encrypted_header = body.contains("Proc-Type: 4,ENCRYPTED");
        let b64: String = body
            .lines()
            .filter(|l| !l.contains(':'))
            .flat_map(|l| l.chars().filter(|c| !c.is_whitespace()))
            .collect();
        let der = base64::engine::general_purpose::STANDARD
            .decode(b64.as_bytes())
            .unwrap_or_default();
        blocks.push((label, der, encrypted_header));
        rest = &body_start[body_end + end_marker.len()..];
    }
    blocks
}

pub fn read_pem(bytes: &[u8]) -> Result<PemFile, CertError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(CertError::TooLarge);
    }
    let blocks = pem_blocks(bytes);
    let cert = blocks
        .iter()
        .find(|(label, _, _)| label == "CERTIFICATE" || label == "TRUSTED CERTIFICATE")
        .ok_or(CertError::NoCertificate)?;
    let key = blocks.iter().find(|(label, _, _)| label.ends_with("PRIVATE KEY"));
    Ok(PemFile {
        info: CertInfo::of_der(&cert.1)?,
        has_key: key.is_some(),
        key_encrypted: key.is_some_and(|(label, _, header)| label == "ENCRYPTED PRIVATE KEY" || *header),
    })
}

/// A PEM key file: whether it holds a private key and whether that is encrypted.
pub fn read_pem_key(bytes: &[u8]) -> Result<bool, CertError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(CertError::TooLarge);
    }
    pem_blocks(bytes)
        .iter()
        .find(|(label, _, _)| label.ends_with("PRIVATE KEY"))
        .map(|(label, _, header)| label == "ENCRYPTED PRIVATE KEY" || *header)
        .ok_or(CertError::NoKey)
}

/// The first certificate of a CA file (PEM or DER) – a CA file may hold several, curl reads them all.
pub fn read_ca(bytes: &[u8]) -> Result<CertInfo, CertError> {
    match detect(bytes)? {
        FileKind::Pem => read_pem(bytes).map(|p| p.info),
        FileKind::Der => CertInfo::of_der(bytes),
        FileKind::Pkcs12 => Err(CertError::Unknown),
    }
}

/// DER certificates as one PEM text (a CA from the Keychain for curl's `cacert`).
pub fn to_pem(ders: &[Vec<u8>]) -> String {
    let mut out = String::new();
    for der in ders {
        let b64 = base64::engine::general_purpose::STANDARD.encode(der);
        out.push_str("-----BEGIN CERTIFICATE-----\n");
        for chunk in b64.as_bytes().chunks(64) {
            out.push_str(&String::from_utf8_lossy(chunk));
            out.push('\n');
        }
        out.push_str("-----END CERTIFICATE-----\n");
    }
    out
}

/// Whether a failed curl call is tried once more with TLS 1.2 (`tls-max = 1.2`).
///
/// Apple's `/usr/bin/curl` (`LibreSSL` 3.3.6) against a TLS 1.3 server built with `OpenSSL` 4 ends the handshake with
/// "tlsv1 alert decode error" as soon as the server asks for a client certificate – with a valid certificate as well
/// as without one; with TLS 1.2 the same certificate works, and without one the real cause (no certificate, server
/// not trusted) shows (macOS CI 2026-12-19; an `OpenSSL` curl never sees it). The error comes in the handshake, before
/// curl sent the request, so the second try never sends a request twice.
pub fn retry_with_tls12(error: &str) -> bool {
    let t = error.to_ascii_lowercase();
    t.contains("libressl") && t.contains("alert decode error")
}

/// What a curl error about TLS means for the user, with the next step (ADR 0070) – `None` for other errors. `text` is
/// curl's stderr; the TLS libraries word their alerts differently (OpenSSL / `LibreSSL` "alert …", Schannel
/// `SEC_E_…`), so several spellings are matched.
pub fn explain_tls_error(text: &str) -> Option<&'static str> {
    let t = text.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if has(&["certificate required", "certificate_required", "alert number 116"]) {
        Some("The server asks for a client certificate – choose one under Login → Certificate")
    } else if has(&["unknown ca", "unknown_ca", "alert number 48"]) {
        Some("The server does not accept the client certificate's issuer – ask its operator which certificate to use")
    } else if has(&[
        "bad certificate",
        "bad_certificate",
        "certificate unknown",
        "certificate_unknown",
        "certificate expired",
        "certificate revoked",
        "alert number 42",
        "alert number 46",
    ]) {
        Some("The server refused the client certificate (expired, revoked or not the one it expects)")
    } else if has(&[
        "unable to set private key",
        "key values mismatch",
        "private key does not match",
    ]) {
        Some("The certificate and the key file do not belong together – choose the key that matches the certificate")
    } else if has(&[
        "could not load pem client certificate",
        "could not load p12 client certificate",
        "unable to set client certificate",
        "could not parse pkcs12",
        "mac verify",
    ]) {
        Some("curl could not read the client certificate – choose the file again and check its passphrase")
    } else if has(&[
        "unable to get local issuer certificate",
        "self-signed certificate",
        "self signed certificate",
        "unable to verify the first certificate",
        "sec_e_untrusted_root",
        "certificate verify failed",
    ]) {
        Some("The server's own certificate is not trusted – choose its CA under Login → Own CA")
    } else if has(&[
        "no alternative certificate subject name",
        "subjectaltname",
        "sec_e_wrong_principal",
    ]) {
        Some("The server's certificate is for another host name – use the name the certificate was issued for")
    } else {
        None
    }
}

/// Base64 of a kept Keychain copy (sealed as JSON text in `secrets.bin`).
pub fn to_base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(text.as_bytes()).ok()
}

/// A passphrase from 24 random bytes (hex – plain ASCII, so every PKCS#12 implementation encodes it alike).
pub fn passphrase(random: &[u8; 24]) -> String {
    random.iter().fold(String::new(), |mut out, b| {
        use fmt::Write as _;
        let _ = write!(out, "{b:02x}");
        out
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    pub(crate) const PASS: &str = "Straße-1";

    #[test]
    fn detects_by_content() {
        assert_eq!(
            detect(include_bytes!("testdata/client-modern.p12")),
            Ok(FileKind::Pkcs12)
        );
        assert_eq!(
            detect(include_bytes!("testdata/client-legacy.p12")),
            Ok(FileKind::Pkcs12)
        );
        assert_eq!(detect(include_bytes!("testdata/client.pem")), Ok(FileKind::Pem));
        assert_eq!(detect(b"hello"), Err(CertError::Unknown));
        assert_eq!(detect(&vec![0u8; MAX_FILE_BYTES + 1]), Err(CertError::TooLarge));
    }

    #[test]
    fn reads_modern_and_legacy_pkcs12() {
        for file in [
            &include_bytes!("testdata/client-modern.p12")[..],
            &include_bytes!("testdata/client-legacy.p12")[..],
        ] {
            let id = read_pkcs12(file, PASS).unwrap();
            assert_eq!(id.info.name, "Max Mustermann");
            assert_eq!(id.info.issuer, "Shop Test Root CA");
            assert!(id.info.client_auth && !id.info.ca);
            assert_eq!(id.chain, 2);
            assert_eq!(read_pkcs12(file, "wrong"), Err(CertError::WrongPassphrase));
            assert_eq!(read_pkcs12(file, ""), Err(CertError::WrongPassphrase));
        }
    }

    #[test]
    fn normalized_file_opens_with_the_new_passphrase_only() {
        let original = include_bytes!("testdata/client-legacy.p12");
        let pass = passphrase(&[7; 24]);
        let out = normalize_pkcs12(original, PASS, &pass).unwrap();
        let id = read_pkcs12(&out, &pass).unwrap();
        assert_eq!(id.info, read_pkcs12(original, PASS).unwrap().info);
        assert_eq!(read_pkcs12(&out, PASS), Err(CertError::WrongPassphrase));
    }

    #[test]
    fn pem_files() {
        let plain = read_pem(include_bytes!("testdata/client.pem")).unwrap();
        assert_eq!(plain.info.name, "Max Mustermann");
        assert!(!plain.has_key);
        let both = read_pem(include_bytes!("testdata/client-with-key.pem")).unwrap();
        assert!(both.has_key && !both.key_encrypted);
        assert_eq!(read_pem_key(include_bytes!("testdata/client-key-enc.pem")), Ok(true));
        assert_eq!(read_pem_key(include_bytes!("testdata/client.key")), Ok(false));
        assert_eq!(
            read_pem_key(include_bytes!("testdata/client.pem")),
            Err(CertError::NoKey)
        );
        let ca = read_ca(include_bytes!("testdata/ca.pem")).unwrap();
        assert!(ca.ca);
        assert_eq!(ca.name, "Shop Test Root CA");
    }

    #[test]
    fn validity_states() {
        let info = read_pem(include_bytes!("testdata/client.pem")).unwrap().info;
        assert_eq!(info.validity(info.not_before - 1), Validity::NotYetValid);
        assert_eq!(info.validity(info.not_before + 1), Validity::Valid);
        assert_eq!(info.validity(info.not_after - 3 * 86_400 - 10), Validity::Expiring(3));
        assert_eq!(info.validity(info.not_after), Validity::Expired);
    }

    #[test]
    fn pem_round_trip() {
        let pem = to_pem(&[vec![1, 2, 3]]);
        assert!(pem.starts_with("-----BEGIN CERTIFICATE-----\nAQID\n"));
        assert_eq!(pem_blocks(pem.as_bytes())[0].1, vec![1, 2, 3]);
    }
}
