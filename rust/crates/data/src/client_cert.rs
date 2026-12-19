//! Client certificates and own CAs of API / MCP module and Monitor check logins (ADR 0070): what curl gets for one
//! request, the Keychain export kept for the app run, the optional sealed copy in `secrets.bin`, and the details the
//! certificate rows and pickers show.
//!
//! - A PKCS#12 file (`.p12` / `.pfx`, also old RC2 / 3DES exports) and a Keychain identity reach curl as a PKCS#12
//!   that MoleCP wrote for the call ([`molecp_api::client_cert::normalize_pkcs12`]) – in a `MemFile` (Linux memfd,
//!   elsewhere a 0600 file in the private temp folder, removed after the call) under a random passphrase that exists
//!   only in memory and in curl's stdin config.
//! - A PEM certificate (+ key) goes to curl as it is (as before ADR 0070).
//! - Windows: a certificate store entry is named to Schannel's curl by its thumbprint – the key never leaves the
//!   store.
//! - A Keychain CA is written as PEM into a `MemFile` for `cacert`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use molecp_api::client_cert::{self as pure, CertError, CertInfo, FileKind, Validity};
use molecp_engine::settings::{CaChoice, ClientIdentity, TlsFiles};
use molecp_platform::certstore::{self, ExportError, StoreKind};
use molecp_platform::memfile::MemFile;
use serde::{Deserialize, Serialize};

use crate::access::{Secret, SecretAccess, StoredSecret};

/// Secret store account of a kept Keychain copy (`client-cert <sha256>`) – one per certificate, shared by every
/// module that uses it.
pub const COPY_PREFIX: &str = "client-cert ";

pub fn copy_account(sha256: &str) -> String {
    format!("{COPY_PREFIX}{sha256}")
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> i64 {
    molecp_platform::time::unix_now()
}

/// Why the certificate part of a login failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertProblem {
    /// The Keychain export needs the user (a background call never prompts) or the saved values are locked.
    Locked,
    Failed(String),
}

/// What the TLS choices add to one curl call; the files live until the parts are dropped (after curl ended).
#[derive(Debug, Default)]
pub struct TlsParts {
    pub options: Vec<(&'static str, Option<String>)>,
    pub files: Vec<Arc<MemFile>>,
}

/// A PKCS#12 ready for curl: encrypted under `pass` (random, app run only).
#[derive(Clone)]
struct Ready {
    p12: Vec<u8>,
    pass: String,
    generation: u64,
}

/// The kept copy as sealed in `secrets.bin`.
#[derive(Serialize, Deserialize)]
struct Copy {
    p12: String,
    pass: String,
}

/// Keychain exports of this app run, by certificate SHA-256 – forgotten with the lock.
#[derive(Default)]
pub struct Certificates {
    exports: Mutex<HashMap<String, Ready>>,
    /// One Keychain export at a time: parallel calls of one module would each make macOS ask.
    exporting: Mutex<()>,
}

impl std::fmt::Debug for Certificates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Certificates").finish_non_exhaustive()
    }
}

/// The one cache of the app run – API modules, MCP servers and Monitor checks with the same certificate share one
/// export (one macOS prompt).
pub fn shared() -> &'static Certificates {
    static SHARED: std::sync::LazyLock<Certificates> = std::sync::LazyLock::new(Certificates::default);
    &SHARED
}

fn random_pass() -> Result<String, CertProblem> {
    let bytes =
        molecp_platform::ids::random_bytes(24).map_err(|e| CertProblem::Failed(format!("no random numbers: {e}")))?;
    let mut array = [0u8; 24];
    array.copy_from_slice(&bytes[..24.min(bytes.len())]);
    Ok(pure::passphrase(&array))
}

fn temp_dir() -> PathBuf {
    molecp_platform::paths::temp_work_dir()
}

fn mem_file(contents: &[u8]) -> Result<Arc<MemFile>, CertProblem> {
    MemFile::create("molecp-cert", contents, &temp_dir())
        .map(Arc::new)
        .map_err(|e| CertProblem::Failed(format!("the certificate could not be handed to curl: {e}")))
}

/// Reads a chosen file, capped (certificates are small; the file is untrusted input).
pub fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > pure::MAX_FILE_BYTES as u64 {
        return Err(CertError::TooLarge.to_string());
    }
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

impl Certificates {
    /// The curl options of the client certificate (`mtls`) and the own CA. `cert_pass`: the saved passphrase of a
    /// file. `interactive`: a Keychain export may ask the user (never in background calls).
    pub fn parts(
        &self,
        secrets: &dyn SecretAccess,
        tls: &TlsFiles,
        mtls: bool,
        cert_pass: &str,
        interactive: bool,
    ) -> Result<TlsParts, CertProblem> {
        let mut parts = TlsParts::default();
        if mtls {
            match tls.identity() {
                ClientIdentity::None => {
                    return Err(CertProblem::Failed(
                        "the client certificate is not chosen on this device (Your settings → Login → Certificate)"
                            .into(),
                    ));
                }
                ClientIdentity::File { .. } if !files_usable() => {
                    return Err(CertProblem::Failed(WINDOWS_FILE.into()));
                }
                ClientIdentity::File { path, key } => file_parts(&path, key.as_deref(), cert_pass, &mut parts)?,
                ClientIdentity::Keychain { sha256 } => {
                    let ready = self.keychain(secrets, &sha256, interactive)?;
                    p12_parts(&ready.p12, &ready.pass, &mut parts)?;
                }
                ClientIdentity::CertStore { sha1 } => {
                    if certstore::store_kind() != Some(StoreKind::Windows) {
                        return Err(CertProblem::Failed(
                            "the certificate was chosen from the Windows certificate store – choose it again on this \
                             computer"
                                .into(),
                        ));
                    }
                    parts
                        .options
                        .push(("cert", Some(certstore::windows_store_reference(&sha1))));
                }
            }
        }
        match tls.ca() {
            CaChoice::System => {}
            CaChoice::File(path) => parts.options.push(("cacert", Some(path))),
            CaChoice::Keychain { sha256 } => {
                let cas = certstore::trusted_cas().map_err(CertProblem::Failed)?;
                let der = cas
                    .into_iter()
                    .find(|der| pure::fingerprint(der) == sha256)
                    .ok_or_else(|| {
                        CertProblem::Failed(
                            "the CA chosen under Own CA is no longer trusted in the Keychain – choose it again".into(),
                        )
                    })?;
                let file = mem_file(pure::to_pem(&[der]).as_bytes())?;
                parts
                    .options
                    .push(("cacert", Some(file.path().to_string_lossy().into_owned())));
                parts.files.push(file);
            }
        }
        Ok(parts)
    }

    /// The Keychain identity ready for curl: this run's export, else the kept copy, else a new export (asks).
    fn keychain(&self, secrets: &dyn SecretAccess, sha256: &str, interactive: bool) -> Result<Ready, CertProblem> {
        let generation = secrets.lock_generation();
        let cached = |this: &Self| {
            let mut exports = locked(&this.exports);
            exports.retain(|_, r| r.generation == generation);
            exports.get(sha256).cloned()
        };
        if let Some(ready) = cached(self) {
            return Ok(ready);
        }
        match secrets.stored_secret(&copy_account(sha256), interactive) {
            StoredSecret::Found(text) => {
                if let Ok(copy) = serde_json::from_str::<Copy>(text.expose())
                    && let Some(p12) = pure::from_base64(&copy.p12)
                {
                    let ready = Ready {
                        p12,
                        pass: copy.pass,
                        generation,
                    };
                    locked(&self.exports).insert(sha256.to_owned(), ready.clone());
                    return Ok(ready);
                }
            }
            StoredSecret::Locked | StoredSecret::Unreadable if !interactive => return Err(CertProblem::Locked),
            // not saved, or locked while the user is there: export from the Keychain below
            StoredSecret::NotSaved | StoredSecret::Locked | StoredSecret::Unreadable => {}
        }
        if !interactive {
            return Err(CertProblem::Locked);
        }
        let _one = locked(&self.exporting);
        if let Some(ready) = cached(self) {
            return Ok(ready);
        }
        let ready = export(secrets, sha256, generation)?;
        locked(&self.exports).insert(sha256.to_owned(), ready.clone());
        Ok(ready)
    }

    /// "Keep a copy" of a Keychain certificate (off by default): on = export now (macOS asks) and seal it in
    /// `secrets.bin`; off = remove the copy.
    pub fn keep_copy(&self, secrets: &dyn SecretAccess, sha256: &str, keep: bool) -> Result<(), String> {
        let account = copy_account(sha256);
        if !keep {
            secrets.delete(&account);
            return Ok(());
        }
        let ready = self.keychain(secrets, sha256, true).map_err(|e| match e {
            CertProblem::Locked => "the saved values stay locked – unlock them, then try again".to_owned(),
            CertProblem::Failed(text) => text,
        })?;
        let copy = Copy {
            p12: pure::to_base64(&ready.p12),
            pass: ready.pass,
        };
        let text = serde_json::to_string(&copy).map_err(|e| e.to_string())?;
        secrets.save(&account, &Secret::new(text));
        Ok(())
    }

    /// Whether a copy is kept – `None` while the saved values are locked (never prompts).
    pub fn has_copy(secrets: &dyn SecretAccess, sha256: &str) -> Option<bool> {
        match secrets.stored_secret(&copy_account(sha256), false) {
            StoredSecret::Found(_) => Some(true),
            StoredSecret::NotSaved => Some(false),
            StoredSecret::Locked | StoredSecret::Unreadable => None,
        }
    }
}

/// Exports one identity (macOS asks the user, through the focus handling) and writes it again for curl.
fn export(secrets: &dyn SecretAccess, sha256: &str, generation: u64) -> Result<Ready, CertProblem> {
    let export_pass = random_pass()?;
    let mut result = Err(ExportError::NotFound);
    secrets.system_prompt(&mut || {
        result = certstore::export_identity(&|der| pure::fingerprint(der) == sha256, &export_pass);
    });
    let exported = result.map_err(|e| CertProblem::Failed(e.to_string()))?;
    // macOS writes RC2 / 3DES – rewritten so every curl reads it (OpenSSL 3 refuses those without its legacy provider)
    let pass = random_pass()?;
    let p12 = pure::normalize_pkcs12(&exported, &export_pass, &pass)
        .map_err(|e| CertProblem::Failed(format!("the Keychain export could not be read: {e}")))?;
    Ok(Ready { p12, pass, generation })
}

fn p12_parts(p12: &[u8], pass: &str, parts: &mut TlsParts) -> Result<(), CertProblem> {
    let file = mem_file(p12)?;
    parts.options.push(("cert-type", Some("P12".into())));
    parts
        .options
        .push(("cert", Some(file.path().to_string_lossy().into_owned())));
    parts.options.push(("pass", Some(pass.to_owned())));
    parts.files.push(file);
    Ok(())
}

fn file_parts(path: &str, key: Option<&str>, cert_pass: &str, parts: &mut TlsParts) -> Result<(), CertProblem> {
    let failed = |e: String| CertProblem::Failed(format!("client certificate {}: {e}", file_name(path)));
    let bytes = read_file(Path::new(path)).map_err(&failed)?;
    match pure::detect(&bytes).map_err(|e| failed(e.to_string()))? {
        FileKind::Pkcs12 => {
            let pass = random_pass()?;
            let p12 = pure::normalize_pkcs12(&bytes, cert_pass, &pass).map_err(|e| match e {
                CertError::WrongPassphrase if cert_pass.is_empty() => {
                    failed("the file needs its passphrase – enter it under Your settings → Login".into())
                }
                CertError::WrongPassphrase => failed(
                    "the saved passphrase does not open the file – enter it again under Your settings → Login".into(),
                ),
                other => failed(other.to_string()),
            })?;
            p12_parts(&p12, &pass, parts)?;
        }
        kind @ (FileKind::Pem | FileKind::Der) => {
            if kind == FileKind::Der {
                parts.options.push(("cert-type", Some("DER".into())));
            }
            parts.options.push(("cert", Some(path.to_owned())));
            if let Some(key) = key {
                parts.options.push(("key", Some(key.to_owned())));
            }
            if !cert_pass.is_empty() {
                parts.options.push(("pass", Some(cert_pass.to_owned())));
            }
        }
    }
    Ok(())
}

// MARK: views for the certificate rows and pickers (public data only – never a key, a passphrase or file content)

/// Where a chosen certificate comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    File,
    Keychain,
    CertStore,
}

/// The chosen client certificate or CA as a row shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CertView {
    pub source: Source,
    /// File name (files) – the folder stays out of the view.
    pub file: Option<String>,
    pub path: Option<String>,
    pub key_path: Option<String>,
    pub kind: Option<FileKind>,
    pub info: Option<CertInfo>,
    pub validity: Option<Validity>,
    /// A PEM certificate without its key: the Key row is needed.
    pub needs_key: bool,
    /// The file / key is encrypted: the passphrase field is shown.
    pub needs_pass: bool,
    /// Keychain: a copy is sealed in the saved values (`None` = locked, cannot tell).
    pub keep_copy: Option<bool>,
    /// Why it cannot be used right now (file gone, no longer in the Keychain, wrong passphrase, …).
    pub problem: Option<String>,
}

impl CertView {
    fn new(source: Source) -> Self {
        Self {
            source,
            file: None,
            path: None,
            key_path: None,
            kind: None,
            info: None,
            validity: None,
            needs_key: false,
            needs_pass: false,
            keep_copy: None,
            problem: None,
        }
    }

    fn with_info(mut self, info: CertInfo) -> Self {
        self.validity = Some(info.validity(now()));
        self.info = Some(info);
        self
    }
}

/// Details of a file the user picked (before or after it is chosen). `pass`: the passphrase typed or saved, to read a
/// PKCS#12's details – a wrong one is a `problem`, never an error.
pub fn describe_file(path: &str, key: Option<&str>, pass: &str) -> CertView {
    let mut view = CertView::new(Source::File);
    view.file = Some(file_name(path));
    view.path = Some(path.to_owned());
    view.key_path = key.map(str::to_owned);
    let bytes = match read_file(Path::new(path)) {
        Ok(b) => b,
        Err(e) => {
            view.problem = Some(e);
            return view;
        }
    };
    match pure::detect(&bytes) {
        Err(e) => view.problem = Some(e.to_string()),
        Ok(kind) => {
            view.kind = Some(kind);
            match kind {
                FileKind::Pkcs12 => {
                    view.needs_pass = true;
                    match pure::read_pkcs12(&bytes, pass) {
                        Ok(identity) => view = view.with_info(identity.info),
                        Err(CertError::WrongPassphrase) if pass.is_empty() => {
                            // an unencrypted-looking file without passphrase: the details show after it is entered
                        }
                        Err(e) => view.problem = Some(e.to_string()),
                    }
                }
                FileKind::Pem => match pure::read_pem(&bytes) {
                    Ok(pem) => {
                        view.needs_key = !pem.has_key && key.is_none();
                        view.needs_pass = pem.key_encrypted
                            || key
                                .and_then(|k| read_file(Path::new(k)).ok())
                                .is_some_and(|k| pure::read_pem_key(&k).unwrap_or(false));
                        view = view.with_info(pem.info);
                    }
                    Err(e) => view.problem = Some(e.to_string()),
                },
                FileKind::Der => {
                    view.needs_key = key.is_none();
                    match CertInfo::of_der(&bytes) {
                        Ok(info) => view = view.with_info(info),
                        Err(e) => view.problem = Some(e.to_string()),
                    }
                }
            }
        }
    }
    view
}

/// The passphrase check when the user saves it (rule 30: checked locally before it is kept): a PKCS#12 file must
/// open with it. Other files: no check possible here (curl reports a wrong PEM key passphrase).
pub fn check_passphrase(tls: &TlsFiles, pass: &str) -> Result<(), String> {
    let ClientIdentity::File { path, .. } = tls.identity() else {
        return Ok(());
    };
    let Ok(bytes) = read_file(Path::new(&path)) else {
        return Ok(());
    };
    if pure::detect(&bytes) == Ok(FileKind::Pkcs12) {
        pure::read_pkcs12(&bytes, pass).map_err(|e| match e {
            CertError::WrongPassphrase => {
                "The passphrase does not open the certificate file – nothing was saved".into()
            }
            other => other.to_string(),
        })?;
    }
    Ok(())
}

/// One entry of the Keychain / certificate store picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreEntry {
    pub info: CertInfo,
    pub validity: Validity,
    /// SHA-1 thumbprint (Windows) – the value chosen there.
    pub thumbprint: String,
    pub place: String,
    /// Greyed with this reason (expired, not for client logins, key can't leave the Keychain).
    pub unusable: Option<String>,
}

/// The identities of this computer's store (no prompt: certificates are public data), usable first.
pub fn store_identities() -> Result<Vec<StoreEntry>, String> {
    let mut out: Vec<StoreEntry> = certstore::identities()?
        .into_iter()
        .filter_map(|id| {
            let info = CertInfo::of_der(&id.der).ok()?;
            let validity = info.validity(now());
            let unusable = id
                .unusable
                .or_else(|| (validity == Validity::Expired).then(|| "Expired".to_owned()))
                .or_else(|| (validity == Validity::NotYetValid).then(|| "Not valid yet".to_owned()))
                .or_else(|| (!info.client_auth).then(|| "Not for client logins".to_owned()));
            Some(StoreEntry {
                info,
                validity,
                thumbprint: id.thumbprint,
                place: id.place,
                unusable,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        (a.unusable.is_some(), a.info.name.to_lowercase()).cmp(&(b.unusable.is_some(), b.info.name.to_lowercase()))
    });
    Ok(out)
}

/// The CAs this computer's Keychain trusts (for Own CA → From Keychain).
pub fn store_cas() -> Result<Vec<StoreEntry>, String> {
    let mut out: Vec<StoreEntry> = certstore::trusted_cas()?
        .into_iter()
        .filter_map(|der| {
            let info = CertInfo::of_der(&der).ok()?;
            let validity = info.validity(now());
            Some(StoreEntry {
                unusable: (validity == Validity::Expired).then(|| "Expired".to_owned()),
                info,
                validity,
                thumbprint: String::new(),
                place: "Keychain".into(),
            })
        })
        .collect();
    out.sort_by_key(|e| e.info.name.to_lowercase());
    Ok(out)
}

/// The chosen client certificate as its row shows it (`None` = nothing chosen).
pub fn describe_identity(secrets: &dyn SecretAccess, tls: &TlsFiles, cert_pass: Option<&str>) -> Option<CertView> {
    match tls.identity() {
        ClientIdentity::None => None,
        ClientIdentity::File { path, key } => {
            let mut view = describe_file(&path, key.as_deref(), cert_pass.unwrap_or(""));
            if !files_usable() {
                view.problem = Some(WINDOWS_FILE.into());
            }
            Some(view)
        }
        ClientIdentity::Keychain { sha256 } => {
            let mut view = CertView::new(Source::Keychain);
            view.keep_copy = Certificates::has_copy(secrets, &sha256);
            match store_identities() {
                Ok(list) => match list.into_iter().find(|e| e.info.sha256 == sha256) {
                    Some(entry) => {
                        view.problem = entry.unusable;
                        view = view.with_info(entry.info);
                    }
                    None => {
                        view.problem = Some(
                            "No longer in the Keychain (renewed or removed?) – choose the certificate again".into(),
                        );
                    }
                },
                Err(e) => view.problem = Some(e),
            }
            Some(view)
        }
        ClientIdentity::CertStore { sha1 } => {
            let mut view = CertView::new(Source::CertStore);
            match store_identities() {
                Ok(list) => match list.into_iter().find(|e| e.thumbprint.eq_ignore_ascii_case(&sha1)) {
                    Some(entry) => {
                        view.problem = entry.unusable;
                        view = view.with_info(entry.info);
                    }
                    None => {
                        view.problem = Some(
                            "No longer in the certificate store (renewed or removed?) – choose the certificate again"
                                .into(),
                        );
                    }
                },
                Err(e) => view.problem = Some(e),
            }
            Some(view)
        }
    }
}

/// The chosen own CA as its row shows it (`None` = the system's trust).
pub fn describe_ca(tls: &TlsFiles) -> Option<CertView> {
    match tls.ca() {
        CaChoice::System => None,
        CaChoice::File(path) => {
            let mut view = CertView::new(Source::File);
            view.file = Some(file_name(&path));
            view.path = Some(path.clone());
            match read_file(Path::new(&path)).and_then(|b| pure::read_ca(&b).map_err(|e| e.to_string())) {
                Ok(info) => view = view.with_info(info),
                Err(e) => view.problem = Some(e),
            }
            Some(view)
        }
        CaChoice::Keychain { sha256 } => {
            let mut view = CertView::new(Source::Keychain);
            match store_cas() {
                Ok(list) => match list.into_iter().find(|e| e.info.sha256 == sha256) {
                    Some(entry) => view = view.with_info(entry.info),
                    None => view.problem = Some("No longer trusted in the Keychain – choose the CA again".into()),
                },
                Err(e) => view.problem = Some(e),
            }
            Some(view)
        }
    }
}

/// Which store pickers this computer offers: `keychain`, `certStore` or none (Linux: files only).
/// Windows' `curl.exe` (Schannel) cannot use a client certificate file: it does not read PEM at all, and a
/// PKCS#12 it imports only for the call (not persisted) fails – EC keys with `SEC_E_UNKNOWN_CREDENTIALS`, RSA keys
/// in the handshake with `SEC_E_INTERNAL_ERROR` (seen on the Windows CI runner 2026-12-19, also with files OpenSSL
/// made). The certificate store is the way there, as for the browser.
pub const WINDOWS_FILE: &str = "Windows' curl can't use a certificate file – import it into your certificate store \
                                (double-click the .p12 / .pfx file), then choose From Certificate Store…";

/// Whether a client certificate may come from a file on this computer (not on Windows – `WINDOWS_FILE`).
pub fn files_usable() -> bool {
    certstore::store_kind() != Some(StoreKind::Windows)
}

pub fn store_name() -> Option<&'static str> {
    match certstore::store_kind() {
        Some(StoreKind::Keychain) => Some("keychain"),
        Some(StoreKind::Windows) => Some("certStore"),
        None => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const PASS: &str = "Straße-1";

    fn testdata(name: &str) -> String {
        format!("{}/../api/src/testdata/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    struct NoSecrets;
    impl SecretAccess for NoSecrets {
        fn stored_secret(&self, _: &str, _: bool) -> StoredSecret {
            StoredSecret::NotSaved
        }
        fn save(&self, _: &str, _: &Secret) {}
        fn delete(&self, _: &str) {}
    }

    fn tls_file(path: &str) -> TlsFiles {
        let mut tls = TlsFiles::default();
        tls.set_identity(ClientIdentity::File {
            path: path.to_owned(),
            key: None,
        });
        tls
    }

    #[test]
    fn legacy_p12_reaches_curl_as_a_new_file_under_a_random_passphrase() {
        // the file logic itself – on Windows `parts` refuses files before it (`files_are_refused_on_windows`)
        let mut parts = TlsParts::default();
        file_parts(&testdata("client-legacy.p12"), None, PASS, &mut parts).unwrap();
        let get = |name: &str| {
            parts
                .options
                .iter()
                .find(|(n, _)| *n == name)
                .and_then(|(_, v)| v.clone())
        };
        assert_eq!(get("cert-type").as_deref(), Some("P12"));
        let pass = get("pass").unwrap();
        assert_ne!(pass, PASS);
        let written = std::fs::read(get("cert").unwrap()).unwrap();
        assert!(pure::read_pkcs12(&written, &pass).is_ok());
        assert_eq!(parts.files.len(), 1);
    }

    #[test]
    fn wrong_passphrase_and_missing_choice_are_named() {
        let certs = Certificates::default();
        let wrong = file_parts(&testdata("client-modern.p12"), None, "x", &mut TlsParts::default());
        assert!(matches!(wrong, Err(CertProblem::Failed(t)) if t.contains("passphrase does not open")));
        let none = certs.parts(&NoSecrets, &TlsFiles::default(), true, "", false);
        assert!(matches!(none, Err(CertProblem::Failed(t)) if t.contains("not chosen")));
        assert!(check_passphrase(&tls_file(&testdata("client-modern.p12")), "x").is_err());
        assert!(check_passphrase(&tls_file(&testdata("client-modern.p12")), PASS).is_ok());
    }

    #[test]
    fn pem_files_go_to_curl_as_they_are() {
        let mut tls = TlsFiles::default();
        tls.set_identity(ClientIdentity::File {
            path: testdata("client.pem"),
            key: Some(testdata("client.key")),
        });
        tls.set_ca(CaChoice::File(testdata("ca.pem")));
        let mut parts = TlsParts::default();
        file_parts(&testdata("client.pem"), Some(&testdata("client.key")), "", &mut parts).unwrap();
        let names: Vec<&str> = parts.options.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, ["cert", "key"]);
        assert!(parts.files.is_empty());
        let view = describe_identity(&NoSecrets, &tls, None).unwrap();
        assert_eq!(view.info.unwrap().name, "Max Mustermann");
        assert!(!view.needs_key);
        assert_eq!(view.problem.is_none(), files_usable());
        assert_eq!(describe_ca(&tls).unwrap().info.unwrap().name, "Shop Test Root CA");
        // the own CA file is used on every computer, Windows included
        let ca_only = Certificates::default()
            .parts(&NoSecrets, &tls, false, "", false)
            .unwrap();
        assert_eq!(ca_only.options, [("cacert", Some(testdata("ca.pem")))]);
    }

    #[test]
    fn files_are_refused_on_windows() {
        let r = Certificates::default().parts(&NoSecrets, &tls_file(&testdata("client.pem")), true, "", false);
        if files_usable() {
            assert!(r.is_ok());
        } else {
            assert_eq!(r.err(), Some(CertProblem::Failed(WINDOWS_FILE.into())));
        }
    }

    #[test]
    fn keychain_choice_never_prompts_in_the_background() {
        let mut tls = TlsFiles::default();
        tls.set_identity(ClientIdentity::Keychain { sha256: "ab".into() });
        let r = Certificates::default().parts(&NoSecrets, &tls, true, "", false);
        assert_eq!(r.err(), Some(CertProblem::Locked));
    }
}
