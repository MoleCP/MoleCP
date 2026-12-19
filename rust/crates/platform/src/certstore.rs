//! The system's certificate store for client certificates (ADR 0070): the macOS Keychain and the Windows store
//! `CurrentUser\MY` – what the browser offers in its certificate picker. Linux has no common store for applications
//! (browsers keep their own NSS databases), so it offers files only.
//!
//! Listing reads certificates (public data) and never asks for a password. Only `export_identity` (macOS) touches a
//! key: macOS asks the user, and keys bound to a token (Secure Enclave, smart card) cannot leave the Keychain.
//! Windows' curl (Schannel) uses a store entry by its thumbprint, so nothing is exported there.

/// Which store this computer has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreKind {
    Keychain,
    Windows,
}

pub const fn store_kind() -> Option<StoreKind> {
    if cfg!(target_os = "macos") {
        Some(StoreKind::Keychain)
    } else if cfg!(windows) {
        Some(StoreKind::Windows)
    } else {
        None
    }
}

/// One certificate with a private key in the store.
#[derive(Debug, Clone)]
pub struct StoreIdentity {
    pub der: Vec<u8>,
    /// Windows: SHA-1 thumbprint (Schannel's name of the entry); empty on macOS.
    pub thumbprint: String,
    /// Where the key lives, when it is not usable through curl: `Some("…")` = the reason.
    pub unusable: Option<String>,
    /// Shown next to the entry ("Keychain", "smart card", "Personal").
    pub place: String,
}

/// Why an export failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportError {
    /// The user denied or cancelled the macOS prompt.
    Denied,
    /// No identity with that certificate any more (renewed or removed).
    NotFound,
    /// No store on this system.
    Unsupported,
    Failed(String),
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Denied => write!(
                f,
                "macOS did not allow MoleCP to use the certificate – try again and allow it"
            ),
            Self::NotFound => write!(f, "the certificate is no longer in the Keychain (renewed or removed?)"),
            Self::Unsupported => write!(f, "this system has no certificate store MoleCP can use"),
            Self::Failed(e) => write!(f, "{e}"),
        }
    }
}

/// The identities (certificate + private key) of the user's store.
pub fn identities() -> Result<Vec<StoreIdentity>, String> {
    imp::identities()
}

/// CA certificates the user's store marks as trusted beyond the system's roots (macOS user / admin trust settings –
/// where company CAs are installed). Windows' Schannel trusts its store already, Linux has none: empty there.
pub fn trusted_cas() -> Result<Vec<Vec<u8>>, String> {
    imp::trusted_cas()
}

/// macOS: the identity whose certificate `matches` as PKCS#12 under `passphrase` (macOS asks the user).
pub fn export_identity(matches: &dyn Fn(&[u8]) -> bool, passphrase: &str) -> Result<Vec<u8>, ExportError> {
    imp::export_identity(matches, passphrase)
}

/// Windows: how Schannel's curl names an entry of `CurrentUser\MY` in `--cert`.
pub fn windows_store_reference(thumbprint: &str) -> String {
    format!("CurrentUser\\MY\\{thumbprint}")
}

#[cfg(target_os = "macos")]
mod imp {
    use core_foundation::base::TCFType as _;
    use security_framework::identity::SecIdentity;
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit, Reference, SearchResult};
    use security_framework::trust_settings::{Domain, TrustSettings};

    use super::{ExportError, StoreIdentity};

    /// `errSecItemNotFound`: an empty search, not an error.
    const ITEM_NOT_FOUND: i32 = -25300;
    /// `userCanceledErr`, `errSecAuthFailed`: the user said no.
    const DENIED: [i32; 2] = [-128, -25293];

    fn all() -> Result<Vec<SecIdentity>, String> {
        match ItemSearchOptions::new()
            .class(ItemClass::identity())
            .load_refs(true)
            .limit(Limit::All)
            .search()
        {
            Ok(results) => Ok(results
                .into_iter()
                .filter_map(|r| match r {
                    SearchResult::Ref(Reference::Identity(id)) => Some(id),
                    _ => None,
                })
                .collect()),
            Err(e) if e.code() == ITEM_NOT_FOUND => Ok(Vec::new()),
            Err(e) => Err(format!("the Keychain could not be read: {e}")),
        }
    }

    /// A key bound to a token (`kSecAttrTokenID`: Secure Enclave, smart card) never leaves it – curl cannot use it.
    fn token_bound(id: &SecIdentity) -> bool {
        let Ok(key) = id.private_key() else { return false };
        // "tkid" is the value of `kSecAttrTokenID` – a documented, stable attribute key
        let token = core_foundation::string::CFString::from_static_string("tkid");
        key.attributes().find(token.as_CFTypeRef()).is_some()
    }

    pub fn identities() -> Result<Vec<StoreIdentity>, String> {
        Ok(all()?
            .into_iter()
            .filter_map(|id| {
                let der = id.certificate().ok()?.to_der();
                let bound = token_bound(&id);
                Some(StoreIdentity {
                    der,
                    thumbprint: String::new(),
                    unusable: bound.then(|| {
                        "its key can't leave the Keychain (Secure Enclave, smart card or a company profile)".to_owned()
                    }),
                    place: if bound { "token" } else { "Keychain" }.to_owned(),
                })
            })
            .collect())
    }

    pub fn trusted_cas() -> Result<Vec<Vec<u8>>, String> {
        let mut out = Vec::new();
        for domain in [Domain::User, Domain::Admin] {
            let certs = TrustSettings::new(domain)
                .iter()
                .map_err(|e| format!("the Keychain's trust settings could not be read: {e}"))?;
            out.extend(certs.map(|c| c.to_der()));
        }
        Ok(out)
    }

    pub fn export_identity(matches: &dyn Fn(&[u8]) -> bool, passphrase: &str) -> Result<Vec<u8>, ExportError> {
        let identity = all()
            .map_err(ExportError::Failed)?
            .into_iter()
            .find(|id| id.certificate().is_ok_and(|c| matches(&c.to_der())))
            .ok_or(ExportError::NotFound)?;
        crate::ffi::keychain::export_pkcs12(&identity, passphrase).map_err(|status| {
            if DENIED.contains(&status) {
                ExportError::Denied
            } else {
                ExportError::Failed(format!(
                    "macOS did not export the certificate's key (error {status}) – its key may not be allowed to leave \
                     the Keychain"
                ))
            }
        })
    }
}

#[cfg(windows)]
mod imp {
    use super::{ExportError, StoreIdentity};

    pub fn identities() -> Result<Vec<StoreIdentity>, String> {
        let certs = crate::ffi::windows::personal_certificates()
            .map_err(|e| format!("the Windows certificate store could not be read: {e}"))?;
        Ok(certs
            .into_iter()
            .filter(|c| c.has_key)
            .map(|c| StoreIdentity {
                der: c.der,
                thumbprint: c.thumbprint,
                unusable: None,
                place: "Personal".to_owned(),
            })
            .collect())
    }

    /// Schannel's curl already trusts the Windows root store – no own CA list is offered there.
    #[allow(clippy::unnecessary_wraps)] // same signature on every system
    pub fn trusted_cas() -> Result<Vec<Vec<u8>>, String> {
        Ok(Vec::new())
    }

    pub fn export_identity(_: &dyn Fn(&[u8]) -> bool, _: &str) -> Result<Vec<u8>, ExportError> {
        Err(ExportError::Unsupported)
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::{ExportError, StoreIdentity};

    #[allow(clippy::unnecessary_wraps)] // same signature on every system
    pub fn identities() -> Result<Vec<StoreIdentity>, String> {
        Ok(Vec::new())
    }

    #[allow(clippy::unnecessary_wraps)]
    pub fn trusted_cas() -> Result<Vec<Vec<u8>>, String> {
        Ok(Vec::new())
    }

    pub fn export_identity(_: &dyn Fn(&[u8]) -> bool, _: &str) -> Result<Vec<u8>, ExportError> {
        Err(ExportError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_reference_names_the_personal_store() {
        assert_eq!(windows_store_reference("ab12"), "CurrentUser\\MY\\ab12");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_offers_files_only() {
        assert_eq!(store_kind(), None);
        assert!(identities().is_ok_and(|l| l.is_empty()));
        assert_eq!(export_identity(&|_| true, "x"), Err(ExportError::Unsupported));
    }
}
